//! Option A of ADR-0012: a named-pipe server in the process that owns the workspace.
//!
//! Frames are `len u32 LE | JSON`. Every pipe instance is created with a DACL that grants access to
//! the current user only, with `PIPE_REJECT_REMOTE_CLIENTS`, and the first one with
//! `FILE_FLAG_FIRST_PIPE_INSTANCE`, so the server fails instead of joining a pipe another process
//! created under the same name. The first frame of a connection must carry the token the server
//! wrote to the workspace folder; anything else closes the connection unanswered by the handler.

use crate::winsec::{self, UserOnly};
use serde_json::{json, Value};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::timeout;

pub const MAX_FRAME: usize = 1 << 20;
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
pub const IO_TIMEOUT: Duration = Duration::from_secs(10);
const ERROR_PIPE_BUSY: i32 = 231;

pub fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// A pipe name no other run uses: the process id and random bytes.
pub fn unique_name(label: &str) -> String {
    format!(
        "keel-spike-{label}-{}-{}",
        std::process::id(),
        winsec::random_hex(8).expect("random")
    )
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, v: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(v)?;
    let len = u32::try_from(body.len()).map_err(io::Error::other)?;
    w.write_all(&len.to_le_bytes()).await?;
    w.write_all(&body).await?;
    w.flush().await
}

/// `Ok(None)` on a clean end of stream before a frame starts.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Option<Value>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame of {len} bytes"),
        ));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub struct PipeServer {
    path: String,
    security: UserOnly,
    options: ServerOptions,
}

impl PipeServer {
    /// Creates the first instance. Fails when any process already serves a pipe of that name.
    pub fn create(name: &str) -> io::Result<(PipeServer, NamedPipeServer)> {
        let mut first = ServerOptions::new();
        first.first_pipe_instance(true).reject_remote_clients(true);
        let mut options = ServerOptions::new();
        options.reject_remote_clients(true);
        let server = PipeServer {
            path: pipe_path(name),
            security: UserOnly::new()?,
            options,
        };
        // SAFETY: `security` holds a valid SECURITY_ATTRIBUTES for as long as `server` lives.
        let instance = unsafe {
            first.create_with_security_attributes_raw(&server.path, server.security.as_ptr())
        }?;
        Ok((server, instance))
    }

    pub fn next_instance(&self) -> io::Result<NamedPipeServer> {
        // SAFETY: as in `create`.
        unsafe {
            self.options
                .create_with_security_attributes_raw(&self.path, self.security.as_ptr())
        }
    }

    pub fn sddl(&self) -> &str {
        &self.security.sddl
    }
}

pub type Handler = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

/// Accepts connections forever; each one is served on its own task.
pub async fn serve(
    server: PipeServer,
    mut instance: NamedPipeServer,
    token: String,
    handler: Handler,
) -> io::Result<()> {
    let token = Arc::new(token);
    loop {
        instance.connect().await?;
        let connected = instance;
        instance = server.next_instance()?;
        tokio::spawn(serve_connection(connected, token.clone(), handler.clone()));
    }
}

async fn serve_connection(mut conn: NamedPipeServer, token: Arc<String>, handler: Handler) {
    let hello = timeout(HANDSHAKE_TIMEOUT, read_frame(&mut conn)).await;
    let authorized = match &hello {
        Ok(Ok(Some(v))) => v["token"]
            .as_str()
            .is_some_and(|t| constant_time_eq(t.as_bytes(), token.as_bytes())),
        _ => false,
    };
    if !authorized {
        // Best effort: the client learns why; the connection closes either way.
        let _ = timeout(
            IO_TIMEOUT,
            write_frame(&mut conn, &json!({"ok": false, "error": "unauthorized"})),
        )
        .await;
        return;
    }
    if timeout(IO_TIMEOUT, write_frame(&mut conn, &json!({"ok": true})))
        .await
        .is_err()
    {
        return;
    }
    loop {
        let req = match read_frame(&mut conn).await {
            Ok(Some(v)) => v,
            Ok(None) | Err(_) => return,
        };
        let resp = handler(&req);
        match timeout(IO_TIMEOUT, write_frame(&mut conn, &resp)).await {
            Ok(Ok(())) => {}
            _ => return,
        }
    }
}

pub struct PipeClient {
    conn: NamedPipeClient,
}

impl PipeClient {
    /// Opens the pipe, retrying while all instances are busy, until `deadline`. Sends the token as
    /// the first frame when given one and fails unless the server accepts it.
    pub async fn connect(
        name: &str,
        token: Option<&str>,
        wait: Duration,
    ) -> io::Result<PipeClient> {
        let path = pipe_path(name);
        let deadline = Instant::now() + wait;
        let conn = loop {
            match ClientOptions::new().open(&path) {
                Ok(c) => break c,
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Err(e) => return Err(e),
            }
        };
        let mut client = PipeClient { conn };
        if let Some(t) = token {
            let resp = client.request(&json!({ "token": t })).await?;
            if resp["ok"] != json!(true) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("handshake refused: {resp}"),
                ));
            }
        }
        Ok(client)
    }

    /// Sends one frame and waits for the answer. A closed connection is an error.
    pub async fn request(&mut self, v: &Value) -> io::Result<Value> {
        timeout(IO_TIMEOUT, write_frame(&mut self.conn, v))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "write timed out"))??;
        match timeout(IO_TIMEOUT, read_frame(&mut self.conn))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "read timed out"))??
        {
            Some(resp) => Ok(resp),
            None => Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "server closed the connection",
            )),
        }
    }
}

pub fn token_path(ws: &std::path::Path) -> std::path::PathBuf {
    ws.join("pipe.token")
}

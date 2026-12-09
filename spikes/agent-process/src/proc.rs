//! Child processes for the benchmark and the tests: every child is killed and waited for when its
//! guard drops, also when a test fails, and every wait on a child's output has a deadline.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub struct Finished {
    pub status: ExitStatus,
    /// Output lines not consumed by `expect` before the exit.
    pub lines: Vec<String>,
    pub exited_at: Instant,
}

pub struct Spawned {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    pub pid: u32,
}

impl Spawned {
    /// Starts `exe` with piped stdin/stdout; stderr lines are forwarded to stdout's channel with an
    /// `stderr: ` prefix.
    pub fn start(exe: &Path, args: &[String]) -> std::io::Result<Spawned> {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (tx, lines) = channel();
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if tx2.send(format!("stderr: {line}")).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let pid = child.id();
        Ok(Spawned {
            child,
            stdin,
            lines,
            pid,
        })
    }

    /// Waits for the next line that starts with `prefix`; returns it, or every line seen on timeout.
    pub fn expect(&mut self, prefix: &str, timeout: Duration) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if line.starts_with(prefix) => return Ok(line),
                Ok(line) => seen.push(line),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "no line starting with {prefix:?} within {timeout:?}; saw {seen:?}"
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!(
                        "process output ended before {prefix:?}; saw {seen:?}"
                    ))
                }
            }
        }
    }

    /// Every line received so far, without waiting.
    pub fn drain(&mut self) -> Vec<String> {
        self.lines.try_iter().collect()
    }

    pub fn send_line(&mut self, line: &str) -> std::io::Result<()> {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{line}")?;
        stdin.flush()
    }

    /// The exit, if the process has exited; does not wait.
    pub fn try_finish(&mut self) -> Result<Option<Finished>, String> {
        let Some(status) = self.child.try_wait().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let exited_at = Instant::now();
        self.stdin.take();
        // The reader threads end when the pipes close; the channel then disconnects.
        let mut lines = Vec::new();
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(2)) {
            lines.push(line);
        }
        Ok(Some(Finished {
            status,
            lines,
            exited_at,
        }))
    }

    /// Waits for the process to exit, killing it at the deadline.
    pub fn finish(&mut self, timeout: Duration) -> Result<Finished, String> {
        self.stdin.take();
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(f) = self.try_finish()? {
                return Ok(f);
            }
            if Instant::now() >= deadline {
                self.kill();
                return Err(format!(
                    "process {} did not exit within {timeout:?}",
                    self.pid
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            self.kill();
        }
    }
}

/// A directory removed on drop. Created under `KEEL_SPIKE_TMP` when set, else the system temp dir.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(label: &str) -> TempDir {
        let base = std::env::var_os("KEEL_SPIKE_TMP")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let suffix = crate::winsec::random_hex(6).expect("random");
        let dir = base.join(format!("keel-ap-{label}-{}-{suffix}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Path of a binary built next to the current executable (benchmark) or the test's binary.
pub fn sibling_exe(name: &str) -> PathBuf {
    let me = std::env::current_exe().expect("current exe");
    me.parent()
        .expect("exe dir")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

//! The "app": owns the workspace as its own peer, serves the named pipe (option A) and polls the
//! other peers' update logs (option B). Runs until killed.

use keel_agent_process_spike::pipe::{self, Handler, PipeServer};
use keel_agent_process_spike::workspace::{ms, now_unix_ns, PeerChoice, Workspace};
use keel_agent_process_spike::{arg, winsec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn handle(ws: &Mutex<Workspace>, req: &Value) -> Value {
    let mut w = ws.lock().expect("workspace lock");
    let Some(id) = req["id"].as_str() else {
        return json!({"ok": false, "error": "missing id"});
    };
    match req["op"].as_str() {
        Some("read") => match w.read_title(id) {
            Some(v) => json!({"ok": true, "value": v}),
            None => json!({"ok": false, "error": format!("no item {id}")}),
        },
        Some("write") => {
            let Some(value) = req["value"].as_str() else {
                return json!({"ok": false, "error": "missing value"});
            };
            match w.set_title(id, value) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        _ => json!({"ok": false, "error": "unknown op"}),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(arg(&args, "--ws").ok_or("missing --ws <dir>")?);
    let name = arg(&args, "--pipe").ok_or("missing --pipe <name>")?;
    let poll = Duration::from_millis(
        arg(&args, "--poll-ms")
            .map(|s| s.parse().map_err(|_| format!("bad --poll-ms {s}")))
            .transpose()?
            .unwrap_or(100),
    );
    let choice = match arg(&args, "--peer") {
        Some(p) => PeerChoice::Fixed(p.parse().map_err(|_| format!("bad --peer {p}"))?),
        None => PeerChoice::Client("app".into()),
    };

    let t = Instant::now();
    let (w, report) = Workspace::open(&dir, &choice, "person:maintainer", "desktop")
        .map_err(|e| e.to_string())?;
    println!(
        "opened peer={} open_ms={:.1} records={} peers={}",
        w.peer,
        ms(t.elapsed()),
        report.records,
        report.peers
    );
    let ws = Arc::new(Mutex::new(w));

    let token = winsec::random_hex(32).map_err(|e| e.to_string())?;
    let token_file = pipe::token_path(&dir);
    std::fs::write(&token_file, &token)
        .map_err(|e| format!("write {}: {e}", token_file.display()))?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (server, first) = rt
        .block_on(async { PipeServer::create(&name) })
        .map_err(|e| format!("create pipe {name}: {e}"))?;

    let poller = ws.clone();
    std::thread::spawn(move || {
        let mut last_error = None;
        loop {
            std::thread::sleep(poll);
            let t = Instant::now();
            let result = poller.lock().expect("workspace lock").scan();
            match result {
                Ok(picked) => {
                    last_error = None;
                    for p in picked {
                        println!(
                            "imported peer={} records={} unix_ns={} scan_ms={:.2}",
                            p.peer,
                            p.records,
                            now_unix_ns(),
                            ms(t.elapsed())
                        );
                    }
                }
                Err(e) => {
                    if last_error.as_ref() != Some(&e) {
                        println!("scan error: {e}");
                    }
                    last_error = Some(e);
                }
            }
        }
    });

    let h = ws.clone();
    let handler: Handler = Arc::new(move |req| handle(&h, req));
    println!(
        "ready pipe={} sddl={}",
        pipe::pipe_path(&name),
        server.sddl()
    );
    rt.block_on(pipe::serve(server, first, token, handler))
        .map_err(|e| format!("serve: {e}"))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

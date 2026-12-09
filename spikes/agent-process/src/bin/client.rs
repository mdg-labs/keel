//! Option A: sends reads and writes to the running host over its named pipe.
//! `--rounds N` times N reads and then N writes on one connection; otherwise one `--read` and/or
//! one `--write <value>` and exit.

use keel_agent_process_spike::pipe::{self, PipeClient};
use keel_agent_process_spike::workspace::{ms, probe};
use keel_agent_process_spike::{arg, flag};
use keel_crdt_spike::replica::percentile;
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn summary(label: &str, mut d: Vec<Duration>) -> String {
    d.sort();
    format!(
        "{label}: n={} p50={:.3} ms p95={:.3} ms p99={:.3} ms max={:.3} ms",
        d.len(),
        ms(percentile(&d, 0.50)),
        ms(percentile(&d, 0.95)),
        ms(percentile(&d, 0.99)),
        ms(*d.last().unwrap_or(&Duration::ZERO))
    )
}

async fn run(start: Instant) -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ws = PathBuf::from(arg(&args, "--ws").ok_or("missing --ws <dir>")?);
    let name = arg(&args, "--pipe").ok_or("missing --pipe <name>")?;
    let id = match arg(&args, "--id") {
        Some(id) => id,
        None => probe(&ws)?,
    };
    let token_file = pipe::token_path(&ws);
    let token = std::fs::read_to_string(&token_file)
        .map_err(|e| format!("read {}: {e}", token_file.display()))?;

    let t = Instant::now();
    let mut c = PipeClient::connect(&name, Some(&token), Duration::from_secs(5))
        .await
        .map_err(|e| format!("connect: {e}"))?;
    println!("connected connect_and_handshake_ms={:.3}", ms(t.elapsed()));

    let call = |resp: serde_json::Value| -> Result<serde_json::Value, String> {
        if resp["ok"] == json!(true) {
            Ok(resp)
        } else {
            Err(format!("host answered {resp}"))
        }
    };

    if let Some(rounds) = arg(&args, "--rounds") {
        let n: usize = rounds
            .parse()
            .map_err(|_| format!("bad --rounds {rounds}"))?;
        let mut reads = Vec::with_capacity(n);
        for _ in 0..n {
            let t = Instant::now();
            call(
                c.request(&json!({"op": "read", "id": id}))
                    .await
                    .map_err(|e| e.to_string())?,
            )?;
            reads.push(t.elapsed());
        }
        let mut writes = Vec::with_capacity(n);
        for i in 0..n {
            let t = Instant::now();
            let req = json!({"op": "write", "id": id, "value": format!("pipe write {i}")});
            call(c.request(&req).await.map_err(|e| e.to_string())?)?;
            writes.push(t.elapsed());
        }
        let last = call(
            c.request(&json!({"op": "read", "id": id}))
                .await
                .map_err(|e| e.to_string())?,
        )?;
        println!("{}", summary("read round trip", reads));
        println!(
            "{}",
            summary(
                "write round trip (commit + append + fsync on the host)",
                writes
            )
        );
        println!("read after the writes: {}", last["value"]);
    }
    if flag(&args, "--read") {
        let resp = call(
            c.request(&json!({"op": "read", "id": id}))
                .await
                .map_err(|e| e.to_string())?,
        )?;
        println!("read value={}", resp["value"].as_str().unwrap_or_default());
    }
    if let Some(value) = arg(&args, "--write") {
        call(
            c.request(&json!({"op": "write", "id": id, "value": value}))
                .await
                .map_err(|e| e.to_string())?,
        )?;
        println!("written");
    }
    println!("total_ms={:.2}", ms(start.elapsed()));
    Ok(())
}

fn main() {
    let start = Instant::now();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    if let Err(e) = rt.block_on(run(start)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

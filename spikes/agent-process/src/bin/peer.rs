//! Option B: opens the workspace folder as its own CRDT peer, reads and/or writes one item's title
//! through its own update log, and exits. Exit code 3: the peer id is held by another process.

use keel_agent_process_spike::log::Split;
use keel_agent_process_spike::workspace::{
    ms, now_unix_ns, probe, OpenError, PeerChoice, Workspace,
};
use keel_agent_process_spike::{arg, flag};
use std::io::BufRead;
use std::path::PathBuf;
use std::time::Instant;

fn wait_for_line() {
    let mut line = String::new();
    // End of input (the parent closed stdin or died) releases the wait as well.
    let _ = std::io::stdin().lock().read_line(&mut line);
}

fn run(start: Instant) -> Result<(), OpenError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ws = PathBuf::from(arg(&args, "--ws").ok_or("missing --ws <dir>".to_string())?);
    let choice = match arg(&args, "--peer") {
        Some(p) => PeerChoice::Fixed(p.parse().map_err(|_| format!("bad --peer {p}"))?),
        None => PeerChoice::Client(arg(&args, "--client").unwrap_or_else(|| "cli".into())),
    };
    let author = arg(&args, "--author").unwrap_or_else(|| "agent:claude-code".into());
    let client = match &choice {
        PeerChoice::Client(k) => k.clone(),
        PeerChoice::Fixed(_) => "cli".into(),
    };
    let id = match arg(&args, "--id") {
        Some(id) => id,
        None => probe(&ws)?,
    };
    let split = match arg(&args, "--split") {
        Some(s) => Some(Split::parse(&s).ok_or(format!("bad --split {s}"))?),
        None => None,
    };
    let repeat: usize = arg(&args, "--repeat")
        .map(|n| n.parse().map_err(|_| format!("bad --repeat {n}")))
        .transpose()?
        .unwrap_or(1);

    let (mut w, r) = Workspace::open(&ws, &choice, &author, &client)?;
    println!(
        "opened peer={} locks_ms={:.2} snapshot_read_ms={:.2} decode_ms={:.2} logs_ms={:.2} records={} peers={} torn_bytes_dropped={}",
        w.peer,
        ms(r.locks),
        ms(r.snapshot_read),
        ms(r.decode),
        ms(r.logs),
        r.records,
        r.peers,
        r.torn_bytes_dropped
    );
    if flag(&args, "--hold") {
        println!("holding peer={}", w.peer);
        wait_for_line();
    }
    if flag(&args, "--read") {
        let t = Instant::now();
        let value = w.read_title(&id).ok_or(format!("no item {id}"))?;
        println!("read first_read_ms={:.2} value={value}", ms(t.elapsed()));
    }
    if let Some(value) = arg(&args, "--write") {
        for i in 0..repeat {
            let v = if repeat > 1 {
                format!("{value} {i}")
            } else {
                value.clone()
            };
            let t = Instant::now();
            let peer = w.peer;
            match split {
                Some(split) => w.set_title_split(&id, &v, split, || {
                    println!("partial peer={peer}");
                    if flag(&args, "--die-after-partial") {
                        std::process::exit(9);
                    }
                    wait_for_line();
                })?,
                None => w.set_title(&id, &v)?,
            }
            println!(
                "committed peer={} unix_ns={} write_ms={:.2}",
                w.peer,
                now_unix_ns(),
                ms(t.elapsed())
            );
        }
    }
    println!("total_ms={:.2}", ms(start.elapsed()));
    Ok(())
}

fn main() {
    let start = Instant::now();
    match run(start) {
        Ok(()) => {}
        Err(e @ OpenError::Locked(_)) => {
            eprintln!("refused: {e}");
            std::process::exit(3);
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

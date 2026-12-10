//! Measurement driver. Builds the 10,000-item fixture into `--dir`, then times, each in fresh
//! processes: peer-mode cold starts (option B) with and without a running host, the pipe round trip
//! and a client-per-command cold start (option A), and how long the host takes to pick up a log
//! record another process wrote. Every child is stopped when the driver exits or fails.

use keel_agent_process_spike::proc::{sibling_exe, Spawned};
use keel_agent_process_spike::workspace::{create_fixture, ms, now_unix_ns, PeerChoice, Workspace};
use keel_agent_process_spike::{arg, pipe};
use keel_crdt_spike::fixture::Scale;
use keel_crdt_spike::replica::percentile;
use std::path::Path;
use std::time::{Duration, Instant};

const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);

fn stats(label: &str, mut d: Vec<Duration>) {
    d.sort();
    let mean = d.iter().sum::<Duration>() / u32::try_from(d.len().max(1)).expect("few runs");
    println!(
        "{label}: n={} min={:.1} p50={:.1} mean={:.1} p95={:.1} max={:.1} ms",
        d.len(),
        ms(d[0]),
        ms(percentile(&d, 0.50)),
        ms(mean),
        ms(percentile(&d, 0.95)),
        ms(*d.last().expect("non-empty"))
    );
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split(' ')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

/// Runs `exe args` to completion `n` times; returns the wall times from spawn to exit and the
/// output of the last run. Fails on a non-zero exit or when no line starts with `expect`.
fn cold_runs(
    exe: &Path,
    args: &[String],
    n: usize,
    expect: &str,
) -> Result<(Vec<Duration>, Vec<String>), String> {
    let mut times = Vec::with_capacity(n);
    let mut last = Vec::new();
    for _ in 0..n {
        let t = Instant::now();
        let mut p = Spawned::start(exe, args).map_err(|e| e.to_string())?;
        let f = p.finish(PROCESS_TIMEOUT)?;
        if !f.status.success() || !f.lines.iter().any(|l| l.starts_with(expect)) {
            return Err(format!(
                "{} {args:?} exited {:?}: {:?}",
                exe.display(),
                f.status,
                f.lines
            ));
        }
        times.push(f.exited_at - t);
        last = f.lines;
    }
    Ok((times, last))
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn start_host(dir: &Path, pipe_name: &str, poll_ms: u64) -> Result<(Spawned, Duration), String> {
    let t = Instant::now();
    let mut host = Spawned::start(
        &sibling_exe("host"),
        &s(&[
            "--ws",
            &dir.display().to_string(),
            "--pipe",
            pipe_name,
            "--poll-ms",
            &poll_ms.to_string(),
        ]),
    )
    .map_err(|e| e.to_string())?;
    let ready = host.expect("ready", PROCESS_TIMEOUT)?;
    let elapsed = t.elapsed();
    println!("host (poll every {poll_ms} ms): {ready}");
    Ok((host, elapsed))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(arg(&args, "--dir").ok_or("missing --dir <empty dir>")?);
    let runs: usize = arg(&args, "--runs")
        .map(|n| n.parse().map_err(|_| format!("bad --runs {n}")))
        .transpose()?
        .unwrap_or(30);
    let scale = if arg(&args, "--scale").as_deref() == Some("small") {
        Scale::small()
    } else {
        Scale::full()
    };
    if dir.exists()
        && std::fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!("{} is not empty", dir.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ws = dir.display().to_string();
    let peer = sibling_exe("peer");
    let client = sibling_exe("client");

    println!("== fixture ==");
    let f = create_fixture(&dir, &scale, 1)?;
    println!(
        "items = {}, changes = {}, snapshot = {} bytes, built in {:.1} s, probe item = {}",
        f.items,
        f.changes,
        f.snapshot_bytes,
        f.build.as_secs_f64(),
        f.probe
    );

    println!("\n== option B: peer process per command, host not running ({runs} runs each; wall time spawn to exit) ==");
    let (t, last) = cold_runs(&peer, &s(&["--ws", &ws, "--read"]), runs, "read")?;
    stats("peer read (cold process)", t);
    println!("last run: {last:?}");
    let (t, last) = cold_runs(
        &peer,
        &s(&["--ws", &ws, "--write", "written by a peer"]),
        runs,
        "committed",
    )?;
    stats("peer write (cold process, record flushed)", t);
    println!("last run: {last:?}");

    let pipe_name = pipe::unique_name("bench");
    let (mut host, started) = start_host(&dir, &pipe_name, 100)?;
    println!("host spawn to ready: {:.1} ms", ms(started));

    println!("\n== option B: peer process per command while the host runs ({runs} runs each) ==");
    let (t, last) = cold_runs(&peer, &s(&["--ws", &ws, "--read"]), runs, "read")?;
    stats("peer read (cold process)", t);
    println!("last run: {last:?}");
    let (t, last) = cold_runs(
        &peer,
        &s(&["--ws", &ws, "--write", "written by a peer"]),
        runs,
        "committed",
    )?;
    stats("peer write (cold process, record flushed)", t);
    println!("last run: {last:?}");

    println!("\n== option A: pipe round trip on one connection ==");
    let mut c = Spawned::start(
        &client,
        &s(&["--ws", &ws, "--pipe", &pipe_name, "--rounds", "1000"]),
    )
    .map_err(|e| e.to_string())?;
    let out = c.finish(PROCESS_TIMEOUT)?;
    if !out.status.success() {
        return Err(format!("client failed: {:?}", out.lines));
    }
    for line in &out.lines {
        println!("{line}");
    }

    println!(
        "\n== option A: client process per command ({runs} runs each; wall time spawn to exit) =="
    );
    let (t, last) = cold_runs(
        &client,
        &s(&["--ws", &ws, "--pipe", &pipe_name, "--read"]),
        runs,
        "read",
    )?;
    stats("client read (cold process, connect + handshake + read)", t);
    println!("last run: {last:?}");
    let (t, last) = cold_runs(
        &client,
        &s(&[
            "--ws",
            &ws,
            "--pipe",
            &pipe_name,
            "--write",
            "written over the pipe",
        ]),
        runs,
        "written",
    )?;
    stats("client write (cold process, host flushed the record)", t);
    println!("last run: {last:?}");

    host.kill();
    let _ = host.drain();

    println!(
        "\n== host pickup of a peer's record: host import time minus the peer's flush return =="
    );
    for poll_ms in [25u64, 100, 250] {
        let name = pipe::unique_name("bench");
        let (mut host, _) = start_host(&dir, &name, poll_ms)?;
        let mut lat = Vec::new();
        let mut before_flush = 0;
        for i in 0..runs {
            let value = format!("pickup {poll_ms} {i}");
            let (_, out) = cold_runs(&peer, &s(&["--ws", &ws, "--write", &value]), 1, "committed")?;
            let committed = out
                .iter()
                .find(|l| l.starts_with("committed"))
                .expect("checked by cold_runs");
            let writer = field(committed, "peer").ok_or("no peer")?.to_string();
            let flushed: i128 = field(committed, "unix_ns")
                .and_then(|v| v.parse().ok())
                .ok_or("no unix_ns")?;
            let imported = loop {
                let line = host.expect("imported", Duration::from_secs(10))?;
                if field(&line, "peer") == Some(writer.as_str()) {
                    break line;
                }
            };
            if field(&imported, "records") != Some("1") {
                return Err(format!("expected one record: {imported}"));
            }
            let at: i128 = field(&imported, "unix_ns")
                .and_then(|v| v.parse().ok())
                .ok_or("no unix_ns")?;
            let d = at - flushed;
            if d < 0 {
                before_flush += 1;
            }
            lat.push(Duration::from_nanos(
                u64::try_from(d.max(0)).expect("small"),
            ));
        }
        stats(&format!("pickup latency, poll {poll_ms} ms"), lat);
        println!("imports that completed before the writer's flush returned: {before_flush}");
        let (_, out) = cold_runs(
            &client,
            &s(&["--ws", &ws, "--pipe", &name, "--read"]),
            1,
            "read",
        )?;
        let expected = format!("read value=pickup {poll_ms} {}", runs - 1);
        if !out.contains(&expected) {
            return Err(format!("host did not show the last peer write: {out:?}"));
        }
        println!("host read over the pipe after the last pickup: {expected}");
        host.kill();
    }

    println!("\n== idle scan cost (in-process, nothing new to import) ==");
    {
        let (mut w, report) =
            Workspace::open(&dir, &PeerChoice::Client("bench".into()), "bench", "bench")
                .map_err(|e| e.to_string())?;
        println!("peer logs in the workspace: {}", report.peers + 1);
        let mut d = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let t = Instant::now();
            let picked = w.scan()?;
            d.push(t.elapsed());
            if !picked.is_empty() {
                return Err(format!("unexpected import: {picked:?}"));
            }
        }
        stats("idle scan", d);
    }

    println!("\n== option B with 10,000 more logged single-field updates (one peer log) ==");
    {
        let (mut w, _) = Workspace::open(&dir, &PeerChoice::Client("bulk".into()), "bulk", "bulk")
            .map_err(|e| e.to_string())?;
        let probe = f.probe.clone();
        let t = Instant::now();
        for i in 0..10_000 {
            w.set_title(&probe, &format!("bulk {i}"))?;
        }
        println!(
            "10,000 commands, each committed, appended and flushed: {:.1} s",
            t.elapsed().as_secs_f64()
        );
    }
    let (t, last) = cold_runs(&peer, &s(&["--ws", &ws, "--read"]), runs, "read")?;
    stats("peer read (cold process)", t);
    println!("last run: {last:?}");
    let (t, last) = cold_runs(
        &peer,
        &s(&["--ws", &ws, "--write", "written by a peer"]),
        runs,
        "committed",
    )?;
    stats("peer write (cold process, record flushed)", t);
    println!("last run: {last:?}");
    let (_host, started) = start_host(&dir, &pipe::unique_name("bench"), 100)?;
    println!("host spawn to ready: {:.1} ms", ms(started));
    println!("\nfinished at unix_ns={}", now_unix_ns());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

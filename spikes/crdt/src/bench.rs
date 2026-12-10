//! Measurement driver shared by the two spike binaries.

use crate::fixture::{generate, Scale};
use crate::model::*;
use crate::replica::{build_history, percentile, Replica};
use crate::rng::Rng;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn mem() -> (usize, usize) {
    memory_stats::memory_stats()
        .map(|m| (m.physical_mem, m.virtual_mem))
        .unwrap_or((0, 0))
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn dir_arg(args: &[String], name: &str) -> Result<PathBuf, String> {
    arg(args, name)
        .map(PathBuf::from)
        .ok_or_else(|| format!("missing {name} <dir>"))
}

fn zstd_len(bytes: &[u8], level: i32) -> usize {
    zstd::encode_all(bytes, level).expect("zstd").len()
}

pub fn main_for<R: Replica>() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build::<R>(&args),
        Some("load") => load::<R>(&args),
        Some("commands") => commands::<R>(&args),
        Some("sync") => sync::<R>(&args),
        Some("all") => all(&args),
        _ => Err("usage: <bin> build|load|commands|sync|all --dir <dir> [--scale full|small] [--no-meta]".into()),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn build<R: Replica>(args: &[String]) -> Result<(), String> {
    let dir = dir_arg(args, "--dir")?;
    let scale = if arg(args, "--scale").as_deref() == Some("small") {
        Scale::small()
    } else {
        Scale::full()
    };
    let seed: u64 = arg(args, "--seed")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let with_meta = !args.iter().any(|a| a == "--no-meta");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    println!("== build ({}) ==", R::NAME);
    let t = Instant::now();
    let plan = generate(&scale, seed);
    let s = &plan.stats;
    println!("plan generated in {:.0} ms", ms(t.elapsed()));
    println!(
        "peers = {}, rounds = {}, seed = {seed}, per-command metadata = {with_meta}",
        plan.peers,
        plan.rounds.len()
    );
    println!(
        "items = {}, items with description = {} ({} KB of text)",
        s.items,
        s.with_description,
        s.description_bytes / 1024
    );
    println!(
        "commands = {}, edits = {} (field sets in edit rounds = {}, description splices = {}, moves = {} [re-parents {}, reorders {}])",
        s.commands, s.edits, s.field_sets, s.desc_splices, s.moves, s.reparents, s.reorders
    );

    let (mut replicas, stats) = build_history::<R>(&plan, with_meta)?;
    println!(
        "history built in {:.1} s; all {} replicas converged to the same state",
        stats.elapsed.as_secs_f64(),
        replicas.len()
    );
    println!(
        "update blobs exchanged = {} ({:.2} MB total)",
        stats.update_blobs,
        mb(stats.update_blob_bytes)
    );

    let r0 = &mut replicas[0];
    let view = r0.view();
    println!(
        "items in document = {}, schema_version = {:?}, changes = {}",
        view.len(),
        r0.schema_version(),
        r0.change_count()
    );

    let snapshot = r0.snapshot()?;
    println!(
        "snapshot = {} bytes ({:.2} MB)",
        snapshot.len(),
        mb(snapshot.len())
    );
    println!(
        "snapshot + zstd-3 = {} bytes ({:.2} MB)",
        zstd_len(&snapshot, 3),
        mb(zstd_len(&snapshot, 3))
    );
    println!(
        "snapshot + zstd-19 = {} bytes ({:.2} MB)",
        zstd_len(&snapshot, 19),
        mb(zstd_len(&snapshot, 19))
    );
    for (name, bytes) in r0.extra_sizes() {
        println!("{name} = {bytes} bytes ({:.2} MB)", mb(bytes));
    }
    for line in r0.diagnostics() {
        println!("{line}");
    }

    std::fs::write(dir.join("snapshot.bin"), &snapshot).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("probe.txt"), &plan.probe_id).map_err(|e| e.to_string())?;
    println!("wrote {}", dir.join("snapshot.bin").display());
    Ok(())
}

fn read_fixture(dir: &Path) -> Result<(Vec<u8>, String), String> {
    let bytes =
        std::fs::read(dir.join("snapshot.bin")).map_err(|e| format!("snapshot.bin: {e}"))?;
    let probe =
        std::fs::read_to_string(dir.join("probe.txt")).map_err(|e| format!("probe.txt: {e}"))?;
    Ok((bytes, probe))
}

fn load<R: Replica>(args: &[String]) -> Result<(), String> {
    let dir = dir_arg(args, "--dir")?;
    let repeats: usize = arg(args, "--repeat")
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    println!("== load ({}) ==", R::NAME);
    let (m0_phys, m0_virt) = mem();

    let t = Instant::now();
    let (bytes, probe) = read_fixture(&dir)?;
    println!(
        "read snapshot file ({:.2} MB): {:.1} ms",
        mb(bytes.len()),
        ms(t.elapsed())
    );

    let t = Instant::now();
    let mut r = R::load(9000, &bytes)?;
    let decode = t.elapsed();
    let t = Instant::now();
    let title = r.read_title(&probe).ok_or("probe item not found")?;
    let first_read = t.elapsed();
    drop(bytes);
    let (m1_phys, m1_virt) = mem();
    println!("cold load (decode snapshot): {:.1} ms", ms(decode));
    println!(
        "first read of one task by id (includes any lazy id lookup build): {:.1} ms (title {:?})",
        ms(first_read),
        title
    );
    println!("cold load to first read: {:.1} ms", ms(decode + first_read));
    println!(
        "resident memory (working set): before {:.1} MB, after load + first read {:.1} MB, delta {:.1} MB; private/commit {:.1} -> {:.1} MB",
        mb(m0_phys), mb(m1_phys), mb(m1_phys.saturating_sub(m0_phys)), mb(m0_virt), mb(m1_virt)
    );

    let t = Instant::now();
    r.refresh();
    let refresh = t.elapsed();
    let (m2_phys, _) = mem();
    println!(
        "full runtime index build (refresh): {:.1} ms; working set afterwards {:.1} MB",
        ms(refresh),
        mb(m2_phys)
    );
    let t = Instant::now();
    let items = r.view().len();
    let (m3_phys, m3_virt) = mem();
    println!(
        "reading every item (full view of {items} items): {:.1} ms; working set afterwards {:.1} MB (private/commit {:.1} MB)",
        ms(t.elapsed()), mb(m3_phys), mb(m3_virt)
    );
    drop(r);

    let (bytes, _) = read_fixture(&dir)?;
    let mut times = Vec::new();
    for i in 0..repeats {
        let t = Instant::now();
        let mut r = R::load(9001 + i as u64, &bytes)?;
        r.read_title(&probe).ok_or("probe item not found")?;
        times.push(t.elapsed());
    }
    times.sort();
    println!(
        "repeated load + first read x{repeats}: min {:.1} ms, median {:.1} ms, max {:.1} ms",
        ms(times[0]),
        ms(times[times.len() / 2]),
        ms(times[times.len() - 1])
    );
    for (name, elapsed) in R::load_variants(&bytes) {
        println!("load variant: {name}: {:.1} ms", ms(elapsed));
    }
    Ok(())
}

fn sample_ids<R: Replica>(r: &mut R) -> Vec<String> {
    r.view().into_keys().collect()
}

fn commands<R: Replica>(args: &[String]) -> Result<(), String> {
    let dir = dir_arg(args, "--dir")?;
    let n: usize = arg(args, "--n")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    println!("== single-field command latency ({}) ==", R::NAME);
    let (bytes, _) = read_fixture(&dir)?;
    let mut r = R::load(9000, &bytes)?;
    r.refresh();
    let ids = sample_ids(&mut r);
    let mut rng = Rng::new(42);
    let mut prev = r.version();
    let (mut apply_t, mut export_t, mut total_t, mut blob_bytes) = (vec![], vec![], vec![], 0usize);
    for i in 0..n {
        let id = ids[rng.below(ids.len())].clone();
        let cmd = Cmd::SetFields {
            id,
            fields: vec![("status", FieldValue::Str(format!("status-{}", i % 5)))],
        };
        let meta = CmdMeta {
            author: "person".into(),
            client: "desktop".into(),
            cmd: "set_fields".into(),
            cmd_id: rng.uuid_like(),
            ts_ms: 1_770_000_000_000 + i as i64 * 10,
        };
        let t0 = Instant::now();
        r.apply(&cmd, Some(&meta))?;
        let t1 = Instant::now();
        let blob = r.export_since(&prev)?;
        prev = r.version();
        let t2 = Instant::now();
        blob_bytes += blob.len();
        apply_t.push(t1 - t0);
        export_t.push(t2 - t1);
        total_t.push(t2 - t0);
    }
    println!(
        "commands measured = {n}, average update blob = {} bytes",
        blob_bytes / n
    );
    let (phys, virt) = mem();
    println!(
        "working set after the run {:.1} MB (private/commit {:.1} MB)",
        mb(phys),
        mb(virt)
    );
    for (name, mut v) in [
        ("commit (apply)", apply_t),
        ("incremental export", export_t),
        ("commit + export", total_t),
    ] {
        v.sort();
        println!(
            "{name}: p50 {:.3} ms, p95 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
            ms(percentile(&v, 0.5)),
            ms(percentile(&v, 0.95)),
            ms(percentile(&v, 0.99)),
            ms(v[v.len() - 1])
        );
    }
    Ok(())
}

fn sync<R: Replica>(args: &[String]) -> Result<(), String> {
    let dir = dir_arg(args, "--dir")?;
    println!("== incremental export / import ({}) ==", R::NAME);
    let only_batch = args.iter().any(|a| a == "--only-batch");
    let (base, _) = read_fixture(&dir)?;
    let mut probe_replica = R::load(9100, &base)?;
    probe_replica.refresh();
    let ids = sample_ids(&mut probe_replica);
    drop(probe_replica);

    for &n in &[1usize, 100, 10_000] {
        let mut rng = Rng::new(n as u64);
        let mut a = R::load(9101, &base)?;
        a.refresh();
        let start = a.version();
        let mut blobs: Vec<Vec<u8>> = Vec::with_capacity(n);
        let mut prev = start.clone();
        for i in 0..n {
            let cmd = Cmd::SetFields {
                id: ids[rng.below(ids.len())].clone(),
                fields: vec![("title", FieldValue::Str(format!("edit {n}/{i}")))],
            };
            let meta = CmdMeta {
                author: "person".into(),
                client: "desktop".into(),
                cmd: "set_fields".into(),
                cmd_id: rng.uuid_like(),
                ts_ms: 1_770_000_000_000 + i as i64 * 10,
            };
            a.apply(&cmd, Some(&meta))?;
            blobs.push(a.export_since(&prev)?);
            prev = a.version();
        }
        let expected = digest(&a.view());

        let t = Instant::now();
        let batch = a.export_since(&start)?;
        let export_batch = t.elapsed();

        let mut b = R::load(9102, &base)?;
        let t = Instant::now();
        b.import(&batch)?;
        let import_batch = t.elapsed();
        let ok_batch = digest(&b.view()) == expected;

        let mut b2 = R::load(9105, &base)?;
        let t = Instant::now();
        b2.import_unchecked(&batch)?;
        let import_batch_unchecked = t.elapsed();
        let ok_unchecked = digest(&b2.view()) == expected;

        println!("-- {n} ops (one single-field command each) --");
        println!(
            "one blob: {} bytes; export {:.2} ms; import {:.2} ms; state equals sender: {ok_batch}",
            batch.len(),
            ms(export_batch),
            ms(import_batch)
        );
        println!(
            "same blob through the library's own unchecked import: {:.2} ms; state equals sender: {ok_unchecked}",
            ms(import_batch_unchecked)
        );
        if only_batch {
            continue;
        }

        let mut c = R::load(9103, &base)?;
        let t = Instant::now();
        for blob in &blobs {
            c.import(blob)?;
        }
        let import_seq = t.elapsed();
        let ok_seq = digest(&c.view()) == expected;

        let mut d = R::load(9104, &base)?;
        let t = Instant::now();
        for blob in blobs.iter().rev() {
            d.import(blob)?;
            d.import(blob)?;
        }
        for blob in &blobs {
            d.import(blob)?;
        }
        let import_ooo = t.elapsed();
        let ok_ooo = digest(&d.view()) == expected;

        println!(
            "{n} per-command blobs ({} bytes total) in order: import {:.2} ms; state equals sender: {ok_seq}",
            blobs.iter().map(Vec::len).sum::<usize>(), ms(import_seq)
        );
        println!(
            "{n} per-command blobs reversed, each delivered twice, then all again in order ({} deliveries): import {:.2} ms; state equals sender: {ok_ooo}",
            3 * n, ms(import_ooo)
        );
        if !(ok_batch && ok_unchecked && ok_seq && ok_ooo) {
            return Err(format!("replicas diverged at n = {n}"));
        }
    }
    Ok(())
}

fn all(args: &[String]) -> Result<(), String> {
    let dir = dir_arg(args, "--dir")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir_s = dir.to_string_lossy().to_string();
    let mut extra: Vec<String> = Vec::new();
    for flag in ["--scale", "--seed"] {
        if let Some(v) = arg(args, flag) {
            extra.push(flag.to_string());
            extra.push(v);
        }
    }
    if args.iter().any(|a| a == "--no-meta") {
        extra.push("--no-meta".into());
    }
    // Each step runs in a fresh process so the memory figures start from a clean heap.
    for step in ["build", "load", "commands", "sync"] {
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg(step).arg("--dir").arg(&dir_s);
        if step == "build" {
            cmd.args(&extra);
        }
        let status = cmd.status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("step {step} failed: {status}"));
        }
        println!();
    }
    Ok(())
}

//! The failure scenarios of the item, in real processes: peers and the host are the spike's own
//! binaries; the host's log reader is also driven in-process where a test needs to stop it at an
//! exact point. Every child is killed and waited for when its guard drops, also on failure.

use keel_agent_process_spike::log::Split;
use keel_agent_process_spike::pipe::{self, PipeClient};
use keel_agent_process_spike::proc::{Finished, Spawned, TempDir};
use keel_agent_process_spike::workspace::{
    create_fixture, segment_path, try_lock_workspace_exclusive, PeerChoice, Pickup, Workspace,
};
use keel_crdt_spike::fixture::Scale;
use loro::{ExportMode, LoroDoc, LoroError};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_secs(60);

fn fixture(label: &str) -> (TempDir, String) {
    let dir = TempDir::new(label);
    let f = create_fixture(dir.path(), &Scale::small(), 7).expect("fixture");
    (dir, f.probe)
}

fn args(dir: &Path, rest: &[&str]) -> Vec<String> {
    let mut v = vec!["--ws".to_string(), dir.display().to_string()];
    v.extend(rest.iter().map(|s| s.to_string()));
    v
}

fn peer(dir: &Path, rest: &[&str]) -> Spawned {
    Spawned::start(Path::new(env!("CARGO_BIN_EXE_peer")), &args(dir, rest)).expect("spawn peer")
}

fn run_peer(dir: &Path, rest: &[&str]) -> Finished {
    peer(dir, rest).finish(STEP).expect("peer exits")
}

fn reader(dir: &Path, peer: u64) -> Workspace {
    Workspace::open(dir, &PeerChoice::Fixed(peer), "test", "test")
        .expect("open reader")
        .0
}

fn records_from(picked: &[Pickup], peer: u64) -> usize {
    picked
        .iter()
        .filter(|p| p.peer == peer)
        .map(|p| p.records)
        .sum()
}

fn value_after(line_prefix: &str, line: &str) -> u64 {
    line.strip_prefix(line_prefix)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no peer id in {line:?}"))
}

/// Scenario 1: a second process started with a peer id another process holds refuses to write.
#[test]
fn second_process_with_the_same_peer_id_refuses_to_write() {
    let (dir, probe) = fixture("same-peer");
    let mut holder = peer(dir.path(), &["--peer", "500", "--hold", "--read"]);
    holder.expect("holding peer=500", STEP).unwrap();

    let second = run_peer(dir.path(), &["--peer", "500", "--write", "second process"]);
    assert_eq!(second.status.code(), Some(3), "{:?}", second.lines);
    assert!(
        second.lines.iter().any(|l| l.contains("refused: locked")),
        "{:?}",
        second.lines
    );
    let seg = segment_path(dir.path(), 500);
    assert_eq!(std::fs::metadata(&seg).map(|m| m.len()).unwrap_or(0), 0);

    holder.send_line("").unwrap();
    assert!(holder.finish(STEP).unwrap().status.success());
    let after = run_peer(
        dir.path(),
        &["--peer", "500", "--write", "after the holder exited"],
    );
    assert!(after.status.success(), "{:?}", after.lines);
    assert_eq!(
        reader(dir.path(), 90).read_title(&probe).as_deref(),
        Some("after the holder exited")
    );
}

/// What the lock prevents: two writers with one peer id produce two different changes with the
/// same op ids. Loro rejects each side's change on the other side (`UsedOpID`), so the two never
/// merge, and every later change of that peer, which depends on its first one, is stuck too.
#[test]
fn same_peer_id_in_two_writers_makes_their_changes_unmergeable() {
    let base = LoroDoc::new();
    base.set_peer_id(1).unwrap();
    base.get_map("m").insert("title", "base").unwrap();
    base.commit();
    let snap = base.export(ExportMode::Snapshot).unwrap();
    let v0 = base.oplog_vv();

    let a = LoroDoc::from_snapshot(&snap).unwrap();
    let b = LoroDoc::from_snapshot(&snap).unwrap();
    a.set_peer_id(7).unwrap();
    b.set_peer_id(7).unwrap();
    a.get_map("m").insert("title", "from a").unwrap();
    a.commit();
    b.get_map("m").insert("title", "from b").unwrap();
    b.commit();
    let from_a = a.export(ExportMode::updates(&v0)).unwrap();
    let from_b = b.export(ExportMode::updates(&v0)).unwrap();
    assert!(matches!(a.import(&from_b), Err(LoroError::UsedOpID { .. })));
    assert!(matches!(b.import(&from_a), Err(LoroError::UsedOpID { .. })));
    assert_ne!(a.get_deep_value(), b.get_deep_value());
}

/// The OS drops a lock with its process: a crashed holder does not block the peer id.
#[test]
fn a_killed_holder_releases_the_peer_id() {
    let (dir, probe) = fixture("crashed-holder");
    let mut holder = peer(dir.path(), &["--peer", "510", "--hold"]);
    holder.expect("holding peer=510", STEP).unwrap();
    holder.kill();

    let next = run_peer(dir.path(), &["--peer", "510", "--write", "after the crash"]);
    assert!(next.status.success(), "{:?}", next.lines);
    assert_eq!(
        reader(dir.path(), 90).read_title(&probe).as_deref(),
        Some("after the crash")
    );
}

/// Scenario 2: the host (over its pipe) and a peer set the same field concurrently. After the host
/// imports the peer's log, the host and a fresh process that loads every log read the same value:
/// the write with the higher (Lamport, peer id) wins.
fn concurrent_field_edit(host_peer: u64, writer_peer: u64, winner: &str) {
    let (dir, probe) = fixture("concurrent");
    let name = pipe::unique_name("scenario2");
    let mut host = Spawned::start(
        Path::new(env!("CARGO_BIN_EXE_host")),
        &args(
            dir.path(),
            &[
                "--pipe",
                &name,
                "--peer",
                &host_peer.to_string(),
                "--poll-ms",
                "20",
            ],
        ),
    )
    .unwrap();
    host.expect("ready", STEP).unwrap();

    let mut writer = peer(
        dir.path(),
        &[
            "--peer",
            &writer_peer.to_string(),
            "--hold",
            "--write",
            "peer value",
        ],
    );
    writer.expect("holding", STEP).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let token = std::fs::read_to_string(pipe::token_path(dir.path())).unwrap();
    let mut client = rt
        .block_on(PipeClient::connect(
            &name,
            Some(&token),
            Duration::from_secs(5),
        ))
        .unwrap();
    let resp = rt
        .block_on(client.request(&json!({"op": "write", "id": probe, "value": "host value"})))
        .unwrap();
    assert_eq!(resp["ok"], json!(true), "{resp}");

    // The peer loaded the workspace before the host's write, so its write is concurrent with it.
    writer.send_line("").unwrap();
    let done = writer.finish(STEP).unwrap();
    assert!(done.status.success(), "{:?}", done.lines);

    host.expect(
        &format!("imported peer={writer_peer} records=1"),
        Duration::from_secs(10),
    )
    .unwrap();
    let resp = rt
        .block_on(client.request(&json!({"op": "read", "id": probe})))
        .unwrap();
    assert_eq!(resp["value"], json!(winner), "host after the import");
    assert_eq!(
        reader(dir.path(), 90).read_title(&probe).as_deref(),
        Some(winner),
        "a fresh process loading every log"
    );
}

#[test]
fn concurrent_edits_converge_when_the_peer_wins() {
    concurrent_field_edit(100, 200, "peer value");
}

#[test]
fn concurrent_edits_converge_when_the_host_wins() {
    concurrent_field_edit(300, 150, "host value");
}

/// Scenario 3: while a peer has written only part of a record, a scan imports nothing from it and
/// does not move past it; once the record is complete, the next scan imports it.
#[test]
fn a_half_written_record_is_imported_only_when_complete() {
    let (dir, probe) = fixture("partial");
    let mut host = reader(dir.path(), 90);
    for (i, mode) in Split::ALL.iter().enumerate() {
        let id = 300 + i as u64;
        let value = format!("complete record ({mode})");
        let before = host.read_title(&probe);
        let mut writer = peer(
            dir.path(),
            &[
                "--peer",
                &id.to_string(),
                "--write",
                &value,
                "--split",
                mode,
            ],
        );
        writer.expect("partial", STEP).unwrap();

        for _ in 0..3 {
            let picked = host.scan().unwrap_or_else(|e| panic!("{mode}: {e}"));
            assert_eq!(
                records_from(&picked, id),
                0,
                "{mode}: partial record imported"
            );
            assert_eq!(host.read_title(&probe), before, "{mode}");
        }

        writer.send_line("").unwrap();
        let done = writer.finish(STEP).unwrap();
        assert!(done.status.success(), "{mode}: {:?}", done.lines);
        let picked = host.scan().unwrap_or_else(|e| panic!("{mode}: {e}"));
        assert_eq!(records_from(&picked, id), 1, "{mode}");
        assert_eq!(
            host.read_title(&probe).as_deref(),
            Some(value.as_str()),
            "{mode}"
        );
    }
}

/// A writer that dies in the middle of an append leaves a torn tail. Readers never import it; the
/// next process that takes the peer id cuts it off before appending.
#[test]
fn a_torn_tail_left_by_a_dead_writer_is_cut_by_the_next_owner() {
    let (dir, probe) = fixture("torn");
    let mut host = reader(dir.path(), 90);
    let before = host.read_title(&probe);

    let died = run_peer(
        dir.path(),
        &[
            "--peer",
            "710",
            "--write",
            "never complete",
            "--split",
            "mid-blob",
            "--die-after-partial",
        ],
    );
    assert_eq!(died.status.code(), Some(9), "{:?}", died.lines);
    assert_eq!(records_from(&host.scan().unwrap(), 710), 0);
    assert_eq!(host.read_title(&probe), before);

    let next = run_peer(dir.path(), &["--peer", "710", "--write", "after the crash"]);
    assert!(next.status.success(), "{:?}", next.lines);
    let opened = next.lines.iter().find(|l| l.starts_with("opened")).unwrap();
    assert!(
        !opened.contains("torn_bytes_dropped=0"),
        "torn tail not reported: {opened}"
    );
    assert_eq!(records_from(&host.scan().unwrap(), 710), 1);
    assert_eq!(host.read_title(&probe).as_deref(), Some("after the crash"));
}

/// A reader scanning in a tight loop while a peer appends 300 records never fails, never imports a
/// record twice and ends with every record.
#[test]
fn scans_during_continuous_appends_import_every_record_once() {
    let (dir, probe) = fixture("stress");
    let mut host = reader(dir.path(), 90);
    let mut writer = peer(
        dir.path(),
        &["--peer", "720", "--write", "stress", "--repeat", "300"],
    );
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut imported = 0;
    let mut scans = 0;
    let exited = loop {
        imported += records_from(&host.scan().unwrap(), 720);
        scans += 1;
        if let Some(f) = writer.try_finish().unwrap() {
            break f;
        }
        assert!(Instant::now() < deadline, "writer still running");
    };
    assert!(exited.status.success(), "{:?}", exited.lines);
    imported += records_from(&host.scan().unwrap(), 720);
    assert_eq!(imported, 300, "after {scans} scans");
    assert_eq!(host.read_title(&probe).as_deref(), Some("stress 299"));
}

/// Peer ids by client kind: two processes running at once get two ids; a later process reuses a
/// free one and continues its counters, because it imports its own log before writing.
#[test]
fn client_peer_ids_are_reused_one_process_at_a_time() {
    let (dir, probe) = fixture("slots");
    let mut a = peer(dir.path(), &["--client", "cli", "--hold"]);
    let mut b = peer(dir.path(), &["--client", "cli", "--hold"]);
    let pa = value_after("holding peer=", &a.expect("holding", STEP).unwrap());
    let pb = value_after("holding peer=", &b.expect("holding", STEP).unwrap());
    assert_ne!(pa, pb);
    for p in [&mut a, &mut b] {
        p.send_line("").unwrap();
        assert!(p.finish(STEP).unwrap().status.success());
    }

    let mut used = Vec::new();
    for value in ["first reuse", "second reuse"] {
        let out = run_peer(dir.path(), &["--client", "cli", "--write", value]);
        assert!(out.status.success(), "{:?}", out.lines);
        let line = out
            .lines
            .iter()
            .find(|l| l.starts_with("committed"))
            .unwrap();
        used.push(value_after("committed peer=", line));
    }
    assert_eq!(used[0], used[1], "the free id is taken again");
    assert!(
        used[0] == pa || used[0] == pb,
        "no new id while one is free"
    );

    let mut host = reader(dir.path(), 90);
    assert_eq!(host.read_title(&probe).as_deref(), Some("second reuse"));
    assert!(host.scan().unwrap().is_empty());
}

/// A peer id belongs to one person and one client kind: a free slot is reused by a later process of
/// the same person and kind, never by another person's process or another kind of client.
#[test]
fn a_free_peer_id_is_reused_only_by_the_same_person_and_client_kind() {
    let (dir, _) = fixture("slot-owner");
    let write_as = |client: &str, author: &str| {
        let out = run_peer(
            dir.path(),
            &["--client", client, "--author", author, "--write", author],
        );
        assert!(out.status.success(), "{:?}", out.lines);
        let line = out
            .lines
            .iter()
            .find(|l| l.starts_with("committed"))
            .unwrap();
        value_after("committed peer=", line)
    };
    let human_cli = write_as("cli", "person:maintainer");
    let agent_cli = write_as("cli", "agent:claude-code");
    let human_mcp = write_as("mcp", "person:maintainer");
    assert_ne!(agent_cli, human_cli, "another person took the human's slot");
    assert_ne!(human_mcp, human_cli, "another client kind took the slot");
    assert_eq!(write_as("cli", "person:maintainer"), human_cli);
    assert_eq!(write_as("cli", "agent:claude-code"), agent_cli);
}

/// Every open process holds the workspace lock shared, so an exclusive holder (the compactor) can
/// be sure no other process is running, and no process opens while it holds it.
#[test]
fn the_exclusive_workspace_lock_excludes_every_open_process() {
    let (dir, _) = fixture("ws-lock");
    let mut holder = peer(dir.path(), &["--peer", "730", "--hold"]);
    holder.expect("holding", STEP).unwrap();
    assert!(try_lock_workspace_exclusive(dir.path()).unwrap().is_none());
    holder.send_line("").unwrap();
    assert!(holder.finish(STEP).unwrap().status.success());

    let exclusive = try_lock_workspace_exclusive(dir.path())
        .unwrap()
        .expect("free");
    let refused = run_peer(dir.path(), &["--peer", "731", "--read"]);
    assert_eq!(refused.status.code(), Some(3), "{:?}", refused.lines);
    drop(exclusive);
    assert!(run_peer(dir.path(), &["--peer", "731", "--read"])
        .status
        .success());
}

/// Why dropping history needs every other writer stopped: a shallow snapshot taken while another
/// peer holds a concurrent change rejects that change later; taken after importing it, it does not.
#[test]
fn a_shallow_snapshot_rejects_a_change_concurrent_with_its_start() {
    let base = LoroDoc::new();
    base.set_peer_id(1).unwrap();
    base.get_map("m").insert("k", 0).unwrap();
    base.commit();
    let snap = base.export(ExportMode::Snapshot).unwrap();
    let v0 = base.oplog_vv();

    let app = LoroDoc::from_snapshot(&snap).unwrap();
    app.set_peer_id(2).unwrap();
    let cli = LoroDoc::from_snapshot(&snap).unwrap();
    cli.set_peer_id(3).unwrap();
    cli.get_map("m").insert("cli", 1).unwrap();
    cli.commit();
    let from_cli = cli.export(ExportMode::updates(&v0)).unwrap();

    app.get_map("m").insert("app", 1).unwrap();
    app.commit();
    let early = app
        .export(ExportMode::shallow_snapshot(&app.oplog_frontiers()))
        .unwrap();
    let compacted = LoroDoc::from_snapshot(&early).unwrap();
    assert!(matches!(
        compacted.import(&from_cli),
        Err(LoroError::ImportUpdatesThatDependsOnOutdatedVersion)
    ));

    app.import(&from_cli).unwrap();
    app.get_map("m").insert("app", 2).unwrap();
    app.commit();
    let late = app
        .export(ExportMode::shallow_snapshot(&app.oplog_frontiers()))
        .unwrap();
    let compacted = LoroDoc::from_snapshot(&late).unwrap();
    assert_eq!(compacted.len_changes(), 1);
    compacted.import(&from_cli).unwrap();
    assert_eq!(compacted.get_deep_value(), app.get_deep_value());
}

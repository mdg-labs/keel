//! Taking in the changes other local processes wrote while a workspace is open
//! (`Core::take_in_local_changes`): two or more cores on one folder stand for the processes of a
//! workspace, each with its own document, peer and log.
//!
//! Every test works in a temporary directory it creates and removes. `an_append_that_is_not_finished_is_not_taken_in`
//! starts this test binary again, running only `child_process`, which does what the
//! `KEEL_LOCAL_CHILD` variable names in the workspace `KEEL_LOCAL_CHILD_DIR` names; the child is
//! killed and waited for when its guard drops, also when an assertion fails.

#![allow(clippy::too_many_lines)]

mod common;

mod local_changes {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command as Process, Stdio};
    use std::time::{Duration, Instant};

    use keel_core::{
        AgentIdentity, Audit, AuthorContext, ChangeEvent, Client, Command, CompactionPolicy, Core,
        HistoryEntity, IdSourceExt, KeelError, LogDamage, NodeId, NodeKind, Normalized, Page,
        PeerId, Person, PersonKind, Query, QueryResult, SYSTEM_PERSON, SeededIdSource,
        SeededPeerIds, Subscription, Timestamp, ValidationError, WorkspaceSummary,
    };
    use keel_domain::CommitMeta;
    use keel_store::test_support::Migration;
    use keel_store::{PeerPolicy, Store};

    use crate::common::{
        TempDir, author, config, config_for, copy_dir, create, create_item, create_project,
        created_item, item, people, person, project_id, retitle,
    };

    const CHILD_ENV: &str = "KEEL_LOCAL_CHILD";
    const CHILD_DIR_ENV: &str = "KEEL_LOCAL_CHILD_DIR";
    const CHILD_OUT_ENV: &str = "KEEL_LOCAL_CHILD_OUT";
    const WAIT: Duration = Duration::from_secs(60);
    const SEGMENT_HEADER_LEN: usize = 56;
    const RECORD_HEADER_LEN: usize = 8;
    /// The people one command of the child `split_big_append` writes, which make a record far
    /// larger than what the search for a record inside an unfinished one may checksum.
    const BIG_PEOPLE: u32 = 8_000;
    const BIG_RECORD_LEN: usize = 1_000_000;

    /// A step to the schema version after the one this build understands.
    const TO_NEXT: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "noop",
        apply: |_, _| Ok(()),
    }];

    // ---- helpers -------------------------------------------------------------------------

    fn rename(name: &str) -> Command {
        Command::RenameWorkspace {
            name: name.to_owned(),
        }
    }

    fn name_of(core: &Core) -> String {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row.name,
            other => panic!("not the workspace: {other:?}"),
        }
    }

    /// The author person `n` has as client `client`.
    fn as_client(n: u32, client: Client) -> AuthorContext {
        AuthorContext::new(person(n), client)
    }

    /// A process of the workspace that writes as person `n` through the MCP server.
    fn open_as(dir: &Path, n: u32, seed: u64) -> (Core, AuthorContext) {
        let by = as_client(n, Client::Mcp);
        (Core::open(dir, config_for(by, seed)).unwrap(), by)
    }

    fn events(subscription: &Subscription) -> Vec<ChangeEvent> {
        std::iter::from_fn(|| subscription.try_recv()).collect()
    }

    fn peer_dir(dir: &Path, peer: PeerId) -> PathBuf {
        dir.join("doc").join("updates").join(peer.to_string())
    }

    fn segment(dir: &Path, peer: PeerId) -> PathBuf {
        peer_dir(dir, peer).join("0.seg")
    }

    /// The segments of one peer's log with their bytes.
    fn log_of(dir: &Path, peer: PeerId) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(peer_dir(dir, peer)).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if Path::new(&name).extension().is_some_and(|ext| ext == "seg") {
                found.insert(name, fs::read(entry.path()).unwrap());
            }
        }
        found
    }

    /// Every file under `doc/` except the lock files, with its bytes.
    fn doc_state(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(root, &entry.path(), into);
                } else if entry.path().extension().is_none_or(|ext| ext != "lock") {
                    let relative = entry.path().strip_prefix(root).unwrap().to_path_buf();
                    into.insert(relative, fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &dir.join("doc"), &mut found);
        found
    }

    /// The offset of every record of a segment's bytes.
    fn record_offsets(bytes: &[u8]) -> Vec<usize> {
        let mut offsets = Vec::new();
        let mut at = SEGMENT_HEADER_LEN;
        while at < bytes.len() {
            offsets.push(at);
            let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            at += RECORD_HEADER_LEN + len;
        }
        offsets
    }

    fn titles_of(core: &Core, id: NodeId) -> String {
        item(core, id).title
    }

    /// A workspace with the project `KEEL`, and the project's ID. Closed again.
    fn workspace(dir: &Path) -> NodeId {
        let mut core = create(dir);
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        project_id(&core, "KEEL")
    }

    // ---- child processes -------------------------------------------------------------------

    struct Guard(Child);

    impl Drop for Guard {
        fn drop(&mut self) {
            // The child may have exited already; killing it by handle never touches another
            // process.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn spawn_child(role: &str, dir: &Path, out: &Path) -> Guard {
        let child = Process::new(std::env::current_exe().unwrap())
            .args(["--exact", "local_changes::child_process", "--nocapture"])
            .env(CHILD_ENV, role)
            .env(CHILD_DIR_ENV, dir)
            .env(CHILD_OUT_ENV, out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Guard(child)
    }

    fn wait_for(path: &Path) {
        let deadline = Instant::now() + WAIT;
        while !path.exists() {
            assert!(
                Instant::now() < deadline,
                "{} did not appear",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Writes a file another process polls for, whole or not at all.
    fn publish(path: &Path) {
        let temp = path.with_extension("partial");
        fs::write(&temp, "").unwrap();
        fs::rename(temp, path).unwrap();
    }

    /// Where, inside the last record of a segment, the child stops it: the bytes of the record
    /// that are written at each point, and then the record extended with zeros to its full size.
    fn stops(record_len: usize) -> Vec<Option<usize>> {
        vec![
            Some(2),                                                        // inside the length
            Some(RECORD_HEADER_LEN), // the header and none of the blob
            Some(RECORD_HEADER_LEN + (record_len - RECORD_HEADER_LEN) / 2), // half the blob
            Some(record_len - 1),    // all but the last byte
            None,                    // the file extended with zeros
        ]
    }

    /// Writes the last record of the segment at `path` again, stopped at each of `stops` until
    /// the test says to go on, and at last whole.
    fn split_last_record(path: &Path, out: &Path, at_least: usize) {
        use std::io::{Seek, SeekFrom, Write};
        let bytes = fs::read(path).unwrap();
        let start = *record_offsets(&bytes).last().unwrap();
        let record = bytes[start..].to_vec();
        assert!(
            record.len() >= at_least,
            "a record of {} bytes",
            record.len()
        );
        let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
        for (at, stop) in stops(record.len()).into_iter().enumerate() {
            file.set_len(start as u64).unwrap();
            file.seek(SeekFrom::Start(start as u64)).unwrap();
            match stop {
                Some(cut) => file.write_all(&record[..cut]).unwrap(),
                None => file.set_len((start + record.len()) as u64).unwrap(),
            }
            file.sync_all().unwrap();
            publish(&out.join(format!("stopped-{at}")));
            wait_for(&out.join(format!("go-{at}")));
        }
        file.seek(SeekFrom::Start(start as u64)).unwrap();
        file.write_all(&record).unwrap();
        file.sync_all().unwrap();
        publish(&out.join("finished"));
        wait_for(&out.join("exit"));
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Ok(role) = std::env::var(CHILD_ENV) else {
            return;
        };
        let dir = PathBuf::from(std::env::var_os(CHILD_DIR_ENV).unwrap());
        let out = PathBuf::from(std::env::var_os(CHILD_OUT_ENV).unwrap());
        match role.as_str() {
            // Acknowledges one command, then writes the record of it again, stopped at each of
            // `stops` until the test says to go on, and at last whole.
            "split_append" => {
                let (mut core, by) = open_as(&dir, 2, 200);
                core.execute(&by, rename("Renamed by the child")).unwrap();
                split_last_record(&segment(&dir, core.peer_id().unwrap()), &out, 0);
            }
            // The same with a record of more than a megabyte, which one command of a store
            // writes.
            "split_big_append" => {
                let by = as_client(2, Client::Mcp);
                let (mut store, report) = Store::open(&dir, &PeerPolicy::new(by)).unwrap();
                let ids = SeededIdSource::new(300);
                let meta = CommitMeta::new(
                    ids.next_id(),
                    by,
                    "create_people",
                    Timestamp::from_millis(1_770_000_000_000),
                );
                store
                    .command(&meta, |doc| {
                        for n in 0..BIG_PEOPLE {
                            doc.put_person(&Person {
                                id: ids.next_id(),
                                kind: PersonKind::Human,
                                display_name: format!("Big person {n}"),
                                email: Some(format!("big.person.{n}@example.com")),
                                audit: Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                                tombstone: None,
                            })?;
                        }
                        Ok(())
                    })
                    .unwrap();
                split_last_record(&segment(&dir, report.peer), &out, BIG_RECORD_LEN);
            }
            other => panic!("unknown child role {other}"),
        }
    }

    // ---- the criteria ----------------------------------------------------------------------

    #[test]
    fn changes_of_another_process_are_taken_in_with_their_authors() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, by) = open_as(&dir, 2, 200);
        let subscription = a.subscribe();
        let a_log = log_of(&dir, a.peer_id().unwrap());

        let made = b
            .execute(&by, create_item(NodeKind::Task, keel, "From B"))
            .unwrap();
        let task = created_item(&made);
        b.execute(&by, retitle(task, "From B, renamed")).unwrap();
        assert!(
            a.query(&Query::GetItem {
                id: task,
                include_deleted: false
            })
            .is_ok_and(|found| matches!(found, QueryResult::Item(None))),
            "A has not looked yet"
        );

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 2);
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
        assert_eq!(titles_of(&a, task), "From B, renamed");
        assert_eq!(taken.version, a.version().unwrap());
        assert_eq!(a.version().unwrap(), b.version().unwrap());

        // The authors and clients of the commits are those of the process that made them.
        let history = match a
            .query(&Query::History {
                entity: HistoryEntity::Node(task),
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => page,
            other => panic!("not history: {other:?}"),
        };
        let mut commands: Vec<&str> = history.entries.iter().map(|e| e.command.as_str()).collect();
        commands.sort_unstable();
        assert_eq!(commands, ["create_item", "update_item"]);
        for entry in &history.entries {
            assert_eq!(entry.author, by.person);
            assert_eq!(entry.client, Client::Mcp);
        }

        // One event, without a command ID, naming the version A reads.
        let sent = events(&subscription);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].command_id, None);
        assert_eq!(sent[0].version, a.version().unwrap());

        // A wrote nothing: the records are in B's log.
        assert_eq!(log_of(&dir, a.peer_id().unwrap()), a_log);

        // A's next command logs its own change and only that: the log of A alone, with the
        // snapshot, does not hold what B wrote.
        a.execute(&author(1), rename("From A")).unwrap();
        let own = tmp.path("own");
        copy_dir(&dir, &own);
        for entry in fs::read_dir(own.join("doc").join("updates")).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap().to_str().unwrap() != a.peer_id().unwrap().to_string() {
                fs::remove_dir_all(path).unwrap();
            }
        }
        // (A's record builds on B's, so it waits there; had it carried B's changes along, the
        // item would be in the document.)
        let alone = Core::open(&own, config(1, 101)).unwrap();
        assert!(
            alone
                .query(&Query::GetItem {
                    id: task,
                    include_deleted: false
                })
                .is_ok_and(|found| matches!(found, QueryResult::Item(None))),
            "B's changes are not in A's log"
        );
        drop(alone);
        // And what A wrote is not taken in again as if it were another process's.
        let later = a.take_in_local_changes().unwrap();
        assert!(!later.changed && later.records == 0, "{later:?}");
    }

    /// What an idle call costs (ADR-0012 counts on about 0.1 ms at 100 ms of polling), with four
    /// other processes of the workspace that have written. Run it with
    /// `cargo test -p keel-core --release --test local_changes -- --ignored --nocapture idle_call`.
    #[test]
    #[ignore = "a measurement; run it with --ignored --nocapture"]
    fn the_cost_of_an_idle_call() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let mut others = Vec::new();
        for n in 2..=5 {
            let (mut core, by) = open_as(&dir, n, 200 + u64::from(n));
            core.execute(&by, rename(&format!("From {n}"))).unwrap();
            others.push(core);
        }
        assert!(a.take_in_local_changes().unwrap().changed);
        let calls: u32 = 2_000;
        let started = Instant::now();
        for _ in 0..calls {
            assert!(!a.take_in_local_changes().unwrap().changed);
        }
        let each = started.elapsed() / calls;
        eprintln!("an idle call, {} other peers: {each:?}", others.len());
        assert!(each < Duration::from_millis(5), "{each:?}");
    }

    #[test]
    fn a_call_that_finds_nothing_new_does_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, by) = open_as(&dir, 2, 200);
        let subscription = a.subscribe();

        // Before B has written anything.
        let nothing = a.take_in_local_changes().unwrap();
        assert!(!nothing.changed && nothing.records == 0, "{nothing:?}");
        assert_eq!(
            a.segments_opened(),
            1,
            "B's new segment, a header only, is read once"
        );
        let again = a.take_in_local_changes().unwrap();
        assert!(!again.changed);
        assert_eq!(a.segments_opened(), 1, "and not again");

        b.execute(&by, rename("B1")).unwrap();
        assert!(a.take_in_local_changes().unwrap().changed);
        let opened = a.segments_opened();
        assert_eq!(opened, 2, "B's segment grew");
        assert_eq!(events(&subscription).len(), 1);

        let state = doc_state(&dir);
        let version = a.version().unwrap();
        for _ in 0..3 {
            let idle = a.take_in_local_changes().unwrap();
            assert!(!idle.changed && idle.records == 0 && idle.damage.is_empty());
            assert_eq!(idle.version, version);
            assert_eq!(idle.normalized, Normalized::default());
        }
        assert!(subscription.try_recv().is_none(), "no event");
        assert_eq!(doc_state(&dir), state, "nothing was written");
        assert_eq!(
            a.segments_opened(),
            opened,
            "no segment whose length is what it was is opened"
        );

        // A segment that grew is opened again, and only that one.
        b.execute(&by, rename("B2")).unwrap();
        assert!(a.take_in_local_changes().unwrap().changed);
        assert_eq!(a.segments_opened(), opened + 1);
        assert_eq!(name_of(&a), "B2");
    }

    #[test]
    fn an_append_that_is_not_finished_is_not_taken_in() {
        waits_for_an_unfinished_append("split_append", 1_000, |a| {
            assert_eq!(name_of(a), "Renamed by the child");
        });
    }

    #[test]
    fn a_large_append_that_is_not_finished_is_not_taken_in_or_reported() {
        waits_for_an_unfinished_append("split_big_append", BIG_RECORD_LEN, |a| {
            let names: Vec<String> = people(a, false)
                .into_iter()
                .map(|person| person.display_name)
                .collect();
            assert_eq!(
                names
                    .iter()
                    .filter(|name| name.starts_with("Big person "))
                    .count(),
                BIG_PEOPLE as usize
            );
        });
    }

    #[test]
    fn a_core_opened_while_a_large_append_is_unfinished_takes_it_in_when_it_is_whole() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let out = tmp.path("out");
        fs::create_dir(&out).unwrap();
        let child = spawn_child("split_big_append", &dir, &out);
        // The open reads the segment with half of its last record in it.
        for at in 0..2 {
            wait_for(&out.join(format!("stopped-{at}")));
            publish(&out.join(format!("go-{at}")));
        }
        wait_for(&out.join("stopped-2"));
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let subscription = a.subscribe();
        for at in 2..stops(BIG_RECORD_LEN).len() {
            wait_for(&out.join(format!("stopped-{at}")));
            let taken = a.take_in_local_changes().unwrap();
            assert!(!taken.changed && taken.records == 0, "stop {at}: {taken:?}");
            assert!(taken.damage.is_empty(), "stop {at}: {:?}", taken.damage);
            publish(&out.join(format!("go-{at}")));
        }
        wait_for(&out.join("finished"));

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 1, "exactly the record that was finished");
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
        assert_eq!(
            names_of_people(&a)
                .iter()
                .filter(|name| name.starts_with("Big person "))
                .count(),
            BIG_PEOPLE as usize
        );
        assert_eq!(events(&subscription).len(), 1);
        publish(&out.join("exit"));
        drop(child);
    }

    /// A core looks at a workspace whose other process (the child `role`, whose record is at
    /// least `at_least` bytes) stops the record of its command at each of `stops`: nothing is
    /// taken in or reported until the record is whole, and then exactly that record is.
    fn waits_for_an_unfinished_append(role: &str, at_least: usize, finished: impl FnOnce(&Core)) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let subscription = a.subscribe();
        let a_log = log_of(&dir, a.peer_id().unwrap());
        let out = tmp.path("out");
        fs::create_dir(&out).unwrap();
        let child = spawn_child(role, &dir, &out);

        let version = a.version().unwrap();
        let stopped = stops(at_least).len();
        for at in 0..stopped {
            wait_for(&out.join(format!("stopped-{at}")));
            // Looked at several times, with the record stopped at the same place.
            let mut opened = None;
            for _ in 0..3 {
                let taken = a.take_in_local_changes().unwrap();
                assert!(!taken.changed && taken.records == 0, "stop {at}: {taken:?}");
                assert!(taken.damage.is_empty(), "stop {at}: {:?}", taken.damage);
                assert_eq!(a.version().unwrap(), version);
                // A file that ends inside a record is not opened again while its length is the
                // same (the last stop is the file extended with zeros, which is read every time).
                if at + 1 < stopped {
                    assert_eq!(
                        *opened.get_or_insert(a.segments_opened()),
                        a.segments_opened()
                    );
                }
            }
            assert!(subscription.try_recv().is_none(), "stop {at}: no event");
            publish(&out.join(format!("go-{at}")));
        }
        wait_for(&out.join("finished"));

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 1, "exactly the record that was finished");
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
        finished(&a);
        let sent = events(&subscription);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].version, a.version().unwrap());
        assert_eq!(log_of(&dir, a.peer_id().unwrap()), a_log);
        publish(&out.join("exit"));
        drop(child);
    }

    /// Two processes (`B` through the MCP server, `C` through the CLI) write in a copy of the
    /// workspace, `C` after it has read `B`'s log, so that `C`'s record depends on `B`'s. The
    /// copy's folder is returned with their peers.
    fn side_workspace(
        tmp: &TempDir,
        dir: &Path,
        keel: NodeId,
    ) -> (PathBuf, PeerId, PeerId, NodeId) {
        let side = tmp.path("side");
        copy_dir(dir, &side);
        let (mut b, b_by) = open_as(&side, 2, 200);
        let made = b
            .execute(&b_by, create_item(NodeKind::Task, keel, "B first"))
            .unwrap();
        let task = created_item(&made);
        b.execute(&b_by, retitle(task, "B second")).unwrap();
        let b_peer = b.peer_id().unwrap();
        drop(b);
        let c_by = as_client(3, Client::Cli);
        let mut c = Core::open(&side, config_for(c_by, 300)).unwrap();
        c.execute(&c_by, retitle(task, "C third")).unwrap();
        let c_peer = c.peer_id().unwrap();
        drop(c);
        (side, b_peer, c_peer, task)
    }

    #[test]
    fn new_peers_new_segments_and_records_that_wait_for_a_later_log_are_taken_in() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let (side, b_peer, c_peer, task) = side_workspace(&tmp, &dir, keel);

        // B's log as two segments: its first record in `0.seg`, the second in a segment of its
        // own (a new segment of a peer that is known by then).
        let b_log = log_of(&side, b_peer);
        let bytes = &b_log["0.seg"];
        let offsets = record_offsets(bytes);
        assert_eq!(offsets.len(), 2);
        let first = &bytes[..offsets[1]];
        let mut second = bytes[..SEGMENT_HEADER_LEN].to_vec();
        second.extend_from_slice(&bytes[offsets[1]..]);

        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let subscription = a.subscribe();
        let updates = dir.join("doc").join("updates");

        // C's directory first: its record builds on records that are in no log A has read.
        copy_dir(&peer_dir(&side, c_peer), &updates.join(c_peer.to_string()));
        let waiting = a.take_in_local_changes().unwrap();
        assert!(!waiting.changed, "{waiting:?}");
        assert_eq!(waiting.records, 1);
        assert!(waiting.damage.is_empty(), "{waiting:?}");
        assert!(subscription.try_recv().is_none());

        // B's peer directory, with its first record.
        let b_target = updates.join(b_peer.to_string());
        fs::create_dir(&b_target).unwrap();
        fs::copy(
            peer_dir(&side, b_peer).join("owner"),
            b_target.join("owner"),
        )
        .unwrap();
        fs::write(b_target.join("0.seg"), first).unwrap();
        let partly = a.take_in_local_changes().unwrap();
        assert!(partly.changed && partly.records == 1, "{partly:?}");
        assert_eq!(titles_of(&a, task), "B first");

        // A new segment of B: the record it holds and the one that waited are both effective.
        fs::write(b_target.join("1.seg"), &second).unwrap();
        let rest = a.take_in_local_changes().unwrap();
        assert!(rest.changed && rest.records == 1, "{rest:?}");
        assert!(rest.damage.is_empty(), "{rest:?}");
        assert_eq!(titles_of(&a, task), "C third");
        assert_eq!(events(&subscription).len(), 2);

        // Nothing is missed or taken twice: a process that reads every log holds this document.
        let held = a.canonical_export().unwrap();
        drop(a);
        let fresh = Core::open(&dir, config(1, 101)).unwrap();
        assert_eq!(fresh.canonical_export().unwrap(), held);
    }

    #[test]
    fn damage_in_one_log_stops_the_reading_of_that_log_only() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, b_by) = open_as(&dir, 2, 200);
        for name in ["B1", "B2", "B3"] {
            b.execute(&b_by, rename(name)).unwrap();
        }
        let b_peer = b.peer_id().unwrap();
        drop(b);
        // The middle record's bytes are damaged while records follow it.
        let path = segment(&dir, b_peer);
        let mut bytes = fs::read(&path).unwrap();
        let offsets = record_offsets(&bytes);
        assert_eq!(offsets.len(), 3);
        let second = offsets[1];
        bytes[second + RECORD_HEADER_LEN + 3] ^= 0xff;
        fs::write(&path, &bytes).unwrap();

        let c_by = as_client(3, Client::Cli);
        let mut c = Core::open(&dir, config_for(c_by, 300)).unwrap();
        let keel = project_id(&c, "KEEL");
        let made = c
            .execute(&c_by, create_item(NodeKind::Task, keel, "From C"))
            .unwrap();
        let task = created_item(&made);
        drop(c);

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 2, "B's first record and C's");
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        let damage = &taken.damage[0];
        assert_eq!(
            (damage.peer, damage.segment, damage.offset),
            (b_peer, 0, second as u64)
        );
        assert!(!damage.retryable, "a log that does not check out is final");
        assert_eq!(name_of(&a), "B1", "what precedes the damage was taken in");
        assert_eq!(titles_of(&a, task), "From C", "the other log was taken in");

        // The workspace is usable, and the damage is not reported again.
        a.execute(&author(1), rename("After")).unwrap();
        let later = a.take_in_local_changes().unwrap();
        assert!(!later.changed && later.damage.is_empty(), "{later:?}");
    }

    /// Writes three records as the peer of process `n` and damages the middle one while another
    /// follows it; returns the peer and the offset of the damaged record.
    fn log_with_damage(dir: &Path, n: u32, seed: u64) -> (PeerId, u64) {
        let (mut b, b_by) = open_as(dir, n, seed);
        for name in ["B1", "B2", "B3"] {
            b.execute(&b_by, rename(name)).unwrap();
        }
        let peer = b.peer_id().unwrap();
        drop(b);
        let path = segment(dir, peer);
        let mut bytes = fs::read(&path).unwrap();
        let offsets = record_offsets(&bytes);
        assert_eq!(offsets.len(), 3);
        bytes[offsets[1] + RECORD_HEADER_LEN + 3] ^= 0xff;
        fs::write(&path, &bytes).unwrap();
        (peer, offsets[1] as u64)
    }

    fn position(damage: &LogDamage) -> (PeerId, u64, u64) {
        (damage.peer, damage.segment, damage.offset)
    }

    #[test]
    fn damage_that_an_open_found_is_reported_once_by_the_next_look() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let (peer, offset) = log_with_damage(&dir, 2, 200);

        // The open reads the damaged log and stops there; no look reads it again.
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        assert_eq!(name_of(&a), "B1", "what precedes the damage was read");
        let taken = a.take_in_local_changes().unwrap();
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(position(&taken.damage[0]), (peer, 0, offset));
        assert!(!taken.damage[0].retryable);
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");
    }

    #[test]
    fn damage_that_a_reopen_found_is_reported_once_by_the_next_look() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let clean = a.take_in_local_changes().unwrap();
        assert!(clean.damage.is_empty(), "{:?}", clean.damage);
        let (peer, offset) = log_with_damage(&dir, 2, 200);

        // A command that fails makes the core read the workspace again, which meets the damage.
        a.fail_next_command_after(1);
        assert!(a.execute(&author(1), rename("Fails")).is_err());
        let taken = a.take_in_local_changes().unwrap();
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(position(&taken.damage[0]), (peer, 0, offset));
        assert!(!taken.damage[0].retryable);
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");
    }

    /// A compaction policy that a few commands reach.
    fn low_policy() -> CompactionPolicy {
        CompactionPolicy {
            max_records: 2,
            max_bytes: u64::MAX,
        }
    }

    /// Runs commands as person 1 until `core` has started `attempts` compactions.
    fn compact_until(core: &mut Core, attempts: u64) {
        let mut count = 0;
        while core.compaction_attempts() < attempts {
            count += 1;
            assert!(count < 40, "no compaction was started");
            core.execute(&author(1), rename(&format!("A{count}")))
                .unwrap();
        }
    }

    #[test]
    fn damage_that_a_compaction_found_is_reported_once_by_the_next_look() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100).with_compaction(low_policy())).unwrap();
        // Another process writes a log with damage in it after A has opened and before it looks.
        let (peer, offset) = log_with_damage(&dir, 2, 200);

        compact_until(&mut a, 1);
        assert!(segment(&dir, peer).is_file(), "the damaged segment stays");
        let taken = a.take_in_local_changes().unwrap();
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(position(&taken.damage[0]), (peer, 0, offset));
        assert!(!taken.damage[0].retryable);
        assert_eq!(name_of(&a), "B1", "what precedes the damage was taken in");
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");

        // A later compaction meets the same damage again and does not report it.
        compact_until(&mut a, 3);
        let after = a.take_in_local_changes().unwrap();
        assert!(after.damage.is_empty(), "{after:?}");
    }

    #[test]
    fn damage_that_a_compaction_found_is_reported_by_a_call_that_takes_in_changes() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100).with_compaction(low_policy())).unwrap();
        let (peer, offset) = log_with_damage(&dir, 2, 200);
        compact_until(&mut a, 1);

        // Another process writes a record the call takes in, and its own scan finds nothing more:
        // the damage is delivered once, with the changes.
        let c_by = as_client(3, Client::Cli);
        let mut c = Core::open(&dir, config_for(c_by, 300)).unwrap();
        c.execute(&c_by, rename("From C")).unwrap();
        drop(c);
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed, "{taken:?}");
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(position(&taken.damage[0]), (peer, 0, offset));
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");
    }

    #[test]
    fn damage_that_a_compaction_found_before_it_met_a_newer_schema_is_reported_once() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100).with_compaction(low_policy())).unwrap();
        let (peer, offset) = log_with_damage(&dir, 2, 200);
        drop(newer_build(&dir, author(3)).0);

        // The compaction reloads the logs, which holds the damage and the newer schema version;
        // it fails and makes the core read-only.
        let mut count = 0;
        while !a.is_read_only() {
            count += 1;
            assert!(count < 20, "no compaction met the newer schema version");
            a.execute(&author(1), rename(&format!("A{count}"))).unwrap();
        }
        let taken = a.take_in_local_changes().unwrap();
        let found: Vec<_> = taken.damage.iter().map(position).collect();
        assert_eq!(found, [(peer, 0, offset)], "{:?}", taken.damage);
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");
    }

    #[test]
    fn damage_that_an_open_reported_is_not_reported_again_by_a_compaction() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let (peer, offset) = log_with_damage(&dir, 2, 200);
        let mut a = Core::open(&dir, config(1, 100).with_compaction(low_policy())).unwrap();
        let taken = a.take_in_local_changes().unwrap();
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(position(&taken.damage[0]), (peer, 0, offset));

        // Every compaction reads the damaged log from its start again.
        compact_until(&mut a, 2);
        let later = a.take_in_local_changes().unwrap();
        assert!(later.damage.is_empty(), "{later:?}");
        assert!(segment(&dir, peer).is_file(), "the damaged segment stays");
    }

    #[test]
    fn an_append_that_is_not_finished_at_an_open_is_not_damage() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let (mut b, b_by) = open_as(&dir, 2, 200);
        for name in ["B1", "B2"] {
            b.execute(&b_by, rename(name)).unwrap();
        }
        let peer = b.peer_id().unwrap();
        drop(b);
        // The last record ends early: the writer is still appending, or died.
        let path = segment(&dir, peer);
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() - 3]).unwrap();

        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        assert_eq!(name_of(&a), "B1");
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
    }

    #[test]
    fn a_record_that_may_still_be_landing_at_an_open_is_not_damage_and_is_taken_in_later() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let (mut b, b_by) = open_as(&dir, 2, 200);
        for name in ["B1", "B2"] {
            b.execute(&b_by, rename(name)).unwrap();
        }
        let peer = b.peer_id().unwrap();
        drop(b);
        // The last record's blob landed in part, and nothing follows it.
        let path = segment(&dir, peer);
        let whole = fs::read(&path).unwrap();
        let last = record_offsets(&whole)[1];
        let mut landing = whole.clone();
        landing[last + RECORD_HEADER_LEN + 3] ^= 0xff;
        fs::write(&path, &landing).unwrap();

        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        assert_eq!(name_of(&a), "B1");
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);

        fs::write(&path, &whole).unwrap();
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed && taken.damage.is_empty(), "{taken:?}");
        assert_eq!(name_of(&a), "B2");
    }

    /// Makes the file at `path` unreadable for a process that opens it afterwards, until the
    /// returned value is dropped; `None` when this process could read it all the same.
    #[cfg(windows)]
    #[allow(clippy::unnecessary_wraps)] // the Unix variant has a case where it cannot
    fn unreadable(path: &Path) -> Option<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        // Held open without sharing: another open for reading is refused.
        Some(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .unwrap(),
        )
    }

    #[cfg(unix)]
    fn unreadable(path: &Path) -> Option<Unreadable> {
        use std::os::unix::fs::PermissionsExt;
        let was = fs::metadata(path).unwrap().permissions();
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        let held = Unreadable(path.to_path_buf(), was);
        // A process that may read anything (root) cannot show the refusal.
        fs::File::open(path).is_err().then_some(held)
    }

    #[cfg(unix)]
    struct Unreadable(PathBuf, fs::Permissions);

    #[cfg(unix)]
    impl Drop for Unreadable {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, self.1.clone());
        }
    }

    #[test]
    fn a_log_that_cannot_be_read_is_reported_and_the_others_are_taken_in() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        // C writes first, so that its change does not wait for B's.
        let (mut c, c_by) = open_as(&dir, 3, 300);
        let keel = project_id(&c, "KEEL");
        let made = c
            .execute(&c_by, create_item(NodeKind::Task, keel, "From C"))
            .unwrap();
        let task = created_item(&made);
        let (mut b, b_by) = open_as(&dir, 2, 200);
        b.execute(&b_by, rename("From B")).unwrap();
        let b_peer = b.peer_id().unwrap();
        drop(b);
        let subscription = a.subscribe();

        let Some(held) = unreadable(&segment(&dir, b_peer)) else {
            return;
        };
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed, "what could be read was taken in: {taken:?}");
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(taken.damage[0].peer, b_peer);
        assert!(taken.damage[0].retryable, "the next call reads it again");
        assert_eq!(titles_of(&a, task), "From C");
        assert_eq!(name_of(&a), "Home");
        let sent = events(&subscription);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].version, a.version().unwrap());

        // A segment that was only unreadable is read again by the next call.
        drop(held);
        let later = a.take_in_local_changes().unwrap();
        assert!(later.changed && later.damage.is_empty(), "{later:?}");
        assert_eq!(name_of(&a), "From B");
    }

    #[test]
    fn an_agent_sees_its_person_created_or_deleted_by_another_process_once_it_looks() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut human = Core::open(&dir, config(1, 100)).unwrap();
        let id = match human.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row.id,
            other => panic!("not the workspace: {other:?}"),
        };
        let summary = WorkspaceSummary {
            id: Some(id),
            dir: dir.clone(),
            name: None,
            read_only: false,
            damaged_snapshot: None,
            problem: None,
        };
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let person = identity.person_id(id);
        let open_agent = |seed: u64| {
            Core::open_as_agent_with(&summary, &identity, |config| {
                config
                    .with_ids(SeededIdSource::new(seed))
                    .with_peer_ids(SeededPeerIds::new(seed))
            })
            .unwrap()
        };
        let mut first = open_agent(40);
        let mut second = open_agent(41);

        // The first process of the identity writes its person with its first command; the second
        // does not write it again once it has looked.
        let author = first.author();
        first.execute(&author, rename("From the first")).unwrap();
        assert!(second.take_in_local_changes().unwrap().changed);
        let subscription = second.subscribe();
        let author = second.author();
        second.execute(&author, rename("From the second")).unwrap();
        assert_eq!(events(&subscription).len(), 1, "one commit, not two");

        // A person another process deleted is seen once it is taken in.
        human.take_in_local_changes().unwrap();
        human
            .execute(&author_of_human(), Command::DeletePerson { id: person })
            .unwrap();
        assert!(first.take_in_local_changes().unwrap().changed);
        let author = first.author();
        let refused = first.execute(&author, rename("Refused"));
        assert!(
            matches!(
                refused,
                Err(KeelError::Validation(ValidationError::AgentPersonDeleted { person: found, .. }))
                    if found == person
            ),
            "{refused:?}"
        );
    }

    fn author_of_human() -> AuthorContext {
        author(1)
    }

    #[test]
    fn a_segment_of_another_workspace_is_reported_and_not_merged() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        // A log of another workspace is copied in among the logs of this one.
        let other = tmp.path("other");
        let mut stranger = Core::create(
            &other,
            "Elsewhere",
            &crate::common::first_person(),
            config(1, 900),
        )
        .unwrap();
        stranger
            .execute(&author(1), rename("Elsewhere again"))
            .unwrap();
        let peer = stranger.peer_id().unwrap();
        drop(stranger);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        copy_dir(
            &peer_dir(&other, peer),
            &dir.join("doc").join("updates").join(peer.to_string()),
        );

        let taken = a.take_in_local_changes().unwrap();
        assert!(!taken.changed, "{taken:?}");
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
        assert_eq!(taken.damage[0].peer, peer);
        assert_eq!(name_of(&a), "Home");
        let again = a.take_in_local_changes().unwrap();
        assert!(again.damage.is_empty(), "{again:?}");
    }

    #[test]
    fn the_next_command_flushes_the_segments_that_were_taken_in_first() {
        struct Writable(PathBuf);
        impl Drop for Writable {
            fn drop(&mut self) {
                if let Ok(meta) = fs::metadata(&self.0) {
                    let mut permissions = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    let _ = fs::set_permissions(&self.0, permissions);
                }
            }
        }

        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, by) = open_as(&dir, 2, 200);
        b.execute(&by, rename("From B")).unwrap();
        let b_segment = segment(&dir, b.peer_id().unwrap());
        drop(b);
        let restore = Writable(b_segment.clone());
        let mut permissions = fs::metadata(&b_segment).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&b_segment, permissions).unwrap();
        if fs::OpenOptions::new().write(true).open(&b_segment).is_ok() {
            // A process that may write read-only files (root) cannot show the refusal.
            return;
        }

        assert!(a.take_in_local_changes().unwrap().changed);
        let a_log = log_of(&dir, a.peer_id().unwrap());
        // The segment cannot be flushed, so A appends nothing of its own.
        let refused = a.execute(&author(1), rename("From A"));
        assert!(matches!(refused, Err(KeelError::Storage(_))), "{refused:?}");
        assert_eq!(
            log_of(&dir, a.peer_id().unwrap()),
            a_log,
            "nothing was appended"
        );
        assert_ne!(name_of(&a), "From A");

        drop(restore);
        a.execute(&author(1), rename("From A")).unwrap();
        assert_eq!(name_of(&a), "From A");
        assert_ne!(log_of(&dir, a.peer_id().unwrap()), a_log);
    }

    #[test]
    fn items_created_with_the_same_next_key_are_repaired_and_the_processes_converge() {
        for a_first in [true, false] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            let keel = workspace(&dir);
            let mut a = Core::open(&dir, config(1, 100)).unwrap();
            let (mut b, b_by) = open_as(&dir, 2, 200);
            let from_a = created_item(
                &a.execute(&author(1), create_item(NodeKind::Task, keel, "From A"))
                    .unwrap(),
            );
            let from_b = created_item(
                &b.execute(&b_by, create_item(NodeKind::Task, keel, "From B"))
                    .unwrap(),
            );
            assert_eq!(item(&a, from_a).key.to_string(), "KEEL-1");
            assert_eq!(item(&b, from_b).key.to_string(), "KEEL-1");
            let subscription = a.subscribe();

            let mut repairs = 0;
            if a_first {
                let taken = a.take_in_local_changes().unwrap();
                repairs += taken.normalized.commits;
                assert!(taken.changed && taken.normalized.settled, "{taken:?}");
                repairs += b.take_in_local_changes().unwrap().normalized.commits;
            } else {
                repairs += b.take_in_local_changes().unwrap().normalized.commits;
                repairs += a.take_in_local_changes().unwrap().normalized.commits;
            }
            assert!(repairs > 0, "a repair was needed");
            // Each has looked again.
            a.take_in_local_changes().unwrap();
            b.take_in_local_changes().unwrap();
            a.take_in_local_changes().unwrap();
            assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
            assert_eq!(a.version().unwrap(), b.version().unwrap());
            let mut keys = [
                item(&a, from_a).key.to_string(),
                item(&a, from_b).key.to_string(),
            ];
            keys.sort();
            assert_eq!(keys, ["KEEL-1", "KEEL-2"]);

            // The events: the change without a command ID, then one per repair A made.
            let sent = events(&subscription);
            assert!(sent.iter().any(|event| event.command_id.is_none()));
            assert_eq!(sent.last().unwrap().version, a.version().unwrap());
        }
    }

    #[test]
    fn records_that_raise_the_schema_version_make_the_workspace_read_only() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let subscription = a.subscribe();
        let a_log = log_of(&dir, a.peer_id().unwrap());
        // A client one schema version ahead of this build opens the workspace and migrates it
        // while A is open.
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(as_client(2, Client::App)),
            &crate::common::ahead_of_this_build(TO_NEXT),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert!(a.is_read_only());
        assert_eq!(name_of(&a), "Home", "queries answer");
        let refused = a.execute(&author(1), rename("Too late"));
        assert!(
            matches!(refused, Err(KeelError::ReadOnly { .. })),
            "{refused:?}"
        );
        let sent = events(&subscription);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].command_id, None);
        assert_eq!(sent[0].version, a.version().unwrap());
        assert_eq!(log_of(&dir, a.peer_id().unwrap()), a_log, "A wrote nothing");
        // A call on a read-only workspace finds nothing, and reports nothing.
        let again = a.take_in_local_changes().unwrap();
        assert!(!again.changed && again.damage.is_empty());
        assert!(subscription.try_recv().is_none());
    }

    /// A client one schema version ahead of this build opens the workspace as `by`, which
    /// migrates it. Returns the store and the peer it writes as.
    fn newer_build(dir: &Path, by: AuthorContext) -> (Store, PeerId) {
        let (store, report) = Store::open_with_registry(
            dir,
            &PeerPolicy::new(by),
            &crate::common::ahead_of_this_build(TO_NEXT),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        (store, report.peer)
    }

    /// The names of the live people of `core`.
    fn names_of_people(core: &Core) -> Vec<String> {
        people(core, false)
            .into_iter()
            .map(|person| person.display_name)
            .collect()
    }

    /// `a` is read-only. A newer build of the same person and client takes the slot `a` let go
    /// of, writes a person to the log of that peer, and `a` takes it in.
    fn takes_in_the_log_of_the_slot_it_let_go_of(a: &mut Core, dir: &Path, a_peer: PeerId) {
        assert!(a.is_read_only());
        let (mut newer, peer) = newer_build(dir, author(1));
        assert_eq!(peer, a_peer, "the slot a let go of is the next process's");
        let by = author(1);
        let ids = SeededIdSource::new(500);
        let meta = CommitMeta::new(
            ids.next_id(),
            by,
            "create_person",
            Timestamp::from_millis(1_770_000_000_001),
        );
        newer
            .command(&meta, |doc| {
                doc.put_person(&Person {
                    id: ids.next_id(),
                    kind: PersonKind::Human,
                    display_name: "Written to a's old slot".to_owned(),
                    email: None,
                    audit: Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                    tombstone: None,
                })
            })
            .unwrap();
        drop(newer);
        let subscription = a.subscribe();

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed, "{taken:?}");
        assert_eq!(taken.records, 1, "only the new record: {taken:?}");
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
        assert!(
            names_of_people(a).contains(&"Written to a's old slot".to_owned()),
            "{:?}",
            names_of_people(a)
        );
        let sent = events(&subscription);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].command_id, None);
        assert_eq!(sent[0].version, a.version().unwrap());
        // What a wrote itself is not taken in again, and a second look finds nothing.
        let again = a.take_in_local_changes().unwrap();
        assert!(!again.changed && again.records == 0 && again.damage.is_empty());
        assert!(subscription.try_recv().is_none());
    }

    #[test]
    fn a_read_only_core_still_reads_the_log_of_the_slot_a_take_in_made_it_let_go_of() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        a.execute(&author(1), rename("A1")).unwrap();
        let a_peer = a.peer_id().unwrap();
        drop(newer_build(&dir, author(2)).0);

        assert!(a.take_in_local_changes().unwrap().changed);
        takes_in_the_log_of_the_slot_it_let_go_of(&mut a, &dir, a_peer);
    }

    #[test]
    fn a_read_only_core_still_reads_the_log_of_the_slot_a_compaction_made_it_let_go_of() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let policy = CompactionPolicy {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        let mut a = Core::open(&dir, config(1, 100).with_compaction(policy)).unwrap();
        let a_peer = a.peer_id().unwrap();
        drop(newer_build(&dir, author(2)).0);
        // The compaction that follows A's commands meets the newer schema version.
        let mut count = 0;
        while !a.is_read_only() {
            count += 1;
            assert!(count < 20, "no compaction met the newer schema version");
            a.execute(&author(1), rename(&format!("A{count}"))).unwrap();
        }
        takes_in_the_log_of_the_slot_it_let_go_of(&mut a, &dir, a_peer);
    }

    #[test]
    fn a_compaction_of_this_core_leaves_nothing_to_import_twice_or_miss() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let policy = CompactionPolicy {
            max_records: 4,
            max_bytes: u64::MAX,
        };
        let mut a = Core::open(&dir, config(1, 100).with_compaction(policy)).unwrap();
        // B writes three records and ends, before A has looked.
        let (mut b, by) = open_as(&dir, 2, 200);
        for name in ["B1", "B2", "B3"] {
            b.execute(&by, rename(name)).unwrap();
        }
        let b_peer = b.peer_id().unwrap();
        drop(b);
        let old = segment(&dir, b_peer);
        assert!(old.is_file());

        // A's commands bring the log past its threshold; the compaction takes B's records in
        // and removes B's segment.
        let mut count = 0;
        while a.compaction_attempts() == 0 {
            count += 1;
            assert!(count < 20, "no compaction was started");
            a.execute(&author(1), rename(&format!("A{count}"))).unwrap();
        }
        assert!(!old.exists(), "the compaction removed B's segment");

        // B comes back, takes the slot it had, and starts a segment of the same name that is
        // shorter than the old one was.
        let (mut b, by) = open_as(&dir, 2, 201);
        assert_eq!(b.peer_id().unwrap(), b_peer);
        b.execute(&by, rename("B4")).unwrap();
        assert!(old.is_file());

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 1, "only the new record");
        assert!(taken.damage.is_empty(), "{:?}", taken.damage);
        assert_eq!(name_of(&a), "B4");
        assert_eq!(a.version().unwrap(), b.version().unwrap());
        assert!(!a.take_in_local_changes().unwrap().changed);
    }

    #[test]
    fn a_reopen_of_this_core_leaves_nothing_to_import_twice_or_miss() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, by) = open_as(&dir, 2, 200);
        b.execute(&by, rename("B1")).unwrap();
        // A command that fails makes A open the workspace again, which reads B's record.
        a.fail_next_command_after(1);
        assert!(a.execute(&author(1), rename("A fails")).is_err());
        assert_eq!(name_of(&a), "B1");
        let subscription = a.subscribe();
        let idle = a.take_in_local_changes().unwrap();
        assert!(!idle.changed && idle.records == 0, "{idle:?}");
        assert!(subscription.try_recv().is_none());

        b.execute(&by, rename("B2")).unwrap();
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.records, 1, "only what B wrote since");
        assert_eq!(name_of(&a), "B2");
    }

    #[test]
    fn a_closed_core_cannot_take_in_anything() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        // The folder stops being a workspace, and a command that fails makes the core open it
        // again, which fails too.
        fs::remove_file(dir.join("workspace.json")).unwrap();
        a.fail_next_command_after(1);
        assert!(a.execute(&author(1), rename("Fails")).is_err());
        let closed = a.take_in_local_changes();
        assert!(matches!(closed, Err(KeelError::Storage(_))), "{closed:?}");
    }

    #[test]
    fn a_call_after_an_unsettled_normalization_looks_again_only_when_something_is_new() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 100)).unwrap();
        let (mut b, by) = open_as(&dir, 2, 200);
        a.execute(&author(1), create_item(NodeKind::Task, keel, "From A"))
            .unwrap();
        b.execute(&by, create_item(NodeKind::Task, keel, "From B"))
            .unwrap();
        let subscription = a.subscribe();

        // The first repair commit fails: the changes stand, the normalization is not settled.
        a.fail_next_repair(0, 1, keel_core::normalize::MAX_PASSES);
        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert!(!taken.normalized.settled && taken.normalized.error.is_some());
        assert!(!a.normalization().settled);
        assert_eq!(taken.version, a.version().unwrap());
        let sent = events(&subscription);
        assert_eq!(sent.last().unwrap().version, a.version().unwrap());

        // A call that finds nothing new does nothing, whatever the last normalization did.
        let state = doc_state(&dir);
        let idle = a.take_in_local_changes().unwrap();
        assert!(!idle.changed && idle.normalized == Normalized::default());
        assert!(!a.normalization().settled);
        assert!(subscription.try_recv().is_none());
        assert_eq!(doc_state(&dir), state);

        // The next change taken in normalizes the whole document again.
        b.execute(&by, rename("B1")).unwrap();
        let again = a.take_in_local_changes().unwrap();
        assert!(again.changed && again.normalized.settled, "{again:?}");
        assert!(a.normalization().settled);
    }
}

//! The workspace folder on disk: durability, crash safety, peers, compaction, damage.
//!
//! Every test works in a temporary directory it creates and removes. The tests that need a
//! second process start this test binary again, running only `child_process`, which does what
//! the `KEEL_PERSIST_CHILD` variable names; each child is killed and waited for when its guard
//! drops, also when an assertion fails.

mod common;

mod persist {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use keel_domain::{
        AuthorContext, Client, FixedClock, PeerId, Person, PersonId, PersonKind, SeededIdSource,
        Timestamp,
    };
    use keel_store::{
        LogPosition, OpenReport, PeerPolicy, SkipKind, Source, Store, StoreError, WorkspaceDoc,
    };

    use crate::common::{audit, id, meta};

    const CHILD_ENV: &str = "KEEL_PERSIST_CHILD";
    const SEGMENT_HEADER_LEN: usize = 56;
    const RECORD_HEADER_LEN: usize = 8;
    const WAIT: Duration = Duration::from_secs(60);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "keel-persist-{}-{}-{nanos}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // The directory was made by `new` and is this test's own.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn author(n: u32) -> AuthorContext {
        AuthorContext::new(id::<PersonId>(0x10 + n), Client::Cli)
    }

    fn policy(n: u32) -> PeerPolicy {
        PeerPolicy::new(author(n))
    }

    fn create_in(dir: &Path, workspace: u32) {
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(dir, id(workspace), &SeededIdSource::new(7), &clock).unwrap();
    }

    fn create(tmp: &TempDir) -> PathBuf {
        let dir = tmp.path("ws");
        create_in(&dir, 1);
        dir
    }

    fn open(dir: &Path, person: u32) -> (Store, OpenReport) {
        Store::open(dir, &policy(person)).unwrap()
    }

    fn person(n: u32) -> Person {
        Person {
            id: id(0x1000 + n),
            kind: PersonKind::Human,
            display_name: format!("Person {n}"),
            email: None,
            audit: audit(),
            tombstone: None,
        }
    }

    /// One command that adds person `n`.
    fn add(store: &mut Store, n: u32) {
        store
            .command(&meta(n), |doc| doc.put_person(&person(n)))
            .unwrap()
            .expect("the command wrote something");
    }

    fn has(store: &Store, n: u32) -> bool {
        store.doc().get_person(id(0x1000 + n)).unwrap().is_some()
    }

    fn peer_dir(dir: &Path, peer: PeerId) -> PathBuf {
        dir.join("doc").join("updates").join(peer.to_string())
    }

    fn segment(dir: &Path, peer: PeerId) -> PathBuf {
        peer_dir(dir, peer).join("0.seg")
    }

    /// The byte offset of every record of a segment.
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

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Every file under `dir` with its length, modification time and bytes.
    fn folder_state(dir: &Path) -> Vec<(PathBuf, u64, SystemTime, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime, Vec<u8>)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), out);
                } else {
                    let meta = entry.metadata().unwrap();
                    out.push((
                        entry.path(),
                        meta.len(),
                        meta.modified().unwrap(),
                        fs::read(entry.path()).unwrap(),
                    ));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, &mut out);
        out.sort();
        out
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

    fn spawn_child(spec: &[&str]) -> Guard {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "persist::child_process", "--nocapture"])
            .env(CHILD_ENV, spec.join("|"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Guard(child)
    }

    fn wait_exit(child: &mut Guard) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the child did not exit in time");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for_file(path: &Path) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Ok(text) = fs::read_to_string(path) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "{} did not appear",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Writes a file another process polls for, whole or not at all.
    fn publish(path: &Path, text: &str) {
        let temp = path.with_extension("partial");
        fs::write(&temp, text).unwrap();
        fs::rename(temp, path).unwrap();
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Ok(spec) = std::env::var(CHILD_ENV) else {
            return;
        };
        let parts: Vec<&str> = spec.split('|').collect();
        let dir = PathBuf::from(parts[1]);
        let person_n: u32 = parts[2].parse().unwrap();
        match parts[0] {
            // Acknowledges one command, says so, and dies without any cleanup.
            "append_then_abort" => {
                let n: u32 = parts[3].parse().unwrap();
                let (mut store, _) = open(&dir, person_n);
                add(&mut store, n);
                publish(Path::new(parts[4]), "acknowledged");
                std::process::abort();
            }
            // Writes one command and reports the peer it wrote as.
            "write_once" => {
                let n: u32 = parts[3].parse().unwrap();
                let (mut store, report) = open(&dir, person_n);
                add(&mut store, n);
                publish(Path::new(parts[4]), &report.peer.to_string());
            }
            // Holds a peer until told to let go.
            "hold" => {
                let (_store, report) = open(&dir, person_n);
                publish(Path::new(parts[3]), &report.peer.to_string());
                let release = Path::new(parts[4]);
                let deadline = Instant::now() + WAIT;
                while !release.exists() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            other => panic!("unknown child role {other}"),
        }
    }

    // ---- the criteria ----------------------------------------------------------------------

    #[test]
    fn killed_after_ack() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        for n in 0..20u32 {
            let ack = tmp.path(&format!("ack-{n}"));
            let mut child = spawn_child(&[
                "append_then_abort",
                dir.to_str().unwrap(),
                "1",
                &n.to_string(),
                ack.to_str().unwrap(),
            ]);
            let status = wait_exit(&mut child);
            assert!(!status.success(), "the child was meant to abort");
            assert_eq!(fs::read_to_string(&ack).unwrap(), "acknowledged");

            let (store, report) = open(&dir, 1);
            for earlier in 0..=n {
                assert!(has(&store, earlier), "person {earlier} lost after run {n}");
            }
            assert!(report.is_clean(), "run {n}: {report:?}");
            assert_eq!(report.records_loaded, n as usize + 1);
        }
    }

    #[test]
    fn crash_during_compaction() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        for n in 0..3 {
            add(&mut store, n);
        }
        let expected = store.doc().canonical_export();
        drop(store);
        let pristine = tmp.path("pristine");
        copy_dir(&dir, &pristine);
        let fresh = |name: &str| {
            let case = tmp.path(name);
            copy_dir(&pristine, &case);
            case
        };
        let state_is_whole = |dir: &Path| {
            let (store, report) = open(dir, 1);
            assert_eq!(store.doc().canonical_export(), expected);
            report
        };

        // The files a finished compaction writes, taken from a copy.
        let scratch = fresh("scratch");
        let (mut compacting, _) = open(&scratch, 1);
        compacting.compact().unwrap();
        drop(compacting);
        let new_snapshot = fs::read(scratch.join("doc").join("snapshot-2.bin")).unwrap();

        // A temporary snapshot whose rename never happened, whole or torn: the previous
        // snapshot and every record are what loads, and the temporary file is removed.
        for (name, cut) in [("temp-whole", new_snapshot.len()), ("temp-torn", 100)] {
            let case = fresh(name);
            let half_written = case.join("doc").join("snapshot-2.bin.tmp");
            fs::write(&half_written, &new_snapshot[..cut]).unwrap();
            let report = state_is_whole(&case);
            assert_eq!(report.snapshot, 1, "{name}");
            assert_eq!(report.removed_temp_files, 1, "{name}");
            assert!(report.is_clean(), "{name}: {report:?}");
            assert!(!half_written.exists(), "{name}");
        }

        // The rename happened and nothing was deleted yet: the new snapshot and every record,
        // which the new snapshot holds already; the next compaction removes the leftovers.
        let case = fresh("renamed");
        fs::write(case.join("doc").join("snapshot-2.bin"), &new_snapshot).unwrap();
        let report = state_is_whole(&case);
        assert_eq!((report.snapshot, report.records_loaded), (2, 3));
        assert!(report.is_clean());
        let (mut store, _) = open(&case, 1);
        let done = store.compact().unwrap();
        assert_eq!((done.snapshot, done.snapshots_removed), (3, 2));
        drop(store);
        let report = state_is_whole(&case);
        assert_eq!((report.snapshot, report.records_loaded), (3, 0));

        // The new snapshot is damaged: the previous one and every record load, and the
        // damage is reported.
        let case = fresh("damaged-new");
        fs::write(
            case.join("doc").join("snapshot-2.bin"),
            &new_snapshot[..new_snapshot.len() / 2],
        )
        .unwrap();
        let report = state_is_whole(&case);
        assert_eq!(report.snapshot, 1);
        assert!(
            report
                .skipped
                .iter()
                .any(|skip| skip.source == Source::Snapshot { number: 2 }
                    && skip.kind == SkipKind::Damaged)
        );

        // Nothing loads at all: the workspace is not opened empty.
        let case = fresh("nothing-loads");
        fs::write(case.join("doc").join("snapshot-1.bin"), b"junk").unwrap();
        assert!(matches!(
            Store::open(&case, &policy(1)).err(),
            Some(StoreError::NoSnapshot(_))
        ));
    }

    #[test]
    fn truncated_update_file() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut writer, report) = open(&dir, 1);
        let peer = report.peer;
        for n in 0..5 {
            add(&mut writer, n);
        }
        drop(writer);
        let bytes = fs::read(segment(&dir, peer)).unwrap();
        let offsets = record_offsets(&bytes);
        assert_eq!(offsets.len(), 5);
        let last = offsets[4];

        let cuts = [
            (last + 1, last),
            (last + 4, last),
            (last + RECORD_HEADER_LEN, last),
            (last + RECORD_HEADER_LEN + 1, last),
            (last + (bytes.len() - last) / 2, last),
            (bytes.len() - 1, last),
            // Inside the segment's header: nothing loads from it.
            (10, 0),
            (0, 0),
        ];
        for (index, (cut, offset)) in cuts.into_iter().enumerate() {
            let case = tmp.path(&format!("case-{index}"));
            copy_dir(&dir, &case);
            fs::write(segment(&case, peer), &bytes[..cut]).unwrap();

            // Another person's process sees this log as a foreign one.
            let (store, report) = open(&case, 2);
            let skipped: Vec<_> = report.skipped.iter().collect();
            assert_eq!(skipped.len(), 1, "cut {cut}: {skipped:?}");
            assert_eq!(skipped[0].kind, SkipKind::IncompleteTail, "cut {cut}");
            assert_eq!(
                skipped[0].source,
                Source::Log(LogPosition {
                    peer,
                    segment: 0,
                    offset: offset as u64
                })
            );
            let kept = if cut >= last { 4 } else { 0 };
            for n in 0..5 {
                assert_eq!(has(&store, n), n < kept, "cut {cut}, person {n}");
            }
            assert_eq!(report.orphaned.len(), 0);
            drop(store);

            // The writer's own next process does not cut the log; it writes as another peer.
            let (mut store, again) = open(&case, 1);
            assert_ne!(again.peer, peer, "cut {cut}");
            add(&mut store, 7);
            drop(store);
            assert_eq!(fs::read(segment(&case, peer)).unwrap(), &bytes[..cut]);
            let (store, _) = open(&case, 1);
            assert!(has(&store, 7));
        }
    }

    #[test]
    fn peer_lock() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let dir_arg = dir.to_str().unwrap();

        // This process holds a peer; a second process of the same person cannot write as it.
        let (mut held, report) = open(&dir, 1);
        add(&mut held, 0);
        let out = tmp.path("child-peer");
        let mut child = spawn_child(&["write_once", dir_arg, "1", "1", out.to_str().unwrap()]);
        assert!(wait_exit(&mut child).success());
        let child_peer: u64 = wait_for_file(&out).parse().unwrap();
        assert_ne!(child_peer, report.peer.get());
        add(&mut held, 2);
        drop(held);
        let (store, report) = open(&dir, 1);
        for n in 0..3 {
            assert!(has(&store, n), "person {n}");
        }
        assert!(report.is_clean());
        assert_eq!(report.records_loaded, 3);
        drop(store);

        // A second process holds a peer; this process opens with another one.
        let ready = tmp.path("ready");
        let release = tmp.path("release");
        let mut holder = spawn_child(&[
            "hold",
            dir_arg,
            "1",
            ready.to_str().unwrap(),
            release.to_str().unwrap(),
        ]);
        let held_peer: u64 = wait_for_file(&ready).parse().unwrap();
        let (mut store, report) = open(&dir, 1);
        assert_ne!(report.peer.get(), held_peer);
        add(&mut store, 3);
        publish(&release, "go");
        assert!(wait_exit(&mut holder).success());
        drop(store);
        let (store, report) = open(&dir, 1);
        assert!((0..4).all(|n| has(&store, n)));
        assert!(report.is_clean());
    }

    #[test]
    fn compaction_keeps_state() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        for n in 0..5_000 {
            add(&mut store, n);
        }
        let before = store.doc().canonical_export();
        let done = store.compact().unwrap();
        assert_eq!(done.snapshot, 2);
        assert_eq!(done.segments_removed, 1);
        assert_eq!(done.segments_kept, 0);
        assert_eq!(done.snapshots_removed, 1);
        assert_eq!(store.doc().canonical_export(), before);
        drop(store);

        let (mut store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 2);
        assert_eq!(
            report.records_loaded, 0,
            "the logs hold nothing the snapshot has"
        );
        assert!(report.is_clean());
        assert_eq!(store.doc().canonical_export(), before);
        // Every segment left is only its header, and the old snapshot is gone.
        for entry in fs::read_dir(peer_dir(&dir, report.peer)).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|ext| ext == "seg") {
                assert_eq!(
                    usize::try_from(entry.metadata().unwrap().len()),
                    Ok(SEGMENT_HEADER_LEN)
                );
            }
        }
        assert!(!dir.join("doc").join("snapshot-1.bin").exists());

        // The store keeps writing after a compaction.
        add(&mut store, 5_000);
        drop(store);
        let (store, report) = open(&dir, 1);
        assert_eq!(report.records_loaded, 1);
        assert!(has(&store, 0) && has(&store, 4_999) && has(&store, 5_000));
    }

    #[test]
    fn compaction_takes_in_what_other_peers_wrote_since_the_load() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut compactor, _) = open(&dir, 1);
        add(&mut compactor, 0);
        {
            let (mut other, _) = open(&dir, 2);
            add(&mut other, 1);
        }
        // `other` exited after the compactor loaded; its record is in no snapshot yet.
        assert!(!has(&compactor, 1));
        let done = compactor.compact().unwrap();
        assert_eq!(done.segments_kept, 0);
        assert!(has(&compactor, 1));
        drop(compactor);
        let (store, report) = open(&dir, 3);
        assert_eq!(report.records_loaded, 0);
        assert!(has(&store, 0) && has(&store, 1));
    }

    #[test]
    fn compaction_needs_the_workspace_to_itself() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut first, _) = open(&dir, 1);
        let (second, _) = open(&dir, 2);
        add(&mut first, 0);
        assert_eq!(first.compact().unwrap_err(), StoreError::CompactionBusy);
        // The failed attempt gave nothing up: both stores still write.
        add(&mut first, 1);
        drop(second);
        first.compact().unwrap();
        add(&mut first, 2);
        drop(first);
        let (store, _) = open(&dir, 1);
        assert!((0..3).all(|n| has(&store, n)));
    }

    #[test]
    fn newer_format_refused() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        {
            let (mut store, _) = open(&dir, 1);
            add(&mut store, 0);
        }
        // A refusal creates neither the lock file nor a peer slot for the person who asks.
        fs::remove_file(dir.join("workspace.lock")).unwrap();
        fs::write(
            dir.join("workspace.json"),
            r#"{"format_version": 2, "workspace_id": "x", "from_the_future": true}"#,
        )
        .unwrap();
        let before = folder_state(&dir);
        assert_eq!(
            Store::open(&dir, &policy(9)).err(),
            Some(StoreError::NewerFormat {
                found: 2,
                supported: 1
            })
        );
        assert_eq!(folder_state(&dir), before);
        assert!(!dir.join("workspace.lock").exists());

        let nothing = tmp.path("nothing");
        fs::create_dir(&nothing).unwrap();
        assert!(matches!(
            Store::open(&nothing, &policy(1)).err(),
            Some(StoreError::NotAWorkspace(_))
        ));
        let clock = FixedClock::new(Timestamp::from_millis(0));
        let other = tmp.path("other");
        create_in(&other, 3);
        assert!(matches!(
            Store::create(&other, id(3), &SeededIdSource::new(1), &clock),
            Err(StoreError::AlreadyExists(_))
        ));
    }

    #[test]
    fn damaged_foreign_log_is_reported() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut writer, report) = open(&dir, 1);
        let peer = report.peer;
        for n in 0..5 {
            add(&mut writer, n);
        }
        drop(writer);
        let bytes = fs::read(segment(&dir, peer)).unwrap();
        let third = record_offsets(&bytes)[2];

        // A flipped bit in the checksum, in the length and in the blob of a middle record.
        for (name, flip_at) in [
            ("checksum", third + 5),
            ("length", third + 3),
            ("blob", third + RECORD_HEADER_LEN + 2),
        ] {
            let case = tmp.path(name);
            copy_dir(&dir, &case);
            let mut damaged = bytes.clone();
            damaged[flip_at] ^= 0x40;
            fs::write(segment(&case, peer), &damaged).unwrap();

            let (mut store, report) = open(&case, 2);
            assert!(!report.is_clean(), "{name}");
            assert_eq!(report.skipped.len(), 1, "{name}: {:?}", report.skipped);
            assert_eq!(report.skipped[0].kind, SkipKind::Damaged, "{name}");
            assert_eq!(
                report.skipped[0].source,
                Source::Log(LogPosition {
                    peer,
                    segment: 0,
                    offset: third as u64
                }),
                "{name}"
            );
            assert_eq!(report.records_loaded, 2, "{name}");
            assert!(has(&store, 0) && has(&store, 1), "{name}");
            assert!(
                !has(&store, 2) && !has(&store, 3) && !has(&store, 4),
                "{name}"
            );

            // Compacting keeps the segment: records after the damage are not in the snapshot.
            add(&mut store, 8);
            let done = store.compact().unwrap();
            assert_eq!(done.segments_kept, 1, "{name}");
            assert_eq!(fs::read(segment(&case, peer)).unwrap(), damaged, "{name}");
            drop(store);
            let (_, again) = open(&case, 2);
            assert!(!again.is_clean(), "{name}: still reported after compaction");
        }
    }

    #[test]
    fn dependent_update_without_prerequisite() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut first, report) = open(&dir, 1);
        let first_peer = report.peer;
        add(&mut first, 0);
        // The second process imports the first one's record, and its own command depends on it.
        let (mut second, report) = open(&dir, 2);
        let second_peer = report.peer;
        assert!(has(&second, 0));
        add(&mut second, 1);
        drop((first, second));

        // The prerequisite is lost from the first log, at a record boundary.
        let seg = segment(&dir, first_peer);
        let bytes = fs::read(&seg).unwrap();
        fs::write(&seg, &bytes[..SEGMENT_HEADER_LEN]).unwrap();

        let (mut third, report) = open(&dir, 3);
        assert_eq!(
            report.orphaned,
            vec![LogPosition {
                peer: second_peer,
                segment: 0,
                offset: SEGMENT_HEADER_LEN as u64
            }]
        );
        assert_eq!(report.skipped.len(), 0);
        assert!(!report.is_clean());
        assert!(!has(&third, 0) && !has(&third, 1));
        add(&mut third, 2);
        let done = third.compact().unwrap();
        assert_eq!(done.segments_kept, 1, "the orphan's segment stays");
        drop(third);
        assert!(segment(&dir, second_peer).exists());
        let (third, report) = open(&dir, 3);
        assert_eq!(report.orphaned.len(), 1);
        assert!(has(&third, 2));
    }

    #[test]
    fn an_orphan_does_not_stop_the_owners_of_its_peers_from_writing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut first, report) = open(&dir, 1);
        let first_peer = report.peer;
        add(&mut first, 0);
        let (mut second, report) = open(&dir, 2);
        let second_peer = report.peer;
        add(&mut second, 1);
        drop((first, second));
        // The first record is lost at a record boundary; the second one depends on it.
        let seg = segment(&dir, first_peer);
        let bytes = fs::read(&seg).unwrap();
        fs::write(&seg, &bytes[..SEGMENT_HEADER_LEN]).unwrap();

        // Both owners come back and write, round after round. Neither may write as a peer
        // whose operations the orphan holds or depends on.
        let mut written = Vec::new();
        for round in 0..3 {
            for owner in [1, 2] {
                let n = 10 + round * 2 + owner;
                let (mut store, report) = open(&dir, owner);
                let retired = if owner == 1 { first_peer } else { second_peer };
                assert_ne!(report.peer, retired, "round {round}, person {owner}");
                add(&mut store, n);
                written.push(n);
            }
        }
        let (mut third, _) = open(&dir, 3);
        third.compact().unwrap();
        drop(third);
        for owner in [1, 2] {
            let n = 100 + owner;
            let (mut store, _) = open(&dir, owner);
            add(&mut store, n);
            written.push(n);
        }
        let (store, report) = open(&dir, 3);
        assert_eq!(report.orphaned.len(), 1);
        for n in written {
            assert!(has(&store, n), "person {n} was acknowledged and is gone");
        }
    }

    /// Holds a file so that reading it fails, and lets go when dropped.
    struct Unreadable(Option<fs::File>, PathBuf, Option<fs::Permissions>);

    impl Unreadable {
        fn new(path: &Path) -> Self {
            #[cfg(windows)]
            let held = {
                use std::os::windows::fs::OpenOptionsExt;
                let file = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(path)
                    .unwrap();
                Self(Some(file), path.to_path_buf(), None)
            };
            #[cfg(unix)]
            let held = {
                use std::os::unix::fs::PermissionsExt;
                let before = fs::metadata(path).unwrap().permissions();
                fs::set_permissions(path, fs::Permissions::from_mode(0)).unwrap();
                Self(None, path.to_path_buf(), Some(before))
            };
            assert!(
                fs::read(path).is_err(),
                "the file could not be made unreadable"
            );
            held
        }
    }

    impl Drop for Unreadable {
        fn drop(&mut self) {
            drop(self.0.take());
            if let Some(before) = self.2.take() {
                let _ = fs::set_permissions(&self.1, before);
            }
        }
    }

    #[test]
    fn an_unreadable_newest_snapshot_fails_the_open_and_loses_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        for n in 0..5 {
            add(&mut store, n);
        }
        let expected = store.doc().canonical_export();
        drop(store);
        let first_snapshot = fs::read(dir.join("doc").join("snapshot-1.bin")).unwrap();
        let (mut store, _) = open(&dir, 1);
        store.compact().unwrap();
        drop(store);

        // A compaction that died after it deleted the segments and before it deleted the
        // previous snapshot.
        let old = dir.join("doc").join("snapshot-1.bin");
        fs::write(&old, &first_snapshot).unwrap();
        let newest = dir.join("doc").join("snapshot-2.bin");

        let held = Unreadable::new(&newest);
        let refused = Store::open(&dir, &policy(1));
        assert!(
            matches!(refused, Err(StoreError::Io { .. })),
            "opened from the older snapshot: {:?}",
            refused.map(|(_, report)| report)
        );
        drop(held);
        assert!(
            old.exists() && newest.exists(),
            "the failed open deleted nothing"
        );

        let (mut store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 2);
        assert_eq!(store.doc().canonical_export(), expected);
        // The next compaction may now remove the older snapshot, never the newer one.
        store.compact().unwrap();
        drop(store);
        let (store, _) = open(&dir, 1);
        assert_eq!(store.doc().canonical_export(), expected);
    }

    #[test]
    fn compaction_keeps_a_newer_snapshot_it_did_not_load() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        drop(store);
        // A newer snapshot this open cannot use.
        let newer = dir.join("doc").join("snapshot-2.bin");
        fs::write(&newer, b"junk").unwrap();

        let (mut store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 1);
        let done = store.compact().unwrap();
        assert_eq!(done.snapshot, 3);
        drop(store);
        assert_eq!(fs::read(&newer).unwrap(), b"junk");
        assert!(!dir.join("doc").join("snapshot-1.bin").exists());
        let (store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 3);
        assert!(has(&store, 0));
    }

    #[test]
    fn compaction_takes_in_a_newer_snapshot_written_since_the_load() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);

        // Another process opened the workspace and compacted while this store was open: its
        // snapshot holds a change this store has not seen, and its segments are gone.
        let other = tmp.path("other");
        copy_dir(&dir, &other);
        let (mut elsewhere, _) = open(&other, 2);
        add(&mut elsewhere, 1);
        elsewhere.compact().unwrap();
        drop(elsewhere);
        let newer = dir.join("doc").join("snapshot-2.bin");
        fs::copy(other.join("doc").join("snapshot-2.bin"), &newer).unwrap();

        // Another workspace's snapshot and a damaged one are never merged and never deleted.
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let wrong = dir.join("doc").join("snapshot-8.bin");
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &wrong).unwrap();
        let damaged = dir.join("doc").join("snapshot-9.bin");
        fs::write(&damaged, b"junk").unwrap();

        store.compact().unwrap();
        drop(store);
        assert!(wrong.exists() && damaged.exists());
        let (store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 10);
        assert!(has(&store, 0) && has(&store, 1), "a change was lost");
        assert_eq!(store.doc().workspace_id().unwrap(), id(1));
        assert!(!newer.exists(), "the snapshot that was merged is redundant");
    }

    #[test]
    fn foreign_records_are_flushed_before_an_append() {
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
        let dir = create(&tmp);
        let (mut first, report) = open(&dir, 1);
        add(&mut first, 0);
        drop(first);
        let seg = segment(&dir, report.peer);
        let restore = Writable(seg.clone());
        let mut permissions = fs::metadata(&seg).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&seg, permissions).unwrap();
        if fs::OpenOptions::new().write(true).open(&seg).is_ok() {
            // A process that may write read-only files (root) cannot show the refusal.
            return;
        }

        let (mut second, _) = open(&dir, 2);
        assert!(has(&second, 0), "the foreign record is read");
        let refused = second.command(&meta(1), |doc| doc.put_person(&person(1)));
        assert!(matches!(refused, Err(StoreError::Io { .. })), "{refused:?}");
        assert!(!has(&second, 1), "nothing was written before the refusal");

        drop(restore);
        add(&mut second, 1);
        drop(second);
        let (store, _) = open(&dir, 2);
        assert!(has(&store, 0) && has(&store, 1));
    }

    #[test]
    fn torn_own_log_is_retired_and_later_removed_by_compaction() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut writer, report) = open(&dir, 1);
        let peer = report.peer;
        for n in 0..3 {
            add(&mut writer, n);
        }
        drop(writer);
        let mut bytes = fs::read(segment(&dir, peer)).unwrap();
        bytes.extend([1, 2, 3, 4, 5]);
        fs::write(segment(&dir, peer), &bytes).unwrap();

        let (mut store, report) = open(&dir, 1);
        assert_ne!(report.peer, peer);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].kind, SkipKind::IncompleteTail);
        assert!(
            (0..3).all(|n| has(&store, n)),
            "the records before the tail load"
        );
        assert_eq!(fs::read(segment(&dir, peer)).unwrap(), bytes, "never cut");

        // Interrupted-append bytes hold no record, so a compaction may remove the segment.
        let done = store.compact().unwrap();
        assert_eq!(done.segments_kept, 0);
        assert!(!segment(&dir, peer).exists());
        drop(store);
        let (store, report) = open(&dir, 1);
        assert!(report.is_clean());
        assert!((0..3).all(|n| has(&store, n)));
    }

    #[test]
    fn another_workspaces_files_are_never_merged() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        drop(store);
        let (store, _) = open(&dir, 1);
        let before = store.doc().canonical_export();
        drop(store);

        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let (mut other, other_report) = open(&foreign, 5);
        add(&mut other, 100);
        drop(other);

        // Its log, copied in whole, and its snapshot under a newer number.
        copy_dir(
            &peer_dir(&foreign, other_report.peer),
            &peer_dir(&dir, other_report.peer),
        );
        fs::copy(
            foreign.join("doc").join("snapshot-1.bin"),
            dir.join("doc").join("snapshot-9.bin"),
        )
        .unwrap();

        let (store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 1);
        assert_eq!(store.workspace_id(), id(1));
        assert_eq!(store.doc().canonical_export(), before);
        assert!(!has(&store, 100));
        let kinds: Vec<_> = report
            .skipped
            .iter()
            .map(|skip| (skip.source, skip.kind))
            .collect();
        assert!(kinds.contains(&(Source::Snapshot { number: 9 }, SkipKind::WrongWorkspace)));
        assert!(kinds.contains(&(
            Source::Log(LogPosition {
                peer: other_report.peer,
                segment: 0,
                offset: 0
            }),
            SkipKind::WrongWorkspace
        )));
        assert_eq!(report.records_loaded, 1);
        let _: &WorkspaceDoc = store.doc();
    }
}

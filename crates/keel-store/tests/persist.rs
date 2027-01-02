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
    use std::time::{Duration, Instant, SystemTime};

    use keel_domain::{
        AuthorContext, Client, FixedClock, PeerId, Person, PersonId, PersonKind, SeededIdSource,
        Timestamp,
    };
    use keel_store::test_support::{
        BusyHook, LockWaits, Migration, MigrationContext, Registry, on_lock_busy,
    };
    use keel_store::{
        CURRENT_SCHEMA_VERSION, CreateStage, LogPosition, LogStats, OpenReport, PeerIdSource,
        PeerPolicy, SkipKind, Source, Store, StoreError, Version, WorkspaceDoc, peek_workspace,
    };
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use crate::common::{TempDir, audit, id, meta};

    /// What a child process does: the role, the person and a number, separated by `|`.
    const CHILD_ENV: &str = "KEEL_PERSIST_CHILD";
    /// The paths a child works with, one variable each, so that a path needs no encoding: the
    /// workspace folder, the file the child publishes to, and the file it waits for.
    const CHILD_DIR_ENV: &str = "KEEL_PERSIST_CHILD_DIR";
    const CHILD_OUT_ENV: &str = "KEEL_PERSIST_CHILD_OUT";
    const CHILD_RELEASE_ENV: &str = "KEEL_PERSIST_CHILD_RELEASE";
    const SEGMENT_HEADER_LEN: usize = 56;
    const RECORD_HEADER_LEN: usize = 8;
    const WAIT: Duration = Duration::from_secs(60);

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

    /// Taken while a child is started, and for as long as a test needs a lock it let go of a
    /// moment ago to be free at once. A child that is forked holds a copy of every lock the
    /// process holds until it execs, and `spawn` returns only after that, so while a test holds
    /// this no child is in that state and none can start.
    static SPAWN: Mutex<()> = Mutex::new(());

    fn no_spawn_meanwhile() -> std::sync::MutexGuard<'static, ()> {
        SPAWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Starts a child that does `role` for `person` on the workspace `dir`, with `n` as its
    /// number, publishes to `out` and, when it waits to be told to go on, waits for `release`.
    fn spawn_child(
        role: &str,
        person: u32,
        n: u32,
        dir: &Path,
        out: &Path,
        release: Option<&Path>,
    ) -> Guard {
        let child = {
            let _starting = no_spawn_meanwhile();
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "persist::child_process", "--nocapture"])
                .env(CHILD_ENV, format!("{role}|{person}|{n}"))
                .env(CHILD_DIR_ENV, dir)
                .env(CHILD_OUT_ENV, out)
                .stdin(Stdio::null())
                .stdout(Stdio::null());
            if let Some(release) = release {
                command.env(CHILD_RELEASE_ENV, release);
            }
            command.spawn().unwrap()
        };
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
        let path = |name: &str| PathBuf::from(std::env::var_os(name).unwrap());
        let (dir, out) = (path(CHILD_DIR_ENV), path(CHILD_OUT_ENV));
        let person_n: u32 = parts[1].parse().unwrap();
        let n: u32 = parts[2].parse().unwrap();
        match parts[0] {
            // Acknowledges one command, says so, and dies without any cleanup.
            "append_then_abort" => {
                let (mut store, _) = open(&dir, person_n);
                add(&mut store, n);
                publish(&out, "acknowledged");
                std::process::abort();
            }
            // Writes one command and reports the peer it wrote as.
            "write_once" => {
                let (mut store, report) = open(&dir, person_n);
                add(&mut store, n);
                publish(&out, &report.peer.to_string());
            }
            // Holds a peer until told to let go.
            "hold" => {
                let (_store, report) = open(&dir, person_n);
                publish(&out, &report.peer.to_string());
                let release = path(CHILD_RELEASE_ENV);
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
            let mut child = spawn_child("append_then_abort", 1, n, &dir, &ack, None);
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
            assert!(
                report.damage.is_empty(),
                "cut {cut}: an append is no damage"
            );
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

        // This process holds a peer; a second process of the same person cannot write as it.
        let (mut held, report) = open(&dir, 1);
        add(&mut held, 0);
        let out = tmp.path("child-peer");
        let mut child = spawn_child("write_once", 1, 1, &dir, &out, None);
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
        let mut holder = spawn_child("hold", 1, 0, &dir, &ready, Some(&release));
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
    fn a_slot_that_is_free_is_taken_again_and_one_that_is_held_is_skipped() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let _no_spawn = no_spawn_meanwhile();

        let (mut store, first) = open(&dir, 1);
        add(&mut store, 0);
        drop(store);
        let (store, again) = open(&dir, 1);
        assert_eq!(again.peer, first.peer, "the slot let go of is taken again");
        assert!(again.is_clean() && has(&store, 0), "{again:?}");
        drop(store);

        // Another handle on the slot's lock makes it busy: the open skips it and writes as a
        // new slot.
        let held = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(peer_dir(&dir, first.peer).join("peer.lock"))
            .unwrap();
        held.try_lock().expect("the slot's lock was free");
        let (mut store, skipped) = open(&dir, 1);
        assert_ne!(skipped.peer, first.peer);
        add(&mut store, 1);
        drop(store);

        // Once it is let go of, both slots are free and the person has no need of a third.
        drop(held);
        let (store, last) = open(&dir, 1);
        assert!([first.peer, skipped.peer].contains(&last.peer), "{last:?}");
        assert!(
            last.is_clean() && has(&store, 0) && has(&store, 1),
            "{last:?}"
        );
    }

    /// Writes a slot for person 1 that was never taken twice, and a copy of its lock handle
    /// that keeps the lock held after the store that took it is dropped, as a child forked
    /// meanwhile does on Unix.
    fn released_slot(dir: &Path) -> (PeerId, fs::File) {
        let (mut store, report) = open(dir, 1);
        add(&mut store, 0);
        let held = store
            .duplicate_peer_lock()
            .unwrap()
            .expect("a writing store holds its slot");
        drop(store);
        (report.peer, held)
    }

    #[test]
    fn only_the_open_that_names_a_released_slot_waits_for_it() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let _no_spawn = no_spawn_meanwhile();
        let (released, held) = released_slot(&dir);
        let held = Rc::new(RefCell::new(Some(held)));

        // An ordinary open waits for no slot: the hook that would let it go never runs, and
        // the open writes as a new slot.
        let waited = Rc::new(Cell::new(false));
        let (late, flag) = (held.clone(), waited.clone());
        let hook = on_lock_busy(move || {
            drop(late.borrow_mut().take());
            flag.set(true);
        });
        let (store, ordinary) = open(&dir, 1);
        assert!(!waited.get(), "an ordinary open does not wait");
        assert_ne!(ordinary.peer, released);
        drop(store);
        drop(hook);

        // The open that names the slot waits for it and takes it, though another free slot
        // of the person is there to be found first or later.
        let (late, flag) = (held.clone(), waited.clone());
        let _hook = on_lock_busy(move || {
            drop(late.borrow_mut().take());
            flag.set(true);
        });
        let after = policy(1).after_release_of(released);
        let (store, again) = Store::open(&dir, &after).unwrap();
        assert!(waited.get(), "the open waited for the released slot");
        assert_eq!(again.peer, released);
        assert!(again.is_clean() && has(&store, 0), "{again:?}");
    }

    #[test]
    fn a_released_slot_retired_while_it_is_waited_for_is_not_taken() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let _no_spawn = no_spawn_meanwhile();
        let (released, held) = released_slot(&dir);
        let held = Rc::new(RefCell::new(Some(held)));

        // The holder of the lock writes the mark and only then lets go, as a replacement of
        // the slot does, so the lock is free when the mark is already there.
        let waited = Rc::new(Cell::new(false));
        let (late, flag, marked) = (held.clone(), waited.clone(), peer_dir(&dir, released));
        let _hook = on_lock_busy(move || {
            fs::write(marked.join("retired"), b"").unwrap();
            drop(late.borrow_mut().take());
            flag.set(true);
        });
        let (mut store, report) = Store::open(&dir, &policy(1).after_release_of(released)).unwrap();
        assert!(waited.get(), "the open waited for the released slot");
        assert_ne!(report.peer, released, "a retired slot is not taken");
        assert!(report.is_clean() && has(&store, 0), "{report:?}");
        add(&mut store, 1);
    }

    #[test]
    fn the_wait_for_a_released_slot_that_stays_held_is_bounded_and_ends_in_a_new_slot() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let _no_spawn = no_spawn_meanwhile();
        let (released, held) = released_slot(&dir);

        let started = Instant::now();
        let (mut store, report) = Store::open(&dir, &policy(1).after_release_of(released)).unwrap();
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(200), "waited {waited:?}");
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
        assert_ne!(report.peer, released);
        assert!(report.is_clean() && has(&store, 0), "{report:?}");
        add(&mut store, 1);
        drop(held);
    }

    #[test]
    fn a_released_slot_is_taken_only_when_any_slot_would_be() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let _no_spawn = no_spawn_meanwhile();
        let (released, held) = released_slot(&dir);
        drop(held);

        // Another person's slot is not taken because it was named.
        let (store, other) = Store::open(&dir, &policy(2).after_release_of(released)).unwrap();
        assert_ne!(other.peer, released);
        drop(store);

        // A peer ID that has no slot makes no directory.
        let nothing = PeerId::new(4242);
        let (store, report) = Store::open(&dir, &policy(1).after_release_of(nothing)).unwrap();
        assert_eq!(report.peer, released);
        assert!(!peer_dir(&dir, nothing).exists());
        drop(store);

        // A log that does not end cleanly is never written to again.
        let mut bytes = fs::read(segment(&dir, released)).unwrap();
        bytes.extend([1, 2, 3, 4, 5]);
        fs::write(segment(&dir, released), &bytes).unwrap();
        let (store, torn) = Store::open(&dir, &policy(1).after_release_of(released)).unwrap();
        assert_ne!(torn.peer, released);
        assert_eq!(fs::read(segment(&dir, released)).unwrap(), bytes);
        drop(store);

        // Nor is a retired slot.
        let (_, fresh) = open(&dir, 3);
        let retired = fresh.peer;
        fs::write(peer_dir(&dir, retired).join("retired"), b"").unwrap();
        let (_store, after) = Store::open(&dir, &policy(3).after_release_of(retired)).unwrap();
        assert_ne!(after.peer, retired);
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
    fn a_folder_that_holds_another_workspace_is_refused_before_anything_is_written() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let before = folder_state(&dir);
        // A refusal creates no lock file, takes no peer slot and writes nothing.
        fs::remove_file(dir.join("workspace.lock")).unwrap();
        let before_without_lock: Vec<_> = before
            .iter()
            .filter(|(path, ..)| path != &dir.join("workspace.lock"))
            .cloned()
            .collect();
        assert_eq!(
            Store::open_expecting(&dir, &policy(1), id(2)).err(),
            Some(StoreError::OtherWorkspace {
                dir: dir.display().to_string(),
                expected: id::<keel_domain::WorkspaceId>(2).to_string(),
                found: id::<keel_domain::WorkspaceId>(1).to_string(),
            })
        );
        assert_eq!(folder_state(&dir), before_without_lock);
        assert!(!dir.join("workspace.lock").exists());

        // The workspace it holds opens as `open` opens it.
        let (store, _) = Store::open_expecting(&dir, &policy(1), id(1)).unwrap();
        assert_eq!(store.workspace_id(), id(1));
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

    fn clock() -> FixedClock {
        FixedClock::new(Timestamp::from_millis(1_760_000_000_000))
    }

    /// Starts a creation of workspace `workspace` in `dir`, as person 1, and stops it when it
    /// reaches `stage` the way a killed process would: nothing is cleaned up.
    fn create_stopped_at(dir: &Path, workspace: u32, stage: CreateStage) {
        let hook = |at: CreateStage| {
            if at == stage {
                std::panic::resume_unwind(Box::new(stage));
            }
        };
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Store::begin_create_hooked(
                dir,
                id(workspace),
                &SeededIdSource::new(7),
                &clock(),
                &policy(1),
                &hook,
            )
        }));
        assert!(stopped.is_err(), "the creation did not reach {stage:?}");
    }

    const STAGES: [CreateStage; 4] = [
        CreateStage::FolderLocked,
        CreateStage::MarkerWritten,
        CreateStage::SnapshotWritten,
        CreateStage::StoreOpened,
    ];

    #[test]
    fn an_unfinished_creation_is_not_a_workspace_and_is_created_again() {
        let tmp = TempDir::new();
        for stage in STAGES {
            let dir = tmp.path(&format!("ws-{stage:?}"));
            create_stopped_at(&dir, 1, stage);
            assert!(
                matches!(
                    Store::open(&dir, &policy(1)).err(),
                    Some(StoreError::NotAWorkspace(_))
                ),
                "{stage:?}: the unfinished folder opens"
            );
            // Creating again, for another workspace ID, replaces what was left.
            create_in(&dir, 2);
            let (store, report) = open(&dir, 1);
            assert!(report.is_clean(), "{stage:?}: {report:?}");
            assert_eq!(store.workspace_id(), id(2), "{stage:?}");
            assert!(!dir.join("workspace.creating").exists(), "{stage:?}");
        }

        // A creation that got as far as a durable command, and one whose log ends inside a
        // record: the next creation removes both logs.
        for torn in [false, true] {
            let dir = tmp.path(&format!("ws-logged-{torn}"));
            let mut store =
                Store::begin_create(&dir, id(1), &SeededIdSource::new(7), &clock(), &policy(1))
                    .unwrap();
            add(&mut store, 5);
            let peer = store.peer_id();
            drop(store);
            if torn {
                let path = segment(&dir, peer);
                let bytes = fs::read(&path).unwrap();
                fs::write(&path, &bytes[..bytes.len() - 3]).unwrap();
            }
            assert!(matches!(
                Store::open(&dir, &policy(1)).err(),
                Some(StoreError::NotAWorkspace(_))
            ));
            create_in(&dir, 2);
            let (store, report) = open(&dir, 1);
            assert!(report.is_clean(), "{report:?}");
            assert!(
                !has(&store, 5),
                "a record of the unfinished creation survived"
            );
            assert_ne!(store.peer_id(), peer);
            assert!(!peer_dir(&dir, peer).exists());
        }
    }

    #[test]
    fn a_finished_creation_has_what_its_command_wrote() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut store =
            Store::begin_create(&dir, id(1), &SeededIdSource::new(7), &clock(), &policy(1))
                .unwrap();
        add(&mut store, 1);
        // The folder is not a workspace yet, and nothing compacts it.
        assert!(matches!(
            Store::open(&dir, &policy(1)).err(),
            Some(StoreError::NotAWorkspace(_))
        ));
        assert_eq!(store.compact().unwrap_err(), StoreError::CompactionBusy);
        store.finish_create().unwrap();
        // Finishing again changes nothing, and the store is a normal one: others can open it.
        store.finish_create().unwrap();
        assert!(!dir.join("workspace.creating").exists());
        let (other, _) = open(&dir, 2);
        assert!(has(&other, 1));
        drop(other);
        add(&mut store, 2);
        drop(store);

        let (store, report) = open(&dir, 1);
        assert!(report.is_clean(), "{report:?}");
        assert!(has(&store, 1) && has(&store, 2));
    }

    #[test]
    fn the_store_never_creates_or_touches_an_index_file() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let names = ["index.sqlite", "index-v6.sqlite"];
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 1);
        store.compact().unwrap();
        assert!(names.iter().all(|name| !dir.join(name).exists()));
        drop(store);

        // Files of those names are not the store's business: opening, writing and compacting
        // leave them as they are.
        for name in names {
            fs::write(dir.join(name), b"derived data").unwrap();
        }
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 2);
        store.compact().unwrap();
        for name in names {
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"derived data", "{name}");
        }
    }

    #[test]
    fn a_creation_holds_the_folder_until_it_is_over() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let during = std::cell::Cell::new(0);
        let hook = |_: CreateStage| {
            let again = Store::create(&dir, id(9), &SeededIdSource::new(1), &clock());
            assert!(
                matches!(again, Err(StoreError::CreationBusy(_))),
                "{again:?}"
            );
            assert!(matches!(
                Store::open(&dir, &policy(1)).err(),
                Some(StoreError::NotAWorkspace(_))
            ));
            during.set(during.get() + 1);
        };
        let mut store = Store::begin_create_hooked(
            &dir,
            id(1),
            &SeededIdSource::new(7),
            &clock(),
            &policy(1),
            &hook,
        )
        .unwrap();
        assert_eq!(during.get(), 4);
        store.finish_create().unwrap();
        drop(store);
        let (store, _) = open(&dir, 1);
        assert_eq!(store.workspace_id(), id(1));
    }

    #[test]
    fn creating_removes_only_what_it_recognises_as_its_own() {
        let tmp = TempDir::new();
        // Everything but the lock file, which a refused creation may have made.
        let state = |dir: &Path| {
            let mut state = folder_state(dir);
            state.retain(|(path, ..)| path.file_name().unwrap() != "workspace.lock");
            state
        };

        // A complete workspace, also one with a stray marker next to it, is refused before
        // anything is touched, the lock file included.
        let complete = tmp.path("complete");
        create_in(&complete, 1);
        let before = folder_state(&complete);
        let clock = clock();
        let ids = SeededIdSource::new(1);
        assert!(matches!(
            Store::create(&complete, id(2), &ids, &clock),
            Err(StoreError::AlreadyExists(_))
        ));
        assert_eq!(folder_state(&complete), before);
        fs::copy(
            complete.join("workspace.json"),
            complete.join("workspace.creating"),
        )
        .unwrap();
        let before = folder_state(&complete);
        assert!(matches!(
            Store::create(&complete, id(2), &ids, &clock),
            Err(StoreError::AlreadyExists(_))
        ));
        assert_eq!(folder_state(&complete), before);

        // A workspace whose workspace.json is gone, with no marker: not ours to clear.
        let orphan = tmp.path("orphan");
        create_in(&orphan, 1);
        fs::remove_file(orphan.join("workspace.json")).unwrap();
        let before = state(&orphan);
        assert!(matches!(
            Store::create(&orphan, id(2), &ids, &clock),
            Err(StoreError::UnrecognisedFolder(_))
        ));
        assert_eq!(state(&orphan), before);

        // A marker that is not readable, or is of a newer format: refused like workspace.json.
        let unfinished = tmp.path("unfinished");
        create_stopped_at(&unfinished, 1, CreateStage::SnapshotWritten);
        let marker = unfinished.join("workspace.creating");
        let good = fs::read(&marker).unwrap();
        for (bytes, expected) in [
            (b"not json".to_vec(), "bad"),
            (
                br#"{"format_version": 2, "workspace_id": "x"}"#.to_vec(),
                "newer",
            ),
        ] {
            fs::write(&marker, bytes).unwrap();
            let before = state(&unfinished);
            let refused = Store::create(&unfinished, id(2), &ids, &clock).unwrap_err();
            match expected {
                "bad" => assert!(matches!(refused, StoreError::BadWorkspaceFile { .. })),
                _ => assert!(matches!(refused, StoreError::NewerFormat { .. })),
            }
            assert_eq!(state(&unfinished), before);
        }

        // Something in attachments/: the creation never writes there, so it is not what a
        // creation left.
        fs::write(&marker, &good).unwrap();
        fs::write(unfinished.join("attachments").join("kept.bin"), b"keep").unwrap();
        let before = state(&unfinished);
        assert!(matches!(
            Store::create(&unfinished, id(2), &ids, &clock),
            Err(StoreError::Io { .. })
        ));
        assert_eq!(state(&unfinished), before);

        // A file of its own next to the leftovers stays where it is.
        fs::remove_file(unfinished.join("attachments").join("kept.bin")).unwrap();
        fs::write(unfinished.join("notes.txt"), b"mine").unwrap();
        Store::create(&unfinished, id(2), &ids, &clock).unwrap();
        assert_eq!(fs::read(unfinished.join("notes.txt")).unwrap(), b"mine");
        assert_eq!(open(&unfinished, 1).0.workspace_id(), id(2));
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
            assert_eq!(
                report.damage, report.skipped,
                "{name}: the log was stopped at the damage"
            );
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

    /// A segment of peer `peer` with two records and, after them, a length that reaches past the
    /// end and a tail in which every fourth offset claims a record of 20,000 bytes that fits:
    /// the search for a record inside it runs out of its budget without finding one, which is
    /// what a large append that is still landing looks like.
    fn segment_with_an_append_in_flight(tmp: &TempDir) -> (PathBuf, PeerId) {
        let dir = create(tmp);
        let (mut writer, report) = open(&dir, 1);
        let peer = report.peer;
        for n in 0..2 {
            add(&mut writer, n);
        }
        drop(writer);
        let mut bytes = fs::read(segment(&dir, peer)).unwrap();
        bytes.extend([0xff; 4]);
        let claim = 20_000_u32.to_le_bytes();
        while bytes.len() < SEGMENT_HEADER_LEN + 70_000 {
            bytes.extend(claim);
        }
        fs::write(segment(&dir, peer), &bytes).unwrap();
        (dir, peer)
    }

    #[test]
    fn an_append_in_flight_is_skipped_but_not_damage_at_an_open() {
        let tmp = TempDir::new();
        let (dir, peer) = segment_with_an_append_in_flight(&tmp);
        let (store, report) = open(&dir, 2);
        assert_eq!(report.records_loaded, 2);
        assert!(has(&store, 0) && has(&store, 1));
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert_eq!(report.skipped[0].kind, SkipKind::Damaged);
        assert!(matches!(
            report.skipped[0].source,
            Source::Log(LogPosition { peer: p, segment: 0, .. }) if p == peer
        ));
        assert!(report.damage.is_empty(), "{:?}", report.damage);
    }

    #[test]
    fn a_record_that_does_not_check_out_at_the_end_is_not_damage_at_an_open_until_bytes_follow() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut writer, report) = open(&dir, 1);
        let peer = report.peer;
        for n in 0..3 {
            add(&mut writer, n);
        }
        drop(writer);
        let bytes = fs::read(segment(&dir, peer)).unwrap();
        let last = record_offsets(&bytes)[2];

        // The last record's blob landed in part: what a reader sees of an append.
        let landing = tmp.path("landing");
        copy_dir(&dir, &landing);
        let mut partly = bytes.clone();
        partly[last + RECORD_HEADER_LEN + 2] ^= 0x40;
        fs::write(segment(&landing, peer), &partly).unwrap();
        let (_, report) = open(&landing, 2);
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert!(report.damage.is_empty(), "{:?}", report.damage);

        // The same bytes with more after them: the writer went on, so it is damage.
        let went_on = tmp.path("went-on");
        copy_dir(&dir, &went_on);
        partly.push(7);
        fs::write(segment(&went_on, peer), &partly).unwrap();
        let (_, report) = open(&went_on, 2);
        assert_eq!(report.damage.len(), 1, "{:?}", report.damage);
        assert_eq!(report.damage, report.skipped);
        assert_eq!(
            report.damage[0].source,
            Source::Log(LogPosition {
                peer,
                segment: 0,
                offset: last as u64
            })
        );
    }

    #[test]
    fn a_segment_of_another_workspace_is_damage_at_an_open() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let other = tmp.path("other");
        create_in(&other, 2);
        let (mut writer, report) = open(&other, 1);
        let peer = report.peer;
        add(&mut writer, 0);
        drop(writer);
        fs::create_dir_all(peer_dir(&dir, peer)).unwrap();
        fs::copy(segment(&other, peer), segment(&dir, peer)).unwrap();

        let (_, report) = open(&dir, 2);
        assert_eq!(report.damage.len(), 1, "{:?}", report.damage);
        assert_eq!(report.damage[0].kind, SkipKind::WrongWorkspace);
        assert!(report.skipped.contains(&report.damage[0]));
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

    /// Holds a file so that reading it fails, and lets go when dropped. Where permissions do not
    /// bind the process (a root user on Unix), the file stays readable:
    /// [`blocks_reads`](Self::blocks_reads) tells, and the test skips itself.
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
                fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
                Self(None, path.to_path_buf(), Some(before))
            };
            held
        }

        /// Whether reading the file fails now.
        fn blocks_reads(&self) -> bool {
            fs::read(&self.1).is_err()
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
        if !held.blocks_reads() {
            eprintln!("skipped: permissions do not stop this process from reading the snapshot");
            return;
        }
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
    fn a_replay_that_fails_after_the_document_changed_makes_the_store_unusable() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        let (mut remote, remote_report) = open(&dir, 2);
        let remote_segment = peer_dir(&dir, remote_report.peer).join("1.seg");

        // Another process holds a share while this one compacts; it lets go of it from inside
        // the wait, after it compacted itself: a newer snapshot this store lacks, and a log
        // this store then cannot read.
        let guard = Rc::new(RefCell::new(None));
        let hooked = guard.clone();
        let _hook = on_lock_busy(move || {
            add(&mut remote, 1);
            remote.compact().unwrap();
            drop(remote);
            *hooked.borrow_mut() = Some(Unreadable::new(&remote_segment));
        });
        let failed = store.compact();
        if guard
            .borrow()
            .as_ref()
            .is_some_and(|held| !held.blocks_reads())
        {
            eprintln!("skipped: permissions do not stop this process from reading the segment");
            return;
        }
        assert!(matches!(failed, Err(StoreError::Io { .. })), "{failed:?}");
        assert!(
            has(&store, 1),
            "the newer snapshot was merged before the failure"
        );

        let refused = store.command(&meta(9), |doc| doc.put_person(&person(9)));
        assert_eq!(refused, Err(StoreError::Unusable));
        drop(store);
        drop(guard.borrow_mut().take());

        let (store, _) = open(&dir, 1);
        assert!(has(&store, 0) && has(&store, 1) && !has(&store, 9));
    }

    #[test]
    fn a_compaction_with_no_snapshot_number_left_changes_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        // A file that is no snapshot but carries the largest number.
        let last = dir.join("doc").join(format!("snapshot-{}.bin", u64::MAX));
        fs::write(&last, b"not a snapshot").unwrap();
        let before = folder_bytes(&dir);

        let refused = store.compact();
        assert!(matches!(refused, Err(StoreError::Io { .. })), "{refused:?}");
        assert_eq!(folder_bytes(&dir), before);
        add(&mut store, 1);
        drop(store);
        let (store, _) = open(&dir, 1);
        assert!(has(&store, 0) && has(&store, 1));
    }

    #[test]
    fn a_newer_snapshot_of_another_workspace_fails_the_compaction_and_changes_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        // A snapshot of another workspace that turns up after this store loaded. It may lie
        // where a snapshot of this workspace was, so a newer one written over it would bury that.
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let newer = dir.join("doc").join("snapshot-2.bin");
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &newer).unwrap();
        let foreign_bytes = fs::read(&newer).unwrap();
        let before = folder_bytes(&dir);

        let compactions = [store.compact(), store.compact()];

        assert_eq!(fs::read(&newer).ok(), Some(foreign_bytes));
        assert_eq!(
            folder_bytes(&dir),
            before,
            "no snapshot written, nothing removed"
        );
        for refused in compactions {
            assert!(
                matches!(&refused, Err(StoreError::Io { path, message })
                    if path.ends_with("snapshot-2.bin") && message.contains("another workspace")),
                "{refused:?}"
            );
        }
        add(&mut store, 1);
        drop(store);
        let (store, report) = open(&dir, 1);
        assert!(report.read_only);
        assert!(has(&store, 0) && has(&store, 1));
        let notice = store.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("doc/snapshot-2.bin belongs to another workspace"),
            "{notice}"
        );
    }

    #[test]
    fn an_open_past_a_newer_snapshot_of_another_workspace_is_read_only() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        drop(store);
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let newer = dir.join("doc").join("snapshot-2.bin");
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &newer).unwrap();
        let before = folder_bytes(&dir);

        let (mut store, report) = open(&dir, 1);

        assert_eq!(report.snapshot, 1);
        assert!(report.read_only && store.is_read_only());
        assert!(has(&store, 0));
        let notice = store.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("doc/snapshot-2.bin belongs to another workspace")
                && notice.contains("opened from the older doc/snapshot-1.bin"),
            "{notice}"
        );
        let refused = store.compact();
        assert!(
            matches!(&refused, Err(StoreError::DamagedSnapshot { message, .. }) if *message == notice),
            "{refused:?}"
        );
        drop(store);
        assert_eq!(folder_bytes(&dir), before);
        let listed = peek_workspace(&dir).unwrap();
        assert!(listed.read_only);
        assert_eq!(listed.damaged_snapshot, Some(notice));
    }

    #[test]
    fn a_damaged_snapshot_is_told_before_one_of_another_workspace_above_it() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        fs::write(dir.join("doc").join("snapshot-2.bin"), b"junk").unwrap();
        fs::copy(
            foreign.join("doc").join("snapshot-1.bin"),
            dir.join("doc").join("snapshot-3.bin"),
        )
        .unwrap();

        let (store, _) = open(&dir, 1);

        let notice = store.damaged_snapshot_notice().expect("a notice");
        assert!(notice.contains("doc/snapshot-2.bin is damaged"), "{notice}");
        assert_eq!(peek_workspace(&dir).unwrap().damaged_snapshot, Some(notice));
    }

    #[test]
    fn a_damaged_newer_snapshot_fails_the_compaction_and_changes_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        // A snapshot another process wrote after this one loaded, damaged: its changes may be
        // in no other file, so a newer snapshot written without it would shadow it for good.
        let damaged = dir.join("doc").join("snapshot-2.bin");
        fs::write(&damaged, b"junk").unwrap();
        let before = folder_bytes(&dir);

        let refused = store.compact();
        assert!(matches!(refused, Err(StoreError::Io { .. })), "{refused:?}");
        assert_eq!(
            folder_bytes(&dir),
            before,
            "no snapshot written, nothing removed"
        );
        add(&mut store, 1);
        drop(store);
        assert_eq!(fs::read(&damaged).unwrap(), b"junk");
        let (store, _) = open(&dir, 1);
        assert!(has(&store, 0) && has(&store, 1));
    }

    #[test]
    fn a_damaged_newest_snapshot_opens_the_store_read_only_and_keeps_every_file() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        store.compact().unwrap();
        drop(store);
        let older = dir.join("doc").join("snapshot-2.bin");
        let older_bytes = fs::read(&older).unwrap();
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 1);
        store.compact().unwrap();
        drop(store);
        // Person 1 is in the newest snapshot only.
        fs::write(&older, older_bytes).unwrap();
        fs::write(dir.join("doc").join("snapshot-3.bin"), b"junk").unwrap();
        let before = folder_state(&dir);

        let (mut store, report) = open(&dir, 1);

        assert!(report.read_only && store.is_read_only());
        assert_eq!(report.snapshot, 2);
        assert!(has(&store, 0) && !has(&store, 1));
        let notice = store.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("doc/snapshot-3.bin") && notice.contains("doc/snapshot-2.bin"),
            "{notice}"
        );
        let refused = store.command(&meta(2), |_| panic!("a read-only store runs no command"));
        for refused in [refused.map(drop), store.compact().map(drop)] {
            assert!(
                matches!(&refused, Err(StoreError::DamagedSnapshot { message, .. })
                    if *message == notice),
                "{refused:?}"
            );
        }
        drop(store);
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn a_compaction_keeps_the_snapshot_it_loaded_that_was_damaged_afterwards() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        store.compact().unwrap();
        drop(store);
        let loaded = dir.join("doc").join("snapshot-2.bin");
        // This store holds what the snapshot holds before the file is damaged.
        let (mut store, _) = open(&dir, 1);
        fs::write(&loaded, b"junk").unwrap();
        add(&mut store, 1);

        let done = store.compact().unwrap();

        assert_eq!((done.snapshot, done.snapshots_removed), (3, 0));
        drop(store);
        assert_eq!(fs::read(&loaded).unwrap(), b"junk");
        let (mut store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 3);
        assert!(!store.is_read_only());
        assert!(has(&store, 0) && has(&store, 1));
        // Nor does a later compaction, to which the damaged file is just an old snapshot.
        add(&mut store, 2);
        let done = store.compact().unwrap();
        assert_eq!((done.snapshot, done.snapshots_removed), (4, 1));
        assert_eq!(fs::read(&loaded).unwrap(), b"junk");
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

        // Another workspace's snapshot above it is never merged: the compaction writes and
        // removes nothing while it is there, also not what it would have merged.
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let wrong = dir.join("doc").join("snapshot-8.bin");
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &wrong).unwrap();
        let before = folder_bytes(&dir);
        let refused = store.compact();
        assert!(matches!(refused, Err(StoreError::Io { .. })), "{refused:?}");
        assert_eq!(folder_bytes(&dir), before);
        assert!(!has(&store, 1), "nothing was taken in");

        fs::remove_file(&wrong).unwrap();
        store.compact().unwrap();
        drop(store);
        let (store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 3);
        assert!(has(&store, 0) && has(&store, 1), "a change was lost");
        assert_eq!(store.doc().workspace_id().unwrap(), id(1));
        assert!(!newer.exists(), "the snapshot that was merged is redundant");
    }

    #[test]
    fn a_compaction_keeps_the_snapshot_it_loaded_that_another_workspaces_file_replaced() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = open(&dir, 1);
        add(&mut store, 0);
        store.compact().unwrap();
        drop(store);
        let loaded = dir.join("doc").join("snapshot-2.bin");
        // This store holds what the snapshot holds before the file is replaced.
        let (mut store, _) = open(&dir, 1);
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &loaded).unwrap();
        let foreign_bytes = fs::read(&loaded).unwrap();
        add(&mut store, 1);

        let done = store.compact().unwrap();

        assert_eq!((done.snapshot, done.snapshots_removed), (3, 0));
        // Nor does a later compaction, to which the file is just an old snapshot.
        add(&mut store, 2);
        let done = store.compact().unwrap();
        assert_eq!((done.snapshot, done.snapshots_removed), (4, 1));
        assert_eq!(fs::read(&loaded).unwrap(), foreign_bytes);
        drop(store);
        let (store, report) = open(&dir, 1);
        assert_eq!(report.snapshot, 4);
        assert!((0..3).all(|n| has(&store, n)));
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

    // ---- updates handed in by another replica ------------------------------------------------

    /// A second replica of the workspace in `dir`: a copy of the folder, opened as another
    /// person, so it writes as another peer.
    fn replica(tmp: &TempDir, dir: &Path, name: &str, person: u32) -> (PathBuf, Store) {
        let copy = tmp.path(name);
        copy_dir(dir, &copy);
        let (store, _) = open(&copy, person);
        (copy, store)
    }

    #[test]
    fn imported_updates_are_in_the_log_before_the_call_returns() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (_, mut remote) = replica(&tmp, &dir, "remote", 2);
        let (mut local, report) = open(&dir, 1);
        assert_ne!(report.peer, remote.peer_id());

        let since = remote.doc().version().unwrap();
        add(&mut remote, 5);
        let blob = remote.export_updates_since(&since).unwrap();

        let before = local.log_stats();
        let imported = local.import_updates(&blob).unwrap();
        assert!(imported.changed);
        assert!(has(&local, 5));
        let after = local.log_stats();
        assert_eq!(after.records, before.records + 1);
        assert_eq!(after.bytes, before.bytes + blob.len() as u64);

        // The own next command is logged after it; the process then ends without cleanup of
        // any kind beyond dropping the store.
        add(&mut local, 6);
        drop(local);
        // The log of the peer `local` wrote as holds the blob as it was handed in, then the
        // command.
        let bytes = fs::read(segment(&dir, report.peer)).unwrap();
        let offsets = record_offsets(&bytes);
        assert_eq!(offsets.len(), 2);
        assert_eq!(
            &bytes[offsets[0] + RECORD_HEADER_LEN..offsets[1]],
            blob.as_slice()
        );
        // Another store reads both back, whichever slot it takes.
        let (store, again) = open(&dir, 1);
        assert!(again.is_clean(), "{again:?}");
        assert!(has(&store, 5) && has(&store, 6));
        drop(store);
    }

    #[test]
    fn importing_the_same_blob_again_changes_and_writes_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (_, mut remote) = replica(&tmp, &dir, "remote", 2);
        let (mut local, report) = open(&dir, 1);
        let since = remote.doc().version().unwrap();
        add(&mut remote, 5);
        let blob = remote.export_updates_since(&since).unwrap();
        assert!(local.import_updates(&blob).unwrap().changed);

        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();
        let (stats, export) = (local.log_stats(), local.doc().canonical_export());
        let again = local.import_updates(&blob).unwrap();
        assert!(!again.changed && !again.pending);
        assert_eq!(fs::read(&log).unwrap(), written);
        assert_eq!(local.log_stats(), stats);
        assert_eq!(local.doc().canonical_export(), export);
        drop(local);
    }

    #[test]
    fn an_update_that_waits_for_changes_the_document_lacks_is_refused_and_not_logged() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (_, mut remote) = replica(&tmp, &dir, "remote", 2);
        let (mut local, report) = open(&dir, 1);
        let start = remote.doc().version().unwrap();
        add(&mut remote, 5);
        let middle = remote.doc().version().unwrap();
        add(&mut remote, 6);
        let first = remote.export_updates_since(&start).unwrap();
        let second = remote.export_updates_since(&middle).unwrap();

        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();
        let (stats, export) = (local.log_stats(), local.doc().canonical_export());
        let refused = local.import_updates(&second);
        assert!(
            matches!(refused, Err(StoreError::InvalidBlob(_))),
            "{refused:?}"
        );
        assert_eq!(fs::read(&log).unwrap(), written, "nothing is logged");
        assert_eq!(
            (local.log_stats(), local.doc().canonical_export()),
            (stats, export)
        );

        // In order, both import; the one that waited is complete now and is accepted whole.
        local.import_updates(&first).unwrap();
        local.import_updates(&second).unwrap();
        assert!(has(&local, 5) && has(&local, 6));
        drop(local);
        let (store, last) = open(&dir, 1);
        assert!(last.is_clean(), "{last:?}");
        assert!(has(&store, 5) && has(&store, 6));
        drop(store);
    }

    /// A remote replica's two changes: C1 adds person 5, and a client that knows the
    /// version after this build's then migrates it, which is C2 and depends on C1. Returns C1 (with all history
    /// before it), C2 alone, and the folder of the replica.
    fn schema_raising_chain(tmp: &TempDir, dir: &Path) -> (Vec<u8>, Vec<u8>, PathBuf) {
        // The remote replica is closed and opened again below, and a child forked meanwhile
        // would keep the locks it let go of.
        let _no_spawn = no_spawn_meanwhile();
        let (remote_dir, mut remote) = replica(tmp, dir, "remote", 2);
        add(&mut remote, 5);
        let after_c1 = remote.doc().version().unwrap();
        let c1 = remote.export_updates_since(&Version::empty()).unwrap();
        drop(remote);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let (mut newer, report) =
            Store::open_with_registry(&remote_dir, &policy(2), &newer_registry(), &clock).unwrap();
        assert_eq!(report.migrated.len(), 1);
        let c2 = newer.export_updates_since(&after_c1).unwrap();
        drop(newer);
        (c1, c2, remote_dir)
    }

    #[test]
    fn a_waiting_schema_raising_update_cannot_be_made_effective_by_its_dependency() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (c1, c2, _) = schema_raising_chain(&tmp, &dir);
        let (mut local, report) = open(&dir, 1);
        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();

        // C2 first: it waits for C1, so it cannot be checked, and it is not accepted.
        assert!(local.import_updates(&c2).is_err());
        assert_eq!(fs::read(&log).unwrap(), written, "nothing is logged");
        // C1 alone is fine, and C2 after it is refused for what it does.
        assert!(local.import_updates(&c1).unwrap().changed);
        let expected = StoreError::ReadOnly {
            doc_version: CURRENT_SCHEMA_VERSION + 1,
            supported: CURRENT_SCHEMA_VERSION,
        };
        assert_eq!(local.import_updates(&c2), Err(expected));
        assert_eq!(
            local.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        assert!(!local.is_read_only());
        add(&mut local, 1);
        drop(local);

        let (store, again) = open(&dir, 1);
        assert!(!again.read_only && again.is_clean(), "{again:?}");
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        drop(store);
    }

    #[test]
    fn a_change_that_waits_in_the_log_is_not_made_effective_by_an_import() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (c1, _, remote_dir) = schema_raising_chain(&tmp, &dir);
        // The remote peer's log as damage could leave it here: only the record of C2 is in
        // it, so C2 waits for C1, which is in no log of this workspace.
        let remote_peer = fs::read_dir(remote_dir.join("doc").join("updates"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .next()
            .unwrap();
        let remote_log = fs::read(
            remote_dir
                .join("doc")
                .join("updates")
                .join(&remote_peer)
                .join("0.seg"),
        )
        .unwrap();
        let offsets = record_offsets(&remote_log);
        assert_eq!(offsets.len(), 2, "C1 and C2");
        let mut only_c2 = remote_log[..SEGMENT_HEADER_LEN].to_vec();
        only_c2.extend_from_slice(&remote_log[offsets[1]..]);
        let peer: PeerId = PeerId::new(remote_peer.parse().unwrap());
        fs::create_dir_all(peer_dir(&dir, peer)).unwrap();
        fs::write(segment(&dir, peer), &only_c2).unwrap();

        let (mut local, report) = open(&dir, 1);
        assert_eq!(report.orphaned.len(), 1, "{report:?}");
        assert!(!report.read_only);
        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();

        // C1 is fine on its own, but it would make the waiting C2 effective: the document would
        // be at the version after this build's in a store that writes.
        let refused = local.import_updates(&c1);
        assert!(
            matches!(refused, Err(StoreError::ImportRejected(_))),
            "{refused:?}"
        );
        assert_eq!(fs::read(&log).unwrap(), written, "nothing is logged");
        // The document in memory is dropped with the store.
        let after = local.import_updates(&c1);
        assert_eq!(after, Err(StoreError::Unusable));
        drop(local);
        let (store, again) = open(&dir, 1);
        assert!(!again.read_only);
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        assert!(!has(&store, 5), "C1 was not accepted");
        drop(store);
    }

    #[test]
    fn a_blob_that_must_not_be_merged_is_refused_and_leaves_everything_as_it_was() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (_, mut remote) = replica(&tmp, &dir, "remote", 2);
        let (mut local, report) = open(&dir, 1);
        add(&mut local, 1);
        let since = remote.doc().version().unwrap();
        add(&mut remote, 5);
        let good = remote.export_updates_since(&since).unwrap();

        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();
        let (stats, export) = (local.log_stats(), local.doc().canonical_export());

        // Damaged: a flipped byte under the library's checksum, and a blob cut short.
        let mut flipped = good.clone();
        flipped[24] ^= 0xff;
        let mut refused = vec![flipped, good[..good.len() - 3].to_vec(), Vec::new()];
        // A snapshot is not an update.
        let mut doc = WorkspaceDoc::new(
            id(1),
            &SeededIdSource::new(7),
            &FixedClock::new(Timestamp::from_millis(1)),
        )
        .unwrap();
        refused.push(doc.export_snapshot().unwrap());
        // Updates of another workspace.
        let foreign = tmp.path("foreign");
        create_in(&foreign, 2);
        let (mut other, _) = open(&foreign, 3);
        add(&mut other, 100);
        refused.push(other.export_updates_since(&Version::empty()).unwrap());
        drop(other);
        for (n, blob) in refused.iter().enumerate() {
            let err = local.import_updates(blob);
            assert!(
                matches!(err, Err(StoreError::InvalidBlob(_))),
                "blob {n}: {err:?}"
            );
        }
        assert_eq!(fs::read(&log).unwrap(), written);
        assert_eq!(local.log_stats(), stats);
        assert_eq!(local.doc().canonical_export(), export);
        assert_eq!(local.workspace_id(), id(1));

        // The store is still usable, and the good blob still imports.
        assert!(local.import_updates(&good).unwrap().changed);
        add(&mut local, 2);
        drop(local);
    }

    /// The registry of a client one version ahead of this build: the shipped steps, then
    /// `TO_NEXT`'s (the step from this build's version to the next).
    fn newer_registry() -> Registry {
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.extend_from_slice(TO_NEXT);
        // A test registry lives as long as the process.
        Registry::new(
            Box::leak(steps.into_boxed_slice()),
            CURRENT_SCHEMA_VERSION + 1,
        )
    }

    const TO_NEXT: &[Migration] = &[Migration {
        from: CURRENT_SCHEMA_VERSION,
        to: CURRENT_SCHEMA_VERSION + 1,
        name: "test-add-person",
        apply: |doc, _: &MigrationContext| doc.put_person(&person(77)),
    }];

    #[test]
    fn updates_that_raise_the_schema_version_are_refused_and_a_read_only_store_imports_nothing() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let copy = tmp.path("newer");
        copy_dir(&dir, &copy);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let (mut newer, migrated) =
            Store::open_with_registry(&copy, &policy(2), &newer_registry(), &clock).unwrap();
        assert_eq!(migrated.migrated.len(), 1);
        let blob = newer.export_updates_since(&Version::empty()).unwrap();

        let (mut local, report) = open(&dir, 1);
        add(&mut local, 1);
        let log = segment(&dir, report.peer);
        let written = fs::read(&log).unwrap();
        let export = local.doc().canonical_export();
        let expected = StoreError::ReadOnly {
            doc_version: CURRENT_SCHEMA_VERSION + 1,
            supported: CURRENT_SCHEMA_VERSION,
        };
        assert_eq!(local.import_updates(&blob), Err(expected.clone()));
        assert_eq!(fs::read(&log).unwrap(), written);
        assert_eq!(local.doc().canonical_export(), export);
        drop(local);

        // A store that is read-only for the same reason refuses every import.
        drop(newer);
        let (mut read_only, report) = open(&copy, 3);
        assert!(report.read_only);
        let before = folder_state(&copy);
        assert_eq!(read_only.import_updates(&blob), Err(expected));
        drop(read_only);
        assert_eq!(folder_state(&copy), before);
    }

    #[test]
    fn log_stats_follow_the_records_loaded_and_appended_until_a_compaction() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, report) = open(&dir, 1);
        assert_eq!(store.log_stats(), LogStats::default());
        assert_eq!(report.records_loaded, 0);
        for n in 0..4 {
            add(&mut store, n);
            assert_eq!(store.log_stats().records, n as usize + 1);
        }
        let stats = store.log_stats();
        assert!(stats.bytes > 0);
        drop(store);

        let (mut store, report) = open(&dir, 1);
        assert_eq!(store.log_stats().records, report.records_loaded);
        assert_eq!(store.log_stats(), stats);
        let export = store.doc().canonical_export();
        store.compact().unwrap();
        assert_eq!(store.log_stats(), LogStats::default());
        assert_eq!(store.doc().canonical_export(), export);
        add(&mut store, 9);
        assert_eq!(store.log_stats().records, 1);
        drop(store);
        let (store, report) = open(&dir, 1);
        assert_eq!(report.records_loaded, 1);
        assert_eq!(store.log_stats().records, 1);
        drop(store);
    }

    // ---- an injected source of peer IDs ----------------------------------------------------

    /// Proposes the given IDs in order, then the last one for ever.
    struct Proposals(Mutex<Vec<u64>>);

    impl Proposals {
        fn new(ids: &[u64]) -> Arc<Self> {
            Arc::new(Self(Mutex::new(ids.iter().rev().copied().collect())))
        }
    }

    impl PeerIdSource for Proposals {
        fn next_peer_id(&self) -> PeerId {
            let mut left = self.0.lock().unwrap();
            let next = if left.len() > 1 {
                left.pop().unwrap()
            } else {
                left[0]
            };
            PeerId::new(next)
        }
    }

    fn open_with_ids(
        dir: &Path,
        person: u32,
        ids: &Arc<Proposals>,
    ) -> Result<(Store, OpenReport), StoreError> {
        Store::open(dir, &policy(person).with_peer_ids(ids.clone()))
    }

    #[test]
    fn an_injected_source_gives_the_peer_id_of_a_new_slot() {
        let tmp = TempDir::new();
        let (first, second) = (tmp.path("a"), tmp.path("b"));
        create_in(&first, 1);
        create_in(&second, 1);
        for dir in [&first, &second] {
            let (store, report) = open_with_ids(dir, 1, &Proposals::new(&[4242])).unwrap();
            assert_eq!(report.peer, PeerId::new(4242));
            assert_eq!(store.peer_id(), PeerId::new(4242));
        }
    }

    #[test]
    fn a_proposal_that_is_taken_is_skipped_never_shared() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        // Another process holds slot 100; a source that proposes it again gets the next one.
        let (mut holder, held) = open_with_ids(&dir, 1, &Proposals::new(&[100])).unwrap();
        assert_eq!(held.peer, PeerId::new(100));
        add(&mut holder, 1);
        let (other, report) = open_with_ids(&dir, 2, &Proposals::new(&[100, 100, 101])).unwrap();
        assert_eq!(report.peer, PeerId::new(101));
        drop(other);

        // A slot that was retired keeps its directory, so it is not proposed back to anyone.
        fs::write(peer_dir(&dir, PeerId::new(101)).join("retired"), b"").unwrap();
        let (third, report) = open_with_ids(&dir, 3, &Proposals::new(&[101, 102])).unwrap();
        assert_eq!(report.peer, PeerId::new(102));
        drop((third, holder));

        // A source that never proposes anything usable fails the open instead of being trusted.
        let refused = open_with_ids(&dir, 4, &Proposals::new(&[100]));
        assert!(
            matches!(refused, Err(StoreError::Io { .. })),
            "{:?}",
            refused.map(|(_, report)| report)
        );
        // IDs that cannot be written as are skipped too.
        let (zeros, report) = open_with_ids(&dir, 5, &Proposals::new(&[0, u64::MAX, 103])).unwrap();
        assert_eq!(report.peer, PeerId::new(103));
        drop(zeros);
    }

    #[test]
    fn a_peer_id_the_document_holds_operations_of_is_not_proposed_back() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, report) = open_with_ids(&dir, 1, &Proposals::new(&[200])).unwrap();
        assert_eq!(report.peer, PeerId::new(200));
        add(&mut store, 1);
        store.compact().unwrap();
        drop(store);
        // The snapshot holds the operations of peer 200; its folder is gone.
        fs::remove_dir_all(peer_dir(&dir, PeerId::new(200))).unwrap();
        let (store, report) = open_with_ids(&dir, 1, &Proposals::new(&[200, 201])).unwrap();
        assert_eq!(report.peer, PeerId::new(201));
        assert!(has(&store, 1));
        drop(store);
    }

    #[test]
    fn a_replacement_slot_never_takes_the_id_of_a_peer_whose_records_wait() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut first, held) = open_with_ids(&dir, 1, &Proposals::new(&[100])).unwrap();
        assert_eq!(held.peer, PeerId::new(100));
        add(&mut first, 0);
        // The second process imports the first one's record, and its own command depends on it.
        let (mut second, report) = open_with_ids(&dir, 2, &Proposals::new(&[200])).unwrap();
        assert_eq!(report.peer, PeerId::new(200));
        add(&mut second, 1);
        drop((first, second));
        // Everything of peer 100 is gone, its folder included: the second record waits for it,
        // and nothing but the waiting record says that 100 is taken.
        fs::remove_dir_all(peer_dir(&dir, PeerId::new(100))).unwrap();

        // The second person's slot is retired because its own record waits, and the source
        // proposes 100 first: the replacement skips it and takes the next clean ID.
        let (store, report) = open_with_ids(&dir, 2, &Proposals::new(&[100, 300])).unwrap();
        assert_eq!(report.orphaned.len(), 1);
        assert_eq!(report.peer, PeerId::new(300));
        assert!(!peer_dir(&dir, PeerId::new(100)).exists());
        drop(store);
    }

    /// Takes `workspace.lock` of `dir` on a handle of this test (exclusively, or shared) and
    /// lets it go from another thread after `delay`, as a duplicate of the lock that outlives
    /// its owner by a moment would. `None` never lets it go; the returned guard holds it until
    /// it drops.
    struct LateLock(Option<std::thread::JoinHandle<()>>);

    impl LateLock {
        fn take(dir: &Path, exclusive: bool, delay: Option<Duration>) -> (Self, Option<fs::File>) {
            fs::create_dir_all(dir).unwrap();
            let file = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(dir.join("workspace.lock"))
                .unwrap();
            if exclusive {
                file.lock().unwrap();
            } else {
                file.lock_shared().unwrap();
            }
            match delay {
                Some(delay) => {
                    let handle = std::thread::spawn(move || {
                        std::thread::sleep(delay);
                        drop(file);
                    });
                    (Self(Some(handle)), None)
                }
                None => (Self(None), Some(file)),
            }
        }
    }

    impl Drop for LateLock {
        fn drop(&mut self) {
            if let Some(handle) = self.0.take() {
                handle.join().unwrap();
            }
        }
    }

    fn waits(wait: Duration) -> LockWaits {
        LockWaits {
            shared: wait,
            exclusive: wait,
        }
    }

    /// Every file under `dir` with its bytes, to show that a refusal wrote nothing.
    fn folder_bytes(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(path) = pending.pop() {
            for entry in fs::read_dir(&path).unwrap() {
                let entry = entry.unwrap().path();
                if entry.is_dir() {
                    pending.push(entry);
                } else if entry.extension().is_some_and(|ext| ext == "lock") {
                    // Lock files hold no data, and a locked one cannot be read on Windows.
                    found.push((entry, Vec::new()));
                } else {
                    let bytes = fs::read(&entry).unwrap();
                    found.push((entry, bytes));
                }
            }
        }
        found.sort();
        found
    }

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(150);
    /// How much longer than its budget a refusal may take; generous, to hold on a loaded runner.
    const SLACK: Duration = Duration::from_secs(2);

    #[test]
    fn a_lock_released_late_is_waited_for() {
        // The open: a lock held exclusively that is let go from inside the open's first wait,
        // so the open met the lock held and retried. No child is forked while the lock is
        // held: on Unix it would keep a copy of it.
        let _no_child = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let released = ReleasedOnBusy::take(&dir, true);
        let (store, _) = Store::open_with_lock_waits(&dir, &policy(1), waits(LONG)).unwrap();
        assert!(released.released(), "the open did not meet the lock held");
        drop((store, released));
        // Still held after the wait: the open is refused, and has waited as long as it may.
        let (held, file) = LateLock::take(&dir, true, None);
        let started = Instant::now();
        let refused = Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT));
        assert!(
            matches!(refused, Err(StoreError::WorkspaceLocked)),
            "{:?}",
            refused.map(|(_, report)| report)
        );
        assert!((SHORT..SHORT + SLACK).contains(&started.elapsed()));
        drop((held, file));
        drop(open(&dir, 1));

        // The compaction: a share another handle holds and lets go from inside the wait.
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = Store::open_with_lock_waits(&dir, &policy(1), waits(LONG)).unwrap();
        add(&mut store, 0);
        let released = ReleasedOnBusy::take(&dir, false);
        store.compact().unwrap();
        assert!(
            released.released(),
            "the compaction did not meet the lock held"
        );
        drop(released);
        // Still held after the wait: refused, nothing written, and the store still writes.
        let (held, file) = LateLock::take(&dir, false, None);
        drop(store);
        let (mut store, _) = Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT)).unwrap();
        add(&mut store, 1);
        let before = folder_bytes(&dir);
        let started = Instant::now();
        assert_eq!(store.compact().unwrap_err(), StoreError::CompactionBusy);
        assert!((SHORT..SHORT + SLACK).contains(&started.elapsed()));
        assert_eq!(folder_bytes(&dir), before);
        add(&mut store, 2);
        drop((held, file));
        store.compact().unwrap();
        drop(store);
        let (store, _) = open(&dir, 1);
        assert!((0..3).all(|n| has(&store, n)));
        drop(store);

        // The creation: a folder whose lock is held and let go from inside the wait.
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let released = ReleasedOnBusy::take(&dir, false);
        Store::create_with_lock_waits(&dir, id(1), &SeededIdSource::new(7), &clock(), waits(LONG))
            .unwrap();
        assert!(
            released.released(),
            "the creation did not meet the lock held"
        );
        drop(released);
        drop(open(&dir, 1));
        // Still held after the wait: refused, and nothing but the lock file is in the folder.
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (held, file) = LateLock::take(&dir, false, None);
        let started = Instant::now();
        let refused = Store::create_with_lock_waits(
            &dir,
            id(1),
            &SeededIdSource::new(7),
            &clock(),
            waits(SHORT),
        );
        assert!(
            matches!(refused, Err(StoreError::CreationBusy(_))),
            "{refused:?}"
        );
        assert!((SHORT..SHORT + SLACK).contains(&started.elapsed()));
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["workspace.lock"]);
        drop((held, file));
    }

    /// Takes `workspace.lock` of `dir` on a handle of this test and lets it go from inside the
    /// first lock wait that finds it held, on the thread that waits (see `on_lock_busy`): the
    /// release needs no other thread to be scheduled, however loaded the machine is. A call that
    /// succeeds with this in place did not give up at its first attempt; how long it waits is
    /// not shown here.
    struct ReleasedOnBusy {
        released: Rc<Cell<bool>>,
        _hook: BusyHook,
    }

    impl ReleasedOnBusy {
        fn take(dir: &Path, exclusive: bool) -> Self {
            Self::take_after(dir, exclusive, || {})
        }

        /// `before_release` runs on the waiting thread, just before the lock is let go.
        fn take_after(
            dir: &Path,
            exclusive: bool,
            before_release: impl FnOnce() + 'static,
        ) -> Self {
            let (held, file) = LateLock::take(dir, exclusive, None);
            let released = Rc::new(Cell::new(false));
            let flag = Rc::clone(&released);
            let hook = on_lock_busy(move || {
                before_release();
                drop((held, file));
                flag.set(true);
            });
            Self {
                released,
                _hook: hook,
            }
        }

        /// Whether a wait found the lock held and this let it go.
        fn released(&self) -> bool {
            self.released.get()
        }
    }

    /// The workspace lock waits the shipped build uses. The two production-waits tests assert
    /// that `LockWaits::default()` holds them, and the second compares the time each refusal
    /// took against them.
    const PRODUCTION_SHARED: Duration = Duration::from_secs(2);
    const PRODUCTION_EXCLUSIVE: Duration = Duration::from_millis(250);

    fn assert_production_waits() {
        assert_eq!(
            LockWaits::default(),
            LockWaits {
                shared: PRODUCTION_SHARED,
                exclusive: PRODUCTION_EXCLUSIVE,
            }
        );
    }

    #[test]
    fn a_lock_released_late_is_waited_for_with_the_production_waits() {
        assert_production_waits();

        // `Store::open`, `Store::compact` on a store that `Store::open` returned, and
        // `Store::create` do not give up at the first attempt that finds the lock held: with no
        // budget injected, each succeeds when another handle lets the lock go while it waits.
        // The release is made by the waiting call itself, after its first attempt, so it does
        // not depend on any thread being scheduled in time. That each waits at least its
        // production budget before it gives up is shown by
        // `a_lock_that_is_never_released_is_waited_for_at_least_the_production_budgets`.
        // No child may be forked while the lock is held: on Unix a forked child would keep a
        // copy of it after the handle that took it is gone.
        let _no_child = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let held = ReleasedOnBusy::take(&dir, true);
        let (mut store, _) = Store::open(&dir, &policy(1)).unwrap();
        assert!(held.released(), "the open did not wait for the lock");
        drop(held);
        add(&mut store, 0);
        let held = ReleasedOnBusy::take(&dir, false);
        store.compact().unwrap();
        assert!(held.released(), "the compaction did not wait for the lock");
        drop(held);
        drop(store);
        let (store, _) = open(&dir, 1);
        assert!(has(&store, 0));
        drop(store);

        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let held = ReleasedOnBusy::take(&dir, false);
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        assert!(held.released(), "the creation did not wait for the lock");
        drop(held);
        drop(open(&dir, 1));
    }

    /// Lower bounds only: a refusal that comes sooner than the production budget is a bug,
    /// while load can only make a call take longer. `lock_for` takes its deadline after the
    /// call has started and refuses only once the clock has reached it, and `Instant` does not
    /// go backwards, so the time measured around the call is at least the budget with no
    /// tolerance needed. No child is kept from forking here: on Unix a copy of the held lock in
    /// a child would only make the refusal later, and nothing below takes a lock that a
    /// leftover copy of the held one would block.
    #[test]
    fn a_lock_that_is_never_released_is_waited_for_at_least_the_production_budgets() {
        assert_production_waits();

        // The open: a lock held exclusively. The refusal writes nothing.
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (held, file) = LateLock::take(&dir, true, None);
        let before = folder_bytes(&dir);
        let started = Instant::now();
        let refused = Store::open(&dir, &policy(1));
        let waited = started.elapsed();
        assert!(
            matches!(refused, Err(StoreError::WorkspaceLocked)),
            "{:?}",
            refused.map(|(_, report)| report)
        );
        assert!(waited >= PRODUCTION_SHARED, "the open waited {waited:?}");
        assert_eq!(folder_bytes(&dir), before);
        drop((held, file));

        // The compaction: a share another handle holds. The refusal writes nothing, and the
        // store still takes a new record.
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (mut store, _) = Store::open(&dir, &policy(1)).unwrap();
        add(&mut store, 0);
        let (held, file) = LateLock::take(&dir, false, None);
        let before = folder_bytes(&dir);
        let started = Instant::now();
        let refused = store.compact();
        let waited = started.elapsed();
        assert_eq!(refused.unwrap_err(), StoreError::CompactionBusy);
        assert!(
            waited >= PRODUCTION_EXCLUSIVE,
            "the compaction waited {waited:?}"
        );
        assert_eq!(folder_bytes(&dir), before);
        add(&mut store, 1);
        drop((held, file));
        drop(store);
        let (store, _) = open(&dir, 1);
        assert!(has(&store, 0) && has(&store, 1));
        drop(store);

        // The creation: a folder whose lock another handle holds. After the refusal only the
        // lock file is in it.
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (held, file) = LateLock::take(&dir, false, None);
        let started = Instant::now();
        let refused = Store::create(&dir, id(1), &SeededIdSource::new(7), &clock());
        let waited = started.elapsed();
        assert!(
            matches!(refused, Err(StoreError::CreationBusy(_))),
            "{refused:?}"
        );
        assert!(
            waited >= PRODUCTION_EXCLUSIVE,
            "the creation waited {waited:?}"
        );
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["workspace.lock"]);
        drop((held, file));
    }

    #[test]
    fn a_wait_that_runs_long_after_the_release_hook_is_still_retried() {
        // The hook's work takes longer than the whole exclusive budget; the wait still tries
        // again after it, so the lock that was let go is taken.
        let _no_child = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let held = ReleasedOnBusy::take_after(&dir, false, || {
            std::thread::sleep(LockWaits::default().exclusive * 2);
        });
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        assert!(held.released());
        drop(held);
        drop(open(&dir, 1));
    }

    #[test]
    fn the_release_hook_runs_on_the_installing_thread_only_and_only_while_installed() {
        let _no_child = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = create(&tmp);
        let (held, file) = LateLock::take(&dir, true, None);
        let ran = Rc::new(Cell::new(false));
        let flag = Rc::clone(&ran);
        let hook = on_lock_busy(move || flag.set(true));

        // A wait on another thread finds the lock held and runs out of budget; it never runs
        // the hook installed here.
        let other = {
            let dir = dir.clone();
            std::thread::spawn(move || {
                Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT)).map(|_| ())
            })
        };
        assert_eq!(other.join().unwrap(), Err(StoreError::WorkspaceLocked));
        assert!(!ran.get(), "a wait on another thread ran the hook");

        // A guard that drops uninstalls the hook.
        drop(hook);
        let refused = Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT));
        assert!(matches!(refused, Err(StoreError::WorkspaceLocked)));
        assert!(!ran.get(), "a dropped hook ran");

        // Installed on this thread, it runs on the first wait that finds the lock held, once.
        let flag = Rc::clone(&ran);
        let hook = on_lock_busy(move || flag.set(true));
        let refused = Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT));
        assert!(matches!(refused, Err(StoreError::WorkspaceLocked)));
        assert!(ran.get(), "the hook did not run on the waiting thread");
        ran.set(false);
        let refused = Store::open_with_lock_waits(&dir, &policy(1), waits(SHORT));
        assert!(matches!(refused, Err(StoreError::WorkspaceLocked)));
        assert!(!ran.get(), "the hook ran twice");
        drop((hook, held, file));
    }
}

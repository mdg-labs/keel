//! A migrating open and the processes that open the workspace meanwhile: an older build, which
//! knows of no lock but the ones it always took, another build that migrates, and an open with
//! nothing to migrate. Then the stores that cannot write for the schema version and stay open, one
//! an older build held back and one whose document is newer than its build: what they do not stop,
//! what they read and what still sees them.
//!
//! The older build is the build of schema version 4: it takes the same locks a released one does,
//! `workspace.lock` shared first, then its peer slot. Every test works in temporary directories
//! it creates and removes.

mod common;

mod migration_exclusion {
    use std::cell::RefCell;
    use std::fs::{self, File, TryLockError};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use keel_domain::{
        AuthorContext, Client, Clock, FixedClock, Person, PersonId, PersonKind, SeededIdSource,
        Timestamp,
    };
    use keel_store::test_support::{LockWaits, Registry, on_lock_busy};
    use keel_store::{
        BackupOptions, CURRENT_SCHEMA_VERSION, OpenReport, PeerPolicy, RestoreOptions, Store,
        StoreError, TakenIn, restore_workspace,
    };

    use crate::common::{TempDir, audit, id, meta};

    /// The schema version of the older build, and of the document before the migration.
    const OLDER: u32 = 4;
    /// The schema version of a build the document of [`OLDER`] is newer than.
    const OLDEST: u32 = OLDER - 1;
    /// How long a thread of a test is waited for; generous, to hold on a loaded runner.
    const WAIT: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(150);
    /// The folder a child process migrates, and the file it says in that it held the lock.
    const CHILD_DIR_ENV: &str = "KEEL_TEST_MIGRATION_DIR";
    const CHILD_OUT_ENV: &str = "KEEL_TEST_MIGRATION_OUT";

    fn clock() -> FixedClock {
        FixedClock::new(Timestamp::from_millis(1_770_000_000_000))
    }

    fn policy(person: u32) -> PeerPolicy {
        PeerPolicy::new(AuthorContext::new(
            id::<PersonId>(0x10 + person),
            Client::Cli,
        ))
    }

    /// The registry of the build whose schema version is `version`.
    fn registry_of(version: u32) -> Registry {
        Registry::new(
            &Registry::shipped().migrations()[..version as usize - 1],
            version,
        )
    }

    fn older_registry() -> Registry {
        registry_of(OLDER)
    }

    /// A workspace folder whose document is the committed fixture of schema version 4.
    fn older_workspace(tmp: &TempDir) -> PathBuf {
        workspace_at(tmp, OLDER)
    }

    /// A workspace folder whose document is the committed fixture of schema version `version`.
    fn workspace_at(tmp: &TempDir, version: u32) -> PathBuf {
        let dir = tmp.path("workspaces").join("ws");
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/schema-v{version}.bin"));
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
        dir
    }

    /// Held exclusively while the child is started, and shared by a test for as long as it needs
    /// a lock it let go of a moment ago to be free at once, so that such tests still run side by
    /// side. A child that is forked holds a copy of every lock the process holds until it execs,
    /// and `spawn` returns only after that, so while a test holds this no child is in that state
    /// and none can start.
    static SPAWN: RwLock<()> = RwLock::new(());

    fn no_spawn_meanwhile() -> RwLockReadGuard<'static, ()> {
        SPAWN.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_file(path: &Path) -> File {
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .unwrap()
    }

    /// Whether a handle of this test can take `workspace.lock` of `dir` exclusively now.
    fn can_lock_exclusively(dir: &Path) -> bool {
        match lock_file(&dir.join("workspace.lock")).try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(err)) => panic!("{err}"),
        }
    }

    /// A clock that runs `act` when it is read for the second time. A migrating open of a
    /// version 4 document reads it for the backup and then for the commit of its one step, so
    /// `act` runs after every look for older writers and before the step is written.
    struct InTheWindow {
        reads: AtomicU32,
        act: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl InTheWindow {
        fn new(act: impl FnOnce() + Send + 'static) -> Self {
            Self {
                reads: AtomicU32::new(0),
                act: Mutex::new(Some(Box::new(act))),
            }
        }

        fn ran(&self) -> bool {
            self.act.lock().unwrap().is_none()
        }
    }

    impl Clock for InTheWindow {
        fn now(&self) -> Timestamp {
            if self.reads.fetch_add(1, Ordering::SeqCst) == 1
                && let Some(act) = self.act.lock().unwrap().take()
            {
                act();
            }
            clock().now()
        }
    }

    /// What became of the older build.
    #[derive(Debug, PartialEq)]
    enum Older {
        Refused(StoreError),
        /// It opened read-only, on a document of this schema version.
        ReadOnly(u32),
        /// It opened for writing and a command it ran was acknowledged, at this schema version.
        Wrote(u32),
    }

    fn older_build(dir: &Path) -> Older {
        match Store::open_with_registry(dir, &policy(2), &older_registry(), &clock()) {
            Err(err) => Older::Refused(err),
            Ok((mut store, report)) => {
                let version = store.doc().schema_version().unwrap();
                if report.read_only {
                    return Older::ReadOnly(version);
                }
                store
                    .command(&meta(1), |doc| doc.put_person(&person(0x12, "Grace")))
                    .unwrap();
                Older::Wrote(version)
            }
        }
    }

    fn person(n: u32, name: &str) -> Person {
        Person {
            id: id(n),
            kind: PersonKind::Human,
            display_name: name.to_owned(),
            email: None,
            audit: audit(),
            tombstone: None,
        }
    }

    /// A store of this build that opened `dir` while the older build had it open for writing and
    /// is still open now that the older build ended. The caller holds [`no_spawn_meanwhile`], so
    /// that no child keeps the older build's locks.
    fn held_back(dir: &Path) -> Store {
        let (older, report) =
            Store::open_with_registry(dir, &policy(2), &older_registry(), &clock()).unwrap();
        assert!(!report.read_only);
        let (store, report) = Store::open(dir, &policy(3)).unwrap();
        assert!(report.read_only && report.migrated.is_empty(), "{report:?}");
        assert!(store.older_writer().is_some());
        drop(older);
        store
    }

    /// A store of the oldest build, open on the version 4 document of `dir`, which is newer than
    /// it understands.
    fn reader_of_a_newer_document(dir: &Path) -> Store {
        let (store, report) =
            Store::open_with_registry(dir, &policy(3), &registry_of(OLDEST), &clock()).unwrap();
        assert!(report.read_only && report.migrated.is_empty(), "{report:?}");
        assert_eq!(store.older_writer(), None);
        store
    }

    /// Asserts that `store`, of the oldest build, refuses every write because the document is at
    /// `doc_version`.
    fn assert_refused_as_newer(store: &mut Store, doc_version: u32) {
        let expected = StoreError::ReadOnly {
            doc_version,
            supported: OLDEST,
        };
        let refused = [
            store
                .command(&meta(3), |doc| doc.put_person(&person(0x14, "Noether")))
                .map(drop),
            store.compact().map(drop),
            store.import_updates(b"anything").map(drop),
        ];
        for refused in refused {
            assert_eq!(refused, Err(expected.clone()));
        }
    }

    /// An open on another thread: `None` when it first has to wait for a lock, then what it
    /// gave.
    fn on_a_thread<T: Send + 'static>(
        open: impl FnOnce() -> T + Send + 'static,
    ) -> (JoinHandle<()>, Receiver<Option<T>>) {
        let (sender, receiver) = channel();
        let thread = std::thread::spawn(move || {
            let waiting = sender.clone();
            let _hook = on_lock_busy(move || waiting.send(None).unwrap());
            let result = open();
            // The receiver is gone when the test has failed already.
            let _ = sender.send(Some(result));
        });
        (thread, receiver)
    }

    /// Opens the version 4 workspace `dir` with this build and starts `open` on another thread
    /// inside the window; returns what the open gave, the thread, its channel and the first
    /// message it sent while the migration was still held up.
    #[allow(clippy::type_complexity)]
    fn migrate_while<T: Send + 'static>(
        dir: &Path,
        open: impl FnOnce() -> T + Send + 'static,
    ) -> (
        (Store, OpenReport),
        JoinHandle<()>,
        Receiver<Option<T>>,
        Option<T>,
    ) {
        let started = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&started);
        let window = InTheWindow::new(move || {
            let (thread, receiver) = on_a_thread(open);
            let first = receiver.recv_timeout(WAIT).unwrap();
            *slot.lock().unwrap() = Some((thread, receiver, first));
        });
        let opened =
            Store::open_with_registry(dir, &policy(1), &Registry::shipped(), &window).unwrap();
        assert!(window.ran(), "the open did not reach the window");
        let (thread, receiver, first) = started.lock().unwrap().take().unwrap();
        (opened, thread, receiver, first)
    }

    fn assert_migrated(store: &Store, report: &OpenReport) {
        assert!(!report.read_only, "{report:?}");
        let steps = (CURRENT_SCHEMA_VERSION - OLDER) as usize;
        assert_eq!(report.migrated.len(), steps, "{report:?}");
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
    }

    #[test]
    fn an_older_build_that_opens_during_a_migration_does_not_write_at_the_old_schema() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let older = Arc::new(Mutex::new(None));
        let (seen, older_dir) = (Arc::clone(&older), dir.clone());
        let window =
            InTheWindow::new(move || *seen.lock().unwrap() = Some(older_build(&older_dir)));

        let (store, report) =
            Store::open_with_registry(&dir, &policy(1), &Registry::shipped(), &window).unwrap();

        // It waits as long as an open does and is refused; the migration is still running.
        assert_eq!(
            older.lock().unwrap().take(),
            Some(Older::Refused(StoreError::WorkspaceLocked))
        );
        assert_migrated(&store, &report);
        // The exclusive hold is over with the open: the open store holds the workspace shared.
        assert!(!can_lock_exclusively(&dir));
        lock_file(&dir.join("workspace.lock"))
            .try_lock_shared()
            .unwrap();
        assert_eq!(
            older_build(&dir),
            Older::ReadOnly(CURRENT_SCHEMA_VERSION),
            "the older build reads the migrated document"
        );
    }

    #[test]
    fn an_older_build_that_waits_for_a_migration_opens_read_only_after_it() {
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let older_dir = dir.clone();

        let ((store, report), thread, older, first) =
            migrate_while(&dir, move || older_build(&older_dir));

        assert_eq!(first, None, "the older build did not wait");
        assert_eq!(
            older.recv_timeout(WAIT).unwrap(),
            Some(Older::ReadOnly(CURRENT_SCHEMA_VERSION))
        );
        thread.join().unwrap();
        assert_migrated(&store, &report);
    }

    #[test]
    fn a_second_build_that_opens_during_a_migration_waits_and_finds_it_done() {
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let second_dir = dir.clone();

        let ((store, report), thread, second, first) = migrate_while(&dir, move || {
            let (store, report) = Store::open(&second_dir, &policy(2)).unwrap();
            (
                report.read_only,
                report.migrated.len(),
                store.doc().schema_version().unwrap(),
            )
        });

        assert!(first.is_none(), "the second open did not wait: {first:?}");
        assert_eq!(
            second.recv_timeout(WAIT).unwrap(),
            Some((false, 0, CURRENT_SCHEMA_VERSION))
        );
        thread.join().unwrap();
        assert_migrated(&store, &report);
    }

    /// Every file of the folder but the lock files, which hold nothing.
    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(path) = pending.pop() {
            for entry in fs::read_dir(&path).unwrap() {
                let entry = entry.unwrap().path();
                if entry.is_dir() {
                    pending.push(entry);
                } else if entry.extension().is_none_or(|ext| ext != "lock") {
                    found.push((entry.clone(), fs::read(entry).unwrap()));
                }
            }
        }
        found.sort();
        found
    }

    fn open_waiting(dir: &Path, wait: Duration) -> Result<(Store, OpenReport), StoreError> {
        let waits = LockWaits {
            shared: wait,
            exclusive: wait,
        };
        Store::open_with_lock_waits(dir, &policy(1), waits)
    }

    #[test]
    fn a_process_that_keeps_the_workspace_open_without_a_slot_holds_the_migration_back() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        // An older build between taking `workspace.lock` and taking its peer slot.
        let older = lock_file(&dir.join("workspace.lock"));
        older.lock_shared().unwrap();
        let before = files(&dir);

        let refused = open_waiting(&dir, SHORT).map(drop).unwrap_err();

        assert!(
            matches!(&refused, StoreError::Io { path, message }
                if path.ends_with("workspace.lock") && message.contains("has the workspace open")),
            "{refused:?}"
        );
        assert_eq!(files(&dir), before, "something was written");
        drop(older);
        let (store, report) = open_waiting(&dir, SHORT).unwrap();
        assert_migrated(&store, &report);
    }

    #[test]
    fn an_older_build_that_takes_its_slot_while_the_migration_waits_holds_it_back() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let older = lock_file(&dir.join("workspace.lock"));
        older.lock_shared().unwrap();
        let slot = dir.join("doc").join("updates").join("12345");
        let peer = Arc::new(Mutex::new(None));
        let held = Arc::clone(&peer);
        let _hook = on_lock_busy(move || {
            fs::create_dir_all(&slot).unwrap();
            fs::write(slot.join("owner"), "app\nsomeone\n").unwrap();
            let peer = lock_file(&slot.join("peer.lock"));
            peer.lock().unwrap();
            *held.lock().unwrap() = Some(peer);
        });

        let (store, report) = open_waiting(&dir, SHORT).unwrap();

        assert!(peer.lock().unwrap().is_some(), "the open did not wait");
        assert!(report.read_only && report.migrated.is_empty(), "{report:?}");
        assert_eq!(store.older_writer(), Some(Client::App));
        assert_eq!(store.doc().schema_version().unwrap(), OLDER);
        // Once the older build is gone, the open store keeps nothing from having the workspace.
        drop(older);
        assert!(can_lock_exclusively(&dir));
    }

    #[test]
    fn a_share_that_is_let_go_during_the_wait_does_not_stop_the_migration() {
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let other = lock_file(&dir.join("workspace.lock"));
        other.lock_shared().unwrap();
        let released = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&released);
        let _hook = on_lock_busy(move || {
            drop(other);
            seen.store(true, Ordering::SeqCst);
        });

        let (store, report) = open_waiting(&dir, WAIT).unwrap();

        assert!(released.load(Ordering::SeqCst), "the open did not wait");
        assert_migrated(&store, &report);
    }

    #[test]
    fn a_migrating_open_waits_its_turn_without_a_share_and_then_looks_again() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        // Another build that has the turn to migrate.
        let turn = lock_file(&dir.join("migration.lock"));
        turn.lock().unwrap();
        let other = Arc::new(Mutex::new(None));
        let (opened, other_dir) = (Arc::clone(&other), dir.clone());
        let free_while_waiting = Arc::new(AtomicBool::new(false));
        let free = Arc::clone(&free_while_waiting);
        let waited_again = Arc::new(AtomicBool::new(false));
        let (again, second_hook) = (Arc::clone(&waited_again), Rc::new(RefCell::new(None)));
        let keep = Rc::clone(&second_hook);
        let _hook = on_lock_busy(move || {
            free.store(can_lock_exclusively(&other_dir), Ordering::SeqCst);
            drop(turn);
            // It migrates and stays open, so no exclusive hold can be had from here on.
            let (store, report) = Store::open(&other_dir, &policy(2)).unwrap();
            assert_migrated(&store, &report);
            *opened.lock().unwrap() = Some(store);
            *keep.borrow_mut() = Some(on_lock_busy(move || again.store(true, Ordering::SeqCst)));
        });

        let (store, report) = Store::open(&dir, &policy(1)).unwrap();

        assert!(other.lock().unwrap().is_some(), "the open did not wait");
        assert!(
            free_while_waiting.load(Ordering::SeqCst),
            "the waiting open held the workspace"
        );
        assert!(
            !waited_again.load(Ordering::SeqCst),
            "it waited for the workspace although the migration was done"
        );
        assert!(
            !report.read_only && report.migrated.is_empty(),
            "{report:?}"
        );
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
    }

    #[test]
    fn an_open_with_nothing_to_migrate_waits_for_no_lock() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        let waited = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&waited);
        let _hook = on_lock_busy(move || seen.store(true, Ordering::SeqCst));

        let (first, _) = Store::open(&dir, &policy(1)).unwrap();
        assert!(
            !dir.join("migration.lock").exists(),
            "no turn to migrate was taken"
        );
        // Beside a process that holds the workspace shared, with the turn to migrate taken and
        // the lock of the held-back stores held exclusively.
        let turn = lock_file(&dir.join("migration.lock"));
        turn.lock().unwrap();
        let held_back = lock_file(&dir.join("held-back.lock"));
        held_back.lock().unwrap();
        let (second, report) = Store::open(&dir, &policy(2)).unwrap();

        assert!(!report.read_only);
        assert!(!waited.load(Ordering::SeqCst), "an open waited for a lock");
        drop((first, second));
    }

    #[test]
    fn a_held_back_store_that_stays_open_does_not_stop_a_later_open_from_migrating() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let mut held = held_back(&dir);
        assert!(can_lock_exclusively(&dir), "it keeps a share");

        let (mut store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_migrated(&store, &report);
        store
            .command(&meta(2), |doc| doc.put_person(&person(0x13, "Hopper")))
            .unwrap();
        // The segments are removed too: what they held is in the new snapshot only.
        store.compact().unwrap();
        drop(store);
        let written = files(&dir);

        assert!(held.take_in_local_changes().unwrap().changed);
        assert_eq!(held.doc().schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert!(held.doc().get_person(id(0x13)).unwrap().is_some());
        assert!(held.is_read_only());
        let refused = [
            held.command(&meta(3), |doc| doc.put_person(&person(0x14, "Noether")))
                .map(drop),
            held.compact().map(drop),
            held.import_updates(b"anything").map(drop),
        ];
        for refused in refused {
            assert!(
                matches!(refused, Err(StoreError::OlderWriter { .. })),
                "{refused:?}"
            );
        }
        assert_eq!(files(&dir), written, "the held-back store wrote");
        assert!(can_lock_exclusively(&dir), "it kept the share of a look");
    }

    #[test]
    fn a_held_back_store_reads_nothing_while_another_process_has_the_workspace_to_itself() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let older = lock_file(&dir.join("workspace.lock"));
        older.lock_shared().unwrap();
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), "app\nsomeone\n").unwrap();
        let peer = lock_file(&slot.join("peer.lock"));
        peer.lock().unwrap();
        let waits = LockWaits {
            shared: SHORT,
            exclusive: SHORT,
        };
        let (mut held, _) = Store::open_with_lock_waits(&dir, &policy(3), waits).unwrap();
        assert!(held.older_writer().is_some());
        drop((older, peer));
        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_migrated(&store, &report);
        drop(store);

        let exclusive = lock_file(&dir.join("workspace.lock"));
        exclusive.lock().unwrap();
        assert_eq!(held.take_in_local_changes().unwrap(), TakenIn::default());
        assert_eq!(held.doc().schema_version().unwrap(), OLDER);
        let dest = tmp.path("copy.keelbackup");
        let backup = held.write_backup(&dest, clock().now(), BackupOptions::default());
        assert!(
            matches!(backup, Err(StoreError::WorkspaceLocked)),
            "{backup:?}"
        );
        assert!(!dest.exists());
        drop(exclusive);

        assert!(held.take_in_local_changes().unwrap().changed);
        assert_eq!(held.doc().schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn an_older_build_is_kept_out_of_a_migration_beside_a_held_back_store() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let held = held_back(&dir);
        let older_dir = dir.clone();

        let ((store, report), thread, older, first) =
            migrate_while(&dir, move || older_build(&older_dir));

        assert_eq!(first, None, "the older build did not wait");
        assert_eq!(
            older.recv_timeout(WAIT).unwrap(),
            Some(Older::ReadOnly(CURRENT_SCHEMA_VERSION))
        );
        thread.join().unwrap();
        assert_migrated(&store, &report);
        drop(held);
    }

    /// Asserts that restoring over the workspace `dir` with the backup `file` is refused while
    /// `open` is, moving and writing nothing, and works once it is closed.
    fn assert_restore_waits_for(dir: &Path, file: &Path, open: Store) {
        let data_dir = dir.parent().unwrap().parent().unwrap();
        let restore = || {
            let options = RestoreOptions {
                set_aside_existing: true,
            };
            restore_workspace(data_dir, file, options, clock().now(), &|_| {})
        };
        let before = files(dir);

        let refused = restore().unwrap_err();

        assert!(
            matches!(refused, StoreError::WorkspaceInUse { .. }),
            "{refused:?}"
        );
        assert_eq!(files(dir), before, "something was moved or written");
        drop(open);
        assert_eq!(restore().unwrap().set_aside.len(), 1);
        assert!(!dir.exists());
    }

    #[test]
    fn a_restore_is_refused_while_a_store_without_a_share_is_open() {
        let _no_spawn = no_spawn_meanwhile();
        for store_of in [held_back, reader_of_a_newer_document] {
            let tmp = TempDir::new();
            let dir = older_workspace(&tmp);
            let mut open = store_of(&dir);
            assert!(can_lock_exclusively(&dir), "it keeps a share");
            let file = tmp.path("copy.keelbackup");
            open.write_backup(&file, clock().now(), BackupOptions::default())
                .unwrap();

            assert_restore_waits_for(&dir, &file, open);
        }
    }

    #[test]
    fn a_store_read_only_on_a_newer_document_does_not_stop_a_newer_build_from_migrating() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let mut reader = reader_of_a_newer_document(&dir);
        assert_refused_as_newer(&mut reader, OLDER);

        let (mut store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_migrated(&store, &report);
        store
            .command(&meta(2), |doc| doc.put_person(&person(0x13, "Hopper")))
            .unwrap();
        // The segments are removed too: what they held is in the new snapshot only.
        store.compact().unwrap();
        drop(store);
        let written = files(&dir);

        assert!(reader.take_in_local_changes().unwrap().changed);
        assert_eq!(
            reader.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        assert!(reader.doc().get_person(id(0x13)).unwrap().is_some());
        assert_refused_as_newer(&mut reader, CURRENT_SCHEMA_VERSION);
        assert_eq!(files(&dir), written, "the read-only store wrote");
        assert!(can_lock_exclusively(&dir), "it kept the share of a look");
    }

    #[test]
    fn a_store_read_only_on_a_newer_document_reads_nothing_while_the_workspace_is_held() {
        let _no_spawn = no_spawn_meanwhile();
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let mut reader = reader_of_a_newer_document(&dir);
        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_migrated(&store, &report);
        drop(store);

        let exclusive = lock_file(&dir.join("workspace.lock"));
        exclusive.lock().unwrap();
        assert_eq!(reader.take_in_local_changes().unwrap(), TakenIn::default());
        assert_eq!(reader.doc().schema_version().unwrap(), OLDER);
        let dest = tmp.path("copy.keelbackup");
        let backup = reader.write_backup(&dest, clock().now(), BackupOptions::default());
        assert!(
            matches!(backup, Err(StoreError::WorkspaceLocked)),
            "{backup:?}"
        );
        assert!(!dest.exists());
        drop(exclusive);

        assert!(reader.take_in_local_changes().unwrap().changed);
        assert_eq!(
            reader.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
    }

    /// How a store that is writing meets records of a newer schema.
    #[derive(Debug, Clone, Copy)]
    enum Meets {
        TakingIn,
        Compacting,
    }

    #[test]
    fn a_store_that_turns_read_only_while_open_does_not_stop_a_newer_build_from_migrating() {
        let _no_spawn = no_spawn_meanwhile();
        for meets in [Meets::TakingIn, Meets::Compacting] {
            let tmp = TempDir::new();
            let dir = workspace_at(&tmp, OLDEST);
            let (mut open, report) =
                Store::open_with_registry(&dir, &policy(3), &registry_of(OLDEST), &clock())
                    .unwrap();
            assert!(!report.read_only);
            // A build that migrates under it, which this registry stands for.
            let (ahead, report) =
                Store::open_with_registry(&dir, &policy(2), &older_registry(), &clock()).unwrap();
            assert_eq!(report.migrated.len(), 1);
            drop(ahead);
            match meets {
                Meets::TakingIn => assert!(open.take_in_local_changes().unwrap().changed),
                Meets::Compacting => assert_eq!(
                    open.compact().unwrap_err(),
                    StoreError::ReadOnly {
                        doc_version: OLDER,
                        supported: OLDEST,
                    }
                ),
            }
            assert!(open.is_read_only(), "{meets:?}");

            let (store, report) = Store::open(&dir, &policy(1)).unwrap();

            assert_migrated(&store, &report);
            drop(store);
            assert!(open.take_in_local_changes().unwrap().changed, "{meets:?}");
            assert_refused_as_newer(&mut open, CURRENT_SCHEMA_VERSION);
            let file = tmp.path("copy.keelbackup");
            open.write_backup(&file, clock().now(), BackupOptions::default())
                .unwrap();
            assert_restore_waits_for(&dir, &file, open);
        }
    }

    #[test]
    fn a_store_opened_past_a_damaged_snapshot_keeps_its_share() {
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        fs::write(dir.join("doc").join("snapshot-2.bin"), b"damaged").unwrap();

        let (store, report) = Store::open(&dir, &policy(1)).unwrap();

        assert!(report.read_only && store.damaged_snapshot_notice().is_some());
        assert!(!can_lock_exclusively(&dir));
    }

    /// Dies as a migrating process that is killed does, inside the window.
    struct DiesInTheWindow {
        reads: AtomicU32,
        dir: PathBuf,
        out: PathBuf,
    }

    impl Clock for DiesInTheWindow {
        fn now(&self) -> Timestamp {
            if self.reads.fetch_add(1, Ordering::SeqCst) == 1 {
                let held = lock_file(&self.dir.join("workspace.lock"))
                    .try_lock_shared()
                    .is_err();
                fs::write(&self.out, if held { "exclusive" } else { "shared" }).unwrap();
                std::process::abort();
            }
            clock().now()
        }
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Some(dir) = std::env::var_os(CHILD_DIR_ENV).map(PathBuf::from) else {
            return;
        };
        let dies = DiesInTheWindow {
            reads: AtomicU32::new(0),
            out: PathBuf::from(std::env::var_os(CHILD_OUT_ENV).unwrap()),
            dir: dir.clone(),
        };
        let _ = Store::open_with_registry(&dir, &policy(2), &Registry::shipped(), &dies);
    }

    #[test]
    fn a_migration_that_dies_leaves_a_workspace_the_next_open_migrates() {
        let tmp = TempDir::new();
        let dir = older_workspace(&tmp);
        let out = tmp.path("held");
        let mut child = {
            let _starting = SPAWN.write().unwrap_or_else(PoisonError::into_inner);
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "migration_exclusion::child_process",
                    "--nocapture",
                ])
                .env(CHILD_DIR_ENV, &dir)
                .env(CHILD_OUT_ENV, &out)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let deadline = Instant::now() + WAIT;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                panic!("the child did not exit in time");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!status.success(), "the child did not die");
        assert_eq!(
            fs::read_to_string(&out).unwrap(),
            "exclusive",
            "the child did not die holding the workspace exclusively"
        );

        let (store, report) = Store::open(&dir, &policy(1)).unwrap();

        assert_migrated(&store, &report);
    }
}

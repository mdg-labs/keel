//! Tree moves to a node the tree did not create (ARCHITECTURE.md section 4.1): such a move can
//! make a node's meta map hold itself, which the library follows without end. An import refuses
//! it before anything is logged, and a log that holds one already is refused by everything that
//! would follow it. Every call that could hang runs under a time limit.
//!
//! Every test works in a temporary directory it creates and removes.

mod common;

mod looping_moves {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::time::Duration;

    use keel_core::{
        BackupOptions, Command, Core, KeelError, NodeId, NodeKind, Place, ValidationError, Version,
    };
    use keel_domain::Timestamp;
    use keel_store::test_support::{ForeignEdit, foreign_update};
    use keel_store::{PeerPolicy, Store, StoreError};

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, created_item,
        get_item, make, project_id, retitle,
    };

    /// Runs `work`, and ends the test process when it does not return in time: what hangs here
    /// takes memory without bound, so it must not go on behind a failed test.
    fn within<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = sender.send(work());
        });
        match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(done) => done,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::panic::resume_unwind(worker.join().unwrap_err())
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                eprintln!("the call did not return within the time limit");
                std::process::exit(101);
            }
        }
    }

    /// A workspace with one project and one task.
    fn workspace() -> (TempDir, PathBuf, Core, NodeId) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let project = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, project, "Task");
        (tmp, dir, core, task)
    }

    fn full(core: &mut Core) -> Vec<u8> {
        core.export_updates_since(&Version::empty()).unwrap()
    }

    fn looping_update(core: &mut Core, node: NodeId) -> Vec<u8> {
        foreign_update(&full(core), 0xF00D, ForeignEdit::LoopingMove(node), None).unwrap()
    }

    /// The log segments of the workspace folder `dir`.
    fn segments(dir: &Path) -> Vec<PathBuf> {
        files(&dir.join("doc"))
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| path.extension().is_some_and(|extension| extension == "seg"))
            .collect()
    }

    /// CRC-32 (IEEE) of `parts`, as a log record carries it.
    fn crc32(parts: &[&[u8]]) -> u32 {
        !parts.iter().copied().flatten().fold(!0, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
            })
        })
    }

    /// Appends `blob` to the log segment `segment` as one record, with no check of what it holds:
    /// what a build without the rule leaves behind.
    fn append(segment: &Path, blob: &[u8]) {
        let len = u32::try_from(blob.len()).unwrap().to_le_bytes();
        let mut bytes = fs::read(segment).unwrap();
        bytes.extend_from_slice(&len);
        bytes.extend_from_slice(&crc32(&[&len, blob]).to_le_bytes());
        bytes.extend_from_slice(blob);
        fs::write(segment, bytes).unwrap();
    }

    /// A segment of a second process of the workspace, which holds one command of its own.
    fn second_writer(dir: &Path, task: NodeId) -> PathBuf {
        let before = segments(dir);
        let mut other = Core::open(dir, config(1, 300)).unwrap();
        other
            .execute(&author(1), retitle(task, "From the other process"))
            .unwrap();
        drop(other);
        let mut new = segments(dir);
        new.retain(|segment| !before.contains(segment));
        assert_eq!(new.len(), 1, "{new:?}");
        new.remove(0)
    }

    fn refused_by_storage(error: &KeelError) {
        assert!(
            matches!(error, KeelError::Storage(why) if why.contains("did not create")),
            "{error:?}"
        );
    }

    /// Every file below `dir` with its bytes.
    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            } else if path.extension().is_none_or(|extension| extension != "lock") {
                found.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn an_import_refuses_a_move_that_puts_a_node_into_its_own_meta_map() {
        within(|| {
            let (_tmp, dir, mut core, task) = workspace();
            let blob = looping_update(&mut core, task);
            let logged = files(&dir.join("doc"));

            // The refusal of the update check, made before anything is taken in.
            assert_eq!(
                core.import_updates(&blob).unwrap_err(),
                KeelError::Validation(ValidationError::InvalidUpdates(
                    "it moves a node in a tree that did not create it".to_owned()
                ))
            );
            assert_eq!(files(&dir.join("doc")), logged);

            core.execute(&author(1), retitle(task, "Renamed")).unwrap();
            drop(core);
            let core = Core::open(&dir, config(1, 900)).unwrap();
            assert_eq!(get_item(&core, task, false).unwrap().node.title, "Renamed");
            assert!(core.index_is_current());
            assert_eq!(
                core.index_dump().unwrap().unwrap(),
                core.rebuilt_index_dump().unwrap()
            );
        });
    }

    #[test]
    fn a_log_that_holds_a_looping_move_is_refused_by_the_open() {
        within(|| {
            let (_tmp, dir, mut core, task) = workspace();
            let blob = looping_update(&mut core, task);
            drop(core);
            let segment = segments(&dir).pop().unwrap();
            append(&segment, &blob);
            let left = files(&dir.join("doc"));

            for seed in [900, 901] {
                let error = Core::open(&dir, config(1, seed)).err().unwrap();
                refused_by_storage(&error);
            }
            assert_eq!(files(&dir.join("doc")), left);

            // Also where a damaged newer snapshot would make the open a read-only one.
            fs::write(dir.join("doc").join("snapshot-999.bin"), b"damaged").unwrap();
            refused_by_storage(&Core::open(&dir, config(1, 902)).err().unwrap());
        });
    }

    #[test]
    fn a_running_core_refuses_a_looping_move_another_process_logged() {
        within(|| {
            let (_tmp, dir, mut core, task) = workspace();
            let theirs = second_writer(&dir, task);
            core.take_in_local_changes().unwrap();
            append(&theirs, &looping_update(&mut core, task));

            refused_by_storage(&core.take_in_local_changes().unwrap_err());
            core.take_in_local_changes().unwrap_err();
        });
    }

    #[test]
    fn a_looping_move_in_a_log_is_neither_backed_up_nor_compacted() {
        within(|| {
            let (tmp, dir, mut core, task) = workspace();
            let theirs = second_writer(&dir, task);
            core.take_in_local_changes().unwrap();
            let blob = looping_update(&mut core, task);

            append(&theirs, &blob);
            let dest = tmp.path("home.keelbackup");
            let options = BackupOptions {
                replace: false,
                document_only: false,
            };
            refused_by_storage(&core.backup(&dest, options).unwrap_err());
            assert!(!dest.exists());
            drop(core);

            // A store that had the folder open before the record was logged.
            let kept = fs::read(&theirs).unwrap();
            let clean = &kept[..kept.len() - blob.len() - 8];
            fs::write(&theirs, clean).unwrap();
            let mut store = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap().0;
            fs::write(&theirs, &kept).unwrap();
            let snapshots = || {
                let mut found = files(&dir.join("doc"));
                found.retain(|(path, _)| path.extension().is_some_and(|ext| ext == "bin"));
                found
            };
            let before = snapshots();
            let error = store.compact().unwrap_err();
            assert!(matches!(error, StoreError::Malformed { .. }), "{error:?}");
            assert_eq!(snapshots(), before);
            assert_eq!(fs::read(&theirs).unwrap(), kept);
            assert!(!store.is_usable());
            let at = Timestamp::from_millis(1_760_000_000_000);
            store
                .write_backup(&dest, at, keel_store::BackupOptions::default())
                .unwrap_err();
            assert!(!dest.exists());
        });
    }

    #[test]
    fn an_import_that_brings_a_waiting_looping_move_into_effect_is_rejected() {
        within(|| {
            let (tmp, dir, mut core, task) = workspace();
            let before = full(&mut core);
            let missing =
                foreign_update(&before, 0xBEEF, ForeignEdit::UnknownKey(task), None).unwrap();
            drop(core);
            // The move builds on a change the workspace does not have, so in its log it waits.
            let ahead = tmp.path("ahead");
            copy_dir(&dir, &ahead);
            let mut ahead = Core::open(&ahead, config(2, 300)).unwrap();
            ahead.import_updates(&missing).unwrap();
            let waiting = looping_update(&mut ahead, task);
            append(&segments(&dir).pop().unwrap(), &waiting);

            let mut core = Core::open(&dir, config(1, 900)).unwrap();
            for _ in 0..2 {
                let error = core.import_updates(&missing).unwrap_err();
                assert!(
                    matches!(
                        &error,
                        KeelError::Validation(ValidationError::InvalidUpdates(why))
                            if why.contains("did not create")
                    ),
                    "{error:?}"
                );
                core.execute(&author(1), retitle(task, "Still works"))
                    .unwrap();
            }
            drop(core);
            let core = Core::open(&dir, config(1, 901)).unwrap();
            assert_eq!(
                get_item(&core, task, false).unwrap().node.title,
                "Still works"
            );
        });
    }

    #[test]
    fn concurrent_moves_within_the_tree_are_taken_in_and_open_again() {
        within(|| {
            let (tmp, dir, mut core, task) = workspace();
            let project = project_id(&core, "KEEL");
            let first = make(&mut core, NodeKind::Epic, project, "First");
            let second = make(&mut core, NodeKind::Epic, project, "Second");
            drop(core);
            let replica_dir = tmp.path("replica");
            copy_dir(&dir, &replica_dir);
            let mut core = Core::open(&dir, config(1, 900)).unwrap();
            let mut replica = Core::open(&replica_dir, config(2, 901)).unwrap();
            let move_to = |id, new_parent| Command::MoveItem {
                id,
                new_parent,
                place: Place::Last,
            };
            // Each moves a node the other also moves, and the replica one it made itself.
            core.execute(&author(1), move_to(task, first)).unwrap();
            replica.execute(&author(2), move_to(task, second)).unwrap();
            let created = replica
                .execute(&author(2), create_item(NodeKind::Task, project, "Own"))
                .unwrap();
            let own = created_item(&created);
            replica.execute(&author(2), move_to(own, first)).unwrap();

            let exchange = |from: &mut Core, to: &mut Core| {
                let since = to.version().unwrap();
                let blob = from.export_updates_since(&since).unwrap();
                to.import_updates(&blob).unwrap();
            };
            exchange(&mut core, &mut replica);
            exchange(&mut replica, &mut core);
            // And one of a node the mover knows only from the other replica.
            core.execute(&author(1), move_to(own, second)).unwrap();
            exchange(&mut core, &mut replica);

            let parents =
                |core: &Core| [task, own].map(|id| get_item(core, id, false).unwrap().parent);
            assert_eq!(parents(&core), parents(&replica));
            drop((core, replica));
            for (dir, seed) in [(&dir, 902), (&replica_dir, 903)] {
                let core = Core::open(dir, config(1, seed)).unwrap();
                assert_eq!(parents(&core)[1], second);
                assert!(core.index_is_current());
            }
        });
    }
}

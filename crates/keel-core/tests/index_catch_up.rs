//! The index is caught up from the version it records, not rebuilt: after an import, at open and
//! after a compaction; a file another process already brought current is used as it is, one a
//! process is behind is left alone, and a catch-up that cannot be done safely falls back to a
//! rebuild. The processes of one workspace that have one index schema
//! share one index file.
//!
//! Every test works in a temporary directory it creates and removes. Two cores opened on one
//! folder stand for two processes of one workspace: each has its own document, peer and handle
//! on the file, and they exchange changes with `export_updates_since` and `import_updates`.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod index_catch_up {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use keel_core::index_file_name;
    use keel_core::{
        ChangedEntity, Command, CompactionPolicy, Core, ItemQuery, KeelError, NodeId, NodeKind,
        Patch, Query, QueryResult, Version, ViewId,
    };
    use keel_index::Index;
    use keel_store::test_support::{ForeignEdit, foreign_update};
    use keel_store::{PeerPolicy, Store};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    use crate::common::{
        TempDir, author, child_ids, children, config, copy_dir, create, create_item,
        create_project, created_item, make, project_id, projects, retitle,
    };
    use crate::support::generator::{command, key, seed, world};

    // ---- helpers -------------------------------------------------------------------------

    type Files = BTreeMap<String, Vec<u8>>;

    fn run(core: &mut Core, command: Command) {
        core.execute(&author(1), command).unwrap();
    }

    /// Asserts that the index of `core` is current and holds what a rebuild from the document
    /// would hold, table by table.
    fn assert_equals_rebuild(core: &Core, context: &str) {
        assert!(
            core.index_is_current(),
            "{context}: the index is not current"
        );
        let held = core.index_dump().unwrap().expect("a current index");
        assert_eq!(held, core.rebuilt_index_dump().unwrap(), "{context}");
    }

    /// The bytes of the index file and its write-ahead log: what a write to the index changes
    /// (the shared-memory file changes with every reader, so it is left out, and so is a log
    /// without a frame, which opening the file leaves behind).
    fn index_files(dir: &Path) -> Files {
        let index = index_file_name();
        [index.clone(), format!("{index}-wal")]
            .into_iter()
            .filter_map(|name| {
                let path = dir.join(&name);
                match fs::read(&path) {
                    Ok(bytes) if bytes.is_empty() => None,
                    Ok(bytes) => Some((name, bytes)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => panic!("{} cannot be read: {error}", path.display()),
                }
            })
            .collect()
    }

    /// A version as a client reads it: the lower-case hex of its bytes.
    fn hex_of(version: &Version) -> String {
        serde_json::to_value(version)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The document version the index file in `dir` records as hex, read while no core holds the
    /// file.
    fn recorded_version(dir: &Path) -> Option<String> {
        let (index, _) = Index::open(&dir.join(index_file_name()), &[]).unwrap();
        let bytes = index.doc_version().unwrap()?;
        Some(bytes.iter().fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        }))
    }

    /// Takes what `from` holds and `to` lacks into `to`.
    fn ship(from: &mut Core, to: &mut Core) {
        let blob = from.export_updates_since(&to.version().unwrap()).unwrap();
        to.import_updates(&blob).unwrap();
    }

    fn make_as(core: &mut Core, person: u32, parent: NodeId, title: &str) -> NodeId {
        let done = core
            .execute(&author(person), create_item(NodeKind::Task, parent, title))
            .unwrap();
        created_item(&done)
    }

    fn titles(core: &Core, parent: NodeId) -> Vec<String> {
        children(core, parent, false)
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    /// A workspace with the project `KEEL`, closed again, and the ID of the project.
    fn workspace(dir: &Path) -> NodeId {
        let mut core = create(dir);
        run(&mut core, create_project("Keel", "KEEL"));
        project_id(&core, "KEEL")
    }

    fn id<T: std::str::FromStr>(n: u32) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap()
    }

    // ---- an import ---------------------------------------------------------------------------

    #[test]
    fn an_import_catches_the_index_up_without_rebuilding_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut origin = Core::open(&dir, config(1, 500)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 501)).unwrap();

        make_as(&mut origin, 1, keel, "First");
        ship(&mut origin, &mut replica);
        make_as(&mut replica, 2, keel, "Second");
        ship(&mut replica, &mut origin);
        let rebuilds = (origin.index_rebuilds(), replica.index_rebuilds());

        // One change each way, touching a bounded number of entities.
        let third = make_as(&mut origin, 1, keel, "Third");
        run(&mut origin, retitle(third, "Third, renamed"));
        run(
            &mut origin,
            Command::SetDescription {
                id: third,
                text: "found by search".to_owned(),
            },
        );
        ship(&mut origin, &mut replica);
        assert_eq!(
            replica.index_rebuilds(),
            rebuilds.1,
            "caught up, not rebuilt"
        );
        assert_eq!(
            titles(&replica, keel),
            ["First", "Second", "Third, renamed"]
        );
        assert_equals_rebuild(&replica, "after the first import");
        let rows = &replica.index_dump().unwrap().unwrap()["nodes_fts"];
        assert!(rows.iter().any(|row| row.contains("found by search")));

        replica
            .execute(&author(2), Command::DeleteItem { id: third })
            .unwrap();
        ship(&mut replica, &mut origin);
        assert_eq!(origin.index_rebuilds(), rebuilds.0);
        assert_equals_rebuild(&origin, "after the second import");
        assert_eq!(titles(&origin, keel), ["First", "Second"]);
    }

    // ---- an open and a compaction ----------------------------------------------------------

    #[test]
    fn open_catches_up_a_file_that_lags_by_commits_of_the_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let index_file = dir.join(index_file_name());
        let early = tmp.path("early.sqlite");

        let mut core = Core::open(&dir, config(1, 600)).unwrap();
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        fs::copy(&index_file, &early).unwrap();
        let mut core = Core::open(&dir, config(1, 602)).unwrap();
        make(&mut core, NodeKind::Task, keel, "Two");
        make(&mut core, NodeKind::Task, keel, "Three");
        drop(core);

        fs::copy(&early, &index_file).unwrap();
        let core = Core::open(&dir, config(1, 601)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two", "Three"]);
        assert_eq!(core.index_rebuilds(), 0, "caught up, not rebuilt");
        assert_equals_rebuild(&core, "lagging index");
    }

    #[test]
    fn an_index_that_records_the_documents_version_is_used_as_it_is_at_open() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 610)).unwrap();
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let before = index_files(&dir);
        let core = Core::open(&dir, config(1, 611)).unwrap();
        assert_eq!(core.index_rebuilds(), 0);
        assert_equals_rebuild(&core, "reopened");
        assert_eq!(index_files(&dir), before, "nothing was written");
    }

    #[test]
    fn a_compaction_that_takes_in_other_processes_changes_catches_the_index_up() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut a = Core::open(&dir, config(1, 700).with_compaction(policy)).unwrap();
        let mut b = Core::open(&dir, config(2, 701)).unwrap();
        make_as(&mut b, 2, keel, "B1");
        // The second commit of the process that then ends is not indexed: the file records the
        // version after B1, which is one the document of A will hold once it has compacted.
        b.fail_next_index_update();
        make_as(&mut b, 2, keel, "B2");
        drop(b);
        assert_eq!(titles(&a, keel), Vec::<String>::new());

        // An import that brings nothing new ends in a compaction, which takes in what B wrote.
        let blob = a.export_updates_since(&Version::empty()).unwrap();
        let before = a.index_rebuilds();
        assert!(!a.import_updates(&blob).unwrap().changed);
        assert_eq!(
            titles(&a, keel),
            ["B1", "B2"],
            "the compaction took them in"
        );
        assert_eq!(a.index_rebuilds(), before, "caught up, not rebuilt");
        assert_equals_rebuild(&a, "after the compaction");
    }

    // ---- processes that share the file --------------------------------------------------------

    #[test]
    fn a_file_another_process_brought_to_this_ones_version_is_used_as_it_is() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 800)).unwrap();
        let mut b = Core::open(&dir, config(1, 801)).unwrap();
        make(&mut a, NodeKind::Task, keel, "From A");
        // B holds a handle from before and has not seen A's commit: the file is ahead of it.
        assert!(!b.index_is_current());
        let before = (index_files(&dir), b.index_rebuilds());
        ship(&mut a, &mut b);
        assert!(b.index_is_current());
        assert_eq!(b.index_rebuilds(), before.1);
        assert_eq!(index_files(&dir), before.0, "no row was written");
        assert_equals_rebuild(&b, "after taking in what the file holds");
    }

    #[test]
    fn two_cores_that_take_in_each_others_changes_never_rebuild_in_full_again() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 810)).unwrap();
        let mut b = Core::open(&dir, config(2, 811)).unwrap();

        make_as(&mut a, 1, keel, "A0");
        ship(&mut a, &mut b);
        make_as(&mut b, 2, keel, "B0");
        ship(&mut b, &mut a);
        let rebuilds = (a.index_rebuilds(), b.index_rebuilds());

        for round in 0..6 {
            let from_a = make_as(&mut a, 1, keel, &format!("A{}", round + 1));
            run(&mut a, retitle(from_a, &format!("A{} again", round + 1)));
            ship(&mut a, &mut b);
            assert_equals_rebuild(&b, &format!("b, round {round}, after taking in a"));
            make_as(&mut b, 2, keel, &format!("B{}", round + 1));
            ship(&mut b, &mut a);
            assert_equals_rebuild(&a, &format!("a, round {round}, after taking in b"));
        }
        assert_eq!((a.index_rebuilds(), b.index_rebuilds()), rebuilds);
        assert_eq!(titles(&a, keel), titles(&b, keel));
        assert_eq!(child_ids(&a, keel).len(), 14);
        assert_eq!(a.index_dump().unwrap(), b.index_dump().unwrap());
    }

    #[test]
    fn a_file_brought_current_between_a_commit_and_its_index_update_is_not_written_again() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 820)).unwrap();
        make(&mut a, NodeKind::Task, keel, "Warm");

        // The commit is durable; before A updates the index, another process opens the
        // workspace, which holds the commit, and brings the file to that version.
        let other: Arc<Mutex<Vec<Core>>> = Arc::new(Mutex::new(Vec::new()));
        let seen: Arc<Mutex<Option<Files>>> = Arc::new(Mutex::new(None));
        let fired = Arc::new(AtomicBool::new(false));
        a.set_after_commit_hook({
            let (dir, other, seen, fired) =
                (dir.clone(), other.clone(), seen.clone(), fired.clone());
            move || {
                if fired.swap(true, Ordering::SeqCst) {
                    return;
                }
                let process = Core::open(&dir, config(3, 821)).unwrap();
                assert!(process.index_is_current());
                *seen.lock().unwrap() = Some(index_files(&dir));
                other.lock().unwrap().push(process);
            }
        });
        let before = a.index_rebuilds();
        make(&mut a, NodeKind::Task, keel, "Raced");
        assert!(fired.load(Ordering::SeqCst));
        assert_eq!(a.index_rebuilds(), before);
        assert_eq!(
            Some(index_files(&dir)),
            seen.lock().unwrap().take(),
            "A wrote nothing to a file that already recorded its version"
        );
        assert_equals_rebuild(&a, "after the race");
        assert_equals_rebuild(&other.lock().unwrap()[0], "the other process");
    }

    #[test]
    fn a_process_behind_the_file_leaves_it_alone_until_it_has_taken_in_what_it_holds() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 830)).unwrap();
        let mut b = Core::open(&dir, config(2, 831)).unwrap();
        make_as(&mut a, 1, keel, "A0");
        ship(&mut a, &mut b);
        make_as(&mut b, 2, keel, "B0");
        ship(&mut b, &mut a);
        make_as(&mut a, 1, keel, "From A");
        let written = index_files(&dir);
        assert!(a.index_is_current());

        // B is behind: a command that changes nothing, and a query, do not write to the file or
        // set it back to B's older version.
        let first = child_ids(&b, keel)[0];
        let done = b
            .execute(
                &author(2),
                Command::UpdateItem {
                    id: first,
                    title: None,
                    start_date: Patch::Keep,
                    due_date: Patch::Keep,
                    priority: Patch::Keep,
                },
            )
            .unwrap();
        assert!(done.change.is_none(), "it changed nothing");
        assert_eq!(titles(&b, keel), ["A0", "B0"], "answered from its document");
        assert_eq!(index_files(&dir), written);
        assert!(a.index_is_current(), "the file is still A's");
        assert!(!b.index_is_current());

        // Once B has taken in the changes, the file is used as it is.
        let rebuilds = b.index_rebuilds();
        ship(&mut a, &mut b);
        assert!(b.index_is_current());
        assert_eq!(b.index_rebuilds(), rebuilds);
        assert_eq!(index_files(&dir), written);
        assert_equals_rebuild(&b, "after taking in A's change");
    }

    #[test]
    fn a_document_that_moved_but_is_still_behind_the_file_does_not_write_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 860)).unwrap();
        let mut b = Core::open(&dir, config(2, 861)).unwrap();
        make_as(&mut a, 1, keel, "A0");
        ship(&mut a, &mut b);
        assert!(b.index_is_current());

        // A makes two commits, so the file records the version after both. B takes in the first
        // only: its document moves, and is still behind the file.
        make_as(&mut a, 1, keel, "A1");
        let first = a.export_updates_since(&b.version().unwrap()).unwrap();
        make_as(&mut a, 1, keel, "A2");
        let written = index_files(&dir);
        let rebuilds = b.index_rebuilds();
        assert!(b.import_updates(&first).unwrap().changed);
        assert_eq!(titles(&b, keel), ["A0", "A1"], "answered from its document");
        assert_eq!(b.index_rebuilds(), rebuilds, "no rebuild");
        assert_eq!(index_files(&dir), written, "the file was not written");
        assert!(!b.index_is_current());
        assert!(a.index_is_current(), "the file is still A's");

        // Taking in the second brings B to the version the file records: used as it is.
        ship(&mut a, &mut b);
        assert!(b.index_is_current());
        assert_eq!(b.index_rebuilds(), rebuilds);
        assert_eq!(index_files(&dir), written);
        assert_equals_rebuild(&b, "after taking in the rest");
    }

    /// Lets `other` take in `blob` and then make a commit of its own, from inside `core`'s write
    /// to the index (once), and returns what the files held right after, which is what `core`
    /// finds when it writes.
    fn move_file_forward_on_first_write(
        core: &mut Core,
        dir: &Path,
        other: Core,
        blob: Option<Vec<u8>>,
        parent: NodeId,
    ) -> (Arc<Mutex<Core>>, Arc<Mutex<Option<Files>>>) {
        let other = Arc::new(Mutex::new(other));
        let seen: Arc<Mutex<Option<Files>>> = Arc::new(Mutex::new(None));
        let fired = Arc::new(AtomicBool::new(false));
        core.set_index_before_write_hook({
            let (dir, other, seen, fired) =
                (dir.to_owned(), other.clone(), seen.clone(), fired.clone());
            move || {
                if fired.swap(true, Ordering::SeqCst) {
                    return;
                }
                let mut other = other.lock().unwrap();
                if let Some(blob) = &blob {
                    other.import_updates(blob).unwrap();
                }
                make_as(&mut other, 2, parent, "Moved the file forward");
                assert!(other.index_is_current());
                *seen.lock().unwrap() = Some(index_files(&dir));
            }
        });
        (other, seen)
    }

    /// A replica in a folder of its own that made a change, as the blob the cores of `dir` have
    /// not seen yet.
    fn blob_from_a_replica(tmp: &TempDir, dir: &Path, keel: NodeId, since: &Version) -> Vec<u8> {
        let replica_dir = tmp.path("replica");
        copy_dir(dir, &replica_dir);
        let mut replica = Core::open(&replica_dir, config(4, 891)).unwrap();
        make_as(&mut replica, 4, keel, "From the replica");
        replica.export_updates_since(since).unwrap()
    }

    #[test]
    fn a_catch_up_planned_on_a_file_that_moved_forward_is_not_written() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 870)).unwrap();
        let other = Core::open(&dir, config(2, 871)).unwrap();
        let blob = blob_from_a_replica(&tmp, &dir, keel, &a.version().unwrap());

        // A decides to catch the file up to the state after the blob. Before it writes, another
        // process takes in the same blob and then makes a commit, so the file records a version
        // A's document has not reached.
        let (other, seen) =
            move_file_forward_on_first_write(&mut a, &dir, other, Some(blob.clone()), keel);
        let rebuilds = a.index_rebuilds();
        assert!(a.import_updates(&blob).unwrap().changed);
        let seen = seen.lock().unwrap().take().expect("the hook ran");
        assert_eq!(index_files(&dir), seen, "A did not write to the file");
        assert_eq!(a.index_rebuilds(), rebuilds);
        assert!(!a.index_is_current());
        assert!(other.lock().unwrap().index_is_current());
        assert_eq!(
            titles(&a, keel),
            ["From the replica"],
            "answered from its document"
        );

        // Taking in what the file holds makes it A's, with nothing written.
        ship(&mut other.lock().unwrap(), &mut a);
        assert!(a.index_is_current());
        assert_eq!(a.index_rebuilds(), rebuilds);
        assert_eq!(index_files(&dir), seen);
        assert_equals_rebuild(&a, "after taking in what the file holds");
    }

    #[test]
    fn a_rebuild_planned_on_a_file_that_moved_forward_is_not_written() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 880)).unwrap();
        make_as(&mut a, 1, keel, "A0");
        let other = Core::open(&dir, config(2, 881)).unwrap();
        // Changes history cannot place: the index is rebuilt for them, not caught up.
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(&full, 0xF00D_0004, ForeignEdit::UnknownRootMap, None).unwrap();

        let (other, seen) =
            move_file_forward_on_first_write(&mut a, &dir, other, Some(blob.clone()), keel);
        let rebuilds = (a.index_rebuilds(), other.lock().unwrap().index_rebuilds());
        assert!(a.import_updates(&blob).unwrap().changed);
        let seen = seen.lock().unwrap().take().expect("the hook ran");
        assert_eq!(index_files(&dir), seen, "A did not write to the file");
        assert_eq!(
            a.index_rebuilds(),
            rebuilds.0,
            "a refused rebuild is not one"
        );
        assert_eq!(
            other.lock().unwrap().index_rebuilds(),
            rebuilds.1 + 1,
            "the other process rebuilt for the same changes"
        );
        assert!(!a.index_is_current());
        assert!(other.lock().unwrap().index_is_current());
        assert_eq!(titles(&a, keel), ["A0"], "answered from its document");

        ship(&mut other.lock().unwrap(), &mut a);
        assert!(a.index_is_current());
        assert_eq!(index_files(&dir), seen);
    }

    #[test]
    fn an_update_after_a_command_on_a_file_that_moved_forward_is_not_written() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 890)).unwrap();
        make_as(&mut a, 1, keel, "Warm");
        assert!(a.index_is_current());

        // After the commit of A is durable and A has checked that the file records its previous
        // version, a process that holds the commit brings the file past it.
        let other: Arc<Mutex<Vec<Core>>> = Arc::new(Mutex::new(Vec::new()));
        let seen: Arc<Mutex<Option<Files>>> = Arc::new(Mutex::new(None));
        let fired = Arc::new(AtomicBool::new(false));
        a.set_index_before_write_hook({
            let (dir, other, seen, fired) =
                (dir.clone(), other.clone(), seen.clone(), fired.clone());
            move || {
                if fired.swap(true, Ordering::SeqCst) {
                    return;
                }
                let mut process = Core::open(&dir, config(3, 892)).unwrap();
                make_as(&mut process, 3, keel, "Past it");
                assert!(process.index_is_current());
                *seen.lock().unwrap() = Some(index_files(&dir));
                other.lock().unwrap().push(process);
            }
        });
        let rebuilds = a.index_rebuilds();
        make_as(&mut a, 1, keel, "Raced");
        assert!(fired.load(Ordering::SeqCst));
        let seen = seen.lock().unwrap().take().unwrap();
        assert_eq!(index_files(&dir), seen, "A did not write to the file");
        assert_eq!(a.index_rebuilds(), rebuilds);
        assert!(!a.index_is_current());
        assert!(other.lock().unwrap()[0].index_is_current());
        assert_eq!(titles(&a, keel), ["Warm", "Raced"]);

        ship(&mut other.lock().unwrap()[0], &mut a);
        assert!(a.index_is_current());
        assert_eq!(index_files(&dir), seen);
        assert_equals_rebuild(&a, "after taking in what the file holds");
    }

    #[test]
    fn the_first_commit_of_a_peer_is_caught_up_not_rebuilt() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 840)).unwrap();
        let mut b = Core::open(&dir, config(2, 841)).unwrap();
        make_as(&mut a, 1, keel, "A0");
        ship(&mut a, &mut b);
        let rebuilds = (a.index_rebuilds(), b.index_rebuilds());

        // The first commit of B writes B's own row in the `peers` map, which history leaves out.
        // B's index update fails, so the file is still at the version before the commit and A
        // is the one that brings it current.
        b.fail_next_index_update();
        make_as(&mut b, 2, keel, "B0");
        ship(&mut b, &mut a);
        assert_eq!((a.index_rebuilds(), b.index_rebuilds()), rebuilds);
        assert_equals_rebuild(&a, "after the first commit of a peer");
    }

    // ---- what falls back to a rebuild ----------------------------------------------------------

    #[test]
    fn a_new_peer_rebuilds_an_index_that_holds_history_of_commits_without_metadata() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut a = Core::open(&dir, config(1, 850)).unwrap();
        make_as(&mut a, 1, keel, "A0");
        // The index now holds rows of a commit that names no author, which the `peers` map is
        // asked about.
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(&full, 0xF00D_0003, ForeignEdit::UnknownKey(keel), None).unwrap();
        assert!(a.import_updates(&blob).unwrap().changed);
        let rows = &a.index_dump().unwrap().unwrap()["history"];
        assert!(rows.iter().any(|row| row.contains("'unknown'")));

        let mut b = Core::open(&dir, config(2, 851)).unwrap();
        b.fail_next_index_update();
        make_as(&mut b, 2, keel, "B0");
        let rebuilds = a.index_rebuilds();
        ship(&mut b, &mut a);
        assert_eq!(
            a.index_rebuilds(),
            rebuilds + 1,
            "B's row may change theirs"
        );
        assert_equals_rebuild(&a, "after the rebuild");
    }

    #[test]
    fn a_catch_up_that_fails_falls_back_to_a_rebuild() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 900)).unwrap();
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let (store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
        let early = store.doc().version().unwrap().to_bytes();
        drop(store);
        let mut core = Core::open(&dir, config(1, 902)).unwrap();
        make(&mut core, NodeKind::Task, keel, "Two");
        drop(core);

        // A file that holds the rows of the later state and says it holds the earlier one: the
        // catch-up would write the history rows of the second commit again, which fails.
        let (store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
        let (mut index, _) = Index::open(&dir.join(index_file_name()), &early).unwrap();
        index.rebuild_from(store.doc(), &early).unwrap();
        drop(index);
        drop(store);

        let core = Core::open(&dir, config(1, 901)).unwrap();
        assert_eq!(core.index_rebuilds(), 1, "the catch-up failed and rebuilt");
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "after the fallback");
    }

    #[test]
    fn a_file_that_records_a_version_the_document_does_not_hold_is_rebuilt() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 910)).unwrap();
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let other = tmp.path("other");
        let mut elsewhere = create(&other);
        run(&mut elsewhere, create_project("Else", "ELSE"));
        drop(elsewhere);
        fs::copy(other.join(index_file_name()), dir.join(index_file_name())).unwrap();
        let _ = fs::remove_file(dir.join(format!("{}-wal", index_file_name())));

        let core = Core::open(&dir, config(1, 911)).unwrap();
        assert_eq!(core.index_rebuilds(), 1);
        assert_eq!(titles(&core, keel), ["One"]);
        assert_equals_rebuild(&core, "foreign file");
    }

    #[test]
    fn an_import_of_changes_history_cannot_place_rebuilds_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 920)).unwrap();
        make(&mut core, NodeKind::Task, keel, "One");
        let rebuilds = core.index_rebuilds();
        let full = core.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(&full, 0xF00D_0001, ForeignEdit::UnknownRootMap, None).unwrap();
        assert!(core.import_updates(&blob).unwrap().changed);
        assert_eq!(core.index_rebuilds(), rebuilds + 1);
        assert_equals_rebuild(&core, "after a change history cannot place");

        // A key no entity defines is placed, under the node.
        let full = core.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(&full, 0xF00D_0002, ForeignEdit::UnknownKey(keel), None).unwrap();
        assert!(core.import_updates(&blob).unwrap().changed);
        assert_eq!(core.index_rebuilds(), rebuilds + 1, "caught up");
        assert_equals_rebuild(&core, "after a key no entity defines");
    }

    // ---- state a record does not name ----------------------------------------------------------

    /// The titles of the items `Query::Items` lists, in the order it lists them.
    fn listed(core: &Core) -> Vec<String> {
        match core.query(&Query::Items(ItemQuery::default())).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node.title).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    /// An epic with a task below it, in the project `keel`.
    fn epic_with_task(core: &mut Core, keel: NodeId) -> (NodeId, NodeId) {
        let done = core
            .execute(&author(1), create_item(NodeKind::Epic, keel, "The epic"))
            .unwrap();
        let epic = created_item(&done);
        (epic, make_as(core, 1, epic, "Below the epic"))
    }

    /// Deletes and restores `epic` in one commit: a commit that, taken on its own, changes
    /// nothing about the epic (and, once the document has seen such a commit before, names
    /// nothing of it in its history), but whose writes win against the writes of every commit
    /// concurrent with it that is not later.
    fn delete_and_restore_in_one_batch(core: &mut Core, epic: NodeId) {
        run(
            core,
            Command::Batch {
                commands: vec![
                    Command::DeleteItem { id: epic },
                    Command::RestoreItem { id: epic },
                ],
            },
        );
    }

    #[test]
    fn an_import_that_overrides_a_deletion_without_naming_the_node_rewrites_its_rows() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut origin = Core::open(&dir, config(1, 1_100)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 1_101)).unwrap();
        let (epic, task) = epic_with_task(&mut origin, keel);
        delete_and_restore_in_one_batch(&mut origin, epic);
        ship(&mut origin, &mut replica);

        // Concurrently: the replica deletes the epic (and so marks the task), the origin deletes
        // and restores it in one commit again, whose writes are the later ones.
        for round in 0..3 {
            run(&mut origin, retitle(task, &format!("Edit {round}")));
        }
        delete_and_restore_in_one_batch(&mut origin, epic);
        replica
            .execute(&author(2), Command::DeleteItem { id: epic })
            .unwrap();
        assert_equals_rebuild(&replica, "after the deletion");
        let rebuilds = replica.index_rebuilds();

        ship(&mut origin, &mut replica);
        assert_equals_rebuild(&replica, "after the import");
        assert_eq!(replica.index_rebuilds(), rebuilds, "caught up, not rebuilt");
        assert!(
            listed(&replica).contains(&"The epic".to_owned()),
            "the epic is live in the document: {:?}",
            listed(&replica)
        );
        assert_eq!(titles(&replica, epic), ["Edit 2"]);
    }

    /// Two processes of one workspace: the first makes an epic with a task and deletes and
    /// restores the epic in one commit, the second takes that in, and then, concurrently, the
    /// first does it again with later writes while the second deletes the epic. The second ends
    /// holding a deletion that the first's writes win against, and has not taken them in.
    fn processes_with_a_deletion_that_loses(dir: &Path, keel: NodeId) -> (Core, Core, NodeId) {
        let mut first = Core::open(dir, config(1, 1_300)).unwrap();
        let mut second = Core::open(dir, config(2, 1_301)).unwrap();
        let (epic, task) = epic_with_task(&mut first, keel);
        delete_and_restore_in_one_batch(&mut first, epic);
        second.take_in_local_changes().unwrap();
        for round in 0..3 {
            run(&mut first, retitle(task, &format!("Edit {round}")));
        }
        delete_and_restore_in_one_batch(&mut first, epic);
        second
            .execute(&author(2), Command::DeleteItem { id: epic })
            .unwrap();
        (first, second, epic)
    }

    #[test]
    fn taking_in_another_processes_commits_rewrites_a_node_they_override_without_naming() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let (first, mut second, epic) = processes_with_a_deletion_that_loses(&dir, keel);
        drop(first);
        assert!(!listed(&second).contains(&"The epic".to_owned()));
        let rebuilds = second.index_rebuilds();

        assert!(second.take_in_local_changes().unwrap().changed);
        assert_equals_rebuild(&second, "after taking in the other process");
        assert_eq!(second.index_rebuilds(), rebuilds, "caught up, not rebuilt");
        assert!(listed(&second).contains(&"The epic".to_owned()));
        assert_eq!(titles(&second, epic), ["Edit 2"]);
    }

    #[test]
    fn an_open_that_catches_up_rewrites_a_node_the_commits_it_takes_in_override_without_naming() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let (first, second, epic) = processes_with_a_deletion_that_loses(&dir, keel);
        drop((first, second));

        // The file records the version the second process left it at, with the epic deleted.
        let reopened = Core::open(&dir, config(3, 1_302)).unwrap();
        assert_eq!(reopened.index_rebuilds(), 0, "caught up, not rebuilt");
        assert_equals_rebuild(&reopened, "after the open");
        assert!(listed(&reopened).contains(&"The epic".to_owned()));
        assert_eq!(titles(&reopened, epic), ["Edit 2"]);
    }

    #[test]
    fn a_compaction_that_takes_in_commits_overriding_a_node_without_naming_it_rewrites_its_rows() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut first = Core::open(&dir, config(1, 1_310)).unwrap();
        let mut second = Core::open(&dir, config(2, 1_311).with_compaction(policy)).unwrap();
        let (epic, task) = epic_with_task(&mut first, keel);
        delete_and_restore_in_one_batch(&mut first, epic);
        second.take_in_local_changes().unwrap();
        for round in 0..3 {
            run(&mut first, retitle(task, &format!("Edit {round}")));
        }
        delete_and_restore_in_one_batch(&mut first, epic);
        // The first process ends, so that a compaction of the second can take in what it wrote.
        drop(first);

        let attempts = second.compaction_attempts();
        second
            .execute(&author(2), Command::DeleteItem { id: epic })
            .unwrap();
        assert!(
            second.compaction_attempts() > attempts,
            "the command ended in a compaction"
        );
        assert_equals_rebuild(&second, "after the compaction");
        assert!(listed(&second).contains(&"The epic".to_owned()));
        assert_eq!(titles(&second, epic), ["Edit 2"]);
    }

    /// Imports what a peer that is not part of the workspace wrote as `edit`, after reading all
    /// that `core` holds.
    fn import_foreign(core: &mut Core, peer: u64, edit: ForeignEdit) {
        let full = core.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(&full, peer, edit, None).unwrap();
        assert!(core.import_updates(&blob).unwrap().changed);
    }

    #[test]
    fn a_container_a_later_commit_replaces_takes_its_older_history_with_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let _keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 1_200)).unwrap();
        let view: ViewId = id(223);

        // Two peers each write a row of the same saved view, one container each. The second
        // replaces the first, which the document no longer holds anywhere, so a rebuild places
        // the commit that wrote it under no entity.
        import_foreign(&mut core, 0xF00D_0001, ForeignEdit::HalfView(view));
        assert_equals_rebuild(&core, "after the first row of the view");
        import_foreign(&mut core, 0xF00D_0002, ForeignEdit::HalfView(view));
        assert_equals_rebuild(&core, "after the second row of the view");
    }

    #[test]
    fn a_node_that_a_later_commit_gives_another_id_takes_its_older_history_with_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let mut core = Core::open(&dir, config(1, 1_210)).unwrap();
        let task = make_as(&mut core, 1, keel, "Task");
        run(&mut core, retitle(task, "Task, renamed"));
        let rebuilds = core.index_rebuilds();

        // A peer that is not part of the workspace sets nothing but the `id` of the task. A
        // record is placed by the ID its node holds now, so the task's older commits belong to
        // the new ID, and the old ID has no node.
        let other: NodeId = id(224);
        import_foreign(
            &mut core,
            0xF00D_0003,
            ForeignEdit::SetNodeId {
                node: task,
                to: other,
            },
        );
        assert_eq!(core.index_rebuilds(), rebuilds + 1, "the index was rebuilt");
        assert_equals_rebuild(&core, "after a node took another ID");
    }

    #[test]
    fn a_node_another_process_creates_does_not_rebuild_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let keel = workspace(&dir);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut origin = Core::open(&dir, config(1, 1_220)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 1_221)).unwrap();
        make_as(&mut origin, 1, keel, "Made elsewhere");
        let rebuilds = replica.index_rebuilds();
        ship(&mut origin, &mut replica);
        assert_eq!(replica.index_rebuilds(), rebuilds, "caught up");
        assert_equals_rebuild(&replica, "after a node another process created");
    }

    // ---- the property ------------------------------------------------------------------------

    /// Indexes that were behind the document and were brought current without a rebuild, by an
    /// import or at a reopen.
    static CATCH_UPS: AtomicU64 = AtomicU64::new(0);
    /// Reopens that found the file recording the version of the document and used it as it was:
    /// not a catch-up.
    static REUSED: AtomicU64 = AtomicU64::new(0);
    static REBUILDS: AtomicU64 = AtomicU64::new(0);
    static UNPLACED: AtomicU64 = AtomicU64::new(0);
    /// Key prefix changes the core accepted.
    static PREFIX_CHANGES: AtomicU64 = AtomicU64::new(0);

    const POLICY: CompactionPolicy = CompactionPolicy {
        max_records: 6,
        max_bytes: u64::MAX,
    };

    /// One step of a sequence: the byte that chooses what happens (a command, an import, a commit
    /// of a stranger, a reopen), the byte that chooses the replica, and the four selector bytes
    /// the generator reads a command from, drawn independently of the other two.
    type Op = [u8; 6];

    /// Two replicas of one workspace, each in a folder of its own.
    struct Pair {
        _tmp: TempDir,
        dirs: [PathBuf; 2],
        cores: [Option<Core>; 2],
        counters: [u32; 2],
        reopened: u64,
        foreign: u64,
    }

    impl Pair {
        fn start() -> Self {
            let tmp = TempDir::new();
            let first = tmp.path("one");
            let second = tmp.path("two");
            let mut core = create(&first);
            seed(&mut core);
            drop(core);
            copy_dir(&first, &second);
            let open = |dir: &Path, n: u32| {
                Core::open(dir, config(n, 1_000 + u64::from(n)).with_compaction(POLICY)).unwrap()
            };
            let cores = [Some(open(&first, 1)), Some(open(&second, 2))];
            Self {
                dirs: [first, second],
                _tmp: tmp,
                cores,
                counters: [1_000, 2_000],
                reopened: 0,
                foreign: 0,
            }
        }

        fn core(&mut self, at: usize) -> &mut Core {
            self.cores[at].as_mut().unwrap()
        }

        fn check(&self, what: &str) -> Result<(), TestCaseError> {
            for (at, core) in self.cores.iter().enumerate() {
                let core = core.as_ref().unwrap();
                prop_assert!(core.index_is_current(), "{}: replica {} is stale", what, at);
                prop_assert_eq!(
                    core.index_dump().unwrap().unwrap(),
                    core.rebuilt_index_dump().unwrap(),
                    "{}: replica {} differs from a rebuild",
                    what,
                    at
                );
            }
            Ok(())
        }

        /// Imports `blob` into replica `at` and tallies how its index was brought current.
        fn import(&mut self, at: usize, blob: &[u8], unplaced: bool) {
            let core = self.core(at);
            let rebuilds = core.index_rebuilds();
            if core.import_updates(blob).unwrap().changed {
                if core.index_rebuilds() == rebuilds {
                    CATCH_UPS.fetch_add(1, Ordering::Relaxed);
                } else {
                    REBUILDS.fetch_add(1, Ordering::Relaxed);
                    if unplaced {
                        UNPLACED.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }

        fn step(&mut self, at: usize, op: Op) -> Result<(), TestCaseError> {
            let other = 1 - at;
            let person = u32::try_from(at).unwrap() + 1;
            let [action, _, selector @ ..] = op;
            match action % 8 {
                0..=3 => {
                    let next = command(
                        &world(self.cores[at].as_ref().unwrap()),
                        &mut self.counters[at],
                        selector,
                    );
                    let Some(next) = next else {
                        return Ok(());
                    };
                    let prefix = matches!(next, Command::SetProjectKeyPrefix { .. });
                    match self.core(at).execute(&author(person), next) {
                        Ok(done) => {
                            if prefix && done.change.is_some() {
                                PREFIX_CHANGES.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Err(KeelError::Validation(_) | KeelError::NotFound { .. }) => {}
                        Err(error) => return Err(TestCaseError::fail(format!("{error}"))),
                    }
                }
                4 | 5 => {
                    let since = self.cores[at].as_ref().unwrap().version().unwrap();
                    let blob = self.core(other).export_updates_since(&since).unwrap();
                    self.import(at, &blob, false);
                }
                6 => {
                    // A commit of a peer that is not in the workspace, without metadata.
                    let node = world(self.cores[at].as_ref().unwrap())
                        .nodes
                        .first()
                        .map_or_else(|| id(1), |(node, _)| node.id);
                    self.foreign += 1;
                    let peer = 0xF00D_0000 + self.foreign;
                    let edit = match selector[1] % 5 {
                        0 => ForeignEdit::UnknownRootMap,
                        1 => ForeignEdit::MapInListUnderMeta,
                        2 => ForeignEdit::UnknownKey(node),
                        3 => ForeignEdit::HalfView(id::<ViewId>(u32::from(selector[2]))),
                        _ => ForeignEdit::DeepContainers(12),
                    };
                    let unplaced = !matches!(edit, ForeignEdit::UnknownKey(_));
                    let full = self
                        .core(at)
                        .export_updates_since(&Version::empty())
                        .unwrap();
                    let blob = foreign_update(&full, peer, edit, None).unwrap();
                    self.import(at, &blob, unplaced);
                }
                _ => {
                    // The process ends and starts again: the file is brought current at open.
                    self.reopened += 1;
                    let held = hex_of(&self.core(at).version().unwrap());
                    drop(self.cores[at].take());
                    let behind = recorded_version(&self.dirs[at]).as_deref() != Some(held.as_str());
                    let core = Core::open(
                        &self.dirs[at],
                        config(person, 5_000 + self.reopened).with_compaction(POLICY),
                    )
                    .unwrap();
                    if core.index_rebuilds() > 0 {
                        REBUILDS.fetch_add(1, Ordering::Relaxed);
                    } else if behind {
                        CATCH_UPS.fetch_add(1, Ordering::Relaxed);
                    } else {
                        REUSED.fetch_add(1, Ordering::Relaxed);
                    }
                    self.cores[at] = Some(core);
                }
            }
            Ok(())
        }
    }

    fn check_sequence(ops: &[Op]) -> Result<(), TestCaseError> {
        let mut pair = Pair::start();
        for (at, op) in ops.iter().enumerate() {
            let who = usize::from(op[1] % 2);
            pair.step(who, *op)?;
            pair.check(&format!("step {at} ({op:?}) by replica {who}"))?;
        }
        Ok(())
    }

    fn cases() -> u32 {
        match std::env::var("PROPTEST_CASES") {
            Err(std::env::VarError::NotPresent) => 64,
            Err(error) => panic!("PROPTEST_CASES: {error}"),
            Ok(text) => match text.trim().parse::<u32>() {
                Ok(count) if count > 0 => count,
                _ => panic!("PROPTEST_CASES must be a whole number above 0, not {text:?}"),
            },
        }
    }

    /// Two replicas run commands, exchange updates (concurrent edits, deletions of entities the
    /// other holds, and what compaction does to their logs among them), take in commits of a
    /// stranger that history cannot place, and are reopened; after every step the index of each
    /// equals a rebuild, history rows included. A step is drawn from six independent bytes: the
    /// action, the replica and the four selectors of the generator, so every command the
    /// generator builds (key prefix changes among them) is reachable.
    ///
    /// The run must have brought an index current without a rebuild at least once for every two
    /// cases (an index that a reopen found current and used as it was is tallied apart and does
    /// not count; a file that lags at open is the case of
    /// `open_catches_up_a_file_that_lags_by_commits_of_the_document`), have rebuilt after
    /// changes history cannot place and, from 128 cases on, have accepted a key prefix change.
    #[test]
    fn the_index_equals_a_rebuild_after_any_commands_imports_and_reopens() {
        let cases = cases();
        let mut runner = TestRunner::new(Config {
            cases,
            failure_persistence: None,
            ..Config::default()
        });
        let result = runner.run(&proptest::collection::vec(any::<Op>(), 1..24), |ops| {
            check_sequence(&ops)
        });
        if let Err(error) = result {
            panic!("{error}");
        }
        let (caught_up, reused, rebuilt, unplaced, prefixes) = (
            CATCH_UPS.load(Ordering::Relaxed),
            REUSED.load(Ordering::Relaxed),
            REBUILDS.load(Ordering::Relaxed),
            UNPLACED.load(Ordering::Relaxed),
            PREFIX_CHANGES.load(Ordering::Relaxed),
        );
        eprintln!(
            "caught up {caught_up}, reused {reused}, rebuilt {rebuilt}, of those after unplaced \
             {unplaced}; key prefix changes {prefixes}"
        );
        if cases >= 16 {
            assert!(caught_up >= u64::from(cases) / 2, "caught up {caught_up}");
            assert!(unplaced >= 1, "no import of a change history cannot place");
        }
        if cases >= 128 {
            assert!(prefixes >= 1, "no key prefix change was accepted");
        }
    }

    // ---- the benchmark -----------------------------------------------------------------------

    /// One change imported into a workspace of 10,000 items and 100,000 commits. Run with
    /// `cargo test --release -p keel-core --test index_catch_up -- --ignored --nocapture benchmark`;
    /// `KEEL_BENCH_COMMITS` sets another number of commits.
    ///
    /// The index step of the import, which catches the file up from the version it recorded, is
    /// asserted to take at most 50 ms; the time of the whole import is printed.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_import_of_one_change_into_10k_items_and_100k_commits() {
        let commits: usize = std::env::var("KEEL_BENCH_COMMITS")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(100_000);
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let mut tasks: Vec<NodeId> = Vec::new();
        let started = Instant::now();
        for project in 0..10 {
            run(
                &mut core,
                create_project(&format!("Project {project}"), &format!("P{}", key(project))),
            );
            let project = projects(&core, false).last().unwrap().id;
            for _ in 0..2 {
                let batch = (0..500)
                    .map(|n| create_item(NodeKind::Task, project, &format!("Task {n}")))
                    .collect();
                let done = core
                    .execute(&author(1), Command::Batch { commands: batch })
                    .unwrap();
                tasks.extend(done.created.iter().filter_map(|entity| match entity {
                    ChangedEntity::Item(id) => Some(*id),
                    _ => None,
                }));
            }
        }
        assert_eq!(tasks.len(), 10_000);
        // The rest of the commits are single edits.
        let mut done = 1 + 10 * 3;
        let mut at = 0;
        while done < commits {
            let task = tasks[at % tasks.len()];
            run(&mut core, retitle(task, &format!("Edit {at}")));
            at += 1;
            done += 1;
            if at % 10_000 == 0 {
                eprintln!("{done} commits after {:?}", started.elapsed());
            }
        }
        assert_equals_rebuild(&core, "after the setup");
        drop(core);
        eprintln!("setup of {done} commits took {:?}", started.elapsed());

        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let opened = Instant::now();
        let mut origin = Core::open(&dir, config(1, 5_000)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 5_001)).unwrap();
        eprintln!("both opened in {:?}", opened.elapsed());
        // The peers' own rows first, so that the change measured is only the change.
        let first = projects(&origin, false)[0].id;
        make_as(&mut replica, 2, first, "Warm");
        ship(&mut replica, &mut origin);
        make_as(&mut origin, 1, first, "Warm too");
        ship(&mut origin, &mut replica);

        replica
            .execute(&author(2), retitle(tasks[4_321], "Imported change"))
            .unwrap();
        let blob = replica
            .export_updates_since(&origin.version().unwrap())
            .unwrap();
        let rebuilds = origin.index_rebuilds();
        let start = Instant::now();
        assert!(origin.import_updates(&blob).unwrap().changed);
        let whole = start.elapsed();
        let step = origin.last_index_sync();
        eprintln!("import of one change: whole import {whole:?}, index step {step:?}");
        assert_eq!(origin.index_rebuilds(), rebuilds, "caught up, not rebuilt");
        assert_equals_rebuild(&origin, "after the import");
        assert!(
            step <= Duration::from_millis(50),
            "the index step of one imported change took {step:?}"
        );
    }
}

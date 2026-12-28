//! The index: kept current by every command and import, caught up when the workspace is opened,
//! answered from only when it records the document's version, and cheap enough per command.
//!
//! Every test works in a temporary directory it creates and removes. `crash_between_commit_and_index`
//! starts this test binary again, running only `child_process`, which does what the
//! `KEEL_INDEX_CHILD` variable names in the workspace `KEEL_INDEX_CHILD_DIR` names; the child is
//! killed and waited for when its guard drops.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod index {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command as Process, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use keel_core::index_file_name;
    use keel_core::{
        ChangedEntity, Command, CompactionPolicy, Core, Direction, Filter, ItemQuery, KeelError,
        MAX_PAGE_LIMIT, Node, NodeId, NodeKind, Page, Person, PersonId, PersonKind, Place,
        Predicate, Query, QueryResult, SYSTEM_PERSON, SortKey, SortSpec, SteppingClock, Timestamp,
        Version, ViewId,
    };
    use keel_index::Index;
    use keel_store::test_support::Migration;
    use keel_store::{PeerPolicy, Store};
    use proptest::prelude::*;

    use crate::common::{
        TempDir, author, child_ids, children, config, copy_dir, create, create_item,
        create_project, get_item, make, people, project_id, projects, retitle, walked,
    };
    use crate::support::generator::{World, command, key, seed, world};

    const CHILD_ENV: &str = "KEEL_INDEX_CHILD";
    const CHILD_DIR_ENV: &str = "KEEL_INDEX_CHILD_DIR";
    const CHILD_TITLE_ENV: &str = "KEEL_INDEX_CHILD_TITLE";
    const WAIT: Duration = Duration::from_secs(60);

    // ---- helpers -------------------------------------------------------------------------

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn titles(core: &Core, parent: NodeId) -> Vec<String> {
        children(core, parent, false)
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    /// Asserts that the index of `core` is current and holds what a rebuild from the document
    /// would hold, table by table.
    fn assert_equals_rebuild(core: &Core, context: &str) {
        assert!(
            core.index_is_current(),
            "{context}: the index is not current"
        );
        let held = core.index_dump().unwrap().expect("a current index");
        let fresh = core.rebuilt_index_dump().unwrap();
        for (table, rows) in &fresh {
            assert_eq!(
                held.get(table),
                Some(rows),
                "{context}: table {table} differs from a rebuild"
            );
        }
        assert_eq!(
            held.keys().collect::<Vec<_>>(),
            fresh.keys().collect::<Vec<_>>()
        );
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

    fn spawn_child(role: &str, dir: &Path, title: &str) -> Guard {
        let child = Process::new(std::env::current_exe().unwrap())
            .args(["--exact", "index::child_process", "--nocapture"])
            .env(CHILD_ENV, role)
            .env(CHILD_DIR_ENV, dir)
            .env(CHILD_TITLE_ENV, title)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Guard(child)
    }

    fn wait_exit(child: &mut Guard) -> std::process::ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the child did not exit in time");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Ok(role) = std::env::var(CHILD_ENV) else {
            return;
        };
        let dir = PathBuf::from(std::env::var_os(CHILD_DIR_ENV).expect("the workspace folder"));
        match role.as_str() {
            // Makes one commit durable and dies before the index is updated for it.
            "abort_after_commit" => {
                let mut core = Core::open(&dir, config(1, 300)).unwrap();
                let project = project_id(&core, "KEEL");
                core.set_after_commit_hook(|| std::process::abort());
                let title = std::env::var(CHILD_TITLE_ENV).expect("the title of the item");
                let _ = core.execute(&author(1), create_item(NodeKind::Task, project, &title));
                unreachable!("the hook aborts the process");
            }
            other => panic!("unknown child role {other}"),
        }
    }

    // ---- the criteria ----------------------------------------------------------------------

    #[test]
    fn crash_between_commit_and_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "Before");
        drop(core);

        let mut child = spawn_child("abort_after_commit", &dir, "Lost");
        assert!(
            !wait_exit(&mut child).success(),
            "the child was meant to abort"
        );

        // The commit is durable and the index file was not updated for it: it still records an
        // older document version and does not hold the item.
        {
            let (stale, _) = Index::open(&dir.join(index_file_name()), &[]).unwrap();
            let nodes = &stale.canonical_dump().unwrap()["nodes"];
            assert!(
                nodes.iter().any(|row| row.contains("'Before'")),
                "{nodes:?}"
            );
            assert!(
                !nodes.iter().any(|row| row.contains("'Lost'")),
                "the child updated the index before it aborted"
            );
        }

        // Opening catches the index up, and a query returns the change.
        let core = Core::open(&dir, config(1, 200)).unwrap();
        assert!(core.index_is_current());
        assert_eq!(titles(&core, keel), ["Before", "Lost"]);
        assert_equals_rebuild(&core, "after the crash");
    }

    #[test]
    fn events_after_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let first = make(&mut core, NodeKind::Task, keel, "First");
        let second = make(&mut core, NodeKind::Task, keel, "Second");

        // At the moment an event is sent, the index already holds what the event is about: it
        // is current, it equals a rebuild, and a query for the entity the event names answers
        // with the new state. Each operation below queues what its event has to show: whether
        // the item is live and its title.
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        let expected: Arc<Mutex<VecDeque<(bool, &'static str)>>> =
            Arc::new(Mutex::new(VecDeque::new()));
        let queue = Arc::clone(&expected);
        let named: Arc<Mutex<Vec<Vec<ChangedEntity>>>> = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&named);
        core.set_event_probe(move |core, event| {
            counter.fetch_add(1, Ordering::SeqCst);
            assert!(
                core.index_is_current(),
                "an event went out before the index"
            );
            let held = core.index_dump().unwrap().unwrap();
            assert_eq!(
                held,
                core.rebuilt_index_dump().unwrap(),
                "the index at the time of the event is not the document's"
            );
            log.lock().unwrap().push(event.entities.clone());
            let (live, title) = queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("an expected event");
            let items: Vec<NodeId> = event
                .entities
                .iter()
                .filter_map(|entity| match entity {
                    ChangedEntity::Item(id) => Some(*id),
                    _ => None,
                })
                .collect();
            let [id] = items.as_slice() else {
                panic!("not exactly one changed item: {:?}", event.entities);
            };
            let named = get_item(core, *id, true).expect("the item the event names");
            assert_eq!(named.node.title, title);
            assert_eq!(named.node.is_live(), live);
            assert_eq!(get_item(core, *id, false).is_some(), live);
            // What the listing (answered by the index) shows is the document's.
            let listed: Vec<NodeId> = children(core, keel, false)
                .into_iter()
                .map(|node| node.id)
                .collect();
            let wanted: Vec<NodeId> = children(core, keel, true)
                .into_iter()
                .filter(Node::is_live)
                .map(|node| node.id)
                .collect();
            assert_eq!(listed, wanted);
        });

        expected.lock().unwrap().push_back((true, "Third"));
        let third = make(&mut core, NodeKind::Task, keel, "Third");
        expected.lock().unwrap().push_back((true, "Renamed"));
        run(&mut core, retitle(first, "Renamed"));
        expected.lock().unwrap().push_back((true, "Renamed"));
        run(
            &mut core,
            Command::MoveItem {
                id: first,
                new_parent: keel,
                place: Place::Last,
            },
        );
        expected.lock().unwrap().push_back((false, "Second"));
        run(&mut core, Command::DeleteItem { id: second });
        assert_eq!(titles(&core, keel), ["Third", "Renamed"]);
        expected.lock().unwrap().push_back((true, "Second"));
        run(&mut core, Command::RestoreItem { id: second });
        assert_eq!(seen.load(Ordering::SeqCst), 5);
        assert!(expected.lock().unwrap().is_empty());
        let item = ChangedEntity::Item;
        let project = ChangedEntity::Project(keel);
        assert_eq!(
            *named.lock().unwrap(),
            [
                vec![item(third), project],
                vec![item(first)],
                vec![item(first)],
                vec![item(second)],
                vec![item(second)],
            ]
        );

        // The same holds for the event of an import.
        drop(core);
        let other_dir = tmp.path("other");
        copy_dir(&dir, &other_dir);
        let mut a = Core::open(&dir, config(1, 400)).unwrap();
        let mut b = Core::open(&other_dir, config(2, 401)).unwrap();
        let before = b.version().unwrap();
        run(&mut a, create_item(NodeKind::Task, keel, "From A"));
        let seen_before = seen.load(Ordering::SeqCst);
        let counter = Arc::clone(&seen);
        b.set_event_probe(move |core, event| {
            counter.fetch_add(1, Ordering::SeqCst);
            assert_eq!(event.command_id, None);
            assert!(core.index_is_current());
            assert_eq!(
                core.index_dump().unwrap().unwrap(),
                core.rebuilt_index_dump().unwrap()
            );
            assert!(
                children(core, keel, false)
                    .iter()
                    .any(|node| node.title == "From A")
            );
        });
        let blob = a.export_updates_since(&before).unwrap();
        b.import_updates(&blob).unwrap();
        assert_eq!(seen.load(Ordering::SeqCst), seen_before + 1);
    }

    #[test]
    fn import_reindexes() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let kept = make(&mut core, NodeKind::Task, keel, "Kept");
        let doomed = make(&mut core, NodeKind::Task, keel, "Doomed");
        drop(core);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);

        let mut origin = Core::open(&dir, config(1, 500)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 501)).unwrap();
        assert_eq!(titles(&replica, keel), ["Kept", "Doomed"]);
        let since = replica.version().unwrap();

        // The other replica adds an item, renames one, deletes one and sets a description.
        let added = make(&mut origin, NodeKind::Task, keel, "Imported");
        run(&mut origin, retitle(kept, "Kept, renamed"));
        run(&mut origin, Command::DeleteItem { id: doomed });
        run(
            &mut origin,
            Command::SetDescription {
                id: added,
                text: "found by search later".to_owned(),
            },
        );
        let blob = origin.export_updates_since(&since).unwrap();
        let done = replica.import_updates(&blob).unwrap();
        assert!(done.changed);

        // Without reopening, the index answers with the imported state, and it equals a rebuild.
        assert_eq!(titles(&replica, keel), ["Kept, renamed", "Imported"]);
        assert_equals_rebuild(&replica, "after the import");
        let rows = &replica.index_dump().unwrap().unwrap()["nodes_fts"];
        assert!(rows.iter().any(|row| row.contains("found by search later")));

        // An import that brings nothing new leaves the index alone and current.
        assert!(!replica.import_updates(&blob).unwrap().changed);
        assert_equals_rebuild(&replica, "after a repeated import");
    }

    /// The nodes in the order of the tree key, as the index of `core` answers it.
    fn in_tree_order(core: &Core, include_deleted: bool) -> Vec<NodeId> {
        let query = Query::Items(ItemQuery {
            sort: vec![SortSpec {
                key: SortKey::Tree,
                direction: Direction::Ascending,
            }],
            page: Page {
                limit: MAX_PAGE_LIMIT,
                offset: 0,
            },
            include_deleted,
            ..ItemQuery::default()
        });
        match core.query(&query).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node.id).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    /// The index is current, holds what a rebuild writes, and its tree order is the one the
    /// listings of the children give.
    fn assert_tree_order(core: &Core, context: &str) {
        assert_equals_rebuild(core, context);
        for include_deleted in [false, true] {
            assert_eq!(
                in_tree_order(core, include_deleted),
                walked(core, include_deleted),
                "{context}: deleted ones {include_deleted}"
            );
        }
    }

    #[test]
    fn tree_order_of_an_updated_index_is_that_of_a_rebuilt_one() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let first = make(&mut core, NodeKind::Epic, keel, "First");
        let second = make(&mut core, NodeKind::Epic, keel, "Second");
        let a = make(&mut core, NodeKind::Task, first, "a");
        let b = make(&mut core, NodeKind::Task, first, "b");
        let c = make(&mut core, NodeKind::Task, first, "c");
        make(&mut core, NodeKind::Subtask, a, "s");
        assert_tree_order(&core, "after the creates");

        let moved = |id, new_parent, place| Command::MoveItem {
            id,
            new_parent,
            place,
        };
        run(&mut core, moved(c, first, Place::First));
        assert_tree_order(&core, "after a move among siblings");
        run(&mut core, moved(a, second, Place::Last));
        assert_tree_order(&core, "after a subtree moved");
        run(&mut core, Command::DeleteItem { id: first });
        assert_tree_order(&core, "after a delete");
        run(&mut core, Command::RestoreItem { id: b });
        assert_tree_order(&core, "after a restore under a deleted parent");
        run(&mut core, Command::RestoreItem { id: first });
        assert_tree_order(&core, "after a restore");

        drop(core);
        let other_dir = tmp.path("other");
        copy_dir(&dir, &other_dir);
        let mut ours = Core::open(&dir, config(1, 600)).unwrap();
        let mut theirs = Core::open(&other_dir, config(2, 601)).unwrap();
        let since = ours.version().unwrap();
        // Both move `a` and `b`, each elsewhere; one deletes `second` while the other moves `c`
        // under it.
        run(&mut ours, moved(a, keel, Place::First));
        run(&mut ours, moved(b, first, Place::First));
        run(&mut ours, Command::DeleteItem { id: second });
        for command in [
            moved(a, first, Place::First),
            moved(c, second, Place::Last),
            moved(b, second, Place::Last),
        ] {
            theirs.execute(&author(2), command).unwrap();
        }
        let from_theirs = theirs.export_updates_since(&since).unwrap();
        let from_ours = ours.export_updates_since(&since).unwrap();
        assert!(ours.import_updates(&from_theirs).unwrap().changed);
        assert!(theirs.import_updates(&from_ours).unwrap().changed);
        assert_tree_order(&ours, "after a concurrent move merge");
        assert_tree_order(&theirs, "after the merge on the other replica");
        // `c` is live under the deleted `second`, so it is listed under the project.
        let parent = |include_deleted| get_item(&ours, c, include_deleted).unwrap().parent;
        assert_eq!((parent(false), parent(true)), (keel, second));
        let merged = in_tree_order(&ours, false);
        assert_eq!(in_tree_order(&theirs, false), merged);

        drop(ours);
        fs::remove_file(dir.join(index_file_name())).unwrap();
        let rebuilt = Core::open(&dir, config(1, 602)).unwrap();
        assert_tree_order(&rebuilt, "after a rebuild from scratch");
        assert_eq!(in_tree_order(&rebuilt, false), merged);
    }

    #[test]
    fn visibility_cascade() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, epic, "Task");
        let sub_a = make(&mut core, NodeKind::Subtask, task, "Sub A");
        let sub_b = make(&mut core, NodeKind::Subtask, task, "Sub B");
        assert_eq!(child_ids(&core, task), [sub_a, sub_b]);

        // Deleting the root marks the subtree, so its rows change with it; restoring the root
        // clears the marks and the rows are as they were.
        let nodes_before = core.index_dump().unwrap().unwrap()["nodes"].clone();
        let subtree = |rows: &[String]| -> Vec<String> {
            rows.iter()
                .filter(|row| row.contains("'Sub A'") || row.contains("'Sub B'"))
                .cloned()
                .collect()
        };

        // Deleting the task deletes its subtasks, which leave the default listing; restoring
        // brings them back.
        run(&mut core, Command::DeleteItem { id: task });
        assert_eq!(child_ids(&core, task), []);
        assert_eq!(child_ids(&core, epic), []);
        assert_eq!(child_ids(&core, sub_a), []);
        assert_eq!(
            children(&core, task, true)
                .into_iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            [sub_a, sub_b]
        );
        assert!(core.index_is_current());
        let marked = subtree(&core.index_dump().unwrap().unwrap()["nodes"]);
        assert_eq!(marked.len(), 2);
        assert_ne!(subtree(&nodes_before), marked, "the rows say deleted now");
        assert_equals_rebuild(&core, "task deleted");

        run(&mut core, Command::RestoreItem { id: task });
        assert_eq!(
            subtree(&nodes_before),
            subtree(&core.index_dump().unwrap().unwrap()["nodes"])
        );
        assert_equals_rebuild(&core, "task restored");
        assert_eq!(child_ids(&core, task), [sub_a, sub_b]);
        assert_eq!(child_ids(&core, epic), [task]);

        run(&mut core, Command::DeleteItem { id: epic });
        assert_eq!(child_ids(&core, epic), []);
        assert_eq!(child_ids(&core, task), []);
        assert_eq!(child_ids(&core, keel), []);
        run(&mut core, Command::DeleteProject { id: keel });
        assert_eq!(child_ids(&core, keel), []);
        run(&mut core, Command::RestoreProject { id: keel });
        assert_eq!(child_ids(&core, keel), []);
        run(&mut core, Command::RestoreItem { id: epic });
        assert_eq!(child_ids(&core, keel), [epic]);
        assert_eq!(child_ids(&core, task), [sub_a, sub_b]);

        // An item deleted on its own before its ancestor stays deleted after the ancestor is
        // restored.
        run(&mut core, Command::DeleteItem { id: sub_a });
        run(&mut core, Command::DeleteItem { id: task });
        run(&mut core, Command::RestoreItem { id: task });
        assert_eq!(child_ids(&core, task), [sub_b]);
        assert_equals_rebuild(&core, "restored");
    }

    // ---- what the index does when things go wrong ---------------------------------------------

    #[test]
    fn a_failing_index_update_never_fails_the_command() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "One");

        core.fail_next_index_update();
        let events = core.subscribe();
        let two = make(&mut core, NodeKind::Task, keel, "Two");
        assert!(events.try_recv().is_some(), "the command's event was sent");
        assert!(!core.index_is_current());
        // The document answers while the index is unavailable.
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_eq!(core.index_dump().unwrap(), None);

        // The next command brings the index current again, with both changes.
        run(&mut core, retitle(two, "Second"));
        assert_equals_rebuild(&core, "after the next command");
        assert_eq!(titles(&core, keel), ["One", "Second"]);
    }

    #[test]
    fn a_command_that_fails_in_the_store_leaves_a_current_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "One");
        let export = core.canonical_export().unwrap();

        core.fail_next_command_after(1);
        let error = core
            .execute(&author(1), create_item(NodeKind::Task, keel, "Never"))
            .unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_equals_rebuild(&core, "after the failed command");
        assert_eq!(titles(&core, keel), ["One"]);
        make(&mut core, NodeKind::Task, keel, "Two");
        assert_equals_rebuild(&core, "after the next command");
    }

    #[test]
    fn open_rebuilds_a_missing_damaged_or_lagging_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let index_file = dir.join(index_file_name());
        let early = tmp.path("early.sqlite");
        fs::copy(&index_file, &early).unwrap();

        let mut core = Core::open(&dir, config(1, 600)).unwrap();
        make(&mut core, NodeKind::Task, keel, "Two");
        drop(core);

        // An index of an earlier state of this document is behind it: rebuilt.
        fs::copy(&early, &index_file).unwrap();
        let core = Core::open(&dir, config(1, 601)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "lagging index");
        drop(core);

        // No file at all.
        fs::remove_file(&index_file).unwrap();
        let core = Core::open(&dir, config(1, 602)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "missing index");
        drop(core);

        // Not a database: kept aside, replaced.
        fs::write(&index_file, b"this is not an index").unwrap();
        let core = Core::open(&dir, config(1, 603)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "damaged index");
        assert_eq!(
            fs::read(dir.join(format!("{}.corrupt", index_file_name()))).unwrap(),
            b"this is not an index"
        );
        drop(core);

        // An index of another workspace's history: rebuilt as well.
        let other = tmp.path("other");
        let mut elsewhere = create(&other);
        run(&mut elsewhere, create_project("Else", "ELSE"));
        drop(elsewhere);
        fs::copy(other.join(index_file_name()), &index_file).unwrap();
        let core = Core::open(&dir, config(1, 604)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "foreign index");
        assert_eq!(projects(&core, false).len(), 1);
    }

    /// Rewrites the kind tag of the `nodes` row of `node` in the index file to `bad`, a tag of
    /// the same length, and nothing else: the row, which holds the ID and then the tag, and its
    /// entry in the kind index, which holds the tag and then the ID, each once. The recorded
    /// document version stays.
    fn damage_kind(index_file: &Path, node: NodeId, tag: &str, bad: &str) {
        assert_eq!(tag.len(), bad.len());
        let id = node.to_string();
        let mut bytes = fs::read(index_file).unwrap();
        for (held, damaged) in [
            (format!("{id}{tag}"), format!("{id}{bad}")),
            (format!("{tag}{id}"), format!("{bad}{id}")),
        ] {
            let (held, damaged) = (held.as_bytes(), damaged.as_bytes());
            let found: Vec<usize> = (0..=bytes.len().saturating_sub(held.len()))
                .filter(|at| &bytes[*at..*at + held.len()] == held)
                .collect();
            assert_eq!(found.len(), 1, "one place holds {held:?}");
            bytes[found[0]..found[0] + held.len()].copy_from_slice(damaged);
        }
        fs::write(index_file, bytes).unwrap();
    }

    /// The rows of `Query::Items` with `filter`, as the List view asks for a project's items.
    fn listed(core: &Core, filter: Filter) -> BTreeSet<NodeId> {
        let query = ItemQuery {
            filter,
            ..ItemQuery::default()
        };
        match core.query(&Query::Items(query)).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node.id).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    /// A `kind` the index holds that is not a kind tag fails the index read, so that the
    /// document answers: the children of the node and the items listing, with the filter of the
    /// List view as well as without, show what the document holds, and nothing is left out for an
    /// index that cannot say.
    #[test]
    fn a_node_kind_the_index_cannot_read_is_answered_from_the_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let epic = make(&mut core, NodeKind::Epic, keel, "Grouping");
        let task = make(&mut core, NodeKind::Task, epic, "Work");
        drop(core);

        damage_kind(&dir.join(index_file_name()), epic, "epic", "epix");

        let core = Core::open(&dir, config(1, 700)).unwrap();
        assert!(core.index_is_current(), "the damaged file is still used");
        assert_eq!(child_ids(&core, epic), [task]);
        assert_eq!(child_ids(&core, keel), [epic]);
        assert_eq!(
            listed(&core, Filter::default()),
            BTreeSet::from([keel, epic, task])
        );
        let list_view = Filter::And(vec![
            Filter::Predicate(Predicate::Project {
                projects: vec![keel],
            }),
            Filter::Predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask],
            }),
        ]);
        assert_eq!(listed(&core, list_view), BTreeSet::from([epic, task]));
    }

    /// A project whose `kind` the index cannot read is listed from the document, where the
    /// index's own list of projects would leave it out.
    #[test]
    fn a_project_kind_the_index_cannot_read_is_answered_from_the_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        run(&mut core, create_project("Other", "OTH"));
        let keel = project_id(&core, "KEEL");
        let other = project_id(&core, "OTH");
        drop(core);

        damage_kind(&dir.join(index_file_name()), keel, "project", "projecx");

        let core = Core::open(&dir, config(1, 700)).unwrap();
        assert!(core.index_is_current(), "the damaged file is still used");
        let held: BTreeSet<NodeId> = projects(&core, false).into_iter().map(|p| p.id).collect();
        assert_eq!(held, BTreeSet::from([keel, other]));
    }

    #[test]
    fn an_unavailable_index_is_retried_by_what_reaches_the_commit_stage() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = make(&mut core, NodeKind::Task, keel, "One");

        // A command that is refused before it reaches the commit stage does not retry; the
        // listing is the document's meanwhile.
        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "Two");
        assert!(!core.index_is_current());
        assert!(
            core.execute(&author(1), Command::DeleteItem { id: keel })
                .is_err()
        );
        assert!(!core.index_is_current());
        assert_eq!(titles(&core, keel), ["One", "Two"]);

        // A command that commits nothing retries ...
        assert_eq!(run(&mut core, retitle(one, "One")).change, None);
        assert_equals_rebuild(&core, "after a command that changed nothing");

        // ... and so does an import that brings nothing new.
        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "Three");
        assert!(!core.index_is_current());
        let own = core.export_updates_since(&Version::empty()).unwrap();
        assert!(!core.import_updates(&own).unwrap().changed);
        assert_equals_rebuild(&core, "after an import that changed nothing");
        assert_eq!(titles(&core, keel), ["One", "Two", "Three"]);
    }

    const TO_V2: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-add-person",
        apply: |doc, context| {
            doc.put_person(&Person {
                id: context.derived_id("test-add-person"),
                kind: PersonKind::Agent,
                display_name: "Migrated".to_owned(),
                email: None,
                audit: keel_core::Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                tombstone: None,
            })
        },
    }];

    /// The newest snapshot number in the folder.
    fn newest_snapshot(dir: &std::path::Path) -> u64 {
        fs::read_dir(dir.join("doc"))
            .unwrap()
            .filter_map(|entry| {
                let name = entry.unwrap().file_name().into_string().unwrap();
                name.strip_prefix("snapshot-")?
                    .strip_suffix(".bin")?
                    .parse()
                    .ok()
            })
            .max()
            .unwrap()
    }

    /// The files of the index in `dir` with their bytes.
    fn index_files(dir: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                name.starts_with(&index_file_name())
                    .then(|| (name, fs::read(entry.path()).unwrap()))
            })
            .collect()
    }

    #[test]
    fn a_read_only_workspace_gets_no_index_file_and_its_index_is_left_alone() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        // A client that knows the next schema version migrates the workspace; this one opens it
        // read-only.
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        // An index file that is there is not opened, read or changed.
        let files = index_files(&dir);
        assert!(files.contains_key(&index_file_name()));
        let core = Core::open(&dir, config(2, 5)).unwrap();
        assert!(core.is_read_only());
        assert!(!core.index_is_current());
        assert_eq!(titles(&core, keel), ["One"]);
        drop(core);
        assert_eq!(index_files(&dir), files);

        // One that is not there is not created.
        for name in files.keys() {
            fs::remove_file(dir.join(name)).unwrap();
        }
        let core = Core::open(&dir, config(2, 6)).unwrap();
        assert_eq!(titles(&core, keel), ["One"]);
        drop(core);
        assert_eq!(index_files(&dir), BTreeMap::new());
    }

    /// A version as a client reads it: the lower-case hex of its bytes.
    fn hex_of(version: &Version) -> String {
        serde_json::to_value(version)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The document version the index file in `dir` records as hex, read once no core holds the
    /// file.
    fn recorded_version(dir: &Path) -> Option<String> {
        let (index, _) = Index::open(&dir.join(index_file_name()), &[]).unwrap();
        let bytes = index.doc_version().unwrap()?;
        Some(bytes.iter().fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        }))
    }

    /// Counts the writes `core` decides on for its index file.
    fn count_index_writes(core: &mut Core) -> Arc<AtomicUsize> {
        let writes = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&writes);
        core.set_index_before_write_hook(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        writes
    }

    /// A newer build opens the workspace in `dir` as person 2 and migrates it; the file of its
    /// slot is released when the store drops.
    fn migrated_by_a_newer_build(dir: &Path) {
        let (newer, _) = Store::open_with_registry(
            dir,
            &PeerPolicy::new(author(2)),
            &crate::common::ahead_of_this_build(TO_V2),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);
    }

    /// What a core that became read-only while open does with the index from then on: nothing is
    /// written, no handle on the file is held, queries are answered from the document, which holds
    /// `title` as the only item of `project` (the last one written), and the file still records
    /// `recorded`. A command on `item` is refused as read-only.
    fn assert_index_left_alone(
        mut core: Core,
        dir: &Path,
        (project, item): (NodeId, NodeId),
        title: &str,
        recorded: &str,
    ) {
        assert!(core.is_read_only());
        assert!(!core.index_is_current());
        let files = index_files(dir);
        assert_eq!(titles(&core, project), [title]);
        let refused = core.execute(&author(1), retitle(item, "No"));
        assert!(
            matches!(refused, Err(KeelError::ReadOnly { .. })),
            "{refused:?}"
        );
        assert_eq!(titles(&core, project), [title]);
        core.take_in_local_changes().unwrap();
        assert_eq!(titles(&core, project), [title]);
        assert!(!core.index_is_current());
        assert_eq!(index_files(dir), files);
        assert_eq!(recorded_version(dir).as_deref(), Some(recorded));
        // The core holds no handle on the file: a newer Keel can replace it (Windows refuses to
        // delete a file that is open).
        fs::remove_file(dir.join(index_file_name())).unwrap();
    }

    #[test]
    fn a_core_that_becomes_read_only_in_a_compaction_stops_writing_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let policy = CompactionPolicy {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 40).with_compaction(policy)).unwrap();
        assert!(core.index_is_current());
        let writes = count_index_writes(&mut core);
        migrated_by_a_newer_build(&dir);

        // The compaction that follows the core's own commands meets the newer schema version.
        let mut count = 0;
        let mut own = 0;
        let mut own_version = String::new();
        while !core.is_read_only() {
            count += 1;
            assert!(count < 20, "no compaction met the newer schema version");
            let before = writes.load(Ordering::SeqCst);
            let done = run(&mut core, retitle(one, &format!("Title {count}")));
            own = writes.load(Ordering::SeqCst) - before;
            own_version = hex_of(&done.version);
        }
        assert_eq!(own, 1, "only the command's own update wrote the index");
        assert_index_left_alone(
            core,
            &dir,
            (keel, one),
            &format!("Title {count}"),
            &own_version,
        );
    }

    #[test]
    fn a_core_opened_again_after_a_failed_write_that_comes_back_read_only_leaves_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = make(&mut core, NodeKind::Task, keel, "One");
        assert!(core.index_is_current());
        let recorded = hex_of(&core.version().unwrap());
        let writes = count_index_writes(&mut core);
        migrated_by_a_newer_build(&dir);

        // The write fails, the workspace is read again, and the document is the newer one.
        core.fail_next_command_after(1);
        let failed = core.execute(&author(1), retitle(one, "Lost"));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        assert_eq!(writes.load(Ordering::SeqCst), 0, "the index was written");
        assert_index_left_alone(core, &dir, (keel, one), "One", &recorded);
    }

    #[test]
    fn a_command_that_changes_nothing_does_not_touch_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = make(&mut core, NodeKind::Task, keel, "One");
        let wal = dir.join(format!("{}-wal", index_file_name()));
        let before = (
            fs::metadata(&wal).map_or(0, |meta| meta.len()),
            core.index_dump().unwrap(),
        );
        let done = run(&mut core, retitle(one, "One"));
        assert_eq!(done.change, None);
        let after = (
            fs::metadata(&wal).map_or(0, |meta| meta.len()),
            core.index_dump().unwrap(),
        );
        assert_eq!(before, after);
    }

    #[test]
    fn compaction_leaves_the_index_current() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let policy = CompactionPolicy {
            max_records: 4,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 700).with_compaction(policy)).unwrap();
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let first_snapshot = newest_snapshot(&dir);
        for n in 0..12 {
            make(&mut core, NodeKind::Task, keel, &format!("Task {n}"));
            assert_equals_rebuild(&core, &format!("after command {n}"));
        }
        assert!(
            newest_snapshot(&dir) > first_snapshot,
            "the log passed its threshold and was compacted"
        );
        assert_eq!(child_ids(&core, keel).len(), 12);
    }

    #[test]
    fn two_cores_on_one_workspace_each_see_their_own_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut a = create(&dir);
        run(&mut a, create_project("Keel", "KEEL"));
        let keel = project_id(&a, "KEEL");
        let mut b = Core::open(&dir, config(2, 800)).unwrap();

        // They share one index file but not one document: each answers from its own state, and
        // the file is rebuilt from whichever document wrote it last.
        make(&mut a, NodeKind::Task, keel, "From A");
        b.execute(&author(2), create_item(NodeKind::Task, keel, "From B"))
            .unwrap();
        assert_eq!(titles(&a, keel), ["From A"]);
        assert_eq!(titles(&b, keel), ["From B"]);
        make(&mut a, NodeKind::Task, keel, "A again");
        assert_eq!(titles(&a, keel), ["From A", "A again"]);
        assert_eq!(titles(&b, keel), ["From B"]);
        assert_equals_rebuild(&a, "a");
    }

    /// What the default listing of every node should show, computed from the document alone: a
    /// node that is deleted, or shown nowhere, has no children; any other has its live children
    /// in sibling order, then the live nodes below its deleted children, whatever their kind,
    /// by rank and then ID.
    fn expected_listing(world: &World, core: &Core) -> BTreeMap<NodeId, Vec<NodeId>> {
        let everything = world.everything();
        let node = |id: NodeId| everything.iter().copied().find(|node| node.id == id);
        let live = |id: NodeId| node(id).is_some_and(Node::is_live);
        let nearest_live = |from: NodeId| {
            let mut at = world.parent_of(from);
            while let Some(up) = at {
                if live(up) {
                    return Some(up);
                }
                at = world.parent_of(up);
            }
            None
        };
        // Shown somewhere: every step up is to a live parent, or to the nearest live ancestor
        // when the parent is deleted.
        let shown = |start: NodeId| {
            let mut at = start;
            for _ in 0..1_000 {
                let Some(parent) = world.parent_of(at) else {
                    return true;
                };
                if live(parent) {
                    at = parent;
                    continue;
                }
                let Some(anchor) = nearest_live(at) else {
                    return false;
                };
                at = anchor;
            }
            false
        };
        everything
            .iter()
            .map(|parent| {
                if !parent.is_live() || !shown(parent.id) {
                    return (parent.id, Vec::new());
                }
                let mut own = Vec::new();
                let mut deleted = Vec::new();
                for child in children(core, parent.id, true) {
                    if child.is_live() {
                        own.push(child.id);
                    } else {
                        deleted.push(child.id);
                    }
                }
                let mut adopted: Vec<Node> = Vec::new();
                let mut at = 0;
                while at < deleted.len() {
                    let below = deleted[at];
                    at += 1;
                    for child in children(core, below, true) {
                        if child.is_live() {
                            adopted.push(child);
                        } else {
                            deleted.push(child.id);
                        }
                    }
                }
                adopted.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                own.extend(adopted.into_iter().map(|node| node.id));
                (parent.id, own)
            })
            .collect()
    }

    fn check_sequence(ops: &[[u8; 4]]) -> Result<(), TestCaseError> {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        seed(&mut core);
        let mut counter = 0;
        for (at, op) in ops.iter().enumerate() {
            let Some(next) = command(&world(&core), &mut counter, *op) else {
                continue;
            };
            let name = next.name();
            match core.execute(&author(1), next) {
                Ok(_) | Err(KeelError::Validation(_) | KeelError::NotFound { .. }) => {}
                Err(other) => {
                    return Err(TestCaseError::fail(format!(
                        "command {at} ({name}) failed: {other}"
                    )));
                }
            }
            prop_assert!(
                core.index_is_current(),
                "command {at} ({name}): index not current"
            );
            let held = core.index_dump().unwrap().unwrap();
            let fresh = core.rebuilt_index_dump().unwrap();
            for (table, rows) in &fresh {
                prop_assert_eq!(
                    held.get(table),
                    Some(rows),
                    "command {} ({}): table {} differs from a rebuild",
                    at,
                    name,
                    table
                );
            }
        }

        check_listing_and_reopen(core, &dir)
    }

    /// The listing of every node is what the document alone gives, and a reopened workspace
    /// holds the index a rebuild would.
    fn check_listing_and_reopen(core: Core, dir: &std::path::Path) -> Result<(), TestCaseError> {
        let after = world(&core);
        let wanted = expected_listing(&after, &core);
        for (parent, shown) in wanted {
            prop_assert_eq!(child_ids(&core, parent), shown, "listing of {}", parent);
        }
        drop(core);
        let reopened = Core::open(dir, config(1, 900)).unwrap();
        prop_assert!(reopened.index_is_current());
        prop_assert_eq!(
            reopened.index_dump().unwrap().unwrap(),
            reopened.rebuilt_index_dump().unwrap()
        );
        Ok(())
    }

    /// How many sequences `incremental_equals_rebuild` runs: 256, or the whole number in
    /// `PROPTEST_CASES` (a value that is not a whole number above 0 is an error).
    fn cases() -> u32 {
        match std::env::var("PROPTEST_CASES") {
            Err(std::env::VarError::NotPresent) => 256,
            Err(error) => panic!("PROPTEST_CASES: {error}"),
            Ok(text) => match text.trim().parse::<u32>() {
                Ok(count) if count > 0 => count,
                _ => panic!("PROPTEST_CASES must be a whole number above 0, not {text:?}"),
            },
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: cases(),
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn incremental_equals_rebuild(ops in proptest::collection::vec(any::<[u8; 4]>(), 1..24)) {
            check_sequence(&ops)?;
        }
    }

    /// The input a run of `incremental_equals_rebuild` once reached: a batch that creates 80
    /// subtasks under a task, deletes the task and restores the subtask that was below it. The
    /// selector has to emit that batch and the batch has to commit, so a change to the generator
    /// that makes it emit nothing, or something the core refuses, fails here instead of passing
    /// as a skipped or refused case.
    #[test]
    fn batch_that_creates_under_a_task_deletes_it_and_restores_a_subtask() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        seed(&mut core);
        let next =
            command(&world(&core), &mut 0, [39, 63, 2, 16]).expect("the selector emits a command");
        let Command::Batch { commands } = &next else {
            panic!("the selector emitted {}, not a batch", next.name());
        };
        let created = commands
            .iter()
            .filter(|inner| matches!(inner, Command::CreateItem { .. }))
            .count();
        assert_eq!(created, 80);
        let task = match commands.first() {
            Some(Command::CreateItem { parent, .. }) => *parent,
            other => panic!("the batch does not start with a create: {other:?}"),
        };
        assert!(
            commands.contains(&Command::DeleteItem { id: task }),
            "the batch deletes the task"
        );
        let restored = commands
            .iter()
            .find_map(|inner| match inner {
                Command::RestoreItem { id } => Some(*id),
                _ => None,
            })
            .expect("the batch restores an item");
        let epic = world(&core)
            .nodes
            .iter()
            .find_map(|(node, parent)| (node.id == task).then_some(*parent))
            .unwrap();
        assert_eq!(child_ids(&core, task), [restored]);

        let done = run(&mut core, next);
        assert!(done.change.is_some(), "the batch committed nothing");
        assert_equals_rebuild(&core, "after the batch");
        // The task is deleted and lists nothing; the restored subtask is shown where the nearest
        // live ancestor lists it.
        assert!(get_item(&core, task, false).is_none());
        assert_eq!(child_ids(&core, task), []);
        assert!(get_item(&core, restored, false).is_some());
        assert_eq!(child_ids(&core, epic), [restored]);
        check_listing_and_reopen(core, &dir).unwrap();
    }

    /// A merge can leave a live item whose descendants hold the mark of its deletion: one replica
    /// deleted it while another deleted and restored it, which clears only the marks that replica
    /// saw. Those descendants read as deleted with the item's tombstone, so deleting the item
    /// again changes their rows, and the incremental update equals a rebuild.
    #[test]
    fn deleting_an_item_rewrites_the_nodes_its_stale_marks_name() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        drop(core);
        let other_dir = tmp.path("other");
        copy_dir(&dir, &other_dir);
        let mut a = Core::open(&dir, config(1, 500)).unwrap();
        let mut b = Core::open(&other_dir, config(2, 501)).unwrap();
        let since = a.version().unwrap();

        let sub = |title: &str| create_item(NodeKind::Subtask, task, title);
        let done = b
            .execute(
                &author(2),
                Command::Batch {
                    commands: vec![
                        sub("Marked A"),
                        sub("Marked B"),
                        Command::DeleteItem { id: task },
                    ],
                },
            )
            .unwrap();
        let marked: Vec<ChangedEntity> = done.created.clone();
        assert_eq!(marked.len(), 2);
        run(
            &mut a,
            Command::Batch {
                commands: vec![
                    sub("Kept C"),
                    sub("Kept D"),
                    Command::DeleteItem { id: task },
                    Command::RestoreItem { id: task },
                ],
            },
        );
        a.import_updates(&b.export_updates_since(&since).unwrap())
            .unwrap();
        // The restore is the later write (more operations came before it), so the item is live.
        assert!(get_item(&a, task, false).is_some(), "the restore wins");
        assert_equals_rebuild(&a, "after the import");

        let done = run(&mut a, Command::DeleteItem { id: task });
        for entity in &marked {
            assert!(
                done.changed.contains(entity),
                "{entity:?} is not reported: {:?}",
                done.changed
            );
        }
        assert_equals_rebuild(&a, "after deleting the item again");
    }

    /// The rows a key prefix change rewrites, the keys of the items and their aliases, are the
    /// rows a rebuild writes, after the change, after a later one that adds to the aliases, after
    /// an item is created under the new prefix and after a reopen.
    #[test]
    fn incremental_equals_rebuild_after_a_key_prefix_change() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let alpha = seed(&mut core);
        let extra = make(&mut core, NodeKind::Task, alpha, "Extra");
        run(&mut core, Command::DeleteItem { id: extra });
        let rows = |core: &Core, table: &str| core.index_dump().unwrap().unwrap()[table].clone();
        assert_eq!(rows(&core, "key_aliases"), Vec::<String>::new());

        let done = run(
            &mut core,
            Command::SetProjectKeyPrefix {
                project: alpha,
                key_prefix: "NEWP".to_owned(),
            },
        );
        assert!(done.change.is_some());
        assert_equals_rebuild(&core, "after the change");
        let aliases = rows(&core, "key_aliases");
        assert_eq!(
            aliases.len(),
            2 * 5,
            "an old and a new key for each of 5 items"
        );
        assert!(
            aliases.iter().any(|row| row.contains("ALPHA-1")),
            "{aliases:?}"
        );
        assert!(
            rows(&core, "nodes")
                .iter()
                .any(|row| row.contains("NEWP-5"))
        );

        run(
            &mut core,
            Command::SetProjectKeyPrefix {
                project: alpha,
                key_prefix: "THIRD".to_owned(),
            },
        );
        assert_equals_rebuild(&core, "after a second change");
        assert_eq!(rows(&core, "key_aliases").len(), 3 * 5);
        make(&mut core, NodeKind::Task, alpha, "After");
        assert_equals_rebuild(&core, "after an item under the new prefix");
        drop(core);
        let reopened = Core::open(&dir, config(1, 900)).unwrap();
        assert_equals_rebuild(&reopened, "after a reopen");
    }

    /// A fixed sequence that makes every kind of command succeed at least once, so that the
    /// property above is known to reach the cases it is about. The selectors are from the
    /// generator's own table.
    #[test]
    fn every_command_family_is_reached() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        seed(&mut core);
        let mut counter = 0;
        let mut succeeded: BTreeSet<&'static str> = BTreeSet::new();
        // Each kind is tried with a spread of selectors, in a fixed order that lets the earlier
        // ones create what the later ones need.
        let order: [u8; 43] = [
            0, 26, 17, 4, 8, 8, 8, 36, 38, 9, 10, 12, 19, 20, 21, 22, 23, 11, 13, 14, 29, 30, 31,
            32, 33, 27, 28, 18, 25, 24, 15, 16, 6, 7, 5, 1, 2, 3, 37, 34, 35, 47, 40,
        ];
        for kind in order {
            // Moves and reorders need a pair of items that fits, which the diagonal of
            // selectors rarely finds: those are tried over every pair.
            let pairs: Vec<(u8, u8, u8)> = if matches!(kind, 13 | 14 | 31) {
                (0..8)
                    .flat_map(|b| (0..8).flat_map(move |c| (0..3).map(move |d| (b, c, d))))
                    .collect()
            } else {
                (0..12u8)
                    .map(|b| (b, b.wrapping_mul(3), b.wrapping_add(5)))
                    .collect()
            };
            for (b, c, d) in pairs {
                let Some(next) = command(&world(&core), &mut counter, [kind, b, c, d]) else {
                    continue;
                };
                let name = next.name();
                if let Ok(done) = core.execute(&author(1), next)
                    && done.change.is_some()
                {
                    succeeded.insert(name);
                }
                assert_equals_rebuild(&core, name);
            }
        }
        let batch = command(&world(&core), &mut counter, [39, 8, 9, 10]).unwrap();
        assert!(core.execute(&author(1), batch).unwrap().change.is_some());
        succeeded.insert("batch");

        // The view commands run in a fixed sequence in which each one has to be emitted by the
        // generator, accepted by the core and commit a change, and the index equals a rebuild
        // after each.
        let mut view_command = |core: &mut Core, op: [u8; 4], name: &'static str| {
            let next = command(&world(core), &mut counter, op)
                .unwrap_or_else(|| panic!("the generator emits no {name} for {op:?}"));
            assert_eq!(next.name(), name);
            let done = core
                .execute(&author(1), next)
                .unwrap_or_else(|error| panic!("{name} was refused: {error}"));
            assert!(done.change.is_some(), "{name} committed nothing");
            assert_equals_rebuild(core, name);
            succeeded.insert(name);
            done
        };
        let created_view = |done: &keel_core::Executed| match done.created.as_slice() {
            [ChangedEntity::View(id)] => *id,
            other => panic!("not exactly one created view: {other:?}"),
        };
        // Which selector picks the view among all of them, and among the live ones.
        let among_all = |core: &Core, id: ViewId| {
            let at = world(core).views.iter().position(|view| view.id == id);
            u8::try_from(at.expect("the view is listed")).unwrap()
        };
        let among_live = |core: &Core, id: ViewId| {
            let at = world(core)
                .live_views()
                .iter()
                .position(|view| view.id == id);
            u8::try_from(at.expect("the view is live")).unwrap()
        };
        let first = created_view(&view_command(&mut core, [41, 0, 1, 2], "create_view"));
        let second = created_view(&view_command(&mut core, [41, 1, 2, 3], "create_view"));
        let pick = among_all(&core, first);
        view_command(&mut core, [42, pick, 0, 0], "rename_view");
        view_command(&mut core, [43, pick, 0, 0], "update_view");
        // Moves the first view behind the second: `c % 3 == 1` puts it after the mate that `d`
        // picks among the other live views of its scope.
        let scope = world(&core)
            .views
            .iter()
            .find(|view| view.id == first)
            .map(|view| view.scope)
            .unwrap();
        let mates: Vec<ViewId> = world(&core)
            .live_views()
            .into_iter()
            .filter(|view| view.id != first && view.scope == scope)
            .map(|view| view.id)
            .collect();
        let behind = u8::try_from(mates.iter().position(|id| *id == second).unwrap()).unwrap();
        let pick = among_live(&core, first);
        view_command(&mut core, [44, pick, 1, behind], "reorder_view");
        let pick = among_all(&core, second);
        view_command(&mut core, [45, pick, 0, 0], "delete_view");
        view_command(&mut core, [46, pick, 0, 0], "restore_view");

        let expected: BTreeSet<&str> = [
            "rename_workspace",
            "create_person",
            "update_person",
            "delete_person",
            "restore_person",
            "create_project",
            "rename_project",
            "delete_project",
            "restore_project",
            "set_project_key_prefix",
            "create_item",
            "update_item",
            "set_description",
            "set_status",
            "set_assignees",
            "move_item",
            "reorder_item",
            "delete_item",
            "restore_item",
            "create_workflow",
            "rename_workflow",
            "add_status",
            "rename_status",
            "reorder_status",
            "set_status_category",
            "set_transitions",
            "delete_status",
            "set_project_workflow",
            "create_field",
            "rename_field",
            "set_field_required",
            "add_field_option",
            "rename_field_option",
            "reorder_field_option",
            "delete_field_option",
            "change_field_type",
            "delete_field",
            "restore_field",
            "enable_field_for_project",
            "disable_field_for_project",
            "set_field_value",
            "create_view",
            "rename_view",
            "update_view",
            "reorder_view",
            "delete_view",
            "restore_view",
            "batch",
        ]
        .into_iter()
        .collect();
        let missing: Vec<&&str> = expected.difference(&succeeded).collect();
        assert!(
            missing.is_empty(),
            "the generator never made these succeed: {missing:?}"
        );
    }

    // ---- the benchmark ---------------------------------------------------------------------------

    fn p95(mut times: Vec<Duration>) -> Duration {
        times.sort();
        times[(times.len() * 95).div_ceil(100) - 1]
    }

    /// Commands on a workspace of 10,000 items (10 projects of 1,000 tasks), each including its
    /// index update. Run with
    /// `cargo test --release -p keel-core --test index -- --ignored --nocapture benchmark`.
    ///
    /// The p95 of the commands that edit one item and of `CreateItem` is asserted. `CreateItem`
    /// finds the rank of the new item from the highest ranks the core kept from the commands
    /// before it, so it does not read the nodes of the document.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_command_with_10k_items() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let mut tasks: Vec<NodeId> = Vec::new();
        let mut flat_project = None;
        for project in 0..10 {
            run(
                &mut core,
                create_project(&format!("Project {project}"), &format!("P{}", key(project))),
            );
            let id = projects(&core, false).last().unwrap().id;
            flat_project.get_or_insert(id);
            for _ in 0..2 {
                let commands = (0..500)
                    .map(|n| create_item(NodeKind::Task, id, &format!("Task {n}")))
                    .collect();
                let done = run(&mut core, Command::Batch { commands });
                tasks.extend(done.created.iter().filter_map(|entity| match entity {
                    ChangedEntity::Item(id) => Some(*id),
                    _ => None,
                }));
            }
        }
        assert_eq!(tasks.len(), 10_000);
        assert_equals_rebuild(&core, "benchmark setup");
        let person: PersonId = people(&core, false)[0].id;

        let mut measure = |label: &str, make: &mut dyn FnMut(usize, NodeId) -> Command| {
            let mut times = Vec::new();
            for (at, task) in tasks.iter().step_by(50).enumerate() {
                let command = make(at, *task);
                let start = Instant::now();
                let done = core.execute(&author(1), command).unwrap();
                times.push(start.elapsed());
                assert!(done.change.is_some());
            }
            let p = p95(times.clone());
            let max = times.iter().max().unwrap();
            println!("{label}: {} commands, p95 {p:?}, max {max:?}", times.len());
            p
        };
        let retitle_p95 = measure("update_item (retitle)", &mut |at, task| {
            retitle(task, &format!("Retitled {at}"))
        });
        let describe_p95 = measure("set_description", &mut |at, task| Command::SetDescription {
            id: task,
            text: format!("A description {at}"),
        });
        let assign_p95 = measure("set_assignees", &mut |_, task| Command::SetAssignees {
            id: task,
            persons: BTreeSet::from([person]),
        });
        let project = flat_project.unwrap();
        let create_p95 = measure("create_item (last of 1000)", &mut |at, _| {
            create_item(NodeKind::Task, project, &format!("New {at}"))
        });
        println!(
            "p95: update {retitle_p95:?}, description {describe_p95:?}, assignees {assign_p95:?}, create {create_p95:?}"
        );
        let slowest = retitle_p95
            .max(describe_p95)
            .max(assign_p95)
            .max(create_p95);
        assert!(
            slowest <= Duration::from_millis(20),
            "a command on 10,000 items took {slowest:?} at p95"
        );
    }
}

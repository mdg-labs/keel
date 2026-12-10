//! The index: kept current by every command and import, caught up when the workspace is opened,
//! answered from only when it records the document's version, and cheap enough per command.
//!
//! Every test works in a temporary directory it creates and removes. `crash_between_commit_and_index`
//! starts this test binary again, running only `child_process`, which does what the
//! `KEEL_INDEX_CHILD` variable names; the child is killed and waited for when its guard drops.

#![allow(clippy::too_many_lines)]

mod common;

mod index {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Child, Command as Process, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use keel_core::{
        ChangedEntity, Command, CompactionPolicy, Core, FieldDef, FieldType, KeelError, LocalDate,
        Node, NodeId, NodeKind, Patch, Person, PersonId, PersonKind, Priority, Query, QueryResult,
        SYSTEM_PERSON, StatusCategory, SteppingClock, Timestamp, Version, Workflow,
    };
    use keel_index::Index;
    use keel_store::test_support::{Migration, Registry};
    use keel_store::{PeerPolicy, Store};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, author, child_ids, children, config, copy_dir, create, create_item, create_person,
        create_project, make, people, project_id, projects, retitle,
    };

    const CHILD_ENV: &str = "KEEL_INDEX_CHILD";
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

    fn spawn_child(spec: &[&str]) -> Guard {
        let child = Process::new(std::env::current_exe().unwrap())
            .args(["--exact", "index::child_process", "--nocapture"])
            .env(CHILD_ENV, spec.join("|"))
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
        let Ok(spec) = std::env::var(CHILD_ENV) else {
            return;
        };
        let parts: Vec<&str> = spec.split('|').collect();
        let dir = PathBuf::from(parts[1]);
        match parts[0] {
            // Makes one commit durable and dies before the index is updated for it.
            "abort_after_commit" => {
                let mut core = Core::open(&dir, config(1, 300)).unwrap();
                let project = project_id(&core, "KEEL");
                core.set_after_commit_hook(|| std::process::abort());
                let _ = core.execute(&author(1), create_item(NodeKind::Task, project, parts[2]));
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

        let mut child = spawn_child(&["abort_after_commit", dir.to_str().unwrap(), "Lost"]);
        assert!(
            !wait_exit(&mut child).success(),
            "the child was meant to abort"
        );

        // The commit is durable and the index file was not updated for it: it still records an
        // older document version and does not hold the item.
        {
            let (stale, _) = Index::open(&dir.join("index.sqlite"), &[]).unwrap();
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
        // with the new state.
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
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
            assert_ne!(event.entities.len(), 0);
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

        let third = make(&mut core, NodeKind::Task, keel, "Third");
        run(&mut core, retitle(first, "Renamed"));
        run(
            &mut core,
            Command::MoveItem {
                id: first,
                new_parent: keel,
                after: None,
            },
        );
        run(&mut core, Command::DeleteItem { id: second });
        assert_eq!(titles(&core, keel), ["Third", "Renamed"]);
        run(&mut core, Command::RestoreItem { id: second });
        let _ = third;
        assert_eq!(seen.load(Ordering::SeqCst), 5);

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

        // The rows of the subtree are not touched by deleting its root.
        let nodes_before = core.index_dump().unwrap().unwrap()["nodes"].clone();
        let subtree = |rows: &[String]| -> Vec<String> {
            rows.iter()
                .filter(|row| row.contains("'Sub A'") || row.contains("'Sub B'"))
                .cloned()
                .collect()
        };

        // Deleting the task hides its subtasks from the default listing, and so do all of its
        // own ancestors being deleted; restoring brings them back.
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
        assert_eq!(
            subtree(&nodes_before),
            subtree(&core.index_dump().unwrap().unwrap()["nodes"])
        );
        assert_equals_rebuild(&core, "task deleted");

        run(&mut core, Command::RestoreItem { id: task });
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
        let index_file = dir.join("index.sqlite");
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
            fs::read(dir.join("index.sqlite.corrupt")).unwrap(),
            b"this is not an index"
        );
        drop(core);

        // An index of another workspace's history: rebuilt as well.
        let other = tmp.path("other");
        let mut elsewhere = create(&other);
        run(&mut elsewhere, create_project("Else", "ELSE"));
        drop(elsewhere);
        fs::copy(other.join("index.sqlite"), &index_file).unwrap();
        let core = Core::open(&dir, config(1, 604)).unwrap();
        assert_eq!(titles(&core, keel), ["One", "Two"]);
        assert_equals_rebuild(&core, "foreign index");
        assert_eq!(projects(&core, false).len(), 1);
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
        from: 1,
        to: 2,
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

    /// The files of the index in `dir` with their bytes.
    fn index_files(dir: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                name.starts_with("index.sqlite")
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
        // A client that knows schema version 2 migrates the workspace; this one opens it
        // read-only.
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &Registry::new(TO_V2, 2),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        // An index file that is there is not opened, read or changed.
        let files = index_files(&dir);
        assert!(files.contains_key("index.sqlite"));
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

    #[test]
    fn a_command_that_changes_nothing_does_not_touch_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = make(&mut core, NodeKind::Task, keel, "One");
        let wal = dir.join("index.sqlite-wal");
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
        for n in 0..12 {
            make(&mut core, NodeKind::Task, keel, &format!("Task {n}"));
            assert_equals_rebuild(&core, &format!("after command {n}"));
        }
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

    // ---- a random sequence of commands ---------------------------------------------------------

    /// What the generator picks its targets from, read from the document.
    struct World {
        people: Vec<Person>,
        projects: Vec<Node>,
        /// Every item, deleted and hidden ones included, with its parent.
        nodes: Vec<(Node, NodeId)>,
        workflows: Vec<Workflow>,
        fields: Vec<FieldDef>,
    }

    fn world(core: &Core) -> World {
        let projects = projects(core, true);
        let mut nodes = Vec::new();
        let mut stack: Vec<NodeId> = projects.iter().map(|project| project.id).collect();
        while let Some(parent) = stack.pop() {
            for child in children(core, parent, true) {
                stack.push(child.id);
                nodes.push((child, parent));
            }
        }
        let workflows = match core
            .query(&Query::ListWorkflows {
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Workflows(found) => found,
            other => panic!("not workflows: {other:?}"),
        };
        let fields = match core
            .query(&Query::ListFields {
                project: None,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Fields(found) => found,
            other => panic!("not fields: {other:?}"),
        };
        World {
            people: people(core, true),
            projects,
            nodes,
            workflows,
            fields,
        }
    }

    fn pick<T>(items: &[T], selector: u8) -> Option<&T> {
        if items.is_empty() {
            None
        } else {
            items.get(usize::from(selector) % items.len())
        }
    }

    impl World {
        /// Every node a command can be aimed at: projects and items.
        fn everything(&self) -> Vec<&Node> {
            self.projects
                .iter()
                .chain(self.nodes.iter().map(|(node, _)| node))
                .collect()
        }

        fn parent_of(&self, id: NodeId) -> Option<NodeId> {
            self.nodes
                .iter()
                .find(|(node, _)| node.id == id)
                .map(|(_, parent)| *parent)
        }

        fn project_of(&self, id: NodeId) -> Option<&Node> {
            let mut current = id;
            while let Some(parent) = self.parent_of(current) {
                current = parent;
            }
            self.projects.iter().find(|project| project.id == current)
        }

        fn workflow(&self, project: Option<&Node>) -> Option<&Workflow> {
            let flow = project?.workflow?;
            self.workflows.iter().find(|workflow| workflow.id == flow)
        }

        fn live_workflows(&self) -> Vec<&Workflow> {
            self.workflows
                .iter()
                .filter(|workflow| workflow.is_live())
                .collect()
        }

        fn live_people(&self) -> Vec<&Person> {
            self.people
                .iter()
                .filter(|person| person.is_live())
                .collect()
        }

        fn live_fields(&self) -> Vec<&FieldDef> {
            self.fields.iter().filter(|field| field.is_live()).collect()
        }
    }

    /// A project key prefix that has not been used: letters only, derived from `n`.
    fn key(n: u32) -> String {
        let mut letters = String::from("K");
        let mut rest = n;
        loop {
            letters.push(char::from(b'A' + u8::try_from(rest % 26).unwrap()));
            rest /= 26;
            if rest == 0 {
                return letters;
            }
        }
    }

    fn date(b: u8, c: u8) -> LocalDate {
        LocalDate::new(2026, 1 + b % 12, 1 + c % 28).unwrap()
    }

    fn value_for(world: &World, field: &FieldDef, b: u8, c: u8, n: u32) -> Value {
        match field.field_type {
            FieldType::Text => json!(format!("v{n}")),
            FieldType::Number => json!(f64::from(c)),
            FieldType::Date => json!(date(b, c).to_string()),
            FieldType::SingleSelect => match pick(&field.live_options(), c) {
                Some(option) => json!(option.id.to_string()),
                None => Value::Null,
            },
            FieldType::MultiSelect => {
                let options = field.live_options();
                let first = pick(&options, c).map(|option| option.id.to_string());
                let second = pick(&options, c.wrapping_add(1)).map(|option| option.id.to_string());
                let mut chosen: Vec<String> = first.into_iter().chain(second).collect();
                chosen.dedup();
                json!(chosen)
            }
            FieldType::Person => match pick(&world.live_people(), c) {
                Some(person) => json!(person.id.to_string()),
                None => Value::Null,
            },
            FieldType::Checkbox => json!(c.is_multiple_of(2)),
            FieldType::Url => json!(format!("https://example.com/{n}")),
        }
    }

    const FIELD_TYPES: [FieldType; 8] = [
        FieldType::Text,
        FieldType::Number,
        FieldType::Date,
        FieldType::SingleSelect,
        FieldType::MultiSelect,
        FieldType::Person,
        FieldType::Checkbox,
        FieldType::Url,
    ];

    const CATEGORIES: [StatusCategory; 3] = [
        StatusCategory::Todo,
        StatusCategory::InProgress,
        StatusCategory::Done,
    ];

    /// A command built from four selector bytes and the document as it is; `None` when there is
    /// nothing for it to be aimed at. Many commands are refused (a move into the item's own
    /// subtree, a rename of a deleted item): the property holds for those too, since they must
    /// leave the index as it was.
    #[allow(clippy::cognitive_complexity)]
    fn command(world: &World, counter: &mut u32, op: [u8; 4]) -> Option<Command> {
        *counter += 1;
        let n = *counter;
        let [kind, b, c, d] = op;
        let everything = world.everything();
        let items: Vec<&Node> = world.nodes.iter().map(|(node, _)| node).collect();
        let live_workflows = world.live_workflows();
        Some(match kind % 41 {
            0 => Command::CreatePerson {
                kind: if b % 2 == 0 {
                    PersonKind::Human
                } else {
                    PersonKind::Agent
                },
                display_name: format!("Person {n}"),
                email: (c % 2 == 0).then(|| format!("p{n}@example.com")),
            },
            1 => Command::UpdatePerson {
                id: pick(&world.people, b)?.id,
                display_name: format!("Renamed {n}"),
                email: (c % 2 == 0).then(|| format!("r{n}@example.com")),
            },
            2 => Command::DeletePerson {
                id: pick(&world.live_people(), b)?.id,
            },
            3 => Command::RestorePerson {
                id: pick(
                    &world
                        .people
                        .iter()
                        .filter(|person| !person.is_live())
                        .collect::<Vec<_>>(),
                    b,
                )?
                .id,
            },
            4 => Command::CreateProject {
                name: format!("Project {n}"),
                key_prefix: key(n),
                workflow: if c % 2 == 0 {
                    pick(&live_workflows, b).map(|workflow| workflow.id)
                } else {
                    None
                },
            },
            5 => Command::RenameProject {
                id: pick(&world.projects, b)?.id,
                name: format!("Project renamed {n}"),
            },
            6 => Command::DeleteProject {
                id: pick(&world.projects, b)?.id,
            },
            7 => Command::RestoreProject {
                id: pick(&world.projects, b)?.id,
            },
            8 => {
                let parent = pick(&everything, b)?;
                let siblings: Vec<&Node> = world
                    .nodes
                    .iter()
                    .filter(|(_, up)| *up == parent.id)
                    .map(|(node, _)| node)
                    .collect();
                let kind = match parent.kind {
                    NodeKind::Project if c % 2 == 0 => NodeKind::Epic,
                    NodeKind::Project | NodeKind::Epic => NodeKind::Task,
                    NodeKind::Task | NodeKind::Subtask => NodeKind::Subtask,
                };
                let flow = world.workflow(world.project_of(parent.id));
                Command::CreateItem {
                    kind,
                    parent: parent.id,
                    title: format!("Item {n}"),
                    after: if d % 3 == 0 {
                        pick(&siblings, d).map(|node| node.id)
                    } else {
                        None
                    },
                    status: if d % 4 == 1 {
                        flow.and_then(|flow| pick(&flow.live_statuses(), c).map(|s| s.id))
                    } else {
                        None
                    },
                    assignees: if c % 3 == 0 {
                        pick(&world.live_people(), d)
                            .map(|person| person.id)
                            .into_iter()
                            .collect()
                    } else {
                        BTreeSet::new()
                    },
                    start_date: (d % 5 == 0).then(|| date(b, c)),
                    due_date: None,
                    priority: (c % 2 == 1).then_some(Priority::High),
                    fields: BTreeMap::new(),
                }
            }
            9 => Command::UpdateItem {
                id: pick(&items, b)?.id,
                title: (c % 3 != 0).then(|| format!("Retitled {n}")),
                start_date: match c % 3 {
                    0 => Patch::Set(date(b, d)),
                    1 => Patch::Clear,
                    _ => Patch::Keep,
                },
                due_date: if d % 2 == 0 {
                    Patch::Set(LocalDate::new(2027, 1 + b % 12, 1 + c % 28).unwrap())
                } else {
                    Patch::Keep
                },
                priority: match d % 3 {
                    0 => Patch::Set(Priority::Urgent),
                    1 => Patch::Clear,
                    _ => Patch::Keep,
                },
            },
            10 => Command::SetDescription {
                id: pick(&items, b)?.id,
                text: format!("description {n} with words{c}"),
            },
            11 => {
                let item = pick(&items, b)?;
                let flow = world.workflow(world.project_of(item.id));
                let status = match flow {
                    Some(flow) if c % 5 != 0 => pick(&flow.live_statuses(), c)?.id,
                    _ => pick(&pick(&live_workflows, c)?.live_statuses(), d)?.id,
                };
                Command::SetStatus {
                    id: item.id,
                    status,
                }
            }
            12 => Command::SetAssignees {
                id: pick(&items, b)?.id,
                persons: world
                    .live_people()
                    .into_iter()
                    .enumerate()
                    .filter(|(at, _)| (usize::from(c) + at) % 2 == 0)
                    .map(|(_, person)| person.id)
                    .collect(),
            },
            13 => {
                let item = pick(&items, b)?;
                // Mostly within the item's own project, which is where a move can succeed.
                let project = world.project_of(item.id).map(|project| project.id);
                let candidates: Vec<&Node> = everything
                    .iter()
                    .copied()
                    .filter(|node| d % 5 == 4 || world.project_of(node.id).map(|p| p.id) == project)
                    .collect();
                let target = *pick(&candidates, c)?;
                let siblings: Vec<&Node> = world
                    .nodes
                    .iter()
                    .filter(|(_, up)| *up == target.id)
                    .map(|(node, _)| node)
                    .collect();
                Command::MoveItem {
                    id: item.id,
                    new_parent: target.id,
                    after: if d % 2 == 0 {
                        pick(&siblings, d).map(|node| node.id)
                    } else {
                        None
                    },
                }
            }
            14 => {
                let item = pick(&items, b)?;
                let mates: Vec<&Node> = items
                    .iter()
                    .copied()
                    .filter(|other| other.id != item.id)
                    .collect();
                Command::ReorderItem {
                    id: item.id,
                    between: match c % 3 {
                        0 => (None, None),
                        1 => (pick(&mates, d).map(|node| node.id), None),
                        _ => (None, pick(&mates, d).map(|node| node.id)),
                    },
                }
            }
            15 => Command::DeleteItem {
                id: pick(&items, b)?.id,
            },
            16 => Command::RestoreItem {
                id: pick(&items, b)?.id,
            },
            17 => Command::CreateWorkflow {
                name: format!("Workflow {n}"),
                statuses: (0..3 + usize::from(b % 3))
                    .map(|at| keel_core::NewStatus {
                        name: format!("Status {n}.{at}"),
                        category: match (at, c % 2) {
                            (0, _) | (1, 1) => StatusCategory::Todo,
                            (1, _) => StatusCategory::InProgress,
                            (2, _) => StatusCategory::Done,
                            _ => CATEGORIES[usize::from(d) % 3],
                        },
                        color: "gray".to_owned(),
                    })
                    .collect(),
            },
            18 => Command::RenameWorkflow {
                id: pick(&live_workflows, b)?.id,
                name: format!("Workflow renamed {n}"),
            },
            19 => Command::AddStatus {
                workflow: pick(&live_workflows, b)?.id,
                name: format!("Added {n}"),
                category: CATEGORIES[usize::from(c) % 3],
                color: "blue".to_owned(),
                after: None,
            },
            20 => {
                let flow = pick(&live_workflows, b)?;
                Command::RenameStatus {
                    status: pick(&flow.live_statuses(), c)?.id,
                    name: format!("Status renamed {n}"),
                }
            }
            21 => {
                let flow = pick(&live_workflows, b)?;
                let statuses = flow.live_statuses();
                Command::ReorderStatus {
                    status: pick(&statuses, c)?.id,
                    between: (None, pick(&statuses, d).map(|status| status.id)),
                }
            }
            22 => {
                let flow = pick(&live_workflows, b)?;
                Command::SetStatusCategory {
                    status: pick(&flow.live_statuses(), c)?.id,
                    category: CATEGORIES[usize::from(d) % 3],
                }
            }
            23 => {
                let flow = pick(&live_workflows, b)?;
                let statuses = flow.live_statuses();
                Command::SetTransitions {
                    workflow: flow.id,
                    transitions: (c % 2 == 0).then(|| {
                        statuses
                            .iter()
                            .zip(statuses.iter().skip(1))
                            .map(|(from, to)| (from.id, to.id))
                            .collect()
                    }),
                }
            }
            24 => {
                let flow = pick(&live_workflows, b)?;
                let statuses = flow.live_statuses();
                let status = pick(&statuses, c)?;
                let to = statuses
                    .iter()
                    .filter(|other| other.id != status.id)
                    .nth(usize::from(d) % statuses.len().max(1))
                    .or_else(|| statuses.iter().find(|other| other.id != status.id))?;
                Command::DeleteStatus {
                    status: status.id,
                    move_items_to: to.id,
                }
            }
            25 => {
                let project = pick(&world.projects, b)?;
                let old = world.workflow(Some(project))?;
                let others: Vec<&Workflow> = live_workflows
                    .iter()
                    .copied()
                    .filter(|flow| flow.id != old.id)
                    .collect();
                let new = *pick(&others, c)?;
                let targets = new.live_statuses();
                Command::SetProjectWorkflow {
                    project: project.id,
                    workflow: new.id,
                    mapping: old
                        .statuses
                        .iter()
                        .enumerate()
                        .map(|(at, status)| {
                            (status.id, targets[(usize::from(d) + at) % targets.len()].id)
                        })
                        .collect(),
                }
            }
            26 => {
                let field_type = FIELD_TYPES[usize::from(b) % 8];
                Command::CreateField {
                    name: format!("Field {n}"),
                    field_type,
                    options: if field_type.has_options() {
                        vec!["Red".to_owned(), "Green".to_owned()]
                    } else {
                        Vec::new()
                    },
                }
            }
            27 => Command::RenameField {
                field: pick(&world.live_fields(), b)?.id,
                name: format!("Field renamed {n}"),
            },
            28 => Command::SetFieldRequired {
                field: pick(&world.live_fields(), b)?.id,
                required: c % 2 == 0,
            },
            29 => Command::AddFieldOption {
                field: pick(&world.live_fields(), b)?.id,
                name: format!("Option {n}"),
                after: None,
            },
            30 => {
                let field = *pick(&world.live_fields(), b)?;
                Command::RenameFieldOption {
                    field: field.id,
                    option: pick(&field.live_options(), c)?.id,
                    name: format!("Option renamed {n}"),
                }
            }
            31 => {
                let field = *pick(&world.live_fields(), b)?;
                let options = field.live_options();
                Command::ReorderFieldOption {
                    field: field.id,
                    option: pick(&options, c)?.id,
                    between: (None, pick(&options, d).map(|option| option.id)),
                }
            }
            32 => {
                let field = *pick(&world.live_fields(), b)?;
                Command::DeleteFieldOption {
                    field: field.id,
                    option: pick(&field.live_options(), c)?.id,
                }
            }
            33 => Command::ChangeFieldType {
                field: pick(&world.live_fields(), b)?.id,
                new_type: FIELD_TYPES[usize::from(c) % 8],
            },
            34 => Command::DeleteField {
                field: pick(&world.live_fields(), b)?.id,
            },
            35 => Command::RestoreField {
                field: pick(
                    &world
                        .fields
                        .iter()
                        .filter(|field| !field.is_live())
                        .collect::<Vec<_>>(),
                    b,
                )?
                .id,
            },
            36 => Command::EnableFieldForProject {
                field: pick(&world.live_fields(), b)?.id,
                project: pick(&world.projects, c)?.id,
            },
            37 => Command::DisableFieldForProject {
                field: pick(&world.live_fields(), b)?.id,
                project: pick(&world.projects, c)?.id,
            },
            38 => {
                let item = pick(&items, b)?;
                let field = *pick(&world.live_fields(), c)?;
                Command::SetFieldValue {
                    item: item.id,
                    field: field.id,
                    value: (d % 5 != 0).then(|| value_for(world, field, c, d, n)),
                }
            }
            39 => {
                let mut inner = Vec::new();
                for sub in [[b, c, d, kind], [d, kind, b, c]] {
                    let sub = [
                        if sub[0] % 41 == 39 { 40 } else { sub[0] },
                        sub[1],
                        sub[2],
                        sub[3],
                    ];
                    inner.extend(command(world, counter, sub));
                }
                if inner.is_empty() {
                    return None;
                }
                Command::Batch { commands: inner }
            }
            _ => Command::RenameWorkspace {
                name: format!("Workspace {n}"),
            },
        })
    }

    /// The setup every sequence starts from: a project with an epic, tasks and a subtask, a
    /// second person, a select field enabled for the project with a value set.
    fn seed(core: &mut Core) -> NodeId {
        run(core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(core, "ALPHA");
        run(core, create_person(PersonKind::Human, "Bob"));
        let epic = make(core, NodeKind::Epic, alpha, "Epic");
        let task = make(core, NodeKind::Task, epic, "Task");
        make(core, NodeKind::Subtask, task, "Subtask");
        make(core, NodeKind::Task, alpha, "Loose task");
        let done = run(
            core,
            Command::CreateField {
                name: "Pick".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["A".to_owned(), "B".to_owned()],
            },
        );
        let Some(ChangedEntity::Field(field)) = done.created.first().copied() else {
            panic!("no field created");
        };
        run(
            core,
            Command::EnableFieldForProject {
                field,
                project: alpha,
            },
        );
        alpha
    }

    /// What the default listing of every node should show, computed from the document alone.
    fn expected_listing(world: &World, core: &Core) -> BTreeMap<NodeId, Vec<NodeId>> {
        let deleted: BTreeSet<NodeId> = world
            .everything()
            .into_iter()
            .filter(|node| !node.is_live())
            .map(|node| node.id)
            .collect();
        let hidden = |id: NodeId| {
            let mut current = Some(id);
            while let Some(at) = current {
                if deleted.contains(&at) {
                    return true;
                }
                current = world.parent_of(at);
            }
            false
        };
        world
            .everything()
            .into_iter()
            .map(|parent| {
                let shown = if hidden(parent.id) {
                    Vec::new()
                } else {
                    children(core, parent.id, true)
                        .into_iter()
                        .filter(Node::is_live)
                        .map(|node| node.id)
                        .collect()
                };
                (parent.id, shown)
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

        let after = world(&core);
        let wanted = expected_listing(&after, &core);
        for (parent, shown) in wanted {
            prop_assert_eq!(child_ids(&core, parent), shown, "listing of {}", parent);
        }
        drop(core);
        let reopened = Core::open(&dir, config(1, 900)).unwrap();
        prop_assert!(reopened.index_is_current());
        prop_assert_eq!(
            reopened.index_dump().unwrap().unwrap(),
            reopened.rebuilt_index_dump().unwrap()
        );
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn incremental_equals_rebuild(ops in proptest::collection::vec(any::<[u8; 4]>(), 1..24)) {
            check_sequence(&ops)?;
        }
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
        let order: [u8; 41] = [
            0, 26, 17, 4, 8, 8, 8, 36, 38, 9, 10, 12, 19, 20, 21, 22, 23, 11, 13, 14, 29, 30, 31,
            32, 33, 27, 28, 18, 25, 24, 15, 16, 6, 7, 5, 1, 2, 3, 37, 34, 35,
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
        let expected: BTreeSet<&str> = [
            "create_person",
            "update_person",
            "delete_person",
            "restore_person",
            "create_project",
            "rename_project",
            "delete_project",
            "restore_project",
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
    /// The p95 of the commands that edit one item is asserted. `CreateItem` is measured and
    /// printed but not asserted: its planning reads every node of the document to find the last
    /// rank of the project (see `Draft::rank_after_last`), which scales with the workspace and
    /// is not the index's cost.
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
        let slowest = retitle_p95.max(describe_p95).max(assign_p95);
        assert!(
            slowest <= Duration::from_millis(20),
            "a command on 10,000 items took {slowest:?} at p95"
        );
    }
}

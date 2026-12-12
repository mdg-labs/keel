//! The rank a new item gets is the one after every item of its project, deleted ones included,
//! whether the core finds it by reading the whole document or from the highest ranks it kept
//! from an earlier command. The kept ranks are used only for the document version they were
//! computed at, so every test here compares them, and the rank a create gives, with a full read
//! of the document.
//!
//! Every test works in a temporary directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod rank_cache {
    use keel_core::{Command, CompactionPolicy, Core, KeelError, NodeId, NodeKind, Place, Rank};
    use proptest::prelude::*;

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, created_item, item,
        make, project_id, retitle,
    };
    use crate::support::generator::{command, pick, seed, world};

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn rank(core: &Core, id: NodeId) -> Rank {
        item(core, id).rank
    }

    /// Asserts that what the core kept, when it holds anything for this document version, is
    /// what a read of the whole document gives. Returns whether it held anything.
    fn assert_kept_equals_scan(core: &Core, context: &str) -> bool {
        match core.cached_last_ranks() {
            Some(kept) => {
                assert_eq!(
                    kept,
                    core.scanned_last_ranks().unwrap(),
                    "{context}: the kept ranks differ from the document"
                );
                true
            }
            None => false,
        }
    }

    /// Creates a task in `project` and asserts that it got the rank after every item of the
    /// project that the document held, found by reading all of it.
    fn create_and_check(core: &mut Core, project: NodeId, title: &str) -> NodeId {
        create_and_check_as(core, 1, project, title)
    }

    /// [`create_and_check`] as person `by`.
    fn create_and_check_as(core: &mut Core, by: u32, project: NodeId, title: &str) -> NodeId {
        let before = core.scanned_last_ranks().unwrap().get(&project).cloned();
        let done = core
            .execute(&author(by), create_item(NodeKind::Task, project, title))
            .unwrap();
        let id = created_item(&done);
        assert_eq!(
            rank(core, id),
            before.as_ref().map_or_else(Rank::first, Rank::after),
            "rank of {title}"
        );
        assert!(
            assert_kept_equals_scan(core, title),
            "the kept ranks are used after {title}"
        );
        id
    }

    #[test]
    fn a_create_ranks_after_deleted_items_and_items_at_any_depth() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        run(&mut core, create_project("Other", "OTHER"));
        let other = project_id(&core, "OTHER");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, epic, "Task");
        let deep = make(&mut core, NodeKind::Subtask, task, "Deep");
        // The highest rank of the project is held by a deleted item at the deepest level.
        let deep_rank = rank(&core, deep);
        run(&mut core, Command::DeleteItem { id: deep });
        let after_deep = create_and_check(&mut core, keel, "After the deleted one");
        assert!(rank(&core, after_deep) > deep_rank);
        // Another project's items do not count, and a project without items starts at the first.
        let first_other = create_and_check(&mut core, other, "First of the other");
        assert_eq!(rank(&core, first_other), Rank::first());
        // The second create in a row is the one that can use the kept ranks.
        let again = create_and_check(&mut core, keel, "Again");
        assert!(rank(&core, again) > rank(&core, after_deep));
    }

    #[test]
    fn a_batch_ranks_each_item_after_the_ones_created_before_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        create_and_check(&mut core, keel, "Warm");
        let done = run(
            &mut core,
            Command::Batch {
                commands: (0..4)
                    .map(|n| create_item(NodeKind::Task, keel, &format!("Batch {n}")))
                    .collect(),
            },
        );
        let ranks: Vec<Rank> = done
            .created
            .iter()
            .filter_map(|entity| match entity {
                keel_core::ChangedEntity::Item(id) => Some(rank(&core, *id)),
                _ => None,
            })
            .collect();
        assert_eq!(ranks.len(), 4);
        assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(assert_kept_equals_scan(&core, "after the batch"));
        create_and_check(&mut core, keel, "After the batch");
    }

    #[test]
    fn commands_that_keep_every_rank_and_place_keep_the_ranks_for_the_next_create() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let one = create_and_check(&mut core, keel, "One");
        create_and_check(&mut core, keel, "Two");
        run(&mut core, retitle(one, "One, renamed"));
        assert!(assert_kept_equals_scan(&core, "after a retitle"));
        run(&mut core, Command::DeleteItem { id: one });
        assert!(assert_kept_equals_scan(&core, "after a delete"));
        run(&mut core, Command::RestoreItem { id: one });
        assert!(assert_kept_equals_scan(&core, "after a restore"));
        create_and_check(&mut core, keel, "Three");
    }

    #[test]
    fn a_reorder_that_lowers_the_highest_rank_is_not_remembered() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let a = create_and_check(&mut core, keel, "A");
        let b = create_and_check(&mut core, keel, "B");
        let last = create_and_check(&mut core, keel, "Last");
        // `Last` goes between `A` and `B`, so the highest rank of the project is `B`'s now.
        run(
            &mut core,
            Command::ReorderItem {
                id: last,
                between: (Some(a), Some(b)),
            },
        );
        assert!(rank(&core, last) < rank(&core, b));
        assert!(!assert_kept_equals_scan(&core, "after the reorder"));
        let next = create_and_check_cold(&mut core, keel, "Next");
        assert!(rank(&core, next) > rank(&core, b));
        assert!(assert_kept_equals_scan(&core, "after the create"));
    }

    /// [`create_and_check`] for a create that has to read the document first.
    fn create_and_check_cold(core: &mut Core, project: NodeId, title: &str) -> NodeId {
        assert!(core.cached_last_ranks().is_none());
        create_and_check(core, project, title)
    }

    #[test]
    fn a_change_of_parent_drops_the_kept_ranks() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        create_and_check(&mut core, keel, "Warm");
        run(
            &mut core,
            Command::MoveItem {
                id: task,
                new_parent: epic,
                place: Place::Last,
            },
        );
        assert!(!assert_kept_equals_scan(&core, "after the move"));
        create_and_check_cold(&mut core, keel, "After the move");
    }

    #[test]
    fn a_batch_that_is_refused_leaves_the_kept_ranks_as_they_were() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        create_and_check(&mut core, keel, "Warm");
        let kept = core.cached_last_ranks().unwrap();
        let refused = core.execute(
            &author(1),
            Command::Batch {
                commands: vec![
                    create_item(NodeKind::Task, keel, "Planned"),
                    create_item(NodeKind::Task, keel, "   "),
                ],
            },
        );
        assert!(
            matches!(refused, Err(KeelError::Validation(_))),
            "{refused:?}"
        );
        assert_eq!(core.cached_last_ranks(), Some(kept));
        assert!(assert_kept_equals_scan(&core, "after the refused batch"));
        create_and_check(&mut core, keel, "After the refused batch");
    }

    #[test]
    fn a_create_after_an_import_ranks_after_the_imported_items() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut origin = create(&dir);
        run(&mut origin, create_project("Keel", "KEEL"));
        let keel = project_id(&origin, "KEEL");
        make(&mut origin, NodeKind::Task, keel, "Shared");
        drop(origin);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut origin = Core::open(&dir, config(1, 500)).unwrap();
        let mut replica = Core::open(&replica_dir, config(2, 501)).unwrap();

        // The replica holds the highest ranks of the project, then the origin makes more.
        create_and_check_as(&mut replica, 2, keel, "Replica one");
        let before = origin.version().unwrap();
        let mut last = None;
        for n in 0..3 {
            last = Some(create_and_check(&mut origin, keel, &format!("Origin {n}")));
        }
        let last = last.unwrap();
        let blob = origin.export_updates_since(&before).unwrap();
        assert!(replica.import_updates(&blob).unwrap().changed);

        // The replica kept ranks for its version before the import; they are not used now.
        assert!(replica.cached_last_ranks().is_none());
        let after = create_and_check_as(&mut replica, 2, keel, "After the import");
        assert!(rank(&replica, after) > rank(&replica, last));
    }

    #[test]
    fn a_create_after_a_reopen_reads_the_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        create_and_check(&mut core, keel, "One");
        create_and_check(&mut core, keel, "Two");
        drop(core);
        let mut reopened = Core::open(&dir, config(1, 600)).unwrap();
        assert!(reopened.cached_last_ranks().is_none());
        create_and_check_cold(&mut reopened, keel, "After the reopen");
        create_and_check(&mut reopened, keel, "And again");
    }

    #[test]
    fn the_rank_does_not_depend_on_the_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        create_and_check(&mut core, keel, "One");
        // The index update after this create fails, and the index stays unavailable.
        core.fail_next_index_update();
        create_and_check(&mut core, keel, "Index fails after this one");
        assert!(!core.index_is_current());
        create_and_check(&mut core, keel, "While the index is unavailable");
    }

    #[test]
    fn another_process_changing_the_workspace_does_not_change_the_rank() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut a = create(&dir);
        run(&mut a, create_project("Keel", "KEEL"));
        let keel = project_id(&a, "KEEL");
        create_and_check(&mut a, keel, "From A");
        // Another core on the same folder writes: this one's document does not change until
        // it imports, reopens or compacts, so its ranks stay what its own document holds.
        let mut b = Core::open(&dir, config(2, 800)).unwrap();
        b.execute(&author(2), create_item(NodeKind::Task, keel, "From B"))
            .unwrap();
        b.execute(
            &author(2),
            create_item(NodeKind::Task, keel, "From B again"),
        )
        .unwrap();
        assert!(assert_kept_equals_scan(&a, "while B writes"));
        create_and_check(&mut a, keel, "A again");
        // An import takes in B's changes: the next create reads them.
        let blob = b.export_updates_since(&a.version().unwrap()).unwrap();
        assert!(a.import_updates(&blob).unwrap().changed);
        assert!(a.cached_last_ranks().is_none());
        create_and_check_cold(&mut a, keel, "After B");
    }

    #[test]
    fn a_compaction_does_not_change_the_rank() {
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
            create_and_check(&mut core, keel, &format!("Task {n}"));
        }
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
            if let Some(kept) = core.cached_last_ranks() {
                prop_assert_eq!(
                    kept,
                    core.scanned_last_ranks().unwrap(),
                    "command {} ({}): the kept ranks differ from the document",
                    at,
                    name
                );
            }
            // Every third step also creates an item, which uses the kept ranks when there are
            // some.
            if op[3] % 3 == 0 {
                let w = world(&core);
                let Some(project) = pick(&w.projects, op[2]) else {
                    continue;
                };
                let before = core.scanned_last_ranks().unwrap().get(&project.id).cloned();
                match core.execute(&author(1), create_item(NodeKind::Task, project.id, "Probe")) {
                    Ok(done) => {
                        let id = crate::common::created_item(&done);
                        prop_assert_eq!(
                            rank(&core, id),
                            before.as_ref().map_or_else(Rank::first, Rank::after),
                            "command {} ({}): rank of the probe",
                            at,
                            name
                        );
                    }
                    Err(KeelError::Validation(_) | KeelError::NotFound { .. }) => {}
                    Err(other) => {
                        return Err(TestCaseError::fail(format!("probe {at}: {other}")));
                    }
                }
            }
        }
        // A reopened core reads the document and agrees with what the first one kept.
        let kept = core.cached_last_ranks();
        let scanned = core.scanned_last_ranks().unwrap();
        drop(core);
        let reopened = Core::open(&dir, config(1, 900)).unwrap();
        prop_assert!(reopened.cached_last_ranks().is_none());
        prop_assert_eq!(reopened.scanned_last_ranks().unwrap(), scanned.clone());
        if let Some(kept) = kept {
            prop_assert_eq!(kept, scanned);
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn kept_ranks_equal_the_scan_across_random_commands(
            ops in proptest::collection::vec(any::<[u8; 4]>(), 1..32)
        ) {
            check_sequence(&ops)?;
        }
    }
}

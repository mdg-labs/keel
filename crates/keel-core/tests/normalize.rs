//! Merge normalization: the states a merge of two replicas leaves in the document that no
//! command writes, the system-authored repairs, and the read-time interpretations of the states
//! that are tolerated (ARCHITECTURE.md section 4.1).
//!
//! The scenarios run two `Core`s on separate temporary directories that exchange updates, and
//! assert on both. Every test works in a temporary directory it creates and removes. The
//! benchmark is ignored by default: `cargo test --release -p keel-core --test normalize --
//! --ignored --nocapture benchmark`.

#![allow(clippy::too_many_lines)]

mod common;

mod normalize {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use keel_core::normalize::{MAX_PASSES, check_invariants};
    use keel_core::{
        AuthorContext, Client, Command, CommandId, Core, CustomOp, FieldId, FieldType, Filter,
        HistoryEntity, Imported, ItemQuery, KeelError, Marker, NamedEntity, NewStatus, Node,
        NodeId, NodeKind, Page, PeerId, Place, Predicate, Query, QueryResult, Rank, SYSTEM_PERSON,
        SeededIdSource, StatusCategory, StatusId, TextOp, Timestamp, ValidationError, Violation,
        Workflow, WorkflowError, WorkflowId,
    };
    use keel_domain::{Handling, IdSourceExt};
    use keel_store::test_support::{Migration, on_lock_busy};
    use keel_store::{PeerPolicy, Position, Store};
    use serde_json::json;

    use crate::common::{
        TempDir, author, child_ids, children, config, copy_dir, create, create_item,
        create_project, get_item, item, list_workflows, make, project, project_id,
    };

    // ---- helpers -------------------------------------------------------------------------

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    /// Two replicas of one workspace, `a` writing as person 1 and `b` as person 2. `setup` runs
    /// on the workspace before it is copied.
    struct Pair {
        tmp: TempDir,
        a_dir: PathBuf,
        a: Core,
        b: Core,
    }

    fn pair(setup: impl FnOnce(&mut Core)) -> Pair {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        setup(&mut base);
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let a = Core::open(&a_dir, config(1, 11)).unwrap();
        let b = Core::open(&b_dir, config(2, 22)).unwrap();
        Pair { tmp, a_dir, a, b }
    }

    fn make_as(
        core: &mut Core,
        person: u32,
        kind: NodeKind,
        parent: NodeId,
        title: &str,
    ) -> NodeId {
        let done = core
            .execute(&author(person), create_item(kind, parent, title))
            .unwrap();
        crate::common::created_item(&done)
    }

    /// Each replica takes in what the other has, once. Returns what `a` and `b` imported.
    fn exchange(a: &mut Core, b: &mut Core) -> (Imported, Imported) {
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let into_b = b.import_updates(&for_b).unwrap();
        let into_a = a.import_updates(&for_a).unwrap();
        (into_a, into_b)
    }

    /// Exchanges until both replicas hold the same document, which takes the repairs each made
    /// on its own into the other. Fails when that is not so after a few rounds.
    fn settle(a: &mut Core, b: &mut Core) {
        for _ in 0..4 {
            exchange(a, b);
            if a.version().unwrap() == b.version().unwrap() {
                assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
                return;
            }
        }
        panic!("the replicas did not converge");
    }

    fn violations(core: &Core, handling: Handling) -> Vec<Violation> {
        core.check_invariants()
            .unwrap()
            .into_iter()
            .filter(|violation| violation.handling() == handling)
            .collect()
    }

    /// The core holds no violation that is repaired or unhandled.
    fn assert_clean(core: &Core) {
        assert_eq!(violations(core, Handling::Repaired), []);
        assert_eq!(violations(core, Handling::Unhandled), []);
    }

    fn query(filter: Filter) -> ItemQuery {
        ItemQuery {
            filter,
            page: Page {
                limit: 500,
                offset: 0,
            },
            ..ItemQuery::default()
        }
    }

    fn ids(core: &Core, filter: Filter) -> Vec<NodeId> {
        match core.query(&Query::Items(query(filter))).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node.id).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    fn predicate(predicate: Predicate) -> Filter {
        Filter::Predicate(predicate)
    }

    fn marked(core: &Core) -> Vec<Marker> {
        match core.query(&Query::Markers { nodes: None }).unwrap() {
            QueryResult::Markers(found) => found,
            other => panic!("not markers: {other:?}"),
        }
    }

    /// The markers of the nodes a client shows, through the public query.
    fn marked_for(core: &Core, nodes: &[NodeId]) -> Vec<Marker> {
        match core
            .query(&Query::Markers {
                nodes: Some(nodes.to_vec()),
            })
            .unwrap()
        {
            QueryResult::Markers(found) => found,
            other => panic!("not markers: {other:?}"),
        }
    }

    fn key_of(core: &Core, id: NodeId) -> String {
        item(core, id).key.to_string()
    }

    fn counter(core: &Core, project_id: NodeId) -> u32 {
        project(core, project_id).unwrap().next_item_number.unwrap()
    }

    fn workflow_of(core: &Core) -> Workflow {
        list_workflows(core, false).remove(0)
    }

    fn status_in(workflow: &Workflow, category: StatusCategory) -> StatusId {
        workflow
            .live_statuses()
            .into_iter()
            .find(|status| status.category == category)
            .unwrap()
            .id
    }

    fn field_id(core: &Core, name: &str) -> FieldId {
        match core
            .query(&Query::ListFields {
                project: None,
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Fields(fields) => {
                fields
                    .into_iter()
                    .find(|field| field.name == name)
                    .unwrap_or_else(|| panic!("no field {name}"))
                    .id
            }
            other => panic!("not fields: {other:?}"),
        }
    }

    fn keel(core: &mut Core) -> NodeId {
        run(core, create_project("Keel", "KEEL"));
        project_id(core, "KEEL")
    }

    /// The document without the `peers` table, which records who wrote and so differs between
    /// replicas that did not write the same commits.
    fn without_peers(mut export: serde_json::Value) -> serde_json::Value {
        if let Some(root) = export.as_object_mut() {
            root.remove("peers");
        }
        export
    }

    fn history_of(core: &Core, id: NodeId) -> Vec<keel_core::HistoryEntry> {
        match core
            .query(&Query::History {
                entity: HistoryEntity::Node(id),
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => page.entries,
            other => panic!("not history: {other:?}"),
        }
    }

    fn assert_index_current(core: &Core, context: &str) {
        assert!(core.index_is_current(), "{context}: the index is stale");
        let held = core.index_dump().unwrap().expect("a current index");
        let fresh = core.rebuilt_index_dump().unwrap();
        for (table, rows) in &fresh {
            assert_eq!(held.get(table), Some(rows), "{context}: table {table}");
        }
    }

    /// Writes below the command layer, as a client that does not know the rules would; the
    /// folder must not be open.
    fn write_raw(
        dir: &Path,
        person: u32,
        write: impl FnOnce(&mut keel_store::WorkspaceDoc) -> Result<(), keel_store::StoreError>,
    ) {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(person))).unwrap();
        let id: CommandId = SeededIdSource::new(900).next_id();
        let meta =
            keel_domain::CommitMeta::new(id, author(person), "foreign", Timestamp::from_millis(5));
        store.command(&meta, write).unwrap();
    }

    // ---- status_deleted_vs_set -----------------------------------------------------------

    #[test]
    fn status_deleted_vs_set() {
        let mut review = None;
        let mut task = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let workflow = workflow_of(core);
            let done = run(
                core,
                Command::AddStatus {
                    workflow: workflow.id,
                    name: "Review".to_owned(),
                    category: StatusCategory::InProgress,
                    color: "blue".to_owned(),
                    after: None,
                },
            );
            review = done.created.iter().find_map(|entity| match entity {
                keel_core::ChangedEntity::Status(id) => Some(*id),
                _ => None,
            });
            task = Some(make(core, NodeKind::Task, keel, "Task"));
        });
        let (review, task) = (review.unwrap(), task.unwrap());
        let workflow = workflow_of(&p.a);
        let todo = status_in(&workflow, StatusCategory::Todo);
        let doing = workflow
            .live_statuses()
            .into_iter()
            .find(|status| status.name == "In progress")
            .unwrap()
            .id;

        // A deletes the status (moving its items); B moves the task onto it.
        run(
            &mut p.a,
            Command::DeleteStatus {
                status: review,
                move_items_to: todo,
            },
        );
        p.b.execute(
            &author(2),
            Command::SetStatus {
                id: task,
                status: review,
            },
        )
        .unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        assert_eq!(p.a.version().unwrap(), p.b.version().unwrap());

        for core in [&p.a, &p.b] {
            // The stored status is the deleted one; nothing was written to change it.
            assert_eq!(item(core, task).status, Some(review));
            // Both replicas show the task in the first live status of the same category.
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Status {
                        statuses: vec![doing]
                    })
                ),
                [task]
            );
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Status {
                        statuses: vec![review]
                    })
                ),
                []
            );
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::StatusCategory {
                        categories: vec![StatusCategory::InProgress]
                    })
                ),
                [task]
            );
            assert!(
                violations(core, Handling::Tolerated).contains(&Violation::StatusDeleted {
                    item: task,
                    status: review
                })
            );
            assert_clean(core);
        }
    }

    // ---- the status of a previous workflow ------------------------------------------------

    /// Two replicas: one switches the project to a second workflow, the other moves the task to
    /// the `done` status of the old one with enough commands that its write is the last one.
    fn workflow_switch_pair() -> (Pair, NodeId, NodeId, Workflow, Workflow) {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let task = make(core, NodeKind::Task, keel, "Task");
            let statuses = |names: [(&str, StatusCategory); 3]| {
                names
                    .into_iter()
                    .map(|(name, category)| NewStatus {
                        name: name.to_owned(),
                        category,
                        color: String::new(),
                    })
                    .collect::<Vec<_>>()
            };
            run(
                core,
                Command::CreateWorkflow {
                    name: "Second".to_owned(),
                    statuses: statuses([
                        ("Open", StatusCategory::Todo),
                        ("Busy", StatusCategory::InProgress),
                        ("Closed", StatusCategory::Done),
                    ]),
                },
            );
            made = Some((keel, task));
        });
        let (keel, task) = made.unwrap();
        let flows = list_workflows(&p.a, false);
        let old = flows
            .iter()
            .find(|flow| flow.name != "Second")
            .unwrap()
            .clone();
        let new = flows
            .iter()
            .find(|flow| flow.name == "Second")
            .unwrap()
            .clone();
        run(
            &mut p.a,
            Command::SetProjectWorkflow {
                project: keel,
                workflow: new.id,
                mapping: BTreeMap::from([(
                    status_in(&old, StatusCategory::Todo),
                    status_in(&new, StatusCategory::Todo),
                )]),
            },
        );
        for status in [
            StatusCategory::InProgress,
            StatusCategory::Todo,
            StatusCategory::InProgress,
            StatusCategory::Done,
        ] {
            p.b.execute(
                &author(2),
                Command::SetStatus {
                    id: task,
                    status: status_in(&old, status),
                },
            )
            .unwrap();
        }
        (p, keel, task, old, new)
    }

    #[test]
    fn status_of_previous_workflow() {
        let (mut p, _keel, task, old, new) = workflow_switch_pair();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        let held = status_in(&old, StatusCategory::Done);
        let closed = status_in(&new, StatusCategory::Done);
        for core in [&p.a, &p.b] {
            assert_eq!(item(core, task).status, Some(held), "nothing was written");
            // The old `done` status reads as the new workflow's `done` status, not its `todo`.
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Status {
                        statuses: vec![closed]
                    })
                ),
                [task]
            );
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::StatusCategory {
                        categories: vec![StatusCategory::Done]
                    })
                ),
                [task]
            );
            assert!(violations(core, Handling::Tolerated).contains(
                &Violation::StatusOfOtherWorkflow {
                    item: task,
                    status: held,
                    workflow: old.id
                }
            ));
            assert_clean(core);
        }
        // `SetStatus` moves it from the status it is shown with: an allow-list that only lets a
        // `done` item move on to `in progress` accepts the move.
        let busy = status_in(&new, StatusCategory::InProgress);
        run(
            &mut p.a,
            Command::SetTransitions {
                workflow: new.id,
                transitions: Some(vec![(closed, busy)]),
            },
        );
        run(
            &mut p.a,
            Command::SetStatus {
                id: task,
                status: busy,
            },
        );
        assert_eq!(item(&p.a, task).status, Some(busy));
    }

    // ---- parent_deleted_vs_child_moved -----------------------------------------------------

    #[test]
    fn parent_deleted_vs_child_moved() {
        let mut ids_made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Epic");
            let task = make(core, NodeKind::Task, keel, "Task");
            let other = make(core, NodeKind::Task, keel, "Other");
            ids_made = Some((keel, epic, task, other));
        });
        let (keel, epic, task, other) = ids_made.unwrap();
        run(&mut p.a, Command::DeleteItem { id: epic });
        p.b.execute(
            &author(2),
            Command::MoveItem {
                id: task,
                new_parent: epic,
                place: Place::Last,
            },
        )
        .unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );

        for core in [&p.a, &p.b] {
            // The task stays live, and the tree keeps it under the deleted epic.
            assert!(get_item(core, task, true).unwrap().node.is_live());
            assert_eq!(get_item(core, task, true).unwrap().parent, epic);
            // It is listed under the project, with its sibling.
            let under_project = ids(core, predicate(Predicate::Parent { parent: Some(keel) }));
            assert_eq!(
                under_project.iter().copied().collect::<BTreeSet<_>>(),
                BTreeSet::from([task, other])
            );
            assert!(
                ids(
                    core,
                    predicate(Predicate::Project {
                        projects: vec![keel]
                    })
                )
                .contains(&task)
            );
            assert_eq!(
                ids(core, predicate(Predicate::Parent { parent: Some(epic) })),
                []
            );
            assert!(violations(core, Handling::Tolerated).contains(
                &Violation::UnderDeletedParent {
                    node: task,
                    parent: epic
                }
            ));
            assert_clean(core);
        }

        // Restoring the epic shows the task under the epic again.
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert_eq!(
            ids(&p.a, predicate(Predicate::Parent { parent: Some(epic) })),
            [task]
        );
        assert_eq!(
            ids(&p.a, predicate(Predicate::Parent { parent: Some(keel) })),
            [epic, other]
        );
        assert_eq!(child_ids(&p.a, epic), [task]);
    }

    #[test]
    fn deleting_a_task_deletes_its_subtasks_and_restoring_it_restores_them() {
        let mut p = pair(|_| {});
        let keel = keel(&mut p.a);
        let task = make(&mut p.a, NodeKind::Task, keel, "Task");
        let sub = make(&mut p.a, NodeKind::Subtask, task, "Sub");
        let before = run(&mut p.a, Command::DeleteItem { id: task });
        assert_eq!(
            before.changed,
            [
                keel_core::ChangedEntity::Item(task),
                keel_core::ChangedEntity::Item(sub)
            ]
        );
        let subtasks = predicate(Predicate::Kind {
            kinds: vec![NodeKind::Subtask],
        });
        assert_eq!(ids(&p.a, subtasks.clone()), []);
        assert!(get_item(&p.a, sub, false).is_none());
        run(&mut p.a, Command::RestoreItem { id: task });
        assert_eq!(ids(&p.a, subtasks), [sub]);
    }

    // ---- misplaced_kind ---------------------------------------------------------------------

    #[test]
    fn misplaced_kind() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        let keel = keel(&mut base);
        let task = make(&mut base, NodeKind::Task, keel, "Task");
        let sub = make(&mut base, NodeKind::Subtask, task, "Sub");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        // A client that does not know the hierarchy rules moves the subtask under the project.
        write_raw(&b_dir, 2, |doc| {
            doc.move_node(sub, Some(keel), Position::Last)
        });
        let mut a = Core::open(&a_dir, config(1, 11)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 22)).unwrap();
        let (into_a, into_b) = exchange(&mut a, &mut b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        assert_eq!(a.version().unwrap(), b.version().unwrap());

        for core in [&a, &b] {
            assert!(marked(core).contains(&Marker::Misplaced { node: sub }));
            // A client that lists the project's children gets the marker for the page it
            // shows, and none for the task, which is where it belongs.
            let page = [task, sub];
            assert_eq!(marked_for(core, &page), [Marker::Misplaced { node: sub }]);
            // Nothing moved it: the tree still has it directly under the project.
            assert!(
                children(core, keel, true).iter().any(|node| node.id == sub),
                "the subtask is a child of the project"
            );
            assert_eq!(child_ids(core, task), Vec::<NodeId>::new());
            assert_eq!(violations(core, Handling::Unhandled), []);
        }
    }

    // ---- duplicate_keys ----------------------------------------------------------------------

    /// Two replicas that each create an item in a project whose counter is at 7.
    fn duplicate_pair() -> (Pair, NodeId, NodeId, NodeId) {
        let mut project_made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            for n in 1..=6 {
                make(core, NodeKind::Task, keel, &format!("Existing {n}"));
            }
            project_made = Some(keel);
        });
        let keel = project_made.unwrap();
        let from_a = make_as(&mut p.a, 1, NodeKind::Task, keel, "From A");
        let from_b = make_as(&mut p.b, 2, NodeKind::Task, keel, "From B");
        assert_eq!(key_of(&p.a, from_a), "KEEL-7");
        assert_eq!(key_of(&p.b, from_b), "KEEL-7");
        (p, keel, from_a, from_b)
    }

    /// Which of two items was created later, by `(created_at, id)`.
    fn later(core: &Core, x: NodeId, y: NodeId) -> (NodeId, NodeId) {
        let order = |id: NodeId| {
            let audit = get_item(core, id, true).unwrap().node.audit;
            (audit.created_at, id)
        };
        if order(x) < order(y) { (x, y) } else { (y, x) }
    }

    #[test]
    fn duplicate_keys() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        // Each replica repaired on its own, with two commits of the system: the keys, and the
        // ranks that tie as well.
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (2, 2)
        );
        assert!(into_a.normalized.settled && into_b.normalized.settled);
        settle(&mut p.a, &mut p.b);

        let (first, second) = later(&p.a, from_a, from_b);
        for core in [&p.a, &p.b] {
            assert_eq!(
                key_of(core, first),
                "KEEL-7",
                "the earlier item keeps the key"
            );
            assert_eq!(
                key_of(core, second),
                "KEEL-8",
                "the later one gets the next free number"
            );
            // Its old key resolves: it is among the aliases.
            let aliases: Vec<String> = item(core, second)
                .key_aliases
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(aliases, ["KEEL-7"]);
            // The repair is nobody's edit: the item still reads as last changed when it was
            // created, by the person who created it.
            let audit = item(core, second).audit;
            assert_eq!(audit.updated_at, audit.created_at);
            assert_eq!(audit.updated_by, audit.created_by);
            assert_ne!(audit.updated_by, SYSTEM_PERSON);
            assert_eq!(item(core, first).key_aliases.len(), 0);
            assert_eq!(counter(core, keel), 9);
            assert_clean(core);
        }
        assert_index_current(&p.a, "a");
        assert_index_current(&p.b, "b");
    }

    #[test]
    fn three_replicas_with_one_key() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        let keel = keel(&mut base);
        make(&mut base, NodeKind::Task, keel, "Existing");
        drop(base);
        let (two_dir, three_dir) = (tmp.path("b"), tmp.path("c"));
        copy_dir(&a_dir, &two_dir);
        copy_dir(&a_dir, &three_dir);
        let mut one = Core::open(&a_dir, config(1, 11)).unwrap();
        let mut two = Core::open(&two_dir, config(2, 22)).unwrap();
        let mut three = Core::open(&three_dir, config(3, 33)).unwrap();
        let from_one = make_as(&mut one, 1, NodeKind::Task, keel, "From A");
        let from_two = make_as(&mut two, 2, NodeKind::Task, keel, "From B");
        let from_three = make_as(&mut three, 3, NodeKind::Task, keel, "From C");
        for _ in 0..5 {
            exchange(&mut one, &mut two);
            exchange(&mut two, &mut three);
            exchange(&mut one, &mut three);
        }
        assert_eq!(
            one.canonical_export().unwrap(),
            two.canonical_export().unwrap()
        );
        assert_eq!(
            two.canonical_export().unwrap(),
            three.canonical_export().unwrap()
        );
        let mut keys: Vec<String> = [from_one, from_two, from_three]
            .iter()
            .map(|id| key_of(&one, *id))
            .collect();
        keys.sort();
        assert_eq!(keys, ["KEEL-2", "KEEL-3", "KEEL-4"]);
        assert_eq!(counter(&one, keel), 5);
        for core in [&one, &two, &three] {
            assert_clean(core);
        }
    }

    #[test]
    fn a_new_conflict_while_a_repair_travels_is_repaired_by_the_next_pass() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        // A takes in B's item and repairs: the later of the two becomes KEEL-8.
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        let into_a = p.a.import_updates(&for_a).unwrap();
        assert_eq!(into_a.normalized.commits, 2);
        // B, which has not heard of the repair, creates another item: its counter is 8 too.
        let extra = make_as(&mut p.b, 2, NodeKind::Task, keel, "Extra from B");
        assert_eq!(key_of(&p.b, extra), "KEEL-8");
        settle(&mut p.a, &mut p.b);

        let mut keys: Vec<String> = [from_a, from_b, extra]
            .iter()
            .map(|id| key_of(&p.a, *id))
            .collect();
        keys.sort();
        assert_eq!(keys, ["KEEL-7", "KEEL-8", "KEEL-9"]);
        assert_eq!(counter(&p.a, keel), 10);
        assert_clean(&p.a);
        assert_clean(&p.b);
    }

    // ---- the key prefix of a project changes --------------------------------------------------

    fn set_prefix(project: NodeId, prefix: &str) -> Command {
        Command::SetProjectKeyPrefix {
            project,
            key_prefix: prefix.to_owned(),
        }
    }

    /// Two replicas of a project `KEEL` with six items (its counter is at 7).
    fn prefix_pair() -> (Pair, NodeId, Vec<NodeId>) {
        let mut made = None;
        let p = pair(|core| {
            let keel = keel(core);
            let items: Vec<NodeId> = (1..=6)
                .map(|n| make(core, NodeKind::Task, keel, &format!("Existing {n}")))
                .collect();
            made = Some((keel, items));
        });
        let (keel, items) = made.unwrap();
        (p, keel, items)
    }

    fn any_item(core: &Core, id: NodeId) -> Node {
        get_item(core, id, true)
            .unwrap_or_else(|| panic!("no item {id}"))
            .node
    }

    fn aliases_of(core: &Core, id: NodeId) -> Vec<String> {
        any_item(core, id)
            .key_aliases
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    fn resolved(core: &Core, key: &str) -> Option<NodeId> {
        let asked = Query::ItemByKey {
            key: key.to_owned(),
            include_deleted: true,
        };
        match core.query(&asked).unwrap() {
            QueryResult::Item(item) => item.map(|detail| detail.node.id),
            other => panic!("not an item: {other:?}"),
        }
    }

    /// Every item of the project, deleted ones included, at any depth.
    fn every_item(core: &Core, project: NodeId) -> Vec<Node> {
        let mut found = Vec::new();
        let mut stack = vec![project];
        while let Some(parent) = stack.pop() {
            for child in children(core, parent, true) {
                stack.push(child.id);
                found.push(child);
            }
        }
        found
    }

    /// Every item holds a key under its project's prefix, and no two hold one key.
    fn assert_keys_fit(core: &Core, project: NodeId) {
        let prefix = project_prefix(core, project);
        let items = every_item(core, project);
        let mut seen = BTreeSet::new();
        for node in &items {
            let text = node.key.to_string();
            assert!(
                text.starts_with(&format!("{prefix}-")),
                "{text} is not under {prefix}"
            );
            assert!(seen.insert(text.clone()), "{text} is held twice");
        }
    }

    fn project_prefix(core: &Core, project_id: NodeId) -> String {
        project(core, project_id).unwrap().key.to_string()
    }

    #[test]
    fn prefix_change_vs_item_create() {
        let (mut p, keel, items) = prefix_pair();
        run(&mut p.a, set_prefix(keel, "NEW"));
        let late = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late");
        assert_eq!(key_of(&p.b, late), "KEEL-7");

        // The third replica of the base that takes in both, and repairs once.
        let c_dir = p.tmp.path("c");
        copy_dir(&p.a_dir, &c_dir);
        let mut c = Core::open(&c_dir, config(3, 33)).unwrap();
        let blob_b = p.b.export_updates_since(&c.version().unwrap()).unwrap();
        let into_c = c.import_updates(&blob_b).unwrap();
        assert_eq!(into_c.normalized.commits, 1, "one commit rewrites the key");

        // A and B each repair before they hear of the other's repair, with the same commit.
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (1, 1)
        );
        assert!(into_a.normalized.settled && into_b.normalized.settled);
        settle(&mut p.a, &mut p.b);

        for core in [&p.a, &p.b, &c] {
            // The late item holds the project's new prefix with its number, and its old key.
            assert_eq!(project_prefix(core, keel), "NEW");
            assert_eq!(key_of(core, late), "NEW-7");
            assert_eq!(aliases_of(core, late), ["KEEL-7", "NEW-7"]);
            for (number, id) in (1..).zip(&items) {
                assert_eq!(key_of(core, *id), format!("NEW-{number}"));
                assert_eq!(
                    aliases_of(core, *id),
                    [format!("KEEL-{number}"), format!("NEW-{number}")]
                );
            }
            assert_keys_fit(core, keel);
            assert_eq!(counter(core, keel), 8);
            // Both keys resolve to the item, and the old one is the alias.
            assert_eq!(resolved(core, "KEEL-7"), Some(late));
            assert_eq!(resolved(core, "NEW-7"), Some(late));
            assert_clean(core);
        }
        assert_index_current(&p.a, "a");
        assert_index_current(&p.b, "b");
        // The repairs of the two replicas merge to the one repair.
        assert_eq!(
            without_peers(p.a.canonical_export().unwrap()),
            without_peers(c.canonical_export().unwrap())
        );
        // The repair is the system's, named like the other rewrites of keys, and nobody's edit.
        for entry in history_of(&p.a, late)
            .iter()
            .filter(|entry| entry.command == "normalize_keys")
        {
            assert_eq!(entry.author, SYSTEM_PERSON);
            assert_eq!(entry.client, Client::System);
        }
        assert!(
            history_of(&p.a, late)
                .iter()
                .any(|entry| entry.command == "normalize_keys"),
            "the repair is in the history of the item"
        );
        let audit = item(&p.a, late).audit;
        assert_eq!(
            (audit.updated_at, audit.updated_by),
            (audit.created_at, audit.created_by)
        );

        // A normalized document is not written again, by a further exchange or by an open.
        let version = p.a.version().unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        assert_eq!(p.a.version().unwrap(), version);
        drop(p.a);
        let reopened = Core::open(&p.a_dir, config(1, 12)).unwrap();
        assert_eq!(reopened.normalization().commits, 0);
        assert_eq!(reopened.version().unwrap(), version);
    }

    #[test]
    fn prefix_change_vs_item_create_with_the_new_prefix_taking_the_number_too() {
        let (mut p, keel, _items) = prefix_pair();
        // A changes the prefix and then creates an item, which takes NEW-7; B creates KEEL-7.
        run(&mut p.a, set_prefix(keel, "NEW"));
        let from_a = make_as(&mut p.a, 1, NodeKind::Task, keel, "From A");
        let from_b = make_as(&mut p.b, 2, NodeKind::Task, keel, "From B");
        assert_eq!(key_of(&p.a, from_a), "NEW-7");
        assert_eq!(key_of(&p.b, from_b), "KEEL-7");
        settle(&mut p.a, &mut p.b);

        // B's item is rewritten to NEW-7 and then collides with A's, so the later of the two by
        // `(created_at, id)` is renumbered by the repair of duplicate keys.
        let (first, second) = later(&p.a, from_a, from_b);
        for core in [&p.a, &p.b] {
            assert_eq!(key_of(core, first), "NEW-7");
            assert_eq!(key_of(core, second), "NEW-8");
            assert_keys_fit(core, keel);
            assert_eq!(counter(core, keel), 9);
            // What each of them resolves to: the old key to B's item, the key both held to the
            // item that keeps it.
            assert_eq!(resolved(core, "KEEL-7"), Some(from_b));
            assert_eq!(resolved(core, "NEW-7"), Some(first));
            assert_eq!(resolved(core, "NEW-8"), Some(second));
            // The aliases each item holds: B's item the key it was created under and the key the
            // repair gave it, whichever of the two it keeps; A's item the key the renumbering
            // gave up, if it is the later one. The key two items hold at once is the current key
            // of the earlier one and an alias of the other, and resolves to the earlier one.
            assert_eq!(aliases_of(core, from_b), ["KEEL-7", "NEW-7"]);
            let alias_of_a = if second == from_a {
                vec!["NEW-7".to_owned()]
            } else {
                Vec::new()
            };
            assert_eq!(aliases_of(core, from_a), alias_of_a);
            assert_clean(core);
        }
        assert_index_current(&p.a, "a");
        assert_index_current(&p.b, "b");
    }

    #[test]
    fn prefix_change_vs_item_create_of_an_item_that_is_deleted_or_hidden() {
        let (mut p, keel, _items) = prefix_pair();
        run(&mut p.a, set_prefix(keel, "NEW"));
        let task = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late task");
        let subtask = make_as(&mut p.b, 2, NodeKind::Subtask, task, "Late subtask");
        let deleted = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late and deleted");
        p.b.execute(&author(2), Command::DeleteItem { id: deleted })
            .unwrap();
        p.b.execute(&author(2), Command::DeleteItem { id: task })
            .unwrap();
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            for (id, key, alias) in [
                (task, "NEW-7", "KEEL-7"),
                (subtask, "NEW-8", "KEEL-8"),
                (deleted, "NEW-9", "KEEL-9"),
            ] {
                assert_eq!(any_item(core, id).key.to_string(), key);
                assert_eq!(aliases_of(core, id), [alias, key]);
                assert_eq!(resolved(core, alias), Some(id));
            }
            assert!(!any_item(core, subtask).is_live(), "the subtask is hidden");
            assert_keys_fit(core, keel);
            assert_clean(core);
        }
        assert_index_current(&p.a, "a");
    }

    #[test]
    fn prefix_change_vs_prefix_change_ends_with_the_prefix_the_project_holds() {
        // The replica that made more writes before it changed the prefix wins: the register of
        // the project's prefix keeps the value with the higher logical time.
        for a_wins in [true, false] {
            let (mut p, keel, items) = prefix_pair();
            // B creates an item under the old prefix and then changes the prefix to its own; A
            // changes it to another one without knowing of the item.
            let late = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late");
            let (more, more_by) = if a_wins { (&mut p.a, 1) } else { (&mut p.b, 2) };
            for n in 0..60 {
                more.execute(
                    &author(more_by),
                    Command::RenameProject {
                        id: keel,
                        name: format!("Keel {n}"),
                    },
                )
                .unwrap();
            }
            let (a_prefix, b_prefix) = ("AAA", "BBB");
            run(&mut p.a, set_prefix(keel, a_prefix));
            p.b.execute(&author(2), set_prefix(keel, b_prefix)).unwrap();
            settle(&mut p.a, &mut p.b);
            let winner = project_prefix(&p.a, keel);
            assert_eq!(winner, if a_wins { a_prefix } else { b_prefix });
            let loser = if a_wins { b_prefix } else { a_prefix };
            for core in [&p.a, &p.b] {
                assert_eq!(project_prefix(core, keel), winner);
                // Every item holds the winning prefix, including those the losing change
                // rewrote, and the key it had before both changes, and the key the losing
                // change gave it, resolve to it.
                for (number, id) in (1..).zip(items.iter().chain([&late])) {
                    assert_eq!(key_of(core, *id), format!("{winner}-{number}"));
                    let held = aliases_of(core, *id);
                    for key in [format!("KEEL-{number}"), format!("{winner}-{number}")] {
                        assert!(held.contains(&key), "{key} is not among {held:?}");
                    }
                    for prefix in ["KEEL", loser] {
                        // The losing change never saw the item that B created, unless it is B's.
                        if prefix == "AAA" && *id == late {
                            continue;
                        }
                        let key = format!("{prefix}-{number}");
                        assert_eq!(resolved(core, &key), Some(*id), "{key}");
                    }
                }
                assert_keys_fit(core, keel);
                assert_clean(core);
            }
            assert_index_current(&p.a, "a");
            assert_index_current(&p.b, "b");
        }
    }

    #[test]
    fn prefix_change_vs_project_delete() {
        let (mut p, keel, items) = prefix_pair();
        run(&mut p.a, set_prefix(keel, "NEW"));
        let late = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late");
        p.b.execute(&author(2), Command::DeleteProject { id: keel })
            .unwrap();
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            let merged = project(core, keel).unwrap();
            assert!(!merged.is_live(), "the project is deleted");
            assert_eq!(merged.key.to_string(), "NEW");
            for (number, id) in (1..).zip(items.iter().chain([&late])) {
                assert_eq!(any_item(core, *id).key.to_string(), format!("NEW-{number}"));
                assert_eq!(
                    aliases_of(core, *id),
                    [format!("KEEL-{number}"), format!("NEW-{number}")]
                );
            }
            assert_keys_fit(core, keel);
            assert_clean(core);
        }
        // The deleted project keeps the new prefix reserved.
        let refused =
            p.a.execute(&author(1), create_project("Again", "NEW"))
                .unwrap_err();
        assert!(matches!(
            refused,
            KeelError::Validation(ValidationError::KeyPrefixTaken(_))
        ));
        assert_index_current(&p.a, "a");
    }

    #[test]
    fn prefix_change_vs_project_create_with_the_new_prefix_leaves_a_duplicate_prefix() {
        let (mut p, keel, items) = prefix_pair();
        run(&mut p.a, set_prefix(keel, "NEW"));
        p.b.execute(&author(2), create_project("Other", "NEW"))
            .unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0),
            "a duplicate prefix is marked, not written"
        );
        assert_eq!(p.a.version().unwrap(), p.b.version().unwrap());
        let both: Vec<Node> = crate::common::projects(&p.a, false)
            .into_iter()
            .filter(|node| node.key.to_string() == "NEW")
            .collect();
        assert_eq!(both.len(), 2);
        let marked_project = both
            .iter()
            .max_by_key(|node| (node.audit.created_at, node.id))
            .unwrap()
            .id;
        for core in [&p.a, &p.b] {
            assert_eq!(
                marked(core),
                [Marker::DuplicatePrefix {
                    project: marked_project
                }]
            );
            assert_eq!(key_of(core, items[0]), "NEW-1");
            assert_clean(core);
        }
    }

    // ---- duplicate_prefix_cleared_by_rename ------------------------------------------------------

    #[test]
    fn duplicate_prefix_cleared_by_rename() {
        for rename_the_later in [true, false] {
            let mut p = pair(|_| {});
            run(&mut p.a, create_project("Alpha", "ZED"));
            p.b.execute(&author(2), create_project("Beta", "ZED"))
                .unwrap();
            exchange(&mut p.a, &mut p.b);
            let zed: Vec<Node> = crate::common::projects(&p.a, false)
                .into_iter()
                .filter(|node| node.key.to_string() == "ZED")
                .collect();
            assert_eq!(zed.len(), 2);
            let later_project = zed
                .iter()
                .max_by_key(|node| (node.audit.created_at, node.id))
                .unwrap()
                .id;
            let earlier_project = zed.iter().find(|node| node.id != later_project).unwrap().id;
            for core in [&p.a, &p.b] {
                assert_eq!(
                    marked(core),
                    [Marker::DuplicatePrefix {
                        project: later_project
                    }]
                );
            }
            // Either replica changes the prefix of one of the two: the marker is gone on both.
            let renamed = if rename_the_later {
                later_project
            } else {
                earlier_project
            };
            p.a.execute(&author(1), set_prefix(renamed, "ZEE")).unwrap();
            exchange(&mut p.a, &mut p.b);
            for core in [&p.a, &p.b] {
                assert_eq!(marked(core), [], "later renamed: {rename_the_later}");
                assert_eq!(marked_for(core, &[later_project, earlier_project]), []);
                assert_eq!(project_prefix(core, renamed), "ZEE");
                assert_clean(core);
            }
        }
    }

    // ---- a failed repair of the prefix ------------------------------------------------------------

    #[test]
    fn a_failed_prefix_repair_leaves_the_import_standing_and_the_next_open_repairs() {
        let (mut p, keel, _items) = prefix_pair();
        run(&mut p.a, set_prefix(keel, "NEW"));
        let late = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late");
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        // The repair's commit fails after its first write.
        p.a.fail_next_repair(0, 1, MAX_PASSES);
        let into_a = p.a.import_updates(&for_a).unwrap();
        assert!(into_a.changed);
        assert!(into_a.normalized.error.is_some(), "{:?}", into_a.normalized);
        assert!(!into_a.normalized.settled);
        assert_eq!(into_a.normalized.commits, 0);
        // The half-written commit is dropped: the item still holds the old key.
        assert_eq!(key_of(&p.a, late), "KEEL-7");
        assert_eq!(aliases_of(&p.a, late), Vec::<String>::new());
        assert_index_current(&p.a, "after the failed repair");

        drop(p.a);
        let mut a = Core::open(&p.a_dir, config(1, 12)).unwrap();
        assert_eq!(a.normalization().commits, 1);
        assert!(a.normalization().settled);
        assert_eq!(key_of(&a, late), "NEW-7");
        assert_eq!(aliases_of(&a, late), ["KEEL-7", "NEW-7"]);
        assert_index_current(&a, "after the open");
        settle(&mut a, &mut p.b);
        assert_keys_fit(&a, keel);
        assert_clean(&a);
    }

    #[test]
    fn a_prefix_repair_of_many_items_is_several_commits() {
        // 520 items under the old prefix: the 520 keys do not fit one commit.
        let mut project_made = None;
        let mut p = pair(|core| project_made = Some(keel(core)));
        let keel = project_made.unwrap();
        run(&mut p.a, set_prefix(keel, "NEW"));
        let batch = Command::Batch {
            commands: (0..520)
                .map(|i| create_item(NodeKind::Task, keel, &format!("Item {i}")))
                .collect(),
        };
        p.b.execute(&author(2), batch).unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (2, 2),
            "500 keys and 20 keys"
        );
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert_keys_fit(core, keel);
            assert_eq!(every_item(core, keel).len(), 520);
            assert_clean(core);
        }
    }

    // ---- repairs_idempotent --------------------------------------------------------------------

    #[test]
    fn repairs_idempotent() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        // A third replica of the base that takes in both changes and repairs once.
        let c_dir = p.tmp.path("c");
        copy_dir(&p.a_dir, &c_dir);
        let mut c = Core::open(&c_dir, config(3, 33)).unwrap();
        let blob_a = p.a.export_updates_since(&c.version().unwrap()).unwrap();
        let blob_b = p.b.export_updates_since(&c.version().unwrap()).unwrap();
        c.import_updates(&blob_a).unwrap();
        let into_c = c.import_updates(&blob_b).unwrap();
        assert_eq!(
            into_c.normalized.commits, 2,
            "one repair: the keys and the ranks"
        );

        // A and B each repair before they hear of the other's repair.
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (2, 2)
        );
        assert_ne!(
            p.a.version().unwrap(),
            p.b.version().unwrap(),
            "the two repairs have not been exchanged yet"
        );
        settle(&mut p.a, &mut p.b);

        // The merge of the two repairs is the single repair: no double renumbering.
        assert_eq!(
            without_peers(p.a.canonical_export().unwrap()),
            without_peers(c.canonical_export().unwrap())
        );
        let (first, second) = later(&p.a, from_a, from_b);
        assert_eq!(key_of(&p.a, first), "KEEL-7");
        assert_eq!(key_of(&p.a, second), "KEEL-8");
        assert_eq!(counter(&p.a, keel), 9);
        // The pass after the exchange found nothing to repair.
        assert_eq!(
            p.a.check_invariants().unwrap(),
            c.check_invariants().unwrap()
        );
    }

    // ---- ties between ranks ---------------------------------------------------------------------

    #[test]
    fn equal_ranks_are_respaced_and_a_reorder_between_them_works() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        let rank = |core: &Core, id: NodeId| item(core, id).rank;
        assert_eq!(rank(&p.a, from_a), rank(&p.b, from_b), "the ranks tie");
        let tied = rank(&p.a, from_a);
        let highest_before = p.a.scanned_last_ranks().unwrap();
        let order_before: Vec<NodeId> = {
            let mut tied = vec![from_a, from_b];
            tied.sort();
            tied
        };
        settle(&mut p.a, &mut p.b);

        for core in [&p.a, &p.b] {
            assert_clean(core);
            let ranks: BTreeSet<Rank> = [from_a, from_b].iter().map(|id| rank(core, *id)).collect();
            assert_eq!(ranks.len(), 2, "the ranks differ now");
            // Nobody changed place: the order the tie was read in, by ID, is still the order.
            let listed: Vec<NodeId> = ids(
                core,
                predicate(Predicate::Kind {
                    kinds: vec![NodeKind::Task],
                }),
            )
            .into_iter()
            .filter(|id| *id == from_a || *id == from_b)
            .collect();
            assert_eq!(listed, order_before);
        }
        // The item with the higher ID keeps the rank, the other went below it, and the highest
        // rank of the project, which new items are placed after, is the one it was.
        let (low, high) = (rank(&p.a, order_before[0]), rank(&p.a, order_before[1]));
        assert_eq!(high, tied);
        assert!(low < high);
        assert_eq!(p.a.scanned_last_ranks().unwrap(), highest_before);

        // A reorder between the two formerly tied neighbours works.
        let between = make(&mut p.a, NodeKind::Task, keel, "Between");
        run(
            &mut p.a,
            Command::ReorderItem {
                id: between,
                between: (Some(order_before[0]), Some(order_before[1])),
            },
        );
        let placed = rank(&p.a, between);
        assert!(low < placed && placed < high);
    }

    #[test]
    fn chunked_repairs() {
        // 520 items on each side: the 520 renumbers do not fit one commit.
        let mut project_made = None;
        let mut p = pair(|core| project_made = Some(keel(core)));
        let keel = project_made.unwrap();
        let batch = |n: usize| Command::Batch {
            commands: (0..n)
                .map(|i| create_item(NodeKind::Task, keel, &format!("Item {i}")))
                .collect(),
        };
        p.a.execute(&author(1), batch(520)).unwrap();
        p.b.execute(&author(2), batch(520)).unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        // Two commits of keys (500 and 20 renumbers, the counter in the last), and two of ranks.
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (4, 4)
        );
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert_clean(core);
            assert_eq!(counter(core, keel), 1_041);
            let keys: BTreeSet<String> = children(core, keel, false)
                .into_iter()
                .map(|node| node.key.to_string())
                .collect();
            assert_eq!(keys.len(), 1_040, "every item has its own key");
        }
    }

    // ---- type_change_vs_edit -----------------------------------------------------------------

    #[test]
    fn type_change_vs_edit() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            run(
                core,
                Command::CreateField {
                    name: "Size".to_owned(),
                    field_type: FieldType::Number,
                    options: Vec::new(),
                },
            );
            let size = field_id(core, "Size");
            run(
                core,
                Command::EnableFieldForProject {
                    field: size,
                    project: keel,
                },
            );
            let task = make(core, NodeKind::Task, keel, "Task");
            made = Some((size, task));
        });
        let (size, task) = made.unwrap();
        run(
            &mut p.a,
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Text,
            },
        );
        p.b.execute(
            &author(2),
            Command::SetFieldValue {
                item: task,
                field: size,
                value: Some(json!(9)),
            },
        )
        .unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        for core in [&p.a, &p.b] {
            // The value is in the document, as a number.
            assert!(item(core, task).field_values.contains_key(&size));
            // It reads as empty: it is found as empty, and by no text search.
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Custom {
                        field: size,
                        op: CustomOp::IsEmpty
                    })
                ),
                ids(
                    core,
                    predicate(Predicate::Kind {
                        kinds: vec![NodeKind::Project, NodeKind::Task]
                    })
                )
            );
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Custom {
                        field: size,
                        op: CustomOp::Text {
                            op: TextOp::Contains,
                            value: "9".to_owned()
                        }
                    })
                ),
                []
            );
            assert!(
                violations(core, Handling::Tolerated).contains(&Violation::StaleFieldValue {
                    item: task,
                    field: size
                })
            );
            assert_clean(core);
        }
    }

    // ---- markers -------------------------------------------------------------------------------

    #[test]
    fn markers() {
        // Two replicas create a project with the same prefix.
        {
            let mut p = pair(|_| {});
            run(&mut p.a, create_project("Alpha", "ZED"));
            p.b.execute(&author(2), create_project("Beta", "ZED"))
                .unwrap();
            let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
            assert_eq!(
                (into_a.normalized.commits, into_b.normalized.commits),
                (0, 0)
            );
            assert_eq!(p.a.version().unwrap(), p.b.version().unwrap(), "no write");
            let zed: Vec<Node> = crate::common::projects(&p.a, false)
                .into_iter()
                .filter(|node| node.key.to_string() == "ZED")
                .collect();
            assert_eq!(zed.len(), 2);
            let later_project = zed
                .iter()
                .max_by_key(|node| (node.audit.created_at, node.id))
                .unwrap()
                .id;
            for core in [&p.a, &p.b] {
                assert_eq!(
                    marked(core),
                    [Marker::DuplicatePrefix {
                        project: later_project
                    }]
                );
                // The same marker, asked for the projects a client lists.
                let listed: Vec<NodeId> = zed.iter().map(|node| node.id).collect();
                assert_eq!(
                    marked_for(core, &listed),
                    [Marker::DuplicatePrefix {
                        project: later_project
                    }]
                );
                assert_clean(core);
            }
        }
        // Two replicas add a status with the same name.
        {
            let mut p = pair(|core| {
                keel(core);
            });
            let workflow = workflow_of(&p.a);
            let add = |name: &str| Command::AddStatus {
                workflow: workflow.id,
                name: name.to_owned(),
                category: StatusCategory::InProgress,
                color: String::new(),
                after: None,
            };
            run(&mut p.a, add("Review"));
            p.b.execute(&author(2), add("review")).unwrap();
            let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
            assert_eq!(
                (into_a.normalized.commits, into_b.normalized.commits),
                (0, 0)
            );
            assert_eq!(p.a.version().unwrap(), p.b.version().unwrap(), "no write");
            let merged = workflow_of(&p.a);
            let reviews: Vec<&keel_core::Status> = merged
                .live_statuses()
                .into_iter()
                .filter(|status| status.name.to_lowercase() == "review")
                .collect();
            assert_eq!(reviews.len(), 2);
            for core in [&p.a, &p.b] {
                assert_eq!(
                    marked(core),
                    [Marker::DuplicateName {
                        entity: NamedEntity::Status {
                            workflow: merged.id,
                            status: reviews[1].id
                        }
                    }]
                );
                assert_clean(core);
            }
        }
        // One replica makes a field required while the other creates an item without it.
        {
            let mut made = None;
            let mut p = pair(|core| {
                let keel = keel(core);
                run(
                    core,
                    Command::CreateField {
                        name: "Notes".to_owned(),
                        field_type: FieldType::Text,
                        options: Vec::new(),
                    },
                );
                let notes = field_id(core, "Notes");
                run(
                    core,
                    Command::EnableFieldForProject {
                        field: notes,
                        project: keel,
                    },
                );
                made = Some((keel, notes));
            });
            let (keel, notes) = made.unwrap();
            run(
                &mut p.a,
                Command::SetFieldRequired {
                    field: notes,
                    required: true,
                },
            );
            let bare = make_as(&mut p.b, 2, NodeKind::Task, keel, "Without notes");
            let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
            assert_eq!(
                (into_a.normalized.commits, into_b.normalized.commits),
                (0, 0)
            );
            assert_eq!(p.a.version().unwrap(), p.b.version().unwrap(), "no write");
            for core in [&p.a, &p.b] {
                assert_eq!(
                    marked(core),
                    [Marker::Incomplete {
                        item: bare,
                        fields: vec![notes]
                    }]
                );
                assert_eq!(
                    marked_for(core, &[bare]),
                    [Marker::Incomplete {
                        item: bare,
                        fields: vec![notes]
                    }]
                );
                assert_clean(core);
            }
        }
        // One replica switches the workflow while the other sets a status of the old one.
        {
            let (mut p, _keel, task, old, new) = workflow_switch_pair();
            let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
            assert_eq!(
                (into_a.normalized.commits, into_b.normalized.commits),
                (0, 0)
            );
            assert_eq!(p.a.version().unwrap(), p.b.version().unwrap(), "no write");
            let closed = status_in(&new, StatusCategory::Done);
            for core in [&p.a, &p.b] {
                assert_eq!(
                    item(core, task).status,
                    Some(status_in(&old, StatusCategory::Done))
                );
                assert_eq!(
                    ids(
                        core,
                        predicate(Predicate::Status {
                            statuses: vec![closed]
                        })
                    ),
                    [task]
                );
                assert_eq!(marked(core), []);
                assert_clean(core);
            }
        }
    }

    // ---- a workflow without a live todo or done status ---------------------------------------

    /// What the two replicas do to the two live statuses of one category.
    #[derive(Clone, Copy, Debug)]
    enum Concurrent {
        /// Each deletes a different one, moving its items to the other.
        Delete,
        /// Each moves a different one to `in_progress`.
        Recategorise,
    }

    /// The live statuses of a category in display order.
    fn live_in(workflow: &Workflow, category: StatusCategory) -> Vec<StatusId> {
        workflow
            .live_statuses()
            .into_iter()
            .filter(|status| status.category == category)
            .map(|status| status.id)
            .collect()
    }

    /// Two replicas of a workflow with two live statuses of `category`, which each take one of
    /// them away from the category, with one item in the project. Returns the pair, the project
    /// and the workflow, before the replicas exchange anything.
    fn without_category_pair(
        category: StatusCategory,
        how: Concurrent,
    ) -> (Pair, NodeId, WorkflowId) {
        let mut project = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            project = Some(keel);
            let workflow = workflow_of(core);
            run(
                core,
                Command::AddStatus {
                    workflow: workflow.id,
                    name: "Second".to_owned(),
                    category,
                    color: "blue".to_owned(),
                    after: None,
                },
            );
            make(core, NodeKind::Task, keel, "Task");
        });
        let workflow = workflow_of(&p.a);
        let held = live_in(&workflow, category);
        assert_eq!(held.len(), 2);
        let (first, second) = (held[0], held[1]);
        let (on_a, on_b) = match how {
            Concurrent::Delete => (
                Command::DeleteStatus {
                    status: first,
                    move_items_to: second,
                },
                Command::DeleteStatus {
                    status: second,
                    move_items_to: first,
                },
            ),
            Concurrent::Recategorise => (
                Command::SetStatusCategory {
                    status: first,
                    category: StatusCategory::InProgress,
                },
                Command::SetStatusCategory {
                    status: second,
                    category: StatusCategory::InProgress,
                },
            ),
        };
        run(&mut p.a, on_a);
        p.b.execute(&author(2), on_b).unwrap();
        for core in [&p.a, &p.b] {
            assert_eq!(violations(core, Handling::Tolerated), []);
            assert_clean(core);
            assert_eq!(marked(core), []);
        }
        (p, project.unwrap(), workflow.id)
    }

    fn the_workflow_is_marked(core: &Core, workflow: WorkflowId, category: StatusCategory) {
        let missing = Violation::WorkflowWithoutCategory { workflow, category };
        assert!(violations(core, Handling::Tolerated).contains(&missing));
        assert_clean(core);
        assert_eq!(
            marked(core),
            [Marker::MissingCategory { workflow, category }]
        );
    }

    fn the_workflow_is_not_marked(core: &Core) {
        assert!(
            !violations(core, Handling::Tolerated)
                .iter()
                .any(|violation| matches!(violation, Violation::WorkflowWithoutCategory { .. }))
        );
        assert_eq!(marked(core), []);
    }

    fn without_category(category: StatusCategory, how: Concurrent) {
        let (mut p, project, workflow_id) = without_category_pair(category, how);
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        assert_eq!(p.a.version().unwrap(), p.b.version().unwrap(), "no write");
        for core in [&p.a, &p.b] {
            the_workflow_is_marked(core, workflow_id, category);
            assert_eq!(
                live_in(&workflow_of(core), category),
                Vec::<StatusId>::new()
            );
        }

        // Opening the folder reports it the same way and writes nothing.
        let Pair { tmp, a_dir, a, b } = p;
        drop(a);
        let reopened = Core::open(&a_dir, config(1, 31)).unwrap();
        assert_eq!(reopened.normalization().commits, 0);
        the_workflow_is_marked(&reopened, workflow_id, category);
        drop(reopened);
        let mut a = Core::open(&a_dir, config(1, 32)).unwrap();
        let mut b = b;

        // Edits that do not take the last status of a category away are accepted.
        let workflow = workflow_of(&a);
        let live = workflow.live_statuses();
        let (first, last) = (live[0].id, live[live.len() - 1].id);
        run(
            &mut a,
            Command::RenameWorkflow {
                id: workflow.id,
                name: "Renamed".to_owned(),
            },
        );
        run(
            &mut a,
            Command::RenameStatus {
                status: last,
                name: "Last renamed".to_owned(),
            },
        );
        run(
            &mut a,
            Command::ReorderStatus {
                status: last,
                between: (None, Some(first)),
            },
        );
        run(
            &mut a,
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: Some(vec![(first, last)]),
            },
        );
        run(
            &mut a,
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: None,
            },
        );
        the_workflow_is_marked(&a, workflow_id, category);

        // The other required category still has its last live status, which stays.
        let (other, rule) = if category == StatusCategory::Todo {
            (StatusCategory::Done, WorkflowError::NoLiveDoneStatus)
        } else {
            (StatusCategory::Todo, WorkflowError::NoLiveTodoStatus)
        };
        let only = live_in(&workflow_of(&a), other)[0];
        let error = a
            .execute(
                &author(1),
                Command::DeleteStatus {
                    status: only,
                    move_items_to: last,
                },
            )
            .unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::LastStatusOfCategory {
                status: only,
                category: other,
            })
        );
        let error = a
            .execute(
                &author(1),
                Command::SetStatusCategory {
                    status: only,
                    category: StatusCategory::InProgress,
                },
            )
            .unwrap_err();
        assert_eq!(refused(error), ValidationError::Workflow(rule));
        the_workflow_is_marked(&a, workflow_id, category);

        // A new item with no status starts in the first live todo status, so it is refused
        // without one; with a live status given it is created whatever the workflow lacks.
        let create = create_item(NodeKind::Task, project, "New");
        if category == StatusCategory::Todo {
            let error = b.execute(&author(2), create.clone()).unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::Workflow(WorkflowError::NoLiveTodoStatus)
            );
        } else {
            b.execute(&author(2), create.clone()).unwrap();
        }
        let mut explicit = create_item(NodeKind::Task, project, "Explicit");
        let chosen = live_in(&workflow_of(&b), StatusCategory::InProgress)[0];
        if let Command::CreateItem { status, .. } = &mut explicit {
            *status = Some(chosen);
        }
        let done = b.execute(&author(2), explicit).unwrap();
        assert_eq!(
            item(&b, crate::common::created_item(&done)).status,
            Some(chosen),
            "the item holds the status it was created with"
        );

        // Any command that brings a live status of the category back clears the state.
        let doing = live_in(&workflow_of(&a), StatusCategory::InProgress)[0];
        run(
            &mut a,
            Command::SetStatusCategory {
                status: doing,
                category,
            },
        );
        the_workflow_is_not_marked(&a);
        assert_clean(&a);
        b.execute(
            &author(2),
            Command::AddStatus {
                workflow: workflow_id,
                name: "Back".to_owned(),
                category,
                color: "blue".to_owned(),
                after: None,
            },
        )
        .unwrap();
        the_workflow_is_not_marked(&b);
        assert_clean(&b);
        if category == StatusCategory::Todo {
            b.execute(&author(2), create).unwrap();
        }
        drop(tmp);
    }

    #[test]
    fn a_workflow_whose_todo_statuses_were_each_deleted_by_one_replica_is_marked_and_stays_editable()
     {
        without_category(StatusCategory::Todo, Concurrent::Delete);
    }

    #[test]
    fn a_workflow_whose_todo_statuses_were_each_recategorised_by_one_replica_is_marked_and_stays_editable()
     {
        without_category(StatusCategory::Todo, Concurrent::Recategorise);
    }

    #[test]
    fn a_workflow_whose_done_statuses_were_each_deleted_by_one_replica_is_marked_and_stays_editable()
     {
        without_category(StatusCategory::Done, Concurrent::Delete);
    }

    #[test]
    fn a_workflow_whose_done_statuses_were_each_recategorised_by_one_replica_is_marked_and_stays_editable()
     {
        without_category(StatusCategory::Done, Concurrent::Recategorise);
    }

    #[test]
    fn a_workflow_without_both_required_categories_reports_each_and_keeps_its_last_statuses_in_other_ones()
     {
        let mut p = pair(|core| {
            let workflow = workflow_of(core);
            for (name, category) in [
                ("Second todo", StatusCategory::Todo),
                ("Second done", StatusCategory::Done),
            ] {
                run(
                    core,
                    Command::AddStatus {
                        workflow: workflow.id,
                        name: name.to_owned(),
                        category,
                        color: "blue".to_owned(),
                        after: None,
                    },
                );
            }
        });
        let workflow = workflow_of(&p.a);
        let todos = live_in(&workflow, StatusCategory::Todo);
        let dones = live_in(&workflow, StatusCategory::Done);
        run(
            &mut p.a,
            Command::DeleteStatus {
                status: todos[0],
                move_items_to: todos[1],
            },
        );
        run(
            &mut p.a,
            Command::DeleteStatus {
                status: dones[0],
                move_items_to: dones[1],
            },
        );
        p.b.execute(
            &author(2),
            Command::DeleteStatus {
                status: todos[1],
                move_items_to: todos[0],
            },
        )
        .unwrap();
        p.b.execute(
            &author(2),
            Command::DeleteStatus {
                status: dones[1],
                move_items_to: dones[0],
            },
        )
        .unwrap();
        exchange(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert_eq!(
                marked(core),
                [
                    Marker::MissingCategory {
                        workflow: workflow.id,
                        category: StatusCategory::Todo,
                    },
                    Marker::MissingCategory {
                        workflow: workflow.id,
                        category: StatusCategory::Done,
                    },
                ]
            );
        }
        run(
            &mut p.a,
            Command::RenameWorkflow {
                id: workflow.id,
                name: "Still editable".to_owned(),
            },
        );
    }

    // ---- delete_vs_edit ------------------------------------------------------------------------

    #[test]
    fn delete_vs_edit() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            made = Some(make(core, NodeKind::Task, keel, "Task"));
        });
        let task = made.unwrap();
        run(&mut p.a, Command::DeleteItem { id: task });
        p.b.execute(&author(2), crate::common::retitle(task, "Edited"))
            .unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        for core in [&p.a, &p.b] {
            // The deletion stands, and the edit is in the document.
            assert!(!get_item(core, task, true).unwrap().node.is_live());
            assert!(get_item(core, task, false).is_none());
            assert_eq!(get_item(core, task, true).unwrap().node.title, "Edited");
            assert_clean(core);
        }
        run(&mut p.a, Command::RestoreItem { id: task });
        assert_eq!(item(&p.a, task).title, "Edited");
        exchange(&mut p.a, &mut p.b);
        assert_eq!(item(&p.b, task).title, "Edited");
    }

    // ---- repairs in history --------------------------------------------------------------------

    #[test]
    fn repairs_are_authored_by_the_system() {
        let (mut p, _keel, from_a, from_b) = duplicate_pair();
        settle(&mut p.a, &mut p.b);
        let (_, second) = later(&p.a, from_a, from_b);
        for core in [&p.a, &p.b] {
            let repairs: Vec<_> = history_of(core, second)
                .into_iter()
                .filter(|entry| entry.command == "normalize_keys")
                .collect();
            assert_ne!(repairs.len(), 0);
            for entry in &repairs {
                assert_eq!(entry.author, SYSTEM_PERSON);
                assert_eq!(entry.client, Client::System);
            }
            let key = repairs[0]
                .changes
                .iter()
                .find(|change| change.field == "key")
                .unwrap();
            assert_eq!(
                (key.old.clone(), key.new.clone()),
                (json!("KEEL-7"), json!("KEEL-8"))
            );
            assert!(
                repairs[0]
                    .changes
                    .iter()
                    .any(|change| change.field.starts_with("key_aliases"))
            );
        }
        // Activity shows them too, next to the people's own commits.
        match p
            .a
            .query(&Query::Activity {
                since: None,
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => {
                assert!(
                    page.entries
                        .iter()
                        .any(|entry| entry.command == "normalize_keys")
                );
                assert!(page.entries.iter().any(|entry| entry.client == Client::Cli));
            }
            other => panic!("not history: {other:?}"),
        }
    }

    #[test]
    fn nothing_can_write_as_the_system_through_a_core() {
        let mut p = pair(|_| {});
        let refused =
            p.a.execute(&AuthorContext::system(), create_project("Keel", "KEEL"))
                .unwrap_err();
        assert!(matches!(
            refused,
            KeelError::Validation(ValidationError::ForeignAuthor { .. })
        ));
    }

    // ---- failure paths ---------------------------------------------------------------------------

    #[test]
    fn a_failed_repair_does_not_fail_the_import_and_the_next_open_repairs() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        // The repair's commit fails after its first write.
        p.a.fail_next_repair(0, 1, MAX_PASSES);
        let into_a = p.a.import_updates(&for_a).unwrap();
        assert!(into_a.changed);
        assert!(into_a.normalized.error.is_some(), "{:?}", into_a.normalized);
        assert!(!into_a.normalized.settled);
        assert_eq!(into_a.normalized.commits, 0);
        // The import stands, the half-written repair does not: the duplicate is still there.
        assert_eq!(key_of(&p.a, from_a), "KEEL-7");
        assert_eq!(key_of(&p.a, from_b), "KEEL-7");
        assert_eq!(counter(&p.a, keel), 8);
        assert!(matches!(
            violations(&p.a, Handling::Repaired).as_slice(),
            [Violation::DuplicateKey { .. }, ..]
        ));
        assert_index_current(&p.a, "after the failed repair");
        assert_eq!(p.a.normalization(), &into_a.normalized);

        // The next open computes the same repair from the document.
        drop(p.a);
        let a = Core::open(&p.a_dir, config(1, 12)).unwrap();
        assert_eq!(a.normalization().commits, 2);
        assert!(a.normalization().settled);
        assert_clean(&a);
        let (first, second) = later(&a, from_a, from_b);
        assert_eq!(key_of(&a, first), "KEEL-7");
        assert_eq!(key_of(&a, second), "KEEL-8");
        assert_eq!(counter(&a, keel), 9);
        assert_index_current(&a, "after the open");

        // The repair that open made merges with B's own.
        let mut a = a;
        settle(&mut a, &mut p.b);
        assert_clean(&a);
        assert_clean(&p.b);
    }

    #[test]
    fn a_state_the_commands_cannot_make_is_reported_and_left_alone() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut base = create(&dir);
        let keel = keel(&mut base);
        let epic = make(&mut base, NodeKind::Epic, keel, "Epic");
        let mut orphan = item(&base, epic);
        orphan.id = SeededIdSource::new(77).next_id();
        drop(base);
        // An epic at the root of the tree, under no project.
        let orphan_id = orphan.id;
        write_raw(&dir, 1, move |doc| {
            doc.create_node(&orphan, None, Position::Last)
        });
        let core = Core::open(&dir, config(1, 5)).unwrap();
        assert_eq!(
            core.normalization().unhandled,
            [Violation::NotInProject { node: orphan_id }]
        );
        assert!(core.normalization().settled);
        assert_eq!(core.normalization().commits, 0);
        assert_eq!(
            violations(&core, Handling::Unhandled),
            [Violation::NotInProject { node: orphan_id }]
        );
    }

    #[test]
    fn a_workspace_of_a_newer_schema_is_never_repaired() {
        const TO_V2: &[Migration] = &[Migration {
            from: keel_store::CURRENT_SCHEMA_VERSION,
            to: keel_store::CURRENT_SCHEMA_VERSION + 1,
            name: "noop",
            apply: |_, _| Ok(()),
        }];
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut base = create(&dir);
        let keel = keel(&mut base);
        let first = make(&mut base, NodeKind::Task, keel, "First");
        let second = make(&mut base, NodeKind::Task, keel, "Second");
        let duplicate = item(&base, first).key;
        drop(base);
        // Two items with one key, and the schema version raised past this client's.
        write_raw(&dir, 1, move |doc| {
            let mut node = doc.get_node(second)?.unwrap();
            node.key = duplicate;
            doc.put_node_fields(&node)
        });
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);
        let before = folder_state(&dir);

        let core = Core::open(&dir, config(1, 6)).unwrap();
        assert!(core.is_read_only());
        assert_eq!(core.normalization().passes, 0, "nothing was checked");
        assert!(matches!(
            violations(&core, Handling::Repaired).as_slice(),
            [Violation::DuplicateKey { .. }]
        ));
        drop(core);
        assert_eq!(folder_state(&dir), before, "the folder was not written");
    }

    fn folder_state(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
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
        walk(dir, dir, &mut found);
        found
    }

    // ---- deleting a node deletes what is below it ------------------------------------------------

    fn move_to(id: NodeId, new_parent: NodeId) -> Command {
        Command::MoveItem {
            id,
            new_parent,
            place: Place::Last,
        }
    }

    fn search_ids(core: &Core, text: &str) -> BTreeSet<NodeId> {
        let query = keel_core::SearchQuery {
            text: text.to_owned(),
            ..keel_core::SearchQuery::default()
        };
        match core.query(&Query::Search(query)).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node.id).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    /// Every query agrees on what is listed: each listed item can be read with `GetItem`, under
    /// the parent a listing of that parent shows it under, and each child a listing shows is in
    /// the item list.
    fn assert_queries_agree(core: &Core) {
        let listed: BTreeSet<NodeId> = ids(
            core,
            predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask],
            }),
        )
        .into_iter()
        .collect();
        for id in &listed {
            let detail = get_item(core, *id, false)
                .unwrap_or_else(|| panic!("{id} is listed and GetItem refuses it"));
            assert!(
                child_ids(core, detail.parent).contains(id),
                "{id} is not among the children of {}",
                detail.parent
            );
            assert_eq!(
                ids(
                    core,
                    predicate(Predicate::Parent {
                        parent: Some(detail.parent)
                    })
                )
                .into_iter()
                .filter(|other| other == id)
                .count(),
                1,
                "{id} is not listed under {}",
                detail.parent
            );
        }
        let mut parents: Vec<NodeId> = crate::common::projects(core, false)
            .iter()
            .map(|project| project.id)
            .collect();
        parents.extend(&listed);
        for parent in parents {
            for child in child_ids(core, parent) {
                assert!(listed.contains(&child), "{child} under {parent}");
                assert_eq!(get_item(core, child, false).unwrap().parent, parent);
            }
        }
    }

    #[test]
    fn deleting_a_node_marks_its_subtree_in_one_commit_and_restoring_it_restores_exactly_that() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Epic");
            let first = make(core, NodeKind::Task, epic, "First");
            let second = make(core, NodeKind::Task, epic, "Second");
            let sub = make(core, NodeKind::Subtask, first, "Sub");
            let early = make(core, NodeKind::Task, epic, "Early");
            run(core, Command::DeleteItem { id: early });
            made = Some((keel, epic, first, second, sub, early));
        });
        let (keel, epic, first, second, sub, early) = made.unwrap();

        let deleted = run(&mut p.a, Command::DeleteItem { id: epic });
        // One commit, naming the node and each descendant it deleted, and not the one that was
        // deleted on its own before.
        assert_eq!(
            deleted.changed.iter().copied().collect::<HashSet<_>>(),
            [epic, first, second, sub]
                .into_iter()
                .map(keel_core::ChangedEntity::Item)
                .collect()
        );
        for gone in [epic, first, second, sub] {
            assert!(get_item(&p.a, gone, false).is_none(), "{gone}");
            assert!(!item_any(&p.a, gone).is_live());
        }
        assert_eq!(child_ids(&p.a, keel), Vec::<NodeId>::new());
        assert_eq!(
            ids(
                &p.a,
                predicate(Predicate::Kind {
                    kinds: vec![NodeKind::Task, NodeKind::Subtask, NodeKind::Epic]
                })
            ),
            Vec::<NodeId>::new()
        );
        assert_eq!(search_ids(&p.a, "first"), BTreeSet::new());
        // Every descendant is deleted by the same commit: their history says so.
        let commit_of = |id: NodeId| {
            history_of(&p.a, id)
                .into_iter()
                .find(|entry| entry.command == "delete_item")
                .map(|entry| entry.command_id)
        };
        assert!(commit_of(epic).is_some());
        for below in [first, second, sub] {
            assert_eq!(commit_of(below), commit_of(epic));
        }
        // `early` was deleted by a command of its own.
        assert_ne!(commit_of(early), commit_of(epic));
        // They refuse every command.
        for command in [
            crate::common::retitle(first, "x"),
            move_to(second, keel),
            Command::DeleteItem { id: sub },
        ] {
            assert!(matches!(
                refused(p.a.execute(&author(1), command).unwrap_err()),
                ValidationError::EntityDeleted { .. } | ValidationError::AlreadyDeleted { .. }
            ));
        }
        assert_index_current(&p.a, "after the delete");

        let restored = run(&mut p.a, Command::RestoreItem { id: epic });
        assert_eq!(
            restored.changed.iter().copied().collect::<HashSet<_>>(),
            deleted.changed.iter().copied().collect()
        );
        assert_eq!(child_ids(&p.a, keel), [epic]);
        assert_eq!(child_ids(&p.a, epic), [first, second]);
        assert_eq!(child_ids(&p.a, first), [sub]);
        assert!(get_item(&p.a, early, false).is_none(), "deleted on its own");
        assert!(search_ids(&p.a, "first").contains(&first));
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the restore");
    }

    #[test]
    fn a_descendant_deleted_on_its_own_stays_deleted_when_the_node_above_is_restored() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Epic");
            let task = make(core, NodeKind::Task, epic, "Task");
            made = Some((epic, task));
        });
        let (epic, task) = made.unwrap();
        // The task is deleted first, and then the epic that holds it.
        run(&mut p.a, Command::DeleteItem { id: task });
        run(&mut p.a, Command::DeleteItem { id: epic });
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert!(get_item(&p.a, task, false).is_none());
        run(&mut p.a, Command::RestoreItem { id: task });
        assert_eq!(child_ids(&p.a, epic), [task]);
    }

    /// Two replicas of a workspace with a project, the epic `epic` (with `inside` in it), the
    /// epic `other` and the task `loose` under the project.
    fn tree_pair() -> (Pair, NodeId, [NodeId; 5]) {
        let mut made = None;
        let p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Epic");
            let inside = make(core, NodeKind::Task, epic, "Inside");
            let other = make(core, NodeKind::Epic, keel, "Other");
            let loose = make(core, NodeKind::Task, keel, "Loose");
            made = Some((keel, [epic, inside, other, loose, keel]));
        });
        let (keel, ids) = made.unwrap();
        (p, keel, ids)
    }

    fn assert_adopted_everywhere(
        core: &Core,
        keel: NodeId,
        epic: NodeId,
        adopted: NodeId,
        word: &str,
    ) {
        // Listed under the project, the nearest live ancestor, by every query.
        assert!(child_ids(core, keel).contains(&adopted));
        assert_eq!(
            child_ids(core, epic),
            Vec::<NodeId>::new(),
            "the epic is deleted"
        );
        assert!(ids(core, predicate(Predicate::Parent { parent: Some(keel) })).contains(&adopted));
        assert!(search_ids(core, word).contains(&adopted));
        let detail = get_item(core, adopted, false).expect("GetItem reads it");
        assert!(detail.node.is_live());
        assert_eq!(detail.parent, keel);
        assert_eq!(
            get_item(core, adopted, true).unwrap().parent,
            epic,
            "the tree keeps it under the deleted epic"
        );
        assert!(
            violations(core, Handling::Tolerated).contains(&Violation::UnderDeletedParent {
                node: adopted,
                parent: epic
            })
        );
        assert_clean(core);
        assert_queries_agree(core);
    }

    #[test]
    fn a_node_moved_under_a_node_that_is_deleted_at_the_same_time_stays_live_and_returns_with_it() {
        let (mut p, keel, [epic, inside, _other, loose, _]) = tree_pair();
        // A deletes the epic, which marks `inside`; B moves the loose task under the epic.
        run(&mut p.a, Command::DeleteItem { id: epic });
        p.b.execute(&author(2), move_to(loose, epic)).unwrap();
        let (into_a, into_b) = exchange(&mut p.a, &mut p.b);
        assert_eq!(
            (into_a.normalized.commits, into_b.normalized.commits),
            (0, 0)
        );
        assert_eq!(p.a.version().unwrap(), p.b.version().unwrap());
        for core in [&p.a, &p.b] {
            assert_adopted_everywhere(core, keel, epic, loose, "loose");
            // What the deletion marked is deleted, and shown nowhere.
            assert!(get_item(core, inside, false).is_none());
            assert!(!search_ids(core, "inside").contains(&inside));
        }
        // The commands act on it like on any live item.
        p.b.execute(&author(2), crate::common::retitle(loose, "Loose edited"))
            .unwrap();
        exchange(&mut p.a, &mut p.b);
        assert_eq!(item(&p.a, loose).title, "Loose edited");

        // Restoring the epic puts it under its parent again, with what the deletion marked.
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert_eq!(child_ids(&p.a, epic), [inside, loose]);
        assert!(!child_ids(&p.a, keel).contains(&loose));
        assert_eq!(get_item(&p.a, loose, false).unwrap().parent, epic);
        assert_queries_agree(&p.a);
        settle(&mut p.a, &mut p.b);
        assert_clean(&p.b);
    }

    #[test]
    fn the_listings_are_the_same_with_and_without_the_index() {
        let (mut p, keel, [epic, inside, other, loose, _]) = tree_pair();
        run(&mut p.a, Command::DeleteItem { id: epic });
        p.b.execute(&author(2), move_to(loose, epic)).unwrap();
        let fresh = make_as(&mut p.b, 2, NodeKind::Task, epic, "Fresh arrival");
        exchange(&mut p.a, &mut p.b);
        let snapshot = |core: &Core| {
            let mut parents = [keel, epic, other, inside, loose, fresh];
            parents.sort();
            let listings: Vec<(NodeId, Vec<NodeId>)> = parents
                .iter()
                .map(|parent| (*parent, child_ids(core, *parent)))
                .collect();
            let everything = ids(core, Filter::default());
            let under_keel = ids(core, predicate(Predicate::Parent { parent: Some(keel) }));
            let details: Vec<Option<NodeId>> = parents
                .iter()
                .map(|id| get_item(core, *id, false).map(|detail| detail.parent))
                .collect();
            (
                listings,
                everything,
                under_keel,
                details,
                search_ids(core, "arrival"),
            )
        };
        let with_index = snapshot(&p.a);
        assert!(with_index.2.contains(&loose) && with_index.2.contains(&fresh));
        // The index is made unavailable by a command whose update fails; everything is then
        // answered from the document, and answers the same.
        p.a.fail_next_index_update();
        run(&mut p.a, crate::common::retitle(other, "Other, retitled"));
        assert!(!p.a.index_is_current());
        assert_eq!(snapshot(&p.a), with_index);
    }

    #[test]
    fn a_node_created_under_a_node_that_is_deleted_at_the_same_time_stays_live() {
        let (mut p, keel, [epic, _inside, _other, _loose, _]) = tree_pair();
        run(&mut p.a, Command::DeleteItem { id: epic });
        let fresh = make_as(&mut p.b, 2, NodeKind::Task, epic, "Fresh arrival");
        exchange(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert_adopted_everywhere(core, keel, epic, fresh, "arrival");
        }
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert!(child_ids(&p.a, epic).contains(&fresh));
        assert_queries_agree(&p.a);
    }

    #[test]
    fn a_node_moved_out_of_a_subtree_that_is_deleted_at_the_same_time_returns_when_the_epic_is_restored()
     {
        let (mut p, _keel, [epic, inside, other, _loose, _]) = tree_pair();
        // A deletes the epic, which marks `inside`; B moves `inside` to another epic.
        run(&mut p.a, Command::DeleteItem { id: epic });
        p.b.execute(&author(2), move_to(inside, other)).unwrap();
        exchange(&mut p.a, &mut p.b);
        let stale = Violation::StaleDeletionMark {
            node: inside,
            root: epic,
        };
        for core in [&p.a, &p.b] {
            // The deletion marked it, so it is deleted wherever it is now, and every query
            // agrees; the checker names the state and tolerates it.
            assert!(get_item(core, inside, false).is_none());
            assert!(!child_ids(core, other).contains(&inside));
            assert!(!item_any(core, inside).is_live());
            assert!(violations(core, Handling::Tolerated).contains(&stale));
            assert_clean(core);
            assert_queries_agree(core);
        }
        // Restoring the epic clears every mark that names it, wherever the marked node is now:
        // the task is back, where B put it, and the index says so on both replicas.
        let restored = run(&mut p.a, Command::RestoreItem { id: epic });
        assert!(
            restored
                .changed
                .contains(&keel_core::ChangedEntity::Item(inside)),
            "{:?}",
            restored.changed
        );
        assert_eq!(get_item(&p.a, inside, false).unwrap().parent, other);
        assert!(!violations(&p.a, Handling::Tolerated).contains(&stale));
        assert_index_current(&p.a, "a, after the restore");
        settle(&mut p.a, &mut p.b);
        assert_index_current(&p.b, "b, after the restore");
        for core in [&p.a, &p.b] {
            assert_eq!(get_item(core, inside, false).unwrap().parent, other);
            assert_eq!(item_any(core, inside).tombstone, None);
            assert_clean(core);
            assert_queries_agree(core);
        }
    }

    #[test]
    fn a_mark_whose_node_is_not_deleted_keeps_the_node_deleted_until_it_is_restored_on_its_own() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut base = create(&dir);
        let keel = keel(&mut base);
        let epic = make(&mut base, NodeKind::Epic, keel, "Epic");
        let task = make(&mut base, NodeKind::Task, epic, "Task");
        drop(base);
        // A mark that names a node that is live: what a delete and a restore that crossed leave.
        write_raw(&dir, 1, |doc| doc.set_mark(task, epic));
        let mut core = Core::open(&dir, config(1, 71)).unwrap();
        assert!(get_item(&core, task, false).is_none());
        assert!(!item_any(&core, task).is_live());
        assert!(
            violations(&core, Handling::Tolerated).contains(&Violation::StaleDeletionMark {
                node: task,
                root: epic
            })
        );
        assert_index_current(&core, "with a stale mark");
        let done = run(&mut core, Command::RestoreItem { id: task });
        assert!(done.changed.contains(&keel_core::ChangedEntity::Item(task)));
        assert_eq!(child_ids(&core, epic), [task]);
        assert_clean(&core);
        assert_index_current(&core, "after the restore");
    }

    #[test]
    fn a_marked_node_restored_on_its_own_is_shown_under_the_nearest_live_ancestor() {
        let (mut p, keel, [epic, inside, ..]) = tree_pair();
        run(&mut p.a, Command::DeleteItem { id: epic });
        assert!(get_item(&p.a, inside, false).is_none());
        // Restored while the epic is still deleted: live, and shown under the project.
        let done = run(&mut p.a, Command::RestoreItem { id: inside });
        assert!(
            done.changed
                .contains(&keel_core::ChangedEntity::Item(inside))
        );
        assert_eq!(get_item(&p.a, inside, false).unwrap().parent, keel);
        assert!(child_ids(&p.a, keel).contains(&inside));
        assert!(
            violations(&p.a, Handling::Tolerated).contains(&Violation::UnderDeletedParent {
                node: inside,
                parent: epic
            })
        );
        assert_clean(&p.a);
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the restore of a marked node");
        // The epic's restore has no mark left to clear on it, and the task is under the epic.
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert_eq!(child_ids(&p.a, epic), [inside]);
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the epic is restored");
    }

    fn item_any(core: &Core, id: NodeId) -> Node {
        get_item(core, id, true).unwrap().node
    }

    #[test]
    fn a_node_deleted_on_its_own_at_the_same_time_stays_deleted_when_the_epic_is_restored() {
        let (mut p, _keel, [epic, inside, ..]) = tree_pair();
        run(&mut p.a, Command::DeleteItem { id: epic });
        p.b.execute(&author(2), Command::DeleteItem { id: inside })
            .unwrap();
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert!(!item_any(core, inside).is_live());
        }
        run(&mut p.a, Command::RestoreItem { id: epic });
        assert!(
            get_item(&p.a, inside, false).is_none(),
            "deleted on its own"
        );
        run(&mut p.a, Command::RestoreItem { id: inside });
        assert_eq!(child_ids(&p.a, epic), [inside]);
        settle(&mut p.a, &mut p.b);
        assert_queries_agree(&p.b);
    }

    #[test]
    fn a_restore_that_meets_the_delete_of_a_descendant_leaves_it_deleted() {
        let (mut p, _keel, [epic, inside, ..]) = tree_pair();
        // A deletes the task on its own; B deletes the epic (which marks the task) and restores
        // it, so that B alone leaves the task as it was.
        run(&mut p.a, Command::DeleteItem { id: inside });
        p.b.execute(&author(2), Command::DeleteItem { id: epic })
            .unwrap();
        p.b.execute(&author(2), Command::RestoreItem { id: epic })
            .unwrap();
        settle(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            assert!(item_any(core, epic).is_live());
            assert!(!item_any(core, inside).is_live());
            assert_clean(core);
            assert_queries_agree(core);
        }
    }

    /// An epic with two tasks, `first` and `second`, in a project.
    fn epic_pair() -> (Pair, NodeId, [NodeId; 3]) {
        let mut made = None;
        let p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Epic");
            let first = make(core, NodeKind::Task, epic, "First");
            let second = make(core, NodeKind::Task, epic, "Second");
            made = Some((keel, [epic, first, second]));
        });
        let (keel, ids) = made.unwrap();
        (p, keel, ids)
    }

    #[test]
    fn a_subtask_created_under_a_task_that_is_deleted_at_the_same_time_is_shown_under_the_epic() {
        let (mut p, _keel, [epic, first, _second]) = epic_pair();
        run(&mut p.a, Command::DeleteItem { id: first });
        let sub = make_as(&mut p.b, 2, NodeKind::Subtask, first, "Orphan subtask");
        exchange(&mut p.a, &mut p.b);
        for who in [1_u32, 2] {
            let core = if who == 1 { &mut p.a } else { &mut p.b };
            // The nearest live ancestor of the subtask is the epic, which the hierarchy does not
            // allow a subtask under: it is shown there as it is, misplaced.
            assert!(item_any(core, sub).is_live());
            assert_eq!(get_item(core, sub, false).unwrap().parent, epic);
            assert!(child_ids(core, epic).contains(&sub));
            assert!(search_ids(core, "orphan").contains(&sub));
            assert_eq!(marked_for(core, &[sub]), [Marker::Misplaced { node: sub }]);
            assert!(marked(core).contains(&Marker::Misplaced { node: sub }));
            let found = violations(core, Handling::Tolerated);
            assert!(found.contains(&Violation::UnderDeletedParent {
                node: sub,
                parent: first
            }));
            assert!(found.contains(&Violation::Misplaced {
                node: sub,
                parent: epic
            }));
            assert_clean(core);
            assert_queries_agree(core);
            // It is edited like any live item.
            core.execute(
                &author(who),
                crate::common::retitle(sub, "Orphan subtask edited"),
            )
            .unwrap();
        }
        settle(&mut p.a, &mut p.b);
        // Restoring the task puts it under the task again, where it is no longer misplaced.
        run(&mut p.a, Command::RestoreItem { id: first });
        assert_eq!(child_ids(&p.a, first), [sub]);
        assert_eq!(get_item(&p.a, sub, false).unwrap().parent, first);
        assert_eq!(marked_for(&p.a, &[sub]), []);
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the restore");
    }

    #[test]
    fn a_misplaced_node_can_be_moved_under_a_node_that_allows_it_and_reordered() {
        let (mut p, _keel, [epic, first, second]) = epic_pair();
        run(&mut p.a, Command::DeleteItem { id: first });
        let sub = make_as(&mut p.b, 2, NodeKind::Subtask, first, "Orphan subtask");
        exchange(&mut p.a, &mut p.b);
        // Among the nodes shown under the epic it is ordered by rank, after the epic's own
        // children, and a reorder between two of the epic's tasks works for it as for any item.
        let third = make(&mut p.a, NodeKind::Task, epic, "Third");
        assert_eq!(child_ids(&p.a, epic), [second, third, sub]);
        run(
            &mut p.a,
            Command::ReorderItem {
                id: sub,
                between: (Some(second), Some(third)),
            },
        );
        assert_eq!(child_ids(&p.a, epic), [second, third, sub]);
        assert_eq!(
            ids(&p.a, predicate(Predicate::Parent { parent: Some(epic) })),
            [second, sub, third]
        );
        // Moving it under a task clears the condition.
        run(&mut p.a, move_to(sub, second));
        assert_eq!(get_item(&p.a, sub, false).unwrap().parent, second);
        assert_eq!(marked_for(&p.a, &[sub]), []);
        assert!(
            !violations(&p.a, Handling::Tolerated)
                .iter()
                .any(|v| matches!(v, Violation::Misplaced { .. }))
        );
        assert_queries_agree(&p.a);
    }

    #[test]
    fn a_node_restored_below_a_deleted_one_that_does_not_fit_is_shown_under_the_nearest_live_ancestor()
     {
        let (mut p, _keel, [epic, first, _second]) = epic_pair();
        let sub = make(&mut p.a, NodeKind::Subtask, first, "Sub");
        run(&mut p.a, Command::DeleteItem { id: sub });
        run(&mut p.a, Command::DeleteItem { id: first });
        // The subtask was deleted on its own, and so it is not marked by the task. Restoring it
        // while the task is deleted shows it under the epic.
        run(&mut p.a, Command::RestoreItem { id: sub });
        assert_eq!(get_item(&p.a, sub, false).unwrap().parent, epic);
        assert_eq!(marked_for(&p.a, &[sub]), [Marker::Misplaced { node: sub }]);
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the restore");
        run(&mut p.a, Command::RestoreItem { id: first });
        assert_eq!(child_ids(&p.a, first), [sub]);
    }

    #[test]
    fn a_node_below_a_deleted_project_refuses_every_command_and_returns_with_the_project() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let alpha = make(core, NodeKind::Task, keel, "Alpha");
            let bravo = make(core, NodeKind::Task, keel, "Bravo");
            run(core, Command::DeleteItem { id: bravo });
            made = Some((keel, alpha, bravo));
        });
        let (keel, alpha, bravo) = made.unwrap();
        // One replica deletes the project while the other creates a task in it.
        run(&mut p.a, Command::DeleteProject { id: keel });
        let late = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late");
        exchange(&mut p.a, &mut p.b);
        let done = p.a.version().unwrap();
        for who in [1_u32, 2] {
            let core = if who == 1 { &mut p.a } else { &mut p.b };
            let before = (core.version().unwrap(), core.canonical_export().unwrap());
            // The item that was live before the deletion, the one created meanwhile, and one that
            // was deleted on its own: no live ancestor is above the project, so they are shown
            // nowhere and every command that acts on them says so. The commands that edit,
            // set a status, a field value, a description or the assignees, move or reorder an
            // item all go through the same check (`editable`) as the retitle; each family that
            // does not is listed on its own.
            let status = status_in(&workflow_of(core), StatusCategory::Done);
            for target in [alpha, late] {
                let commands = [
                    crate::common::retitle(target, "Edited"),
                    Command::SetStatus { id: target, status },
                    Command::SetDescription {
                        id: target,
                        text: "words".to_owned(),
                    },
                    Command::SetAssignees {
                        id: target,
                        persons: BTreeSet::new(),
                    },
                    move_to(target, keel),
                    Command::ReorderItem {
                        id: target,
                        between: (None, None),
                    },
                    Command::DeleteItem { id: target },
                    create_item(NodeKind::Subtask, target, "Under a hidden task"),
                ];
                for command in commands {
                    let name = command.name();
                    let error = refused(core.execute(&author(who), command).unwrap_err());
                    assert!(
                        matches!(error, ValidationError::AncestorDeleted { .. }),
                        "{name} on {target}: {error:?}"
                    );
                }
            }
            // A deleted item below the project is not restored either.
            let error = refused(
                core.execute(&author(who), Command::RestoreItem { id: bravo })
                    .unwrap_err(),
            );
            assert!(
                matches!(error, ValidationError::AncestorDeleted { .. }),
                "{error:?}"
            );
            // A create under the deleted project itself is refused for the project.
            let error = refused(
                core.execute(&author(who), create_item(NodeKind::Task, keel, "Direct"))
                    .unwrap_err(),
            );
            assert!(
                matches!(error, ValidationError::EntityDeleted { .. }),
                "{error:?}"
            );
            // Nothing was written by any of them.
            assert_eq!(
                (core.version().unwrap(), core.canonical_export().unwrap()),
                before
            );
            assert_eq!(core.version().unwrap(), done);
            assert_eq!(get_item(core, alpha, false), None);
            assert_eq!(get_item(core, late, false), None);
        }

        // Restoring the project shows the items again, and they are edited like any other.
        run(&mut p.a, Command::RestoreProject { id: keel });
        assert_eq!(child_ids(&p.a, keel), [alpha, late]);
        run(&mut p.a, crate::common::retitle(late, "Late, edited"));
        run(&mut p.a, Command::RestoreItem { id: bravo });
        assert_eq!(child_ids(&p.a, keel), [alpha, bravo, late]);
        assert_queries_agree(&p.a);
        assert_index_current(&p.a, "after the project is restored");
        settle(&mut p.a, &mut p.b);
        assert_eq!(item(&p.b, late).title, "Late, edited");
    }

    #[test]
    fn a_task_created_in_a_project_that_is_deleted_at_the_same_time_is_shown_nowhere_until_it_returns()
     {
        let mut made = None;
        let mut p = pair(|core| made = Some(keel(core)));
        let keel = made.unwrap();
        run(&mut p.a, Command::DeleteProject { id: keel });
        let task = make_as(&mut p.b, 2, NodeKind::Task, keel, "Late task");
        exchange(&mut p.a, &mut p.b);
        for core in [&p.a, &p.b] {
            // A live item of a deleted project: the project hides everything below it.
            assert!(get_item(core, task, false).is_none());
            assert_eq!(child_ids(core, keel), Vec::<NodeId>::new());
            assert!(!search_ids(core, "late").contains(&task));
            assert!(violations(core, Handling::Tolerated).contains(
                &Violation::UnderDeletedParent {
                    node: task,
                    parent: keel
                }
            ));
            assert_clean(core);
        }
        run(&mut p.a, Command::RestoreProject { id: keel });
        assert_eq!(child_ids(&p.a, keel), [task]);
        assert!(search_ids(&p.a, "late").contains(&task));
    }

    #[test]
    fn deleting_and_restoring_a_large_subtree_is_one_commit_each() {
        let mut made = None;
        let mut p = pair(|core| {
            let keel = keel(core);
            let epic = make(core, NodeKind::Epic, keel, "Big epic");
            made = Some((keel, epic));
        });
        let (keel, epic) = made.unwrap();
        p.a.execute(
            &author(1),
            Command::Batch {
                commands: (0..1_200)
                    .map(|n| create_item(NodeKind::Task, epic, &format!("Task {n}")))
                    .collect(),
            },
        )
        .unwrap();
        let below = child_ids(&p.a, epic);
        assert_eq!(below.len(), 1_200);
        let deleted = run(&mut p.a, Command::DeleteItem { id: epic });
        assert_eq!(deleted.changed.len(), 1_201);
        let restored = run(&mut p.a, Command::RestoreItem { id: epic });
        assert_eq!(restored.changed.len(), 1_201);
        let commands = |id: NodeId| -> Vec<keel_core::CommandId> {
            history_of(&p.a, id)
                .into_iter()
                .filter(|entry| entry.command == "delete_item" || entry.command == "restore_item")
                .map(|entry| entry.command_id)
                .collect()
        };
        let reference = commands(epic);
        assert_eq!(reference.len(), 2);
        for id in [below[0], below[600], below[1_199]] {
            assert_eq!(
                commands(id),
                reference,
                "one commit each, whatever the size"
            );
        }
        assert_eq!(child_ids(&p.a, epic).len(), 1_200);
        assert_eq!(child_ids(&p.a, keel), [epic]);
        assert_index_current(&p.a, "after the delete and the restore");
    }

    // ---- ReorderItem and equal ranks --------------------------------------------------------

    fn rank_of(core: &Core, id: NodeId) -> Rank {
        item(core, id).rank
    }

    /// The tasks of the project in the order their ranks give (equal ranks by ID).
    fn by_rank(core: &Core, keel: NodeId) -> Vec<NodeId> {
        let mut nodes = children(core, keel, false);
        nodes.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
        nodes.into_iter().map(|node| node.id).collect()
    }

    #[test]
    fn reordering_repeatedly_into_one_gap_always_succeeds_and_leaves_no_equal_ranks() {
        let mut made = None;
        let mut p = pair(|core| made = Some(keel(core)));
        let keel = made.unwrap();
        let first = make(&mut p.a, NodeKind::Task, keel, "First");
        let last = make(&mut p.a, NodeKind::Task, keel, "Last");
        let movers: Vec<NodeId> = (0..60)
            .map(|n| make(&mut p.a, NodeKind::Task, keel, &format!("Mover {n}")))
            .collect();
        // Each mover goes into the gap the one before it left, between it and `last`, and then
        // the other way round, between `first` and it.
        let mut expected = vec![first, last];
        let (mut lower, mut upper) = (first, last);
        for (n, mover) in movers.iter().copied().enumerate() {
            run(
                &mut p.a,
                Command::ReorderItem {
                    id: mover,
                    between: (Some(lower), Some(upper)),
                },
            );
            let at = expected.iter().position(|id| *id == lower).unwrap() + 1;
            expected.insert(at, mover);
            if n % 2 == 0 {
                lower = mover;
            } else {
                upper = mover;
            }
        }
        assert_eq!(by_rank(&p.a, keel), expected);
        assert_eq!(violations(&p.a, Handling::Repaired), []);
        assert_index_current(&p.a, "after the reorders");
    }

    #[test]
    fn a_reorder_between_two_items_that_a_command_gave_one_rank_re_spaces_them() {
        let mut made = None;
        let mut p = pair(|core| made = Some(keel(core)));
        let keel = made.unwrap();
        let [low, high, one, two, between] = ["Low", "High", "One", "Two", "Between"]
            .map(|title| make(&mut p.a, NodeKind::Task, keel, title));
        // Two reorders into the gap between `low` and `high`, naming those two both times, give
        // the second item the rank of the first.
        for mover in [one, two] {
            run(
                &mut p.a,
                Command::ReorderItem {
                    id: mover,
                    between: (Some(low), Some(high)),
                },
            );
        }
        assert_eq!(rank_of(&p.a, one), rank_of(&p.a, two));
        // A reorder between the two works: they are given ranks by the rule normalization uses,
        // in the same commit.
        let done = run(
            &mut p.a,
            Command::ReorderItem {
                id: between,
                between: (Some(one), Some(two)),
            },
        );
        assert!(done.changed.contains(&keel_core::ChangedEntity::Item(one)));
        assert!(
            done.changed
                .contains(&keel_core::ChangedEntity::Item(between))
        );
        // The tied items were shown by ID, and are still: the higher ID keeps the rank.
        let (first, second) = if one < two { (one, two) } else { (two, one) };
        assert_eq!(by_rank(&p.a, keel), [low, first, between, second, high]);
        assert_eq!(violations(&p.a, Handling::Repaired), []);
        assert_index_current(&p.a, "after the reorder");
    }

    #[test]
    fn a_reorder_between_two_items_a_merge_gave_one_rank_re_spaces_them_as_normalization_does() {
        let (mut p, keel, from_a, from_b) = duplicate_pair();
        let middle = make(&mut p.a, NodeKind::Task, keel, "Middle");
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        let for_b = p.a.export_updates_since(&p.b.version().unwrap()).unwrap();
        // The merge leaves the two with one rank. On `b` the import repairs it; on `a` the
        // repair that follows the import fails.
        p.b.import_updates(&for_b).unwrap();
        p.a.fail_next_repair(0, 1, MAX_PASSES);
        let into_a = p.a.import_updates(&for_a).unwrap();
        assert!(into_a.normalized.error.is_some());
        assert_eq!(rank_of(&p.a, from_a), rank_of(&p.a, from_b));
        let tied = rank_of(&p.a, from_a);
        let before = by_rank(&p.a, keel);

        run(
            &mut p.a,
            Command::ReorderItem {
                id: middle,
                between: (Some(from_a), Some(from_b)),
            },
        );
        let (first, second) = if from_a < from_b {
            (from_a, from_b)
        } else {
            (from_b, from_a)
        };
        let order = by_rank(&p.a, keel);
        let at = |id: NodeId| order.iter().position(|other| *other == id).unwrap();
        assert!(
            at(first) < at(middle) && at(middle) < at(second),
            "{order:?}"
        );
        // Nothing but the tied items and the one moved changed place.
        let mut others = before;
        others.retain(|id| ![first, second, middle].contains(id));
        let mut now = order;
        now.retain(|id| ![first, second, middle].contains(id));
        assert_eq!(now, others);

        // The reorder wrote the ranks normalization wrote on the other replica: the higher ID
        // kept the rank and the other went below it.
        assert_eq!(rank_of(&p.a, second), tied);
        assert!(rank_of(&p.a, first) < tied);
        for id in [first, second] {
            assert_eq!(rank_of(&p.a, id), rank_of(&p.b, id), "{id}");
        }
    }

    #[test]
    fn the_pass_bound_is_reported_and_the_next_open_carries_on() {
        let (mut p, _keel, from_a, from_b) = duplicate_pair();
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        // The import is taken in and nothing is repaired: a repair that fails leaves the state.
        p.a.fail_next_repair(0, 1, MAX_PASSES);
        p.a.import_updates(&for_a).unwrap();
        drop(p.a);

        // No pass is allowed: nothing is checked, the state stays, and the report says it is not
        // settled.
        let a = Core::open_hooked(&p.a_dir, config(1, 31), 0, None).unwrap();
        assert_eq!(
            (a.normalization().passes, a.normalization().commits),
            (0, 0)
        );
        assert!(!a.normalization().settled);
        assert_eq!(key_of(&a, from_a), "KEEL-7");
        assert_eq!(key_of(&a, from_b), "KEEL-7");
        drop(a);

        // One pass repairs everything but cannot say it did: it ends with writes, not with a
        // check that found nothing.
        let a = Core::open_hooked(&p.a_dir, config(1, 32), 1, None).unwrap();
        assert_eq!(
            (a.normalization().passes, a.normalization().commits),
            (1, 2)
        );
        assert!(!a.normalization().settled);
        drop(a);

        // The next open finds nothing to repair, which settles it.
        let a = Core::open(&p.a_dir, config(1, 33)).unwrap();
        assert_eq!(
            (a.normalization().passes, a.normalization().commits),
            (1, 0)
        );
        assert!(a.normalization().settled);
        assert_clean(&a);
        let (first, second) = later(&a, from_a, from_b);
        assert_eq!(key_of(&a, first), "KEEL-7");
        assert_eq!(key_of(&a, second), "KEEL-8");
    }

    /// Two replicas that each created an item with the same key, `a` having taken in `b`'s change
    /// without repairing it, and closed. Returns the folder of `a` with its owner of the
    /// temporary directory, the peer `a` wrote as and the peer directories.
    fn unrepaired_on_disk() -> (TempDir, PathBuf, PeerId, BTreeSet<String>) {
        let (p, _keel, _from_a, _from_b) = duplicate_pair();
        let Pair {
            tmp,
            a_dir,
            mut a,
            mut b,
        } = p;
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        a.fail_next_repair(0, 1, MAX_PASSES);
        a.import_updates(&for_a).unwrap();
        let peer = a.peer_id().unwrap();
        drop(a);
        drop(b);
        let peers = peer_dirs(&a_dir);
        (tmp, a_dir, peer, peers)
    }

    /// The names of the peer directories of the folder.
    fn peer_dirs(dir: &Path) -> BTreeSet<String> {
        fs::read_dir(dir.join("doc").join("updates"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    /// A copy of the slot's `peer.lock` handle, kept open across the failed repair, holds the lock
    /// after the open dropped its store, as a child process spawned by another thread does on
    /// Unix. Taking a clone of the handle makes the same late release on Windows, where a lock
    /// lives as long as any duplicate of the handle that took it.
    #[test]
    fn the_reopen_after_a_failed_repair_at_open_waits_for_the_slot_it_released() {
        let (_tmp, a_dir, peer, peers) = unrepaired_on_disk();
        let held = Rc::new(RefCell::new(None));
        let released = Rc::new(Cell::new(false));
        let mut hook = None;
        let (sink, late, ran) = (held.clone(), held.clone(), released.clone());
        let a = Core::open_hooked_holding_peer_lock(
            &a_dir,
            config(1, 41),
            MAX_PASSES,
            Some((0, 1)),
            &mut |lock| {
                assert!(lock.is_some(), "the open writes, so it holds a slot");
                *sink.borrow_mut() = lock;
                // The release happens from inside the reopen's wait for the slot: the first
                // attempt that finds the lock held runs this, so no scheduling decides whether
                // it is late. It is installed after the first open, which waits for nothing.
                let (late, ran) = (late.clone(), ran.clone());
                hook = Some(on_lock_busy(move || {
                    drop(late.borrow_mut().take());
                    ran.set(true);
                }));
            },
        )
        .unwrap();

        assert!(released.get(), "the reopen waited for the slot's lock");
        assert!(a.normalization().error.is_some(), "the repair failed");
        assert_eq!(a.peer_id().unwrap(), peer, "the core writes as its peer");
        assert_eq!(peer_dirs(&a_dir), peers, "no peer directory was made");
        drop(a);
        drop(hook);

        // What the failed repair left is repaired by the next open, as its own peer again.
        let a = Core::open(&a_dir, config(1, 42)).unwrap();
        assert_eq!(a.peer_id().unwrap(), peer);
        assert!(a.normalization().settled);
        assert_eq!(peer_dirs(&a_dir), peers);
    }

    #[test]
    fn the_reopen_after_a_failed_repair_at_open_gives_up_on_a_slot_that_stays_held() {
        let (_tmp, a_dir, peer, peers) = unrepaired_on_disk();
        // Another holder of the lock that does not let go.
        let held = Rc::new(RefCell::new(None));
        let sink = held.clone();
        let started = Instant::now();
        let a = Core::open_hooked_holding_peer_lock(
            &a_dir,
            config(1, 41),
            MAX_PASSES,
            Some((0, 1)),
            &mut |lock| *sink.borrow_mut() = lock,
        )
        .unwrap();
        let waited = started.elapsed();

        // The wait is short and bounded, and what follows is a new slot, not an error.
        assert!(held.borrow().is_some(), "the slot's lock was held");
        assert!(waited >= Duration::from_millis(200), "waited {waited:?}");
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
        assert!(a.normalization().error.is_some(), "the repair failed");
        assert_ne!(a.peer_id().unwrap(), peer);
        assert_eq!(peer_dirs(&a_dir).len(), peers.len() + 1);
        drop(a);
        drop(held);
    }

    #[test]
    fn two_replicas_that_both_fail_a_repair_half_way_converge_when_they_carry_on() {
        // 520 items on each side: the repair is four commits, and both replicas fail the second
        // one, after the first is durable.
        let mut made = None;
        let mut p = pair(|core| made = Some(keel(core)));
        let keel = made.unwrap();
        let batch = |n: usize| Command::Batch {
            commands: (0..n)
                .map(|i| create_item(NodeKind::Task, keel, &format!("Item {i}")))
                .collect(),
        };
        p.a.execute(&author(1), batch(520)).unwrap();
        p.b.execute(&author(2), batch(520)).unwrap();
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        let for_b = p.a.export_updates_since(&p.b.version().unwrap()).unwrap();
        p.a.fail_next_repair(1, 3, MAX_PASSES);
        p.b.fail_next_repair(1, 3, MAX_PASSES);
        let into_a = p.a.import_updates(&for_a).unwrap();
        let into_b = p.b.import_updates(&for_b).unwrap();
        for imported in [&into_a, &into_b] {
            assert_eq!(
                imported.normalized.commits, 1,
                "the first commit is durable"
            );
            assert!(imported.normalized.error.is_some());
        }
        // Half of the keys are renumbered and the counter is still where the merge left it.
        assert_eq!(counter(&p.a, keel), 521);
        let (a_dir, b_dir) = (p.a_dir.clone(), p.tmp.path("b"));
        drop((p.a, p.b));

        // Both carry on from what is on disk and finish the same repair.
        let mut a = Core::open(&a_dir, config(1, 41)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 42)).unwrap();
        for core in [&a, &b] {
            assert!(core.normalization().settled);
            assert_clean(core);
        }
        settle(&mut a, &mut b);
        assert_eq!(counter(&a, keel), 1_041);
        let keys: BTreeSet<String> = children(&a, keel, false)
            .into_iter()
            .map(|node| node.key.to_string())
            .collect();
        assert_eq!(keys.len(), 1_040);
    }

    #[test]
    fn repairs_made_independently_are_two_system_entries_that_write_the_same_values() {
        let (mut p, _keel, from_a, from_b) = duplicate_pair();
        settle(&mut p.a, &mut p.b);
        let (_, second) = later(&p.a, from_a, from_b);
        for core in [&p.a, &p.b] {
            let repairs: Vec<_> = history_of(core, second)
                .into_iter()
                .filter(|entry| entry.command == "normalize_keys")
                .collect();
            // Each replica made the repair on its own, so the history holds both, with the
            // time of each replica's clock and the same change.
            assert_eq!(repairs.len(), 2, "{repairs:?}");
            assert_ne!(repairs[0].command_id, repairs[1].command_id);
            let key = |entry: &keel_core::HistoryEntry| {
                let change = entry.changes.iter().find(|c| c.field == "key").unwrap();
                (change.old.clone(), change.new.clone())
            };
            assert_eq!(key(&repairs[0]), key(&repairs[1]));
            assert_eq!(key(&repairs[0]), (json!("KEEL-7"), json!("KEEL-8")));
        }
    }

    // ---- compaction and the schema migration ---------------------------------------------------

    #[test]
    fn a_compaction_that_takes_in_another_process_is_normalized_like_an_import() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut base = create(&dir);
        let keel = keel(&mut base);
        for n in 1..=6 {
            make(&mut base, NodeKind::Task, keel, &format!("Existing {n}"));
        }
        drop(base);
        let policy = keel_core::CompactionPolicy {
            max_records: 4,
            max_bytes: u64::MAX,
        };
        let mut a = Core::open(&dir, config(1, 81).with_compaction(policy)).unwrap();
        let mut b = Core::open(&dir, config(2, 82)).unwrap();
        // Each process creates an item in the project: both are KEEL-7. The first cannot be
        // compacted while the other holds the workspace.
        let from_a = make_as(&mut a, 1, NodeKind::Task, keel, "From A");
        let from_b = make_as(&mut b, 2, NodeKind::Task, keel, "From B");
        assert_eq!(key_of(&a, from_a), "KEEL-7");
        assert_eq!(key_of(&b, from_b), "KEEL-7");
        drop(b);
        let events = a.subscribe();

        // The next commands of the first process compact its log, which takes in what the other
        // wrote; the result is normalized without a reopen.
        let mut extra = Vec::new();
        for n in 0..12 {
            if a.normalization().commits > 0 {
                break;
            }
            extra.push(make_as(
                &mut a,
                1,
                NodeKind::Task,
                keel,
                &format!("Extra {n}"),
            ));
        }
        assert!(a.normalization().commits >= 2, "{:?}", a.normalization());
        assert!(a.normalization().settled);
        let mut keys: Vec<String> = [from_a, from_b]
            .iter()
            .chain(&extra)
            .map(|id| key_of(&a, *id))
            .collect();
        let total = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), total, "unique keys: {keys:?}");
        assert_clean(&a);
        assert_index_current(&a, "after the compaction");
        // The repairs were announced, with their own events.
        let mut named = 0;
        while let Some(event) = events.try_recv() {
            named += usize::from(event.command_id.is_some() && !event.entities.is_empty());
        }
        assert!(named >= 3, "the commands and the repairs: {named}");
    }

    /// A folder of schema version 1: the committed fixture, as `edit` changes it.
    fn version_1_folder(
        tmp: &TempDir,
        edit: impl FnOnce(&mut keel_store::WorkspaceDoc),
    ) -> PathBuf {
        let bytes = fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("keel-store")
                .join("tests")
                .join("fixtures")
                .join("schema-v1.bin"),
        )
        .unwrap();
        let mut doc = keel_store::WorkspaceDoc::from_snapshot(&bytes).unwrap();
        edit(&mut doc);
        let meta = keel_domain::CommitMeta::new(
            SeededIdSource::new(901).next_id(),
            author(1),
            "edit",
            Timestamp::from_millis(9),
        );
        doc.commit(&meta).unwrap();
        let workspace = doc.workspace_id().unwrap();
        let dir = tmp.path("v1");
        Store::create(
            &dir,
            workspace,
            &SeededIdSource::new(7),
            &keel_core::FixedClock::new(Timestamp::from_millis(1)),
        )
        .unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            doc.export_snapshot().unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn restoring_a_project_deleted_in_version_1_brings_its_items_back() {
        let tmp = TempDir::new();
        let node =
            |n: u32| -> NodeId { format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap() };
        let (project, task) = (node(1), node(2));
        let dir = version_1_folder(&tmp, |doc| {
            doc.set_tombstone(
                project,
                &keel_core::Tombstone::new(Timestamp::from_millis(5), crate::common::person(1)),
            )
            .unwrap();
        });
        let mut core = Core::open(&dir, config(1, 91)).unwrap();
        // The version 1 meaning is kept: the project hides its task, and the migration marked
        // nothing with the project.
        assert!(get_item(&core, task, false).is_none());
        assert!(get_item(&core, task, true).unwrap().node.is_live());
        // (The fixture's project names a workflow the fixture does not hold: unhandled, and
        // nothing to do with the project.)
        assert_eq!(violations(&core, Handling::Repaired), []);
        run(&mut core, Command::RestoreProject { id: project });
        assert_eq!(item(&core, task).title, "A task");
        assert_eq!(child_ids(&core, project), [task]);
        assert_index_current(&core, "after the restore of the project");
    }

    #[test]
    fn a_task_below_a_deleted_epic_and_a_deleted_project_in_version_1_needs_both_restored() {
        let tmp = TempDir::new();
        let node =
            |n: u32| -> NodeId { format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap() };
        let (project, task) = (node(1), node(2));
        let epic = node(3);
        let dir = version_1_folder(&tmp, |doc| {
            let mut epic_node = doc.get_node(task).unwrap().unwrap();
            epic_node.id = epic;
            epic_node.kind = NodeKind::Epic;
            epic_node.key = "KEEL-2".parse().unwrap();
            epic_node.title = "Epic".to_owned();
            epic_node.rank = Rank::after(&epic_node.rank);
            doc.create_node(&epic_node, Some(project), Position::Last)
                .unwrap();
            doc.move_node(task, Some(epic), Position::Last).unwrap();
            let gone =
                keel_core::Tombstone::new(Timestamp::from_millis(5), crate::common::person(1));
            doc.set_tombstone(epic, &gone).unwrap();
            doc.set_tombstone(project, &gone).unwrap();
        });
        let mut core = Core::open(&dir, config(1, 92)).unwrap();
        run(&mut core, Command::RestoreProject { id: project });
        // The epic still deletes the task, as it did in version 1.
        assert!(get_item(&core, task, false).is_none());
        assert!(!get_item(&core, task, true).unwrap().node.is_live());
        run(&mut core, Command::RestoreItem { id: epic });
        assert_eq!(child_ids(&core, epic), [task]);
        assert_index_current(&core, "after both are restored");
    }

    // ---- open --------------------------------------------------------------------------------

    #[test]
    fn opening_a_workspace_that_needs_no_repair_writes_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let keel = keel(&mut core);
        make(&mut core, NodeKind::Task, keel, "Task");
        drop(core);
        drop(Core::open(&dir, config(1, 5)).unwrap());
        let before = folder_state(&dir);
        let core = Core::open(&dir, config(1, 6)).unwrap();
        assert_eq!(core.normalization().commits, 0);
        assert!(core.normalization().settled);
        drop(core);
        assert_eq!(folder_state(&dir), before, "no file changed");
    }

    #[test]
    fn a_folder_that_is_opened_twice_is_repaired_once() {
        let (mut p, _keel, from_a, from_b) = duplicate_pair();
        let for_a = p.b.export_updates_since(&p.a.version().unwrap()).unwrap();
        p.a.fail_next_repair(0, 1, MAX_PASSES);
        p.a.import_updates(&for_a).unwrap();
        drop(p.a);
        // The first process repairs; the second finds what the first wrote when it opens (it
        // would not if the two were opened at the same instant, in which case each repairs and
        // the commits are the same values; `repairs_idempotent` shows what that leaves).
        let one = Core::open(&p.a_dir, config(1, 51)).unwrap();
        assert_eq!(one.normalization().commits, 2);
        let two = Core::open(&p.a_dir, config(1, 52)).unwrap();
        assert_eq!(two.normalization().commits, 0);
        assert_eq!(
            one.canonical_export().unwrap(),
            two.canonical_export().unwrap()
        );
        assert_ne!(one.peer_id().unwrap(), two.peer_id().unwrap());
        assert_clean(&one);
        assert_clean(&two);
        let (first, second) = later(&one, from_a, from_b);
        assert_eq!(key_of(&two, first), "KEEL-7");
        assert_eq!(key_of(&two, second), "KEEL-8");
    }

    // ---- the benchmark ---------------------------------------------------------------------------

    /// Reading a workspace of 10,000 items for normalization, at open and at import. Run with
    /// `cargo test --release -p keel-core --test normalize -- --ignored --nocapture benchmark`.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_check_with_10k_items() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        for project in 0..10 {
            run(
                &mut core,
                create_project(
                    &format!("Project {project}"),
                    &format!("PR{}", (b'A' + project) as char),
                ),
            );
        }
        let projects = crate::common::projects(&core, false);
        for project in &projects {
            let commands = (0..1_000)
                .map(|n| create_item(NodeKind::Task, project.id, &format!("Task {n}")))
                .collect();
            run(&mut core, Command::Batch { commands });
        }
        drop(core);

        let started = Instant::now();
        let core = Core::open(&dir, config(1, 7)).unwrap();
        let open = started.elapsed();
        let started = Instant::now();
        let found = check_invariants_of(&core);
        let check = started.elapsed();
        assert_eq!(found, 0);
        println!("open (check, no repair, index current): {open:?}; check_invariants: {check:?}");
        drop(core);

        // An import that has to repair: 1,000 keys and ranks collide.
        let c_dir = tmp.path("c");
        copy_dir(&dir, &c_dir);
        let mut a = Core::open(&dir, config(1, 8)).unwrap();
        let mut b = Core::open(&c_dir, config(2, 9)).unwrap();
        let target = crate::common::projects(&a, false)[0].id;
        let batch = |n: usize| Command::Batch {
            commands: (0..n)
                .map(|i| create_item(NodeKind::Task, target, &format!("New {i}")))
                .collect(),
        };
        a.execute(&author(1), batch(1_000)).unwrap();
        b.execute(&author(2), batch(1_000)).unwrap();
        let blob = b.export_updates_since(&a.version().unwrap()).unwrap();
        let started = Instant::now();
        let imported = a.import_updates(&blob).unwrap();
        println!(
            "import with 1,000 renumbers and 1,000 respaced ranks: {:?} ({} commits)",
            started.elapsed(),
            imported.normalized.commits
        );
        // Deleting a node reads its subtree; restoring it reads the nodes of its project (it
        // looks for the marks that name it). Neither reads the rest of the workspace: an epic
        // with 20 tasks in a project of this workspace.
        let epic = make(&mut a, NodeKind::Epic, target, "Epic");
        let batch = Command::Batch {
            commands: (0..20)
                .map(|n| create_item(NodeKind::Task, epic, &format!("Below {n}")))
                .collect(),
        };
        a.execute(&author(1), batch).unwrap();
        let started = Instant::now();
        a.execute(&author(1), Command::DeleteItem { id: epic })
            .unwrap();
        let delete = started.elapsed();
        let started = Instant::now();
        a.execute(&author(1), Command::RestoreItem { id: epic })
            .unwrap();
        println!(
            "delete of an epic with 20 tasks (reads its subtree): {delete:?}; restore (reads the \
             {} direct children of the project and what is below them): {:?}",
            children(&a, target, false).len(),
            started.elapsed()
        );
        let _ = check_invariants;
    }

    fn check_invariants_of(core: &Core) -> usize {
        core.check_invariants()
            .unwrap()
            .into_iter()
            .filter(|violation| violation.handling() != Handling::Tolerated)
            .count()
    }
}

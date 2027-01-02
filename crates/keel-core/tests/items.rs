//! The item commands and queries: create with keys and ranks, edits, status transitions, moves in
//! the tree, reorders by rank, delete and restore with their cascades, custom field values on
//! creation, and descriptions that merge.

#![allow(clippy::too_many_lines)]

mod common;

mod items {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use keel_core::{
        Audit, ChangedEntity, Command, Core, FieldDef, FieldError, FieldType, FieldValue,
        KeelError, LocalDate, Node, NodeError, NodeId, NodeKind, Patch, PersonId, PersonKind,
        Place, Priority, Rank, RankError, SeededIdSource, Status, StatusCategory, StatusId,
        Tombstone, ValidationError, Workflow, WorkflowError, default_workflow_template,
        initial_status,
    };
    use keel_domain::{CommandId, CommitMeta, FieldId, IdSourceExt, Timestamp, WorkflowId};
    use keel_store::{PeerPolicy, Store, StoreError, WorkspaceDoc};

    use crate::common::{
        TempDir, assert_commits, author, child_ids, children, config, copy_dir,
        create as create_workspace, create_item, create_person, create_project, created_item,
        get_item, item, make, person, person_id, project, retitle, workflows,
    };

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn reopen(dir: &Path, seed: u64) -> Core {
        Core::open(dir, config(1, seed)).unwrap()
    }

    /// Runs `write` below the command layer, as a seed for state no command can make yet. The
    /// folder must not be open.
    fn seed(dir: &Path, n: u32, write: impl FnOnce(&mut WorkspaceDoc) -> Result<(), StoreError>) {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        let meta = CommitMeta::new(
            format!("01900000-0000-7000-8000-{:012x}", 0xb000 + n)
                .parse::<CommandId>()
                .unwrap(),
            author(1),
            "seed",
            Timestamp::from_millis(1_770_000_000_000),
        );
        store.command(&meta, write).unwrap();
    }

    fn project_created(core: &mut Core, name: &str, prefix: &str) -> NodeId {
        let done = core
            .execute(&author(1), create_project(name, prefix))
            .unwrap();
        match done.created.as_slice() {
            [ChangedEntity::Project(id)] => *id,
            other => panic!("not exactly one created project: {other:?}"),
        }
    }

    /// A workspace with the project `KEEL` and the workflow it follows. The folder is open
    /// again as `core`.
    fn world() -> (TempDir, std::path::PathBuf, Core, NodeId, Workflow) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create_workspace(&dir));
        let workflow = workflows(&dir).remove(0);
        let mut core = reopen(&dir, 200);
        let keel = project_created(&mut core, "Keel", "KEEL");
        (tmp, dir, core, keel, workflow)
    }

    fn move_to(id: NodeId, new_parent: NodeId, after: Option<NodeId>) -> Command {
        move_to_place(id, new_parent, after.map_or(Place::Last, Place::After))
    }

    fn move_to_place(id: NodeId, new_parent: NodeId, place: Place) -> Command {
        Command::MoveItem {
            id,
            new_parent,
            place,
        }
    }

    fn reorder(id: NodeId, lower: Option<NodeId>, upper: Option<NodeId>) -> Command {
        Command::ReorderItem {
            id,
            between: (lower, upper),
        }
    }

    fn key(node: &Node) -> String {
        node.key.to_string()
    }

    /// A `CreateItem` a test can change a part of, with struct update syntax.
    struct Create {
        kind: NodeKind,
        parent: NodeId,
        title: &'static str,
        place: Place,
        status: Option<StatusId>,
        assignees: BTreeSet<PersonId>,
        start_date: Option<LocalDate>,
        due_date: Option<LocalDate>,
        priority: Option<Priority>,
        fields: BTreeMap<FieldId, serde_json::Value>,
    }

    impl Create {
        fn new(kind: NodeKind, parent: NodeId, title: &'static str) -> Self {
            Self {
                kind,
                parent,
                title,
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            }
        }

        fn command(self) -> Command {
            Command::CreateItem {
                kind: self.kind,
                parent: self.parent,
                title: self.title.to_owned(),
                place: self.place,
                status: self.status,
                assignees: self.assignees,
                start_date: self.start_date,
                due_date: self.due_date,
                priority: self.priority,
                fields: self.fields,
            }
        }
    }

    #[test]
    fn create() {
        let (tmp, dir, mut core, keel, workflow) = world();
        let events = core.subscribe();
        let start = initial_status(&workflow).unwrap();

        let epic_done = core
            .execute(&author(1), create_item(NodeKind::Epic, keel, "Core"))
            .unwrap();
        let epic = created_item(&epic_done);
        // The created item and the project whose counter moved are both reported, and the
        // change event says the same.
        assert_eq!(
            epic_done.changed,
            [ChangedEntity::Item(epic), ChangedEntity::Project(keel)]
        );
        let event = events.try_recv().unwrap();
        assert_eq!(event.entities, epic_done.changed);
        assert_eq!(event.command_id, Some(epic_done.command_id));

        let task_done = core
            .execute(&author(1), create_item(NodeKind::Task, epic, "Model"))
            .unwrap();
        let task = created_item(&task_done);
        let subtask_done = core
            .execute(&author(1), create_item(NodeKind::Subtask, task, "Sketch"))
            .unwrap();
        let subtask = created_item(&subtask_done);

        let nodes = [epic, task, subtask].map(|id| item(&core, id));
        let keys: Vec<String> = nodes.iter().map(key).collect();
        assert_eq!(keys, ["KEEL-1", "KEEL-2", "KEEL-3"]);
        for node in &nodes {
            assert_eq!(node.status, Some(start), "the workflow's initial status");
            assert!(node.is_live());
            assert_eq!(node.audit.created_by, person(1));
            assert_eq!(node.audit.updated_at, node.audit.created_at);
        }
        assert!(
            nodes.windows(2).all(|pair| pair[0].rank < pair[1].rank),
            "ranks increase in creation order"
        );
        assert_eq!(get_item(&core, task, false).unwrap().parent, epic);
        assert_eq!(get_item(&core, subtask, false).unwrap().parent, task);
        assert_eq!(project(&core, keel).unwrap().next_item_number, Some(4));

        // A refused create writes nothing and leaves the counter alone.
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let ghost: NodeId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        let refusals = [
            (
                create_item(NodeKind::Subtask, epic, "Under an epic"),
                ValidationError::ParentKind {
                    kind: NodeKind::Subtask,
                    parent: NodeKind::Epic,
                },
            ),
            (
                create_item(NodeKind::Epic, epic, "Epic in epic"),
                ValidationError::ParentKind {
                    kind: NodeKind::Epic,
                    parent: NodeKind::Epic,
                },
            ),
            (
                create_item(NodeKind::Project, keel, "A project"),
                ValidationError::ParentKind {
                    kind: NodeKind::Project,
                    parent: NodeKind::Project,
                },
            ),
            (
                create_item(NodeKind::Task, keel, "  "),
                ValidationError::Node(NodeError::EmptyTitle),
            ),
            (
                Create {
                    place: Place::After(subtask),
                    ..Create::new(NodeKind::Task, keel, "Anchored elsewhere")
                }
                .command(),
                ValidationError::NotASibling {
                    anchor: subtask,
                    parent: keel,
                },
            ),
        ];
        for (command, expected) in refusals {
            let error = core.execute(&author(1), command).unwrap_err();
            assert_eq!(refused(error), expected);
        }
        assert!(matches!(
            core.execute(&author(1), create_item(NodeKind::Task, ghost, "Orphan"))
                .unwrap_err(),
            KeelError::NotFound {
                entity: "parent",
                ..
            }
        ));
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(project(&core, keel).unwrap().next_item_number, Some(4));

        // An item under a deleted project is refused; after the restore the next key follows
        // without a gap.
        core.execute(&author(1), Command::DeleteProject { id: keel })
            .unwrap();
        let error = core
            .execute(&author(1), create_item(NodeKind::Task, keel, "Late"))
            .unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "project",
                id: keel.to_string()
            }
        );
        core.execute(&author(1), Command::RestoreProject { id: keel })
            .unwrap();
        let next = make(&mut core, NodeKind::Task, keel, "After the refusals");
        assert_eq!(key(&item(&core, next)), "KEEL-4");

        // Every command's commit records its name, author and client.
        drop(core);
        assert_commits(
            &dir,
            author(1),
            &[
                (&epic_done, "create_item", author(1)),
                (&task_done, "create_item", author(1)),
                (&subtask_done, "create_item", author(1)),
            ],
        );
        drop(tmp);
    }

    #[test]
    fn create_places_the_item_and_numbers_a_batch() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let first = make(&mut core, NodeKind::Task, keel, "First");
        let second = make(&mut core, NodeKind::Task, keel, "Second");
        let between = core
            .execute(
                &author(1),
                Create {
                    place: Place::After(first),
                    ..Create::new(NodeKind::Task, keel, "Between")
                }
                .command(),
            )
            .unwrap();
        let between = created_item(&between);
        assert_eq!(child_ids(&core, keel), [first, between, second]);
        // The tree order and the rank order are separate: the new item has the last rank.
        let ranks: Vec<Rank> = [first, between, second]
            .map(|id| item(&core, id).rank)
            .to_vec();
        assert!(ranks[1] > ranks[2], "{ranks:?}");

        // Two creates in one batch take consecutive keys.
        let batch = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        create_item(NodeKind::Task, keel, "B1"),
                        create_item(NodeKind::Task, keel, "B2"),
                    ],
                },
            )
            .unwrap();
        let [ChangedEntity::Item(b1), ChangedEntity::Item(b2)] = batch.created.as_slice() else {
            panic!("not two created items: {:?}", batch.created);
        };
        assert_eq!(key(&item(&core, *b1)), "KEEL-4");
        assert_eq!(key(&item(&core, *b2)), "KEEL-5");
        assert!(item(&core, *b1).rank < item(&core, *b2).rank);

        // A batch that fails in its second command leaves no key used.
        let version = core.version().unwrap();
        let error = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        create_item(NodeKind::Task, keel, "Fine"),
                        create_item(NodeKind::Task, keel, ""),
                    ],
                },
            )
            .unwrap_err();
        assert!(matches!(refused(error), ValidationError::Node(_)));
        assert_eq!(core.version().unwrap(), version);
        let after = make(&mut core, NodeKind::Task, keel, "After");
        assert_eq!(key(&item(&core, after)), "KEEL-6");
    }

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn create_at(parent: NodeId, title: &'static str, place: Place) -> Command {
        Create {
            place,
            ..Create::new(NodeKind::Task, parent, title)
        }
        .command()
    }

    #[test]
    fn create_can_place_the_item_first_among_the_siblings() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let a = make(&mut core, NodeKind::Task, keel, "A");
        let b = make(&mut core, NodeKind::Task, keel, "B");
        // Among several siblings, the deleted ones counted: first is before every child.
        run(&mut core, Command::DeleteItem { id: epic });
        let first = created_item(&run(&mut core, create_at(keel, "First", Place::First)));
        assert_eq!(
            children(&core, keel, true)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            [first, epic, a, b]
        );
        // The tree order is separate from the rank: the new item has the last rank.
        assert!(item(&core, first).rank > item(&core, b).rank);
        // Under an empty parent, first and last are the same place.
        run(&mut core, Command::RestoreItem { id: epic });
        let only = created_item(&run(&mut core, create_at(epic, "Only", Place::First)));
        assert_eq!(child_ids(&core, epic), [only]);
        // Under a parent with one child.
        let before = created_item(&run(&mut core, create_at(epic, "Before", Place::First)));
        assert_eq!(child_ids(&core, epic), [before, only]);
    }

    #[test]
    fn a_batch_can_place_two_creations_first_in_turn() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let a = make(&mut core, NodeKind::Task, keel, "A");
        let done = run(
            &mut core,
            Command::Batch {
                commands: vec![
                    create_at(keel, "X", Place::First),
                    create_at(keel, "Y", Place::First),
                ],
            },
        );
        let [ChangedEntity::Item(x), ChangedEntity::Item(y)] = done.created.as_slice() else {
            panic!("not two created items: {:?}", done.created);
        };
        assert_eq!(child_ids(&core, keel), [*y, *x, a]);
    }

    #[test]
    fn move_can_place_the_item_first_among_the_siblings() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let a = make(&mut core, NodeKind::Task, keel, "A");
        let b = make(&mut core, NodeKind::Task, keel, "B");
        let c = make(&mut core, NodeKind::Task, keel, "C");
        let before = item(&core, c);
        // From the last place to the first.
        run(&mut core, move_to_place(c, keel, Place::First));
        assert_eq!(child_ids(&core, keel), [c, epic, a, b]);
        // The move changes the place and nothing the item holds.
        assert_eq!(item(&core, c), before);
        // From the middle.
        run(&mut core, move_to_place(a, keel, Place::First));
        assert_eq!(child_ids(&core, keel), [a, c, epic, b]);
        // The first item put first changes nothing.
        let done = core
            .execute(&author(1), move_to_place(a, keel, Place::First))
            .unwrap();
        assert!(done.change.is_none());
        assert_eq!(done.inverse, None);
        assert_eq!(child_ids(&core, keel), [a, c, epic, b]);
        // Across parents: first under an empty one, and first under one with children.
        run(&mut core, move_to_place(b, epic, Place::First));
        assert_eq!(child_ids(&core, epic), [b]);
        run(&mut core, move_to_place(a, epic, Place::First));
        assert_eq!(child_ids(&core, epic), [a, b]);
        // The deleted siblings count: first is before them.
        run(&mut core, Command::DeleteItem { id: c });
        run(&mut core, move_to_place(b, keel, Place::First));
        assert_eq!(
            children(&core, keel, true)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            [b, c, epic]
        );
    }

    #[test]
    fn a_batch_can_place_two_moves_first_in_turn() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let a = make(&mut core, NodeKind::Task, keel, "A");
        let b = make(&mut core, NodeKind::Task, keel, "B");
        let c = make(&mut core, NodeKind::Task, keel, "C");
        run(
            &mut core,
            Command::Batch {
                commands: vec![
                    move_to_place(b, keel, Place::First),
                    move_to_place(c, keel, Place::First),
                ],
            },
        );
        assert_eq!(child_ids(&core, keel), [c, b, a]);
    }

    #[test]
    fn a_first_place_refuses_what_an_anchored_one_does() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, epic, "Task");
        let sub = make(&mut core, NodeKind::Subtask, task, "Sub");
        let version = core.version().unwrap();
        // An item still cannot go inside its own subtree, or under a parent of another kind.
        for (command, expected) in [
            (
                move_to_place(epic, task, Place::First),
                ValidationError::MoveIntoOwnSubtree {
                    id: epic,
                    parent: task,
                },
            ),
            (
                move_to_place(sub, epic, Place::First),
                ValidationError::ParentKind {
                    kind: NodeKind::Subtask,
                    parent: NodeKind::Epic,
                },
            ),
            (
                create_at(keel, "Misplaced", Place::After(sub)),
                ValidationError::NotASibling {
                    anchor: sub,
                    parent: keel,
                },
            ),
        ] {
            let error = core.execute(&author(1), command).unwrap_err();
            assert_eq!(refused(error), expected);
        }
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn a_create_that_fails_while_writing_leaves_nothing() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let first = make(&mut core, NodeKind::Task, keel, "First");
        let export = core.canonical_export().unwrap();
        // The item is written first and the project's counter second: failing after either
        // step leaves neither.
        for steps in 1..=2 {
            core.fail_next_command_after(steps);
            let error = core
                .execute(&author(1), create_item(NodeKind::Task, keel, "Lost"))
                .unwrap_err();
            assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
            assert_eq!(core.canonical_export().unwrap(), export);
            assert_eq!(child_ids(&core, keel), [first]);
            assert_eq!(project(&core, keel).unwrap().next_item_number, Some(2));
        }
        let next = make(&mut core, NodeKind::Task, keel, "Next");
        assert_eq!(key(&item(&core, next)), "KEEL-2");
    }

    #[test]
    fn create_with_values_and_defaults() {
        let (_tmp, _dir, mut core, keel, workflow) = world();
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        let bob = person_id(&core, "Bob");
        let doing = workflow.statuses[1].id;
        let done = core
            .execute(
                &author(1),
                Create {
                    status: Some(doing),
                    assignees: BTreeSet::from([bob]),
                    start_date: Some(LocalDate::new(2026, 3, 1).unwrap()),
                    due_date: Some(LocalDate::new(2026, 3, 31).unwrap()),
                    priority: Some(Priority::High),
                    ..Create::new(NodeKind::Epic, keel, "Full")
                }
                .command(),
            )
            .unwrap();
        let node = item(&core, created_item(&done));
        assert_eq!(node.status, Some(doing));
        assert_eq!(node.assignees, BTreeSet::from([bob]));
        assert_eq!(node.start_date, Some(LocalDate::new(2026, 3, 1).unwrap()));
        assert_eq!(node.due_date, Some(LocalDate::new(2026, 3, 31).unwrap()));
        assert_eq!(node.priority, Some(Priority::High));

        let version = core.version().unwrap();
        let ghost: StatusId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        let refusals = [
            (
                Create {
                    status: Some(ghost),
                    ..Create::new(NodeKind::Task, keel, "Foreign status")
                },
                ValidationError::Workflow(WorkflowError::UnknownStatus(ghost)),
            ),
            (
                Create {
                    assignees: BTreeSet::from([person(99)]),
                    ..Create::new(NodeKind::Task, keel, "Ghost assignee")
                },
                ValidationError::Node(NodeError::UnknownAssignee(person(99))),
            ),
            (
                Create {
                    start_date: Some(LocalDate::new(2026, 3, 2).unwrap()),
                    due_date: Some(LocalDate::new(2026, 3, 1).unwrap()),
                    ..Create::new(NodeKind::Task, keel, "Backwards")
                },
                ValidationError::Node(NodeError::DueBeforeStart {
                    start: LocalDate::new(2026, 3, 2).unwrap(),
                    due: LocalDate::new(2026, 3, 1).unwrap(),
                }),
            ),
        ];
        for (create, expected) in refusals {
            let error = core.execute(&author(1), create.command()).unwrap_err();
            assert_eq!(refused(error), expected);
        }
        assert_eq!(core.version().unwrap(), version);
    }

    /// The ID of the workflow the status tests seed.
    fn strict_id() -> WorkflowId {
        "01900000-0000-7000-8000-0000000000c1".parse().unwrap()
    }

    /// A workflow with an allow-list (to do -> in progress -> done, and back from in progress)
    /// and a deleted status.
    fn strict_workflow() -> Workflow {
        let ids = SeededIdSource::new(5);
        let audit = Audit::created(Timestamp::from_millis(1), person(1));
        let mut workflow = default_workflow_template(strict_id(), &ids, audit);
        let [todo, doing, done] = [0, 1, 2].map(|at| workflow.statuses[at].id);
        workflow.transitions = Some(vec![(todo, doing), (doing, done), (doing, todo)]);
        workflow.statuses.push(Status {
            id: ids.next_id(),
            name: "Blocked".to_owned(),
            category: StatusCategory::InProgress,
            color: "#ef4444".to_owned(),
            rank: Rank::after(&workflow.statuses[2].rank),
            tombstone: Some(Tombstone::new(Timestamp::from_millis(2), person(1))),
        });
        workflow
    }

    #[test]
    fn status_transitions() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create_workspace(&dir));
        let default_status = workflows(&dir)[0].statuses[0].id;
        let strict = strict_workflow();
        seed(&dir, 1, |doc| doc.put_workflow(&strict));
        let mut core = reopen(&dir, 200);
        let created = core
            .execute(
                &author(1),
                Command::CreateProject {
                    name: "Strict".to_owned(),
                    key_prefix: "STR".to_owned(),
                    workflow: Some(strict_id()),
                },
            )
            .unwrap();
        let ChangedEntity::Project(project) = created.created[0] else {
            panic!("no project");
        };
        let [todo, doing, done, blocked] = [0, 1, 2, 3].map(|at| strict.statuses[at].id);
        let task = make(&mut core, NodeKind::Task, project, "Work");
        assert_eq!(item(&core, task).status, Some(todo));

        let set = |status| Command::SetStatus { id: task, status };
        let version = core.version().unwrap();
        // The allow-list is respected: no jump to done, no move back from done.
        let error = core.execute(&author(1), set(done)).unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::TransitionNotAllowed {
                from: todo,
                to: done
            })
        );
        // A deleted status and a status of another workflow are refused.
        let error = core.execute(&author(1), set(blocked)).unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::StatusNotLive(blocked))
        );
        let error = core.execute(&author(1), set(default_status)).unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::UnknownStatus(default_status))
        );
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(item(&core, task).status, Some(todo));

        let to_doing = core.execute(&author(1), set(doing)).unwrap();
        assert_eq!(to_doing.changed, [ChangedEntity::Item(task)]);
        let node = item(&core, task);
        assert_eq!(node.status, Some(doing));
        assert_eq!(node.audit.updated_by, person(1));
        assert!(node.audit.updated_at > node.audit.created_at);
        // Setting the status the item has changes nothing.
        let again = core.execute(&author(1), set(doing)).unwrap();
        assert!(again.change.is_none() && again.changed.is_empty());
        core.execute(&author(1), set(done)).unwrap();
        let error = core.execute(&author(1), set(todo)).unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::TransitionNotAllowed {
                from: done,
                to: todo
            })
        );
        assert_eq!(item(&core, task).status, Some(done));

        // A new item may start in any live status of the workflow, and in no other.
        let early = core
            .execute(
                &author(1),
                Create {
                    status: Some(doing),
                    ..Create::new(NodeKind::Task, project, "Started")
                }
                .command(),
            )
            .unwrap();
        assert_eq!(item(&core, created_item(&early)).status, Some(doing));
        for status in [blocked, default_status] {
            let error = core
                .execute(
                    &author(1),
                    Create {
                        status: Some(status),
                        ..Create::new(NodeKind::Task, project, "Refused")
                    }
                    .command(),
                )
                .unwrap_err();
            assert!(matches!(
                refused(error),
                ValidationError::Workflow(
                    WorkflowError::StatusNotLive(_) | WorkflowError::UnknownStatus(_)
                )
            ));
        }

        // An item that is deleted cannot change status.
        core.execute(&author(1), Command::DeleteItem { id: task })
            .unwrap();
        let error = core.execute(&author(1), set(doing)).unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { entity: "item", .. }
        ));
    }

    #[test]
    fn update_and_assign() {
        let (_tmp, _dir, mut core, keel, _) = world();
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        core.execute(&author(1), create_person(PersonKind::Agent, "Claude"))
            .unwrap();
        let (bob, claude) = (person_id(&core, "Bob"), person_id(&core, "Claude"));
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        let created = item(&core, task);

        let march = |day| LocalDate::new(2026, 3, day).unwrap();
        let done = core
            .execute(
                &author(1),
                Command::UpdateItem {
                    id: task,
                    title: Some("Final".to_owned()),
                    start_date: Patch::Set(march(1)),
                    due_date: Patch::Set(march(9)),
                    priority: Patch::Set(Priority::Urgent),
                },
            )
            .unwrap();
        assert_eq!(done.changed, [ChangedEntity::Item(task)]);
        let node = item(&core, task);
        assert_eq!(node.title, "Final");
        assert_eq!(node.start_date, Some(march(1)));
        assert_eq!(node.due_date, Some(march(9)));
        assert_eq!(node.priority, Some(Priority::Urgent));
        assert_eq!(key(&node), key(&created), "an edit never renumbers");
        assert_eq!(node.rank, created.rank);
        assert!(node.audit.updated_at > created.audit.updated_at);
        assert_eq!(node.audit.created_at, created.audit.created_at);

        // The same values again change nothing, and leave the audit fields as they are.
        let version = core.version().unwrap();
        let same = core
            .execute(
                &author(1),
                Command::UpdateItem {
                    id: task,
                    title: Some("Final".to_owned()),
                    start_date: Patch::Set(march(1)),
                    due_date: Patch::Keep,
                    priority: Patch::Set(Priority::Urgent),
                },
            )
            .unwrap();
        assert!(same.change.is_none() && same.created.is_empty() && same.changed.is_empty());
        assert_eq!(core.version().unwrap(), version);

        // Clearing a date and a priority; a due date before the start is refused.
        core.execute(
            &author(1),
            Command::UpdateItem {
                id: task,
                title: None,
                start_date: Patch::Keep,
                due_date: Patch::Clear,
                priority: Patch::Clear,
            },
        )
        .unwrap();
        let node = item(&core, task);
        assert_eq!((node.due_date, node.priority), (None, None));
        assert_eq!(node.title, "Final");
        let error = core
            .execute(
                &author(1),
                Command::UpdateItem {
                    id: task,
                    title: None,
                    start_date: Patch::Keep,
                    due_date: Patch::Set(LocalDate::new(2026, 2, 28).unwrap()),
                    priority: Patch::Keep,
                },
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::Node(NodeError::DueBeforeStart { .. })
        ));
        let error = core.execute(&author(1), retitle(task, " ")).unwrap_err();
        assert_eq!(refused(error), ValidationError::Node(NodeError::EmptyTitle));

        // Assignees: a live person is accepted, a person who does not exist is not, and a
        // deleted assignee stays and does not block unrelated edits.
        core.execute(
            &author(1),
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([bob, claude]),
            },
        )
        .unwrap();
        assert_eq!(item(&core, task).assignees, BTreeSet::from([bob, claude]));
        let error = core
            .execute(
                &author(1),
                Command::SetAssignees {
                    id: task,
                    persons: BTreeSet::from([bob, person(99)]),
                },
            )
            .unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Node(NodeError::UnknownAssignee(person(99)))
        );
        core.execute(&author(1), Command::DeletePerson { id: bob })
            .unwrap();
        core.execute(&author(1), retitle(task, "Still editable"))
            .unwrap();
        assert_eq!(item(&core, task).assignees, BTreeSet::from([bob, claude]));
        let same = core
            .execute(
                &author(1),
                Command::SetAssignees {
                    id: task,
                    persons: BTreeSet::from([bob, claude]),
                },
            )
            .unwrap();
        assert!(same.change.is_none());
        core.execute(
            &author(1),
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([claude]),
            },
        )
        .unwrap();
        assert_eq!(item(&core, task).assignees, BTreeSet::from([claude]));

        // A project is not an item.
        let error = core
            .execute(&author(1), retitle(keel, "Renamed"))
            .unwrap_err();
        assert!(matches!(error, KeelError::NotFound { entity: "item", .. }));
    }

    #[test]
    fn move_local_cycle() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let other = project_created(&mut core, "Other", "OTH");
        let e1 = make(&mut core, NodeKind::Epic, keel, "E1");
        let e2 = make(&mut core, NodeKind::Epic, keel, "E2");
        let task = make(&mut core, NodeKind::Task, e1, "T");
        let sub = make(&mut core, NodeKind::Subtask, task, "S");
        let foreign = make(&mut core, NodeKind::Epic, other, "F");
        let before = item(&core, task);
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();

        // A node cannot go under itself or inside its own subtree.
        for (id, parent) in [(task, sub), (task, task), (e1, e1), (e1, sub), (e1, task)] {
            let error = core
                .execute(&author(1), move_to(id, parent, None))
                .unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::MoveIntoOwnSubtree { id, parent },
                "{id} under {parent}"
            );
        }
        // Items stay in their project, and the hierarchy's kinds are kept.
        for (id, parent) in [(task, foreign), (task, other), (e1, other)] {
            let error = core
                .execute(&author(1), move_to(id, parent, None))
                .unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::OtherProject {
                    node: id,
                    other: parent
                }
            );
        }
        for (id, parent, kind, parent_kind) in [
            (sub, e2, NodeKind::Subtask, NodeKind::Epic),
            (sub, keel, NodeKind::Subtask, NodeKind::Project),
            (e2, e1, NodeKind::Epic, NodeKind::Epic),
        ] {
            let error = core
                .execute(&author(1), move_to(id, parent, None))
                .unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::ParentKind {
                    kind,
                    parent: parent_kind
                }
            );
        }
        for anchor in [sub, task] {
            let error = core
                .execute(&author(1), move_to(e1, keel, Some(anchor)))
                .unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::NotASibling {
                    anchor,
                    parent: keel
                }
            );
        }
        let error = core
            .execute(&author(1), move_to(task, e2, Some(task)))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::NotASibling { .. }
        ));
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);

        // A task goes to another epic of its project, with its subtask and its key.
        let moved = core.execute(&author(1), move_to(task, e2, None)).unwrap();
        assert_eq!(moved.changed, [ChangedEntity::Item(task)]);
        assert_eq!(child_ids(&core, e1), []);
        assert_eq!(child_ids(&core, e2), [task]);
        assert_eq!(get_item(&core, sub, false).unwrap().parent, task);
        assert_eq!(
            item(&core, task),
            before,
            "a move changes nothing on the row"
        );

        // Where the item already is, a move changes nothing.
        let again = core.execute(&author(1), move_to(task, e2, None)).unwrap();
        assert!(again.change.is_none() && again.changed.is_empty());

        // A task goes to the project itself, and among the siblings where asked.
        core.execute(&author(1), move_to(task, keel, Some(e1)))
            .unwrap();
        assert_eq!(child_ids(&core, keel), [e1, task, e2]);
        core.execute(&author(1), move_to(e1, keel, None)).unwrap();
        assert_eq!(child_ids(&core, keel), [task, e2, e1]);
        core.execute(&author(1), move_to(e1, keel, Some(task)))
            .unwrap();
        assert_eq!(child_ids(&core, keel), [task, e1, e2]);

        // Nothing goes under a deleted node, and a project cannot be moved as an item.
        core.execute(&author(1), Command::DeleteItem { id: e2 })
            .unwrap();
        let error = core
            .execute(&author(1), move_to(task, e2, None))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { entity: "item", .. }
        ));
        let error = core
            .execute(&author(1), move_to(keel, other, None))
            .unwrap_err();
        assert!(matches!(error, KeelError::NotFound { entity: "item", .. }));
    }

    /// Two replicas move two items under each other at the same time. Items of different kinds
    /// cannot do this through the commands (a parent is always of a higher kind than its
    /// child), so the two moves are written below the command layer, which is where the
    /// merge has to hold: both replicas end with one canonical state, no loop, and both items.
    #[test]
    fn concurrent_cycle_moves() {
        let tmp = TempDir::new();
        let dir_a = tmp.path("a");
        let mut core = create_workspace(&dir_a);
        let keel = project_created(&mut core, "Keel", "KEEL");
        let a = make(&mut core, NodeKind::Task, keel, "A");
        let b = make(&mut core, NodeKind::Task, keel, "B");
        drop(core);
        let dir_b = tmp.path("b");
        copy_dir(&dir_a, &dir_b);

        let (mut store_a, _) = Store::open(&dir_a, &PeerPolicy::new(author(1))).unwrap();
        let (mut store_b, _) = Store::open(&dir_b, &PeerPolicy::new(author(2))).unwrap();
        assert_ne!(store_a.peer_id(), store_b.peer_id());
        let meta = |n: u32, by: u32| {
            CommitMeta::new(
                format!("01900000-0000-7000-8000-{:012x}", 0xc000 + n)
                    .parse::<CommandId>()
                    .unwrap(),
                author(by),
                "move_item",
                Timestamp::from_millis(1_770_000_000_000 + i64::from(n)),
            )
        };
        store_a
            .command(&meta(1, 1), |doc| {
                doc.move_node(a, Some(b), keel_store::Position::Last)
            })
            .unwrap();
        store_b
            .command(&meta(2, 2), |doc| {
                doc.move_node(b, Some(a), keel_store::Position::Last)
            })
            .unwrap();

        let for_b = store_a
            .export_updates_since(&store_b.doc().version().unwrap())
            .unwrap();
        let for_a = store_b
            .export_updates_since(&store_a.doc().version().unwrap())
            .unwrap();
        store_b.import_updates(&for_b).unwrap();
        store_a.import_updates(&for_a).unwrap();
        assert_eq!(
            store_a.doc().canonical_export(),
            store_b.doc().canonical_export()
        );
        drop((store_a, store_b));

        // Both replicas, opened as workspaces, agree, and everything is still reachable from
        // the project without a loop.
        let cores = [
            Core::open(&dir_a, config(1, 300)).unwrap(),
            Core::open(&dir_b, config(2, 301)).unwrap(),
        ];
        assert_eq!(
            cores[0].canonical_export().unwrap(),
            cores[1].canonical_export().unwrap()
        );
        for core in &cores {
            for id in [a, b] {
                let mut at = id;
                for _ in 0..4 {
                    at = get_item(core, at, true).map_or(at, |detail| detail.parent);
                }
                assert_eq!(at, keel, "{id} is not below the project");
            }
            let mut found = Vec::new();
            let mut pending = vec![keel];
            while let Some(parent) = pending.pop() {
                for child in children(core, parent, true) {
                    found.push(child.id);
                    pending.push(child.id);
                }
            }
            found.sort();
            let mut expected = vec![a, b];
            expected.sort();
            assert_eq!(found, expected, "both items exist exactly once");
        }
    }

    #[test]
    fn reorder_many() {
        let (_tmp, _dir, mut core, keel, _) = world();
        // The worst case for key growth: each reorder goes into the gap the last one left, on
        // alternating sides.
        let count = 1_000;
        let mut commands = vec![
            create_item(NodeKind::Task, keel, "Low"),
            create_item(NodeKind::Task, keel, "High"),
        ];
        commands.extend((0..count).map(|_| create_item(NodeKind::Task, keel, "Mover")));
        let made = core
            .execute(&author(1), Command::Batch { commands })
            .unwrap();
        let ids: Vec<NodeId> = made
            .created
            .iter()
            .map(|entity| match entity {
                ChangedEntity::Item(id) => *id,
                other => panic!("not an item: {other:?}"),
            })
            .collect();
        let (low, high) = (ids[0], ids[1]);
        let tree_order = child_ids(&core, keel);
        assert_eq!(tree_order, ids);

        let mut order = vec![low, high];
        let (mut lower, mut upper) = (low, high);
        for (n, mover) in ids[2..].iter().copied().enumerate() {
            core.execute(&author(1), reorder(mover, Some(lower), Some(upper)))
                .unwrap();
            let at = order.iter().position(|id| *id == lower).unwrap() + 1;
            order.insert(at, mover);
            if n % 2 == 0 {
                lower = mover;
            } else {
                upper = mover;
            }
        }

        let mut by_rank = children(&core, keel, false);
        by_rank.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
        assert_eq!(by_rank.len(), ids.len());
        assert!(
            by_rank.windows(2).all(|pair| pair[0].rank < pair[1].rank),
            "ranks are strictly increasing, so no two are equal"
        );
        let listed: Vec<NodeId> = by_rank.iter().map(|node| node.id).collect();
        assert_eq!(listed, order);
        let longest = by_rank
            .iter()
            .map(|node| node.rank.as_str().len())
            .max()
            .unwrap();
        assert!(
            longest <= keel_domain::rank::MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS,
            "{longest}"
        );
        // Reordering never touches the tree's sibling order.
        assert_eq!(child_ids(&core, keel), tree_order);
    }

    #[test]
    fn a_batch_ranks_a_new_item_after_what_it_reordered() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let [a, b] = ["A", "B"].map(|title| make(&mut core, NodeKind::Task, keel, title));
        let done = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        reorder(a, Some(b), None),
                        create_item(NodeKind::Task, keel, "C"),
                    ],
                },
            )
            .unwrap();
        let c = created_item(&done);
        assert!(item(&core, a).rank > item(&core, b).rank);
        assert!(item(&core, c).rank > item(&core, a).rank);
    }

    #[test]
    fn commands_have_a_json_form() {
        let id: NodeId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        let update: Command = serde_json::from_value(serde_json::json!({
            "type": "update_item",
            "id": id,
            "title": "New",
            "due_date": {"type": "set", "value": "2026-03-09"},
            "priority": {"type": "clear"},
        }))
        .unwrap();
        assert_eq!(
            update,
            Command::UpdateItem {
                id,
                title: Some("New".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Set(LocalDate::new(2026, 3, 9).unwrap()),
                priority: Patch::Clear,
            }
        );
        let create = Create {
            place: Place::After(id),
            priority: Some(Priority::Low),
            ..Create::new(NodeKind::Task, id, "Task")
        }
        .command();
        let json = serde_json::to_value(&create).unwrap();
        assert_eq!(json["type"], "create_item");
        assert_eq!(json["kind"], "task");
        assert_eq!(serde_json::from_value::<Command>(json).unwrap(), create);
        for command in [
            move_to(id, id, None),
            reorder(id, None, Some(id)),
            Command::DeleteItem { id },
        ] {
            let json = serde_json::to_value(&command).unwrap();
            assert_eq!(serde_json::from_value::<Command>(json).unwrap(), command);
        }
    }

    #[test]
    fn reorder_between_neighbours() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let other = project_created(&mut core, "Other", "OTH");
        let [a, b, c] = ["A", "B", "C"].map(|title| make(&mut core, NodeKind::Task, keel, title));
        let foreign = make(&mut core, NodeKind::Task, other, "F");
        let rank = |core: &Core, id| item(core, id).rank;
        let (rank_a, rank_b) = (rank(&core, a), rank(&core, b));
        let audit_c = item(&core, c).audit;

        // C goes between A and B; nothing else changes, and neither does the tree.
        let done = core
            .execute(&author(1), reorder(c, Some(a), Some(b)))
            .unwrap();
        assert_eq!(done.changed, [ChangedEntity::Item(c)]);
        assert_eq!((rank(&core, a), rank(&core, b)), (rank_a, rank_b));
        assert!(rank(&core, a) < rank(&core, c) && rank(&core, c) < rank(&core, b));
        assert_eq!(child_ids(&core, keel), [a, b, c]);
        assert_eq!(item(&core, c).audit, audit_c, "a reorder is not an edit");

        // Already between them: nothing is written.
        let same = core
            .execute(&author(1), reorder(c, Some(a), Some(b)))
            .unwrap();
        assert!(same.change.is_none());
        // To the front and to the end.
        core.execute(&author(1), reorder(c, None, Some(a))).unwrap();
        assert!(rank(&core, c) < rank(&core, a));
        core.execute(&author(1), reorder(c, Some(b), None)).unwrap();
        assert!(rank(&core, c) > rank(&core, b));

        // Neighbours must be other items of the same project, in a gap that has room.
        let ghost: NodeId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        for bad in [c, foreign, other, ghost] {
            let error = core
                .execute(&author(1), reorder(c, Some(bad), None))
                .unwrap_err();
            assert_eq!(refused(error), ValidationError::NotANeighbour(bad));
        }
        let error = core
            .execute(&author(1), reorder(a, Some(c), Some(b)))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::Rank(RankError::NoRoom { .. })
        ));
    }

    #[test]
    fn delete_restore() {
        let (tmp, dir, mut core, keel, _) = world();
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        let bob = person_id(&core, "Bob");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, epic, "Task");
        let sibling = make(&mut core, NodeKind::Task, epic, "Sibling");
        let sub = make(&mut core, NodeKind::Subtask, task, "Sub");
        let early = make(&mut core, NodeKind::Subtask, task, "Deleted early");
        core.execute(
            &author(1),
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([bob]),
            },
        )
        .unwrap();
        core.execute(
            &author(1),
            Command::UpdateItem {
                id: task,
                title: None,
                start_date: Patch::Set(LocalDate::new(2026, 3, 1).unwrap()),
                due_date: Patch::Keep,
                priority: Patch::Set(Priority::High),
            },
        )
        .unwrap();
        core.execute(
            &author(1),
            Command::SetDescription {
                id: task,
                text: "# Task\n\nSome words.".to_owned(),
            },
        )
        .unwrap();
        core.execute(&author(1), Command::DeleteItem { id: early })
            .unwrap();
        let task_before = get_item(&core, task, false).unwrap();
        let sub_before = item(&core, sub);
        let early_before = get_item(&core, early, true).unwrap();
        assert!(!early_before.node.is_live());

        let deleted = core
            .execute(&author(1), Command::DeleteItem { id: task })
            .unwrap();
        // The deletion marks the descendants the task had that were live: the subtask, and not
        // the one that was deleted before.
        assert_eq!(
            deleted.changed,
            [ChangedEntity::Item(task), ChangedEntity::Item(sub)]
        );
        // The task and what hangs below it are deleted, and shown nowhere.
        assert_eq!(child_ids(&core, epic), [sibling]);
        assert_eq!(child_ids(&core, task), []);
        assert!(get_item(&core, task, false).is_none());
        assert!(get_item(&core, sub, false).is_none());
        // With `include_deleted` everything is still there, as it was.
        let all: Vec<NodeId> = children(&core, epic, true)
            .iter()
            .map(|node| node.id)
            .collect();
        assert_eq!(all, [task, sibling]);
        // The subtask is deleted with the task and otherwise as it was.
        let marked = item_with_deleted(&core, sub);
        assert_eq!(
            marked.tombstone,
            Some(Tombstone::cascaded(
                tombstone_of_task_at(&core, task).deleted_at,
                person(1),
                task
            ))
        );
        assert_eq!(
            Node {
                tombstone: None,
                ..marked
            },
            sub_before
        );
        assert_eq!(
            children(&core, task, true)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            [sub, early]
        );
        let tombstone = item_with_deleted(&core, task).tombstone.unwrap();
        assert_eq!(tombstone.deleted_by, person(1));

        // Deleting it again is refused, and so is every write to the subtree it deleted.
        let version = core.version().unwrap();
        let error = core
            .execute(&author(1), Command::DeleteItem { id: task })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::AlreadyDeleted { entity: "item", .. }
        ));
        for command in [
            retitle(sub, "Edit"),
            Command::DeleteItem { id: sub },
            Command::SetDescription {
                id: sub,
                text: "x".to_owned(),
            },
            move_to(sub, sibling, None),
        ] {
            let error = core.execute(&author(1), command).unwrap_err();
            let error = refused(error);
            assert!(
                matches!(
                    error,
                    ValidationError::EntityDeleted { entity: "item", .. }
                        | ValidationError::AlreadyDeleted { entity: "item", .. }
                ),
                "{error:?}"
            );
        }
        let error = core.execute(&author(1), retitle(task, "Edit")).unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { entity: "item", .. }
        ));
        let error = core
            .execute(
                &author(1),
                create_item(NodeKind::Subtask, task, "Under a deleted task"),
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { entity: "item", .. }
        ));
        let error = core
            .execute(&author(1), move_to(sibling, task, None))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::ParentKind { .. } | ValidationError::EntityDeleted { .. }
        ));
        assert_eq!(core.version().unwrap(), version);

        // Restoring brings the task and the subtask its deletion marked back, unchanged, in the
        // same place. The subtask deleted before stays deleted.
        let restored = core
            .execute(&author(1), Command::RestoreItem { id: task })
            .unwrap();
        assert_eq!(
            restored.changed,
            [ChangedEntity::Item(task), ChangedEntity::Item(sub)]
        );
        assert_eq!(child_ids(&core, epic), [task, sibling]);
        assert_eq!(get_item(&core, task, false).unwrap(), task_before);
        assert_eq!(item(&core, sub), sub_before);
        assert_eq!(child_ids(&core, task), [sub]);
        assert!(get_item(&core, early, false).is_none());
        assert_eq!(get_item(&core, early, true).unwrap(), early_before);
        let error = core
            .execute(&author(1), Command::RestoreItem { id: task })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::NotDeleted { entity: "item", .. }
        ));
        core.execute(&author(1), Command::RestoreItem { id: early })
            .unwrap();
        assert_eq!(child_ids(&core, task), [sub, early]);

        drop(core);
        assert_commits(
            &dir,
            author(1),
            &[
                (&deleted, "delete_item", author(1)),
                (&restored, "restore_item", author(1)),
            ],
        );
        drop(tmp);
    }

    fn tombstone_of_task_at(core: &Core, id: NodeId) -> Tombstone {
        item_with_deleted(core, id).tombstone.unwrap()
    }

    fn item_with_deleted(core: &Core, id: NodeId) -> Node {
        get_item(core, id, true)
            .unwrap_or_else(|| panic!("no item {id}"))
            .node
    }

    #[test]
    fn project_delete_cascade() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let mut epics = Vec::new();
        let mut tasks = Vec::new();
        for n in 0..3 {
            let epic = make(&mut core, NodeKind::Epic, keel, &format!("Epic {n}"));
            epics.push(epic);
            for m in 0..3 {
                tasks.push(make(
                    &mut core,
                    NodeKind::Task,
                    epic,
                    &format!("Task {n}.{m}"),
                ));
            }
        }
        tasks.push(make(&mut core, NodeKind::Task, keel, "Loose task"));
        assert_eq!((epics.len(), tasks.len()), (3, 10));
        // A task with another status, so the restore has something to keep.
        core.execute(&author(1), Command::DeleteItem { id: tasks[4] })
            .unwrap();
        let ids: Vec<NodeId> = epics.iter().chain(&tasks).copied().collect();
        let before: Vec<Node> = ids.iter().map(|id| item_with_deleted(&core, *id)).collect();
        let counter = project(&core, keel).unwrap().next_item_number;

        core.execute(&author(1), Command::DeleteProject { id: keel })
            .unwrap();
        assert_eq!(child_ids(&core, keel), []);
        for epic in &epics {
            assert_eq!(child_ids(&core, *epic), []);
            assert!(get_item(&core, *epic, false).is_none());
        }
        for task in &tasks {
            assert!(get_item(&core, *task, false).is_none());
        }
        // Nothing was written to the items themselves.
        let hidden: Vec<Node> = ids.iter().map(|id| item_with_deleted(&core, *id)).collect();
        assert_eq!(hidden, before);

        core.execute(&author(1), Command::RestoreProject { id: keel })
            .unwrap();
        let after: Vec<Node> = ids.iter().map(|id| item_with_deleted(&core, *id)).collect();
        assert_eq!(
            after, before,
            "keys, ranks, statuses and rows are unchanged"
        );
        assert_eq!(
            child_ids(&core, keel),
            [epics[0], epics[1], epics[2], tasks[9]]
        );
        assert_eq!(
            child_ids(&core, epics[1]),
            [tasks[3], tasks[5]],
            "task 4 stays deleted"
        );
        assert!(get_item(&core, tasks[4], false).is_none());
        assert_eq!(project(&core, keel).unwrap().next_item_number, counter);
        let next = make(&mut core, NodeKind::Task, keel, "Next");
        assert_eq!(key(&item(&core, next)), "KEEL-14");
    }

    fn field_def(n: u32, name: &str, field_type: FieldType, required: bool) -> FieldDef {
        FieldDef {
            id: format!("01900000-0000-7000-8000-{:012x}", 0xf000 + n)
                .parse()
                .unwrap(),
            name: name.to_owned(),
            field_type,
            options: Vec::new(),
            required,
            audit: Audit::created(Timestamp::from_millis(1_770_000_000_000), person(1)),
            tombstone: None,
        }
    }

    #[test]
    fn create_with_fields() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create_workspace(&dir);
        let keel = project_created(&mut core, "Keel", "KEEL");
        drop(core);
        let team = field_def(1, "Team", FieldType::Text, true);
        let points = field_def(2, "Points", FieldType::Number, false);
        let spare = field_def(3, "Spare", FieldType::Text, false);
        let mut retired = field_def(4, "Retired", FieldType::Text, true);
        retired.tombstone = Some(Tombstone::new(Timestamp::from_millis(5), person(1)));
        // The definitions and the project's enabled fields are written below the command
        // layer, which lets the test choose the field IDs.
        seed(&dir, 1, |doc| {
            for field in [&team, &points, &spare, &retired] {
                doc.put_field(field)?;
            }
            let mut project = doc.get_node(keel)?.unwrap();
            project.enabled_fields = vec![team.id, points.id, retired.id];
            doc.put_node_fields(&project)
        });
        let mut core = reopen(&dir, 200);

        let with = |fields: &[(FieldId, serde_json::Value)]| Create {
            fields: fields.iter().cloned().collect(),
            ..Create::new(NodeKind::Task, keel, "Fielded")
        };
        // Clients send the plain value; the document stores it with its type.
        let text = |value: &str| serde_json::json!(value);
        let number = |value: f64| serde_json::json!(value);
        let stored_text = |value: &str| FieldValue::Text(value.to_owned()).to_json();
        let done = core
            .execute(
                &author(1),
                with(&[(team.id, text("Core")), (points.id, number(3.0))]).command(),
            )
            .unwrap();
        let node = item(&core, created_item(&done));
        assert_eq!(
            node.field_values,
            BTreeMap::from([
                (team.id, stored_text("Core")),
                (points.id, FieldValue::Number(3.0).to_json())
            ])
        );
        // A required field alone is enough, and a deleted required field is never required.
        let only_team = core
            .execute(&author(1), with(&[(team.id, text("Core"))]).command())
            .unwrap();
        assert_eq!(item(&core, created_item(&only_team)).field_values.len(), 1);

        let version = core.version().unwrap();
        let refusals = [
            (
                with(&[]),
                ValidationError::Field(FieldError::RequiredMissing(team.id)),
            ),
            (
                with(&[(points.id, number(1.0))]),
                ValidationError::Field(FieldError::RequiredMissing(team.id)),
            ),
            (
                with(&[(team.id, text("  "))]),
                ValidationError::Field(FieldError::RequiredMissing(team.id)),
            ),
            (
                with(&[(team.id, text("Core")), (spare.id, text("x"))]),
                ValidationError::FieldNotEnabled(spare.id),
            ),
            (
                with(&[(team.id, text("Core")), (points.id, text("three"))]),
                ValidationError::Field(FieldError::WrongShape {
                    expected: FieldType::Number,
                }),
            ),
            (
                with(&[(team.id, text("Core")), (retired.id, text("old"))]),
                ValidationError::Field(FieldError::FieldDeleted(retired.id)),
            ),
        ];
        for (create, expected) in refusals {
            let error = core.execute(&author(1), create.command()).unwrap_err();
            assert_eq!(refused(error), expected);
        }
        assert_eq!(core.version().unwrap(), version, "nothing was written");
        let next = make_with_team(&mut core, keel, team.id);
        assert_eq!(key(&item(&core, next)), "KEEL-3", "no key was used up");
    }

    fn make_with_team(core: &mut Core, keel: NodeId, team: FieldId) -> NodeId {
        let done = core
            .execute(
                &author(1),
                Create {
                    fields: BTreeMap::from([(team, serde_json::json!("T"))]),
                    ..Create::new(NodeKind::Task, keel, "Next")
                }
                .command(),
            )
            .unwrap();
        created_item(&done)
    }

    #[test]
    fn set_description_writes_the_difference() {
        let (_tmp, _dir, mut core, keel, _) = world();
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let created = item(&core, task);
        let describe = |text: &str| Command::SetDescription {
            id: task,
            text: text.to_owned(),
        };
        assert_eq!(get_item(&core, task, false).unwrap().description, "");

        let done = core.execute(&author(1), describe("one\n\ntwo")).unwrap();
        assert_eq!(done.changed, [ChangedEntity::Item(task)]);
        let detail = get_item(&core, task, false).unwrap();
        assert_eq!(detail.description, "one\n\ntwo");
        assert!(detail.node.audit.updated_at > created.audit.updated_at);
        let same = core.execute(&author(1), describe("one\n\ntwo")).unwrap();
        assert!(same.change.is_none() && same.changed.is_empty());
        core.execute(&author(1), describe("")).unwrap();
        assert_eq!(get_item(&core, task, false).unwrap().description, "");

        // Two writes of one batch end in the second text.
        core.execute(
            &author(1),
            Command::Batch {
                commands: vec![describe("a"), describe("b")],
            },
        )
        .unwrap();
        assert_eq!(get_item(&core, task, false).unwrap().description, "b");
    }

    #[test]
    fn description_merge() {
        let tmp = TempDir::new();
        let dir_a = tmp.path("a");
        let mut core = create_workspace(&dir_a);
        let keel = project_created(&mut core, "Keel", "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        core.execute(
            &author(1),
            Command::SetDescription {
                id: task,
                text: "first paragraph\n\nsecond paragraph\n\nthird paragraph".to_owned(),
            },
        )
        .unwrap();
        drop(core);
        let dir_b = tmp.path("b");
        copy_dir(&dir_a, &dir_b);
        let mut a = Core::open(&dir_a, config(1, 1)).unwrap();
        let mut b = Core::open(&dir_b, config(2, 2)).unwrap();

        a.execute(
            &author(1),
            Command::SetDescription {
                id: task,
                text: "first paragraph, edited by A\n\nsecond paragraph\n\nthird paragraph"
                    .to_owned(),
            },
        )
        .unwrap();
        b.execute(
            &author(2),
            Command::SetDescription {
                id: task,
                text: "first paragraph\n\nsecond paragraph\n\nthird paragraph, edited by B"
                    .to_owned(),
            },
        )
        .unwrap();
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        b.import_updates(&for_b).unwrap();
        a.import_updates(&for_a).unwrap();

        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        for core in [&a, &b] {
            assert_eq!(
                get_item(core, task, false).unwrap().description,
                "first paragraph, edited by A\n\nsecond paragraph\n\nthird paragraph, edited by B"
            );
        }
    }
}

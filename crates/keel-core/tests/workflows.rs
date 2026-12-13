//! The workflow commands and the workflow query: editing statuses with the domain's refusals,
//! deleting a status together with the items that hold it, and switching a project to another
//! workflow with an explicit status mapping.

#![allow(clippy::too_many_lines)]

mod common;

mod workflows {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use keel_core::{
        ChangedEntity, Command, Core, Executed, KeelError, NewStatus, NodeId, NodeKind, Status,
        StatusCategory, StatusId, ValidationError, Workflow, WorkflowError, initial_status,
    };

    use crate::common::{
        TempDir, assert_commits, author, child_ids, config, create as create_workspace,
        create_item, create_project, get_item, list_workflows, make, person, project, project_id,
    };

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    /// A workspace with the project `KEEL`, which follows the default workflow. The folder is
    /// open as `core`.
    fn world() -> (TempDir, PathBuf, Core, NodeId, Workflow) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create_workspace(&dir));
        let mut core = Core::open(&dir, config(1, 200)).unwrap();
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&core, "KEEL");
        let workflow = list_workflows(&core, false).remove(0);
        (tmp, dir, core, keel, workflow)
    }

    fn flow(core: &Core, id: keel_core::WorkflowId) -> Workflow {
        list_workflows(core, true)
            .into_iter()
            .find(|workflow| workflow.id == id)
            .unwrap()
    }

    fn status_id(workflow: &Workflow, name: &str) -> StatusId {
        workflow
            .live_statuses()
            .into_iter()
            .find(|status| status.name == name)
            .unwrap_or_else(|| panic!("no live status {name}"))
            .id
    }

    fn live_names(workflow: &Workflow) -> Vec<&str> {
        workflow
            .live_statuses()
            .into_iter()
            .map(|status| status.name.as_str())
            .collect()
    }

    fn unknown_status() -> StatusId {
        "01900000-0000-7000-8000-00000000ff01".parse().unwrap()
    }

    fn new_status(name: &str, category: StatusCategory) -> NewStatus {
        NewStatus {
            name: name.to_owned(),
            category,
            color: "#123456".to_owned(),
        }
    }

    fn add(workflow: &Workflow, name: &str, category: StatusCategory) -> Command {
        Command::AddStatus {
            workflow: workflow.id,
            name: name.to_owned(),
            category,
            color: "#abcdef".to_owned(),
            after: None,
        }
    }

    fn set_status(core: &mut Core, id: NodeId, status: StatusId) {
        core.execute(&author(1), Command::SetStatus { id, status })
            .unwrap();
    }

    fn item_status(core: &Core, id: NodeId) -> StatusId {
        get_item(core, id, true)
            .unwrap_or_else(|| panic!("no item {id}"))
            .node
            .status
            .unwrap()
    }

    /// Runs `command`, which must be refused, and checks it wrote nothing.
    fn refuse(core: &mut Core, command: Command) -> KeelError {
        let export = core.canonical_export().unwrap();
        let version = core.version().unwrap();
        let events = core.subscribe();
        let error = core.execute(&author(1), command).unwrap_err();
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(core.version().unwrap(), version);
        assert!(
            events.try_recv().is_none(),
            "a refused command sent an event"
        );
        error
    }

    fn created_status(done: &Executed) -> StatusId {
        match done.created.as_slice() {
            [ChangedEntity::Status(id)] => *id,
            other => panic!("not exactly one created status: {other:?}"),
        }
    }

    #[test]
    fn edit() {
        let (tmp, dir, mut core, _keel, workflow) = world();
        let events = core.subscribe();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let done_status = status_id(&workflow, "Done");
        let mut commits = Vec::new();

        // A status goes after the one named, or last.
        let review = Command::AddStatus {
            workflow: workflow.id,
            name: "Review".to_owned(),
            category: StatusCategory::InProgress,
            color: "#a855f7".to_owned(),
            after: Some(doing),
        };
        let added = core.execute(&author(1), review).unwrap();
        let review = created_status(&added);
        assert_eq!(
            added.changed,
            [
                ChangedEntity::Workflow(workflow.id),
                ChangedEntity::Status(review)
            ]
        );
        assert_eq!(events.try_recv().unwrap().entities, added.changed);
        commits.push((added, "add_status"));
        let current = flow(&core, workflow.id);
        assert_eq!(
            live_names(&current),
            ["To do", "In progress", "Review", "Done"]
        );
        assert!(current.audit.updated_at > workflow.audit.updated_at);
        assert_eq!(current.audit.updated_by, person(1));

        let last = core
            .execute(&author(1), add(&workflow, "Shipped", StatusCategory::Done))
            .unwrap();
        commits.push((last, "add_status"));
        assert_eq!(
            live_names(&flow(&core, workflow.id)),
            ["To do", "In progress", "Review", "Done", "Shipped"]
        );

        let renamed = core
            .execute(
                &author(1),
                Command::RenameStatus {
                    status: review,
                    name: "In review".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(
            renamed.changed,
            [
                ChangedEntity::Workflow(workflow.id),
                ChangedEntity::Status(review)
            ]
        );
        commits.push((renamed, "rename_status"));

        let reordered = core
            .execute(
                &author(1),
                Command::ReorderStatus {
                    status: review,
                    between: (None, Some(todo)),
                },
            )
            .unwrap();
        commits.push((reordered, "reorder_status"));
        let current = flow(&core, workflow.id);
        assert_eq!(
            live_names(&current),
            ["In review", "To do", "In progress", "Done", "Shipped"]
        );

        // The first live `todo` status is where a new item starts.
        let recategorized = core
            .execute(
                &author(1),
                Command::SetStatusCategory {
                    status: review,
                    category: StatusCategory::Todo,
                },
            )
            .unwrap();
        commits.push((recategorized, "set_status_category"));
        assert_eq!(
            initial_status(&flow(&core, workflow.id)),
            Some(review),
            "the reordered todo status comes first"
        );

        let allow = vec![(todo, doing), (doing, done_status)];
        let limited = core
            .execute(
                &author(1),
                Command::SetTransitions {
                    workflow: workflow.id,
                    transitions: Some(allow.clone()),
                },
            )
            .unwrap();
        commits.push((limited, "set_transitions"));
        assert_eq!(
            flow(&core, workflow.id)
                .transitions
                .map(BTreeSet::from_iter),
            Some(allow.iter().copied().collect::<BTreeSet<_>>())
        );

        let renamed_flow = core
            .execute(
                &author(1),
                Command::RenameWorkflow {
                    id: workflow.id,
                    name: "Delivery".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(renamed_flow.changed, [ChangedEntity::Workflow(workflow.id)]);
        commits.push((renamed_flow, "rename_workflow"));
        assert_eq!(flow(&core, workflow.id).name, "Delivery");

        // A workflow is created with statuses in the order given, and the first command that
        // reports it reports its statuses too.
        let created = core
            .execute(
                &author(1),
                Command::CreateWorkflow {
                    name: "Support".to_owned(),
                    statuses: vec![
                        new_status("Open", StatusCategory::Todo),
                        new_status("Closed", StatusCategory::Done),
                    ],
                },
            )
            .unwrap();
        assert!(matches!(
            created.created.as_slice(),
            [
                ChangedEntity::Workflow(_),
                ChangedEntity::Status(_),
                ChangedEntity::Status(_)
            ]
        ));
        commits.push((created, "create_workflow"));
        let workflows = list_workflows(&core, false);
        assert_eq!(
            workflows.len(),
            2,
            "the new workflow comes after the default"
        );
        assert_eq!(live_names(&workflows[1]), ["Open", "Closed"]);
        assert_eq!(workflows[1].transitions, None);

        // Setting what a workflow holds writes nothing: no commit, no event, no audit change.
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let silent = core.subscribe();
        for same in [
            Command::RenameWorkflow {
                id: workflow.id,
                name: "Delivery".to_owned(),
            },
            Command::RenameStatus {
                status: todo,
                name: "To do".to_owned(),
            },
            Command::SetStatusCategory {
                status: doing,
                category: StatusCategory::InProgress,
            },
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: Some(vec![(doing, done_status), (todo, doing), (todo, doing)]),
            },
            Command::ReorderStatus {
                status: todo,
                between: (Some(review), Some(doing)),
            },
        ] {
            let name = same.name();
            let done = core.execute(&author(1), same).unwrap();
            assert_eq!(done.change, None, "{name} changed something");
            assert!(done.changed.is_empty() && done.created.is_empty());
        }
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert!(silent.try_recv().is_none(), "a no-op sent an event");
        let commit_count = commits.len();
        assert!(
            events.try_recv().is_some(),
            "the commands before the no-ops sent events"
        );

        // Every command's commit records its name, author and client.
        drop(core);
        let expected: Vec<(&Executed, &str, keel_core::AuthorContext)> = commits
            .iter()
            .map(|(done, name)| (done, *name, author(1)))
            .collect();
        assert_eq!(expected.len(), commit_count);
        assert_commits(&dir, author(1), &expected);
        drop(tmp);
    }

    #[test]
    fn edit_refusals_write_nothing() {
        let (_tmp, _dir, mut core, _keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let done = status_id(&workflow, "Done");

        // The last live status of the todo or done category cannot be deleted.
        for (status, to, category) in [
            (todo, doing, StatusCategory::Todo),
            (done, doing, StatusCategory::Done),
        ] {
            let error = refuse(
                &mut core,
                Command::DeleteStatus {
                    status,
                    move_items_to: to,
                },
            );
            assert_eq!(
                refused(error),
                ValidationError::Workflow(WorkflowError::LastStatusOfCategory { status, category })
            );
        }
        // Nor can a category change take the last one away.
        for (status, category, rule) in [
            (
                todo,
                StatusCategory::InProgress,
                WorkflowError::NoLiveTodoStatus,
            ),
            (
                done,
                StatusCategory::InProgress,
                WorkflowError::NoLiveDoneStatus,
            ),
        ] {
            let error = refuse(&mut core, Command::SetStatusCategory { status, category });
            assert_eq!(refused(error), ValidationError::Workflow(rule));
        }
        // Live names are unique, ignoring case and surrounding spaces.
        for command in [
            Command::RenameStatus {
                status: doing,
                name: " to DO ".to_owned(),
            },
            add(&workflow, "done", StatusCategory::InProgress),
        ] {
            let error = refuse(&mut core, command);
            assert!(matches!(
                refused(error),
                ValidationError::Workflow(WorkflowError::DuplicateStatusName(_))
            ));
        }
        let error = refuse(
            &mut core,
            Command::RenameStatus {
                status: doing,
                name: "  ".to_owned(),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::EmptyStatusName(doing))
        );
        let error = refuse(
            &mut core,
            Command::RenameWorkflow {
                id: workflow.id,
                name: " ".to_owned(),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::EmptyName)
        );
        let error = refuse(
            &mut core,
            Command::CreateWorkflow {
                name: "No end".to_owned(),
                statuses: vec![new_status("Open", StatusCategory::Todo)],
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::NoLiveDoneStatus)
        );

        // Moves and neighbours have to be live statuses of the same workflow.
        let error = refuse(
            &mut core,
            Command::DeleteStatus {
                status: doing,
                move_items_to: doing,
            },
        );
        assert_eq!(refused(error), ValidationError::MoveToDeletedStatus(doing));
        let error = refuse(
            &mut core,
            Command::DeleteStatus {
                status: doing,
                move_items_to: unknown_status(),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::UnknownStatus(unknown_status()))
        );
        let error = refuse(
            &mut core,
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: Some(vec![(todo, unknown_status())]),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::UnknownStatus(unknown_status()))
        );
        let error = refuse(
            &mut core,
            Command::ReorderStatus {
                status: doing,
                between: (Some(doing), None),
            },
        );
        assert_eq!(refused(error), ValidationError::StatusNotANeighbour(doing));
        let error = refuse(
            &mut core,
            Command::ReorderStatus {
                status: doing,
                between: (Some(done), Some(todo)),
            },
        );
        assert!(matches!(refused(error), ValidationError::Rank(_)));
        let error = refuse(
            &mut core,
            Command::RenameStatus {
                status: unknown_status(),
                name: "Ghost".to_owned(),
            },
        );
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "status",
                ..
            }
        ));

        // A deleted status is not edited, deleted again or used.
        core.execute(
            &author(1),
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
        )
        .unwrap();
        let error = refuse(
            &mut core,
            Command::RenameStatus {
                status: doing,
                name: "Back".to_owned(),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "status",
                id: doing.to_string()
            }
        );
        let error = refuse(
            &mut core,
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "status",
                id: doing.to_string()
            }
        );
        for command in [
            Command::ReorderStatus {
                status: todo,
                between: (Some(doing), None),
            },
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: Some(vec![(todo, doing)]),
            },
            Command::AddStatus {
                workflow: workflow.id,
                name: "Late".to_owned(),
                category: StatusCategory::InProgress,
                color: String::new(),
                after: Some(doing),
            },
        ] {
            let error = refuse(&mut core, command);
            assert!(matches!(
                refused(error),
                ValidationError::Workflow(WorkflowError::StatusNotLive(status))
                    if status == doing
            ),);
        }
        // A deleted status's name is free again.
        core.execute(
            &author(1),
            add(&workflow, "In progress", StatusCategory::InProgress),
        )
        .unwrap();
    }

    /// A project with 20 items in "In progress", a deleted item and an item under a deleted
    /// epic in that status too, and a project of another workflow with an item of its own.
    struct Crowd {
        todo: StatusId,
        doing: StatusId,
        tasks: Vec<NodeId>,
        deleted: NodeId,
        hidden: NodeId,
        other_project: NodeId,
        other_item: NodeId,
        other_status: StatusId,
        third_item: NodeId,
    }

    fn crowd(core: &mut Core, keel: NodeId, workflow: &Workflow) -> Crowd {
        let todo = status_id(workflow, "To do");
        let doing = status_id(workflow, "In progress");
        let tasks: Vec<NodeId> = (0..20)
            .map(|n| {
                let id = make(core, NodeKind::Task, keel, &format!("Task {n}"));
                set_status(core, id, doing);
                id
            })
            .collect();
        let deleted = make(core, NodeKind::Task, keel, "Deleted");
        set_status(core, deleted, doing);
        core.execute(&author(1), Command::DeleteItem { id: deleted })
            .unwrap();
        let epic = make(core, NodeKind::Epic, keel, "Hiding");
        let hidden = make(core, NodeKind::Task, epic, "Hidden");
        set_status(core, hidden, doing);
        core.execute(&author(1), Command::DeleteItem { id: epic })
            .unwrap();

        // A second project on the same workflow, and a third on another one.
        core.execute(&author(1), create_project("Third", "THIRD"))
            .unwrap();
        let third = project_id(core, "THIRD");
        let third_item = make(core, NodeKind::Task, third, "Third item");
        set_status(core, third_item, doing);
        let other = core
            .execute(
                &author(1),
                Command::CreateWorkflow {
                    name: "Other".to_owned(),
                    statuses: vec![
                        new_status("Backlog", StatusCategory::Todo),
                        new_status("Finished", StatusCategory::Done),
                    ],
                },
            )
            .unwrap();
        let other_workflow = match other.created[0] {
            ChangedEntity::Workflow(id) => id,
            ref entity => panic!("not a workflow: {entity:?}"),
        };
        core.execute(
            &author(1),
            Command::CreateProject {
                name: "Other".to_owned(),
                key_prefix: "OTHER".to_owned(),
                workflow: Some(other_workflow),
            },
        )
        .unwrap();
        let other_project = project_id(core, "OTHER");
        let other_item = make(core, NodeKind::Task, other_project, "Other item");
        let other_status = status_id(&flow(core, other_workflow), "Finished");
        set_status(core, other_item, other_status);
        Crowd {
            todo,
            doing,
            tasks,
            deleted,
            hidden,
            other_project,
            other_item,
            other_status,
            third_item,
        }
    }

    #[test]
    fn delete_status_moves_items() {
        let (_tmp, dir, mut core, keel, workflow) = world();
        let held = crowd(&mut core, keel, &workflow);
        let everything: Vec<NodeId> = held
            .tasks
            .iter()
            .copied()
            .chain([held.deleted, held.hidden, held.third_item])
            .collect();
        for id in &everything {
            assert_eq!(item_status(&core, *id), held.doing);
        }
        let events = core.subscribe();
        let other_before = get_item(&core, held.other_item, false).unwrap();

        let done = core
            .execute(
                &author(1),
                Command::DeleteStatus {
                    status: held.doing,
                    move_items_to: held.todo,
                },
            )
            .unwrap();

        // One commit: one result, one event, and the written entities are the workflow, the
        // status and every item that moved, the deleted and hidden ones included.
        assert!(done.change.is_some());
        let mut expected = vec![
            ChangedEntity::Workflow(workflow.id),
            ChangedEntity::Status(held.doing),
        ];
        expected.extend(everything.iter().map(|id| ChangedEntity::Item(*id)));
        assert_eq!(
            done.changed
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            done.changed.len()
        );
        assert_eq!(
            done.changed.len(),
            expected.len(),
            "changed: {:?}",
            done.changed
        );
        for entity in &expected {
            assert!(done.changed.contains(entity), "{entity:?} is not reported");
        }
        let event = events.try_recv().unwrap();
        assert_eq!(event.entities, done.changed);
        assert!(events.try_recv().is_none(), "more than one event");

        // No item of the workspace, live, deleted or hidden, holds the deleted status.
        for id in &everything {
            assert_eq!(item_status(&core, *id), held.todo);
        }
        let moved = get_item(&core, held.tasks[0], false).unwrap().node;
        assert_eq!(moved.audit.updated_by, person(1));
        assert!(moved.audit.updated_at > moved.audit.created_at);
        // An item of a project that follows another workflow is left as it is.
        assert_eq!(
            get_item(&core, held.other_item, false).unwrap(),
            other_before
        );
        assert_eq!(item_status(&core, held.other_item), held.other_status);
        assert!(project(&core, held.other_project).is_some());

        let current = flow(&core, workflow.id);
        assert_eq!(live_names(&current), ["To do", "Done"]);
        let tombstone = current
            .status(held.doing)
            .and_then(|status: &Status| status.tombstone)
            .expect("the status keeps a tombstone");
        assert_eq!(tombstone.deleted_by, person(1));

        // It is durable, and the commit records the command, author and client.
        drop(core);
        assert_commits(&dir, author(1), &[(&done, "delete_status", author(1))]);
        let reopened = Core::open(&dir, config(1, 300)).unwrap();
        for id in &everything {
            assert_eq!(item_status(&reopened, *id), held.todo);
        }
    }

    #[test]
    fn delete_status_ignores_the_allow_list_and_keeps_its_transitions() {
        let (_tmp, _dir, mut core, keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let done = status_id(&workflow, "Done");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        set_status(&mut core, task, doing);
        let transitions = vec![(todo, doing), (doing, done)];
        core.execute(
            &author(1),
            Command::SetTransitions {
                workflow: workflow.id,
                transitions: Some(transitions.clone()),
            },
        )
        .unwrap();
        // "In progress" may only go to "Done", yet the delete moves the item to "To do".
        core.execute(
            &author(1),
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
        )
        .unwrap();
        assert_eq!(item_status(&core, task), todo);
        // Transitions that name the deleted status stay and allow nothing.
        assert_eq!(flow(&core, workflow.id).transitions, Some(transitions));
        let error = core
            .execute(
                &author(1),
                Command::SetStatus {
                    id: task,
                    status: doing,
                },
            )
            .unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::StatusNotLive(doing))
        );
    }

    #[test]
    fn delete_status_that_fails_while_writing_leaves_nothing() {
        let (_tmp, dir, mut core, keel, workflow) = world();
        let held = crowd(&mut core, keel, &workflow);
        let export = core.canonical_export().unwrap();
        // The workflow is written first and the items after it: failing after any of the steps
        // leaves neither.
        for steps in [1, 2, 13, 24] {
            core.fail_next_command_after(steps);
            let error = core
                .execute(
                    &author(1),
                    Command::DeleteStatus {
                        status: held.doing,
                        move_items_to: held.todo,
                    },
                )
                .unwrap_err();
            assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
            assert_eq!(core.canonical_export().unwrap(), export, "after {steps}");
            assert_eq!(item_status(&core, held.tasks[0]), held.doing);
            assert!(
                flow(&core, workflow.id)
                    .status(held.doing)
                    .unwrap()
                    .is_live()
            );
        }
        drop(core);
        let reopened = Core::open(&dir, config(1, 300)).unwrap();
        assert_eq!(item_status(&reopened, held.hidden), held.doing);
    }

    #[test]
    fn switch_project_workflow() {
        let (_tmp, dir, mut core, keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let finished = status_id(&workflow, "Done");

        let first = make(&mut core, NodeKind::Task, keel, "First");
        let second = make(&mut core, NodeKind::Task, keel, "Second");
        set_status(&mut core, second, doing);
        let third = make(&mut core, NodeKind::Task, keel, "Third");
        set_status(&mut core, third, finished);
        let gone = make(&mut core, NodeKind::Task, keel, "Gone");
        set_status(&mut core, gone, doing);
        core.execute(&author(1), Command::DeleteItem { id: gone })
            .unwrap();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let below = make(&mut core, NodeKind::Task, epic, "Below");
        set_status(&mut core, below, finished);
        core.execute(&author(1), Command::DeleteItem { id: epic })
            .unwrap();
        // A project that stays where it is.
        core.execute(&author(1), create_project("Stay", "STAY"))
            .unwrap();
        let stay = project_id(&core, "STAY");
        let stayer = make(&mut core, NodeKind::Task, stay, "Stayer");
        set_status(&mut core, stayer, doing);

        let created = core
            .execute(
                &author(1),
                Command::CreateWorkflow {
                    name: "Support".to_owned(),
                    statuses: vec![
                        new_status("Open", StatusCategory::Todo),
                        new_status("Working", StatusCategory::InProgress),
                        new_status("Waiting", StatusCategory::InProgress),
                        new_status("Closed", StatusCategory::Done),
                    ],
                },
            )
            .unwrap();
        let support = match created.created[0] {
            ChangedEntity::Workflow(id) => id,
            ref entity => panic!("not a workflow: {entity:?}"),
        };
        let support_flow = flow(&core, support);
        let open = status_id(&support_flow, "Open");
        let working = status_id(&support_flow, "Working");
        let waiting = status_id(&support_flow, "Waiting");
        let closed = status_id(&support_flow, "Closed");
        let mapping = BTreeMap::from([(todo, open), (doing, working), (finished, closed)]);
        let switch = |mapping: &BTreeMap<StatusId, StatusId>| Command::SetProjectWorkflow {
            project: keel,
            workflow: support,
            mapping: mapping.clone(),
        };

        // An incomplete mapping, one that points at a status the new workflow lacks, and one
        // that points at a deleted status are refused, and nothing is written.
        let mut incomplete = mapping.clone();
        incomplete.remove(&finished);
        let error = refuse(&mut core, switch(&incomplete));
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::UnmappedStatus(finished))
        );
        let mut foreign = mapping.clone();
        foreign.insert(doing, doing);
        let error = refuse(&mut core, switch(&foreign));
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::MappedToUnavailableStatus {
                from: doing,
                to: doing
            })
        );
        core.execute(
            &author(1),
            Command::DeleteStatus {
                status: waiting,
                move_items_to: working,
            },
        )
        .unwrap();
        let mut stale = mapping.clone();
        stale.insert(doing, waiting);
        let error = refuse(&mut core, switch(&stale));
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::MappedToUnavailableStatus {
                from: doing,
                to: waiting
            })
        );
        // The project's own workflow, a workflow that is not there, a project that is not
        // there and a deleted project cannot be switched.
        let error = refuse(
            &mut core,
            Command::SetProjectWorkflow {
                project: keel,
                workflow: workflow.id,
                mapping: mapping.clone(),
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::SameWorkflow)
        );
        let missing: keel_core::WorkflowId =
            "01900000-0000-7000-8000-00000000ff02".parse().unwrap();
        let error = refuse(
            &mut core,
            Command::SetProjectWorkflow {
                project: keel,
                workflow: missing,
                mapping: mapping.clone(),
            },
        );
        assert_eq!(refused(error), ValidationError::UnknownWorkflow(missing));
        let error = refuse(
            &mut core,
            Command::SetProjectWorkflow {
                project: epic,
                workflow: support,
                mapping: mapping.clone(),
            },
        );
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "project",
                ..
            }
        ));

        // A complete mapping moves the project and every item in one commit.
        let events = core.subscribe();
        let before = get_item(&core, stayer, false).unwrap();
        let done = core.execute(&author(1), switch(&mapping)).unwrap();
        assert!(done.change.is_some());
        let mut expected = vec![ChangedEntity::Project(keel)];
        expected.extend(
            [first, second, third, gone, epic, below]
                .iter()
                .map(|id| ChangedEntity::Item(*id)),
        );
        assert_eq!(done.changed.len(), expected.len(), "{:?}", done.changed);
        for entity in &expected {
            assert!(done.changed.contains(entity), "{entity:?} is not reported");
        }
        assert_eq!(events.try_recv().unwrap().entities, done.changed);
        assert!(events.try_recv().is_none(), "more than one event");
        assert_eq!(project(&core, keel).unwrap().workflow, Some(support));
        for (id, status) in [
            (first, open),
            (second, working),
            (third, closed),
            (gone, working),
            (epic, open),
            (below, closed),
        ] {
            assert_eq!(item_status(&core, id), status);
        }
        assert_eq!(get_item(&core, stayer, false).unwrap(), before);
        assert_eq!(
            project(&core, stay).unwrap().workflow,
            Some(workflow.id),
            "another project keeps its workflow"
        );
        let switched = project(&core, keel).unwrap();
        assert_eq!(switched.audit.updated_by, person(1));
        assert!(switched.audit.updated_at > switched.audit.created_at);

        // New items start in the new workflow, and a restored item is on one of its statuses.
        let fresh = make(&mut core, NodeKind::Task, keel, "Fresh");
        assert_eq!(item_status(&core, fresh), open);
        core.execute(&author(1), Command::RestoreItem { id: gone })
            .unwrap();
        assert_eq!(item_status(&core, gone), working);
        assert_eq!(child_ids(&core, keel).len(), 5);

        drop(core);
        assert_commits(
            &dir,
            author(1),
            &[(&done, "set_project_workflow", author(1))],
        );
    }

    #[test]
    fn switch_counts_the_items_nobody_sees() {
        let (_tmp, _dir, mut core, keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let finished = status_id(&workflow, "Done");
        let hidden = make(&mut core, NodeKind::Task, keel, "Hidden");
        set_status(&mut core, hidden, doing);
        core.execute(&author(1), Command::DeleteItem { id: hidden })
            .unwrap();
        let created = core
            .execute(
                &author(1),
                Command::CreateWorkflow {
                    name: "Two".to_owned(),
                    statuses: vec![
                        new_status("Open", StatusCategory::Todo),
                        new_status("Closed", StatusCategory::Done),
                    ],
                },
            )
            .unwrap();
        let ChangedEntity::Workflow(two) = created.created[0] else {
            panic!("not a workflow");
        };
        let two_flow = flow(&core, two);
        let open = status_id(&two_flow, "Open");
        let closed = status_id(&two_flow, "Closed");
        let switch = |mapping| Command::SetProjectWorkflow {
            project: keel,
            workflow: two,
            mapping,
        };
        // Only a deleted item holds "In progress", and the mapping still has to cover it.
        let error = refuse(
            &mut core,
            switch(BTreeMap::from([(todo, open), (finished, closed)])),
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::UnmappedStatus(doing))
        );
        core.execute(
            &author(1),
            switch(BTreeMap::from([
                (todo, open),
                (doing, open),
                (finished, closed),
            ])),
        )
        .unwrap();
        assert_eq!(item_status(&core, hidden), open);
    }

    #[test]
    fn a_batch_sees_the_workflow_edits_before_it() {
        let (_tmp, _dir, mut core, keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let existing = make(&mut core, NodeKind::Task, keel, "Existing");
        let delete_doing = Command::DeleteStatus {
            status: doing,
            move_items_to: todo,
        };

        // An item the batch creates or moves into the status earlier is moved out of it later.
        let mut fresh = create_item(NodeKind::Task, keel, "Fresh");
        if let Command::CreateItem { status, .. } = &mut fresh {
            *status = Some(doing);
        }
        core.execute(
            &author(1),
            Command::Batch {
                commands: vec![
                    fresh,
                    Command::SetStatus {
                        id: existing,
                        status: doing,
                    },
                    delete_doing.clone(),
                ],
            },
        )
        .unwrap();
        let ids = child_ids(&core, keel);
        assert_eq!(ids.len(), 2);
        for id in ids {
            assert_eq!(item_status(&core, id), todo);
        }

        // Later commands are checked against the statuses the batch left: the name a status
        // was given is taken.
        let error = refuse(
            &mut core,
            Command::Batch {
                commands: vec![
                    Command::AddStatus {
                        workflow: workflow.id,
                        name: "Review".to_owned(),
                        category: StatusCategory::InProgress,
                        color: String::new(),
                        after: None,
                    },
                    Command::RenameStatus {
                        status: todo,
                        name: "review".to_owned(),
                    },
                ],
            },
        );
        assert!(matches!(
            refused(error),
            ValidationError::Workflow(WorkflowError::DuplicateStatusName(_))
        ));
        let error = refuse(
            &mut core,
            Command::Batch {
                commands: vec![
                    add(&workflow, "Waiting", StatusCategory::InProgress),
                    Command::DeleteStatus {
                        status: unknown_status(),
                        move_items_to: todo,
                    },
                ],
            },
        );
        assert!(matches!(error, KeelError::NotFound { .. }));
    }

    #[test]
    fn a_batch_cannot_use_a_status_it_deleted() {
        let (_tmp, _dir, mut core, keel, workflow) = world();
        let todo = status_id(&workflow, "To do");
        let doing = status_id(&workflow, "In progress");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let error = refuse(
            &mut core,
            Command::Batch {
                commands: vec![
                    Command::DeleteStatus {
                        status: doing,
                        move_items_to: todo,
                    },
                    Command::SetStatus {
                        id: task,
                        status: doing,
                    },
                ],
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::Workflow(WorkflowError::StatusNotLive(doing))
        );
        let error = refuse(
            &mut core,
            Command::Batch {
                commands: vec![
                    Command::DeleteStatus {
                        status: doing,
                        move_items_to: todo,
                    },
                    Command::DeleteStatus {
                        status: doing,
                        move_items_to: todo,
                    },
                ],
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "status",
                id: doing.to_string()
            }
        );
    }
}

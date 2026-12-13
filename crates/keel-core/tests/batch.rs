//! A batch of item commands that create under a parent and delete or restore it leaves the
//! document and the index as the same commands executed one by one do, or is refused whole with
//! nothing written.
//!
//! Every test works in temporary directories it creates and removes. The two workspaces of a
//! comparison are made by the same steps with the same seeds, so they hold the same IDs up to
//! the point where the batch and the single commands start; the items they create then get
//! different IDs, and the comparison names an item by its title.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod batch {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    use keel_core::{Command, Core, FieldId, FieldType, KeelError, NodeId, NodeKind};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    use serde_json::Value;

    use crate::common::{
        TempDir, author, child_ids, children, create, create_item, create_project, make,
    };
    use crate::support::generator::{command, seed, world};

    /// A workspace with the project `ALPHA`, an epic below it, a task below the epic, a
    /// subtask below the task and a text field enabled for the project.
    struct Fixture {
        core: Core,
        epic: NodeId,
        task: NodeId,
        subtask: NodeId,
        /// A text field enabled for the project.
        note: FieldId,
        /// Declared after `core`, so the core and its workspace lock are dropped before the
        /// directory is removed.
        _tmp: TempDir,
    }

    fn fixture() -> Fixture {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_project("Alpha", "ALPHA"))
            .unwrap();
        let alpha = crate::common::project_id(&core, "ALPHA");
        let epic = make(&mut core, NodeKind::Epic, alpha, "Epic");
        let task = make(&mut core, NodeKind::Task, epic, "Task");
        let subtask = make(&mut core, NodeKind::Subtask, task, "Subtask");
        let note = match core
            .execute(
                &author(1),
                Command::CreateField {
                    name: "Note".to_owned(),
                    field_type: FieldType::Text,
                    options: Vec::new(),
                },
            )
            .unwrap()
            .created
            .as_slice()
        {
            [keel_core::ChangedEntity::Field(field)] => *field,
            other => panic!("not exactly one created field: {other:?}"),
        };
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: note,
                project: alpha,
            },
        );
        Fixture {
            core,
            epic,
            task,
            subtask,
            note,
            _tmp: tmp,
        }
    }

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn subtasks(parent: NodeId, titles: &[&str]) -> Vec<Command> {
        titles
            .iter()
            .map(|title| create_item(NodeKind::Subtask, parent, title))
            .collect()
    }

    fn assert_index_current(core: &Core, context: &str) {
        assert!(
            core.index_is_current(),
            "{context}: the index is not current"
        );
        assert_eq!(
            core.index_dump().unwrap().expect("a current index"),
            core.rebuilt_index_dump().unwrap(),
            "{context}: the index differs from a rebuild"
        );
    }

    // ---- what a document holds, by title -------------------------------------------------------

    fn node_titles(tree: &Value, found: &mut BTreeMap<String, String>) {
        for node in tree.as_array().into_iter().flatten() {
            let meta = &node["meta"];
            if let (Some(id), Some(title)) = (meta["id"].as_str(), meta["title"].as_str()) {
                assert!(
                    found.insert(id.to_owned(), title.to_owned()).is_none(),
                    "two nodes titled alike would not tell apart: {title}"
                );
            }
            node_titles(&node["children"], found);
        }
    }

    fn by_title(value: Value, titles: &BTreeMap<String, String>) -> Value {
        match value {
            Value::String(text) => titles.get(&text).map_or(Value::String(text), |title| {
                Value::String(format!("node:{title}"))
            }),
            Value::Array(items) => Value::Array(
                items
                    .into_iter()
                    .map(|item| by_title(item, titles))
                    .collect(),
            ),
            Value::Object(entries) => Value::Object(
                entries
                    .into_iter()
                    // Times differ between a batch (one clock reading) and single commands, and so
                    // can the rank values: the listings, which sort by rank, are compared instead.
                    .filter(|(name, _)| !name.ends_with("_at") && name != "rank")
                    .map(|(name, entry)| {
                        let name = titles
                            .get(&name)
                            .map_or(name, |title| format!("node:{title}"));
                        (name, by_title(entry, titles))
                    })
                    .collect(),
            ),
            other => other,
        }
    }

    /// The whole document with the node IDs replaced by titles, and without the times, the
    /// ranks and the workspace's peers: what two documents hold when the same
    /// commands were applied to them, one commit or several.
    fn snapshot(core: &Core) -> Value {
        let mut export = core.canonical_export().unwrap();
        let mut titles = BTreeMap::new();
        node_titles(&export["tree"], &mut titles);
        export.as_object_mut().unwrap().remove("peers");
        by_title(export, &titles)
    }

    /// The titles of the children the listing shows, and of those with the deleted ones, for
    /// every node of the document.
    fn listings(core: &Core) -> BTreeMap<String, (Vec<String>, Vec<String>)> {
        let mut found = BTreeMap::new();
        let mut stack: Vec<NodeId> = crate::common::projects(core, true)
            .iter()
            .map(|project| project.id)
            .collect();
        let title = |id: NodeId| {
            crate::common::get_item(core, id, true)
                .map_or_else(|| format!("project {id}"), |detail| detail.node.title)
        };
        while let Some(parent) = stack.pop() {
            let titles = |include_deleted: bool| -> Vec<String> {
                children(core, parent, include_deleted)
                    .into_iter()
                    .map(|node| node.title)
                    .collect()
            };
            for child in children(core, parent, true) {
                stack.push(child.id);
            }
            let name = title(parent);
            found.insert(name, (titles(false), titles(true)));
        }
        found
    }

    /// Runs `commands` as one batch on a fixture and one by one on another, and asserts that the
    /// two end alike. Returns the batched one.
    fn assert_batch_equals_singles(shape: impl Fn(&Fixture) -> Vec<Command>) -> Fixture {
        let mut batched = fixture();
        let mut singles = fixture();
        let commands = shape(&batched);
        assert_eq!(snapshot(&batched.core), snapshot(&singles.core));
        let done = run(
            &mut batched.core,
            Command::Batch {
                commands: commands.clone(),
            },
        );
        assert!(done.change.is_some());
        for command in commands {
            run(&mut singles.core, command);
        }
        assert_eq!(
            snapshot(&batched.core),
            snapshot(&singles.core),
            "the batch left another document than the commands one by one"
        );
        assert_eq!(listings(&batched.core), listings(&singles.core));
        assert_index_current(&batched.core, "after the batch");
        assert_index_current(&singles.core, "after the single commands");
        batched
    }

    // ---- the scenarios --------------------------------------------------------------------------

    #[test]
    fn a_batch_creating_under_a_parent_and_deleting_it_equals_the_commands_one_by_one() {
        let batched = assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1", "New 2", "New 3"]);
            commands.push(Command::DeleteItem { id: f.task });
            commands
        });
        // The new items are deleted with the task: gone from the listing, kept below it.
        assert_eq!(child_ids(&batched.core, batched.task), []);
        let kept = children(&batched.core, batched.task, true);
        assert_eq!(kept.len(), 4);
        assert!(
            kept.iter()
                .all(|node| node.tombstone.and_then(|t| t.cascaded_from) == Some(batched.task))
        );
    }

    #[test]
    fn a_batch_creating_under_a_parent_deleting_it_and_restoring_it_equals_the_commands_one_by_one()
    {
        let batched = assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1", "New 2"]);
            commands.push(Command::DeleteItem { id: f.task });
            commands.push(Command::RestoreItem { id: f.task });
            commands
        });
        let titles: Vec<String> = children(&batched.core, batched.task, false)
            .into_iter()
            .map(|node| node.title)
            .collect();
        assert_eq!(titles, ["Subtask", "New 1", "New 2"]);
    }

    #[test]
    fn a_batch_creating_under_a_parent_deleting_it_and_restoring_a_node_below_it_equals_the_commands_one_by_one()
     {
        let batched = assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1", "New 2"]);
            commands.push(Command::DeleteItem { id: f.task });
            commands.push(Command::RestoreItem { id: f.subtask });
            commands
        });
        // The restored subtask is shown under the epic, the nearest live ancestor; the items
        // the batch created stay deleted with the task.
        assert_eq!(child_ids(&batched.core, batched.epic), [batched.subtask]);
        assert_eq!(children(&batched.core, batched.task, true).len(), 3);
    }

    #[test]
    fn a_batch_deleting_and_restoring_a_parent_twice_equals_the_commands_one_by_one() {
        assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1"]);
            commands.extend([
                Command::DeleteItem { id: f.task },
                Command::RestoreItem { id: f.task },
                Command::DeleteItem { id: f.task },
                Command::RestoreItem { id: f.subtask },
                Command::RestoreItem { id: f.task },
            ]);
            commands
        });
    }

    #[test]
    fn a_batch_creating_below_an_item_and_deleting_an_ancestor_equals_the_commands_one_by_one() {
        let batched = assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1", "New 2"]);
            commands.push(Command::DeleteItem { id: f.epic });
            commands.push(Command::RestoreItem { id: f.epic });
            commands
        });
        assert_eq!(children(&batched.core, batched.task, false).len(), 3);
    }

    #[test]
    fn a_batch_describing_an_item_it_created_equals_the_commands_one_by_one() {
        // The ID a new item gets is the next one the core draws, which the same steps on a
        // second workspace draw alike: it is learned there and named in the batch.
        let mut probe = fixture();
        let id = make(&mut probe.core, NodeKind::Subtask, probe.task, "New");
        let mut batched = fixture();
        let mut singles = fixture();
        let commands = vec![
            create_item(NodeKind::Subtask, batched.task, "New"),
            Command::SetDescription {
                id,
                text: "written in the batch".to_owned(),
            },
        ];
        run(
            &mut batched.core,
            Command::Batch {
                commands: commands.clone(),
            },
        );
        for command in commands {
            run(&mut singles.core, command);
        }
        assert_eq!(snapshot(&batched.core), snapshot(&singles.core));
        let detail = crate::common::get_item(&batched.core, id, false).expect("the new item");
        assert_eq!(detail.description, "written in the batch");
        assert_index_current(&batched.core, "after the batch");
    }

    #[test]
    fn a_batch_that_fails_after_creating_under_a_parent_writes_nothing() {
        let mut f = fixture();
        let before = f.core.canonical_export().unwrap();
        let version = f.core.version().unwrap();
        let mut commands = subtasks(f.task, &["New 1", "New 2"]);
        commands.push(Command::DeleteItem { id: f.task });
        commands.push(Command::DeleteItem { id: f.task });
        let error = f
            .core
            .execute(&author(1), Command::Batch { commands })
            .unwrap_err();
        assert!(matches!(error, KeelError::Validation(_)), "{error:?}");
        assert_eq!(f.core.canonical_export().unwrap(), before);
        assert_eq!(f.core.version().unwrap(), version);
        assert_index_current(&f.core, "after the refused batch");
        assert_eq!(child_ids(&f.core, f.task), [f.subtask]);
    }

    #[test]
    fn a_batch_deleting_the_status_of_items_it_created_equals_the_commands_one_by_one() {
        let workflow = crate::common::list_workflows(&fixture().core, false).remove(0);
        let statuses = workflow.live_statuses();
        let (todo, doing) = (statuses[0].id, statuses[1].id);
        let batched = assert_batch_equals_singles(|f| {
            let mut commands = subtasks(f.task, &["New 1", "New 2"]);
            for command in &mut commands {
                if let Command::CreateItem { status, .. } = command {
                    *status = Some(doing);
                }
            }
            commands.push(Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            });
            commands
        });
        let moved = children(&batched.core, batched.task, false);
        assert_eq!(moved.len(), 3);
        assert!(moved.iter().all(|node| node.status == Some(todo)));
    }

    #[test]
    fn a_batch_changing_the_type_of_a_field_an_item_it_created_holds_equals_the_commands_one_by_one()
     {
        let batched = assert_batch_equals_singles(|f| {
            let mut created = create_item(NodeKind::Subtask, f.task, "New");
            if let Command::CreateItem { fields, .. } = &mut created {
                fields.insert(f.note, serde_json::json!("not a number"));
            }
            vec![
                created,
                Command::ChangeFieldType {
                    field: f.note,
                    new_type: FieldType::Number,
                },
            ]
        });
        let new = children(&batched.core, batched.task, false)
            .into_iter()
            .find(|node| node.title == "New")
            .unwrap();
        assert!(
            new.field_values.values().all(serde_json::Value::is_null),
            "{:?}",
            new.field_values
        );
    }

    // ---- the property ---------------------------------------------------------------------------

    /// The kind selectors of the commands a random batch is made of: items created, deleted,
    /// restored, moved and reordered.
    const TREE_KINDS: [u8; 8] = [8, 8, 8, 8, 15, 16, 13, 14];

    static OK: AtomicU64 = AtomicU64::new(0);
    static REFUSED: AtomicU64 = AtomicU64::new(0);
    static CREATE_THEN_DELETE_OR_RESTORE: AtomicU64 = AtomicU64::new(0);

    fn creates_before_a_delete_or_restore(commands: &[Command]) -> bool {
        let mut created = false;
        for command in commands {
            match command {
                Command::CreateItem { .. } => created = true,
                Command::DeleteItem { .. } | Command::RestoreItem { .. } if created => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn variant(error: &KeelError) -> String {
        let text = format!("{error:?}");
        text.split(['(', ' ', '{'])
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A workspace made by the generator's seed and then the `prelude` commands, which leave
    /// deleted, moved and nested nodes for the batch to aim at.
    fn twin(prelude: &[[u8; 4]]) -> (TempDir, Core) {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        seed(&mut core);
        let mut counter = 1_000;
        for op in prelude {
            let Some(next) = command(&world(&core), &mut counter, *op) else {
                continue;
            };
            let _ = core.execute(&author(1), next);
        }
        (tmp, core)
    }

    /// Runs the commands `build` makes from a workspace as one batch on one of two identical
    /// workspaces and one by one on the other. The batch has to be accepted exactly when every
    /// command is, and then leave the same document and listings; when it is refused, the error
    /// is the one the first refused command gives, a validation one, and nothing is written.
    fn check_batch(
        prelude: &[[u8; 4]],
        build: impl Fn(&Core) -> Vec<Command>,
    ) -> Result<(), TestCaseError> {
        let (_tmp_a, mut batched) = twin(prelude);
        let (_tmp_b, mut singles) = twin(prelude);
        prop_assert_eq!(snapshot(&batched), snapshot(&singles));
        let commands = build(&batched);
        if commands.is_empty() {
            return Ok(());
        }
        let before = batched.canonical_export().unwrap();
        let version = batched.version().unwrap();

        let mut first_refusal = None;
        for next in commands.iter().cloned() {
            match singles.execute(&author(1), next) {
                Ok(_) => {}
                Err(error @ (KeelError::Validation(_) | KeelError::NotFound { .. })) => {
                    first_refusal = Some(error);
                    break;
                }
                Err(other) => {
                    return Err(TestCaseError::fail(format!(
                        "a single command failed: {other:?}"
                    )));
                }
            }
        }

        let result = batched.execute(
            &author(1),
            Command::Batch {
                commands: commands.clone(),
            },
        );
        match (result, first_refusal) {
            (Ok(_), None) => {
                OK.fetch_add(1, Ordering::Relaxed);
                if creates_before_a_delete_or_restore(&commands) {
                    CREATE_THEN_DELETE_OR_RESTORE.fetch_add(1, Ordering::Relaxed);
                }
                prop_assert_eq!(
                    snapshot(&batched),
                    snapshot(&singles),
                    "the batch left another document than the commands one by one"
                );
                prop_assert_eq!(listings(&batched), listings(&singles));
            }
            (Err(error), Some(first)) => {
                REFUSED.fetch_add(1, Ordering::Relaxed);
                prop_assert!(
                    matches!(error, KeelError::Validation(_) | KeelError::NotFound { .. }),
                    "the refusal of the batch is not a validation one: {:?}",
                    error
                );
                prop_assert_eq!(variant(&error), variant(&first));
                prop_assert_eq!(batched.canonical_export().unwrap(), before);
                prop_assert_eq!(batched.version().unwrap(), version);
            }
            (Ok(_), Some(first)) => {
                return Err(TestCaseError::fail(format!(
                    "the batch was accepted, but one by one the commands are refused: {first:?}"
                )));
            }
            (Err(error), None) => {
                return Err(TestCaseError::fail(format!(
                    "the batch failed ({error:?}), but one by one the commands work"
                )));
            }
        }
        prop_assert!(batched.index_is_current());
        prop_assert_eq!(
            batched.index_dump().unwrap().unwrap(),
            batched.rebuilt_index_dump().unwrap()
        );
        Ok(())
    }

    fn tree_op() -> impl Strategy<Value = [u8; 4]> {
        // An odd last selector keeps the generator from writing the 80-item batch.
        (0..TREE_KINDS.len(), any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(kind, b, c, d)| [TREE_KINDS[kind], b, c, d | 1])
    }

    #[derive(Debug, Clone, Copy)]
    enum Tail {
        DeleteParent,
        RestoreParent,
        DeleteOther,
        RestoreOther,
    }

    /// What follows the creations of a batch of the second shape: the parent deleted, and then
    /// restored, deleted again, or another node restored (one the prelude left deleted, or one
    /// the deletion of the parent hid).
    const TAILS: [&[Tail]; 6] = [
        &[Tail::DeleteParent],
        &[Tail::DeleteParent, Tail::RestoreParent],
        &[Tail::DeleteParent, Tail::RestoreOther],
        &[Tail::DeleteParent, Tail::RestoreOther, Tail::RestoreParent],
        &[Tail::DeleteParent, Tail::RestoreParent, Tail::DeleteParent],
        &[Tail::DeleteOther, Tail::DeleteParent, Tail::RestoreParent],
    ];

    /// Creations under one parent the generator picks, then the deletes and restores of `tail`,
    /// aimed at that parent or, for the other node, at what the selector picks.
    fn creating_under_a_parent(
        core: &Core,
        aim: [u8; 3],
        creates: usize,
        tail: &[Tail],
        other: u8,
    ) -> Vec<Command> {
        let mut counter = 0;
        let world = world(core);
        let Some(first) = command(&world, &mut counter, [8, aim[0], aim[1], aim[2] | 1]) else {
            return Vec::new();
        };
        let Command::CreateItem { parent, .. } = &first else {
            return Vec::new();
        };
        let parent = *parent;
        let mut commands = vec![first.clone()];
        for at in 1..creates {
            let mut next = first.clone();
            if let Command::CreateItem { title, .. } = &mut next {
                *title = format!("Created {at}");
            }
            commands.push(next);
        }
        for step in tail {
            let next = match step {
                Tail::DeleteParent => Some(Command::DeleteItem { id: parent }),
                Tail::RestoreParent => Some(Command::RestoreItem { id: parent }),
                Tail::DeleteOther => command(&world, &mut counter, [15, other, 0, 1]),
                Tail::RestoreOther => command(&world, &mut counter, [16, other, 0, 1]),
            };
            commands.extend(next);
        }
        commands
    }

    #[test]
    fn a_batch_of_tree_commands_equals_the_commands_one_by_one_or_is_refused_whole() {
        let prelude = || proptest::collection::vec(tree_op(), 0..6);
        let mut runner = TestRunner::new(Config {
            cases: 96,
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(
                &(prelude(), proptest::collection::vec(tree_op(), 1..6)),
                |(prelude, ops)| {
                    check_batch(&prelude, |core| {
                        let mut counter = 0;
                        ops.iter()
                            .filter_map(|op| command(&world(core), &mut counter, *op))
                            .collect()
                    })
                },
            )
            .unwrap_or_else(|error| panic!("{error}"));

        let mut runner = TestRunner::new(Config {
            cases: 160,
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(
                &(
                    prelude(),
                    any::<[u8; 3]>(),
                    1usize..5,
                    0..TAILS.len(),
                    any::<u8>(),
                ),
                |(prelude, aim, creates, tail, other)| {
                    check_batch(&prelude, |core| {
                        creating_under_a_parent(core, aim, creates, TAILS[tail], other)
                    })
                },
            )
            .unwrap_or_else(|error| panic!("{error}"));

        let (ok, refused, shaped) = (
            OK.load(Ordering::Relaxed),
            REFUSED.load(Ordering::Relaxed),
            CREATE_THEN_DELETE_OR_RESTORE.load(Ordering::Relaxed),
        );
        eprintln!(
            "batches accepted {ok}, refused whole {refused}, accepted with a create before a \
             delete or restore {shaped}"
        );
        assert!(ok >= 32, "only {ok} batches were accepted");
        assert!(refused >= 8, "only {refused} batches were refused");
        assert!(
            shaped >= 32,
            "only {shaped} accepted batches created before a delete or restore"
        );
    }
}

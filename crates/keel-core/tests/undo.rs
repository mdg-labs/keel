//! Undo: `Executed::inverse` is the command that brings back what an item command changed. It is
//! an ordinary command: checked against the document as it is when it runs, written as whoever
//! runs it, shown in history under its own name, and it returns its own inverse (redo).
//!
//! `inverse_restores_state` runs random item commands, singly and in batches, over the random
//! workspaces of the generators, executes each command's inverse and compares the document with
//! the one before the command, apart from the differences `comparable` names. Every test works
//! in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod undo {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Mutex;

    use keel_core::{
        AuthorContext, ChangedEntity, Client, Command, Core, Executed, FieldType, HistoryEntity,
        HistoryPage, KeelError, Node, NodeError, NodeId, NodeKind, Page, Patch, PersonId,
        PersonKind, Priority, Query, QueryResult, ValidationError, Workflow, WorkflowError,
        allowed_parent,
    };
    use keel_domain::{FieldId, StatusId};
    use keel_store::{PeerPolicy, Store};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    use serde_json::Value;

    use crate::common::{
        TempDir, author, child_ids, children, config, config_for, copy_dir, create, create_item,
        create_person, create_project, created_item, get_item, item, list_workflows, make, person,
        person_id, project_id, retitle,
    };
    use crate::support::generator::{command, pick, seed, world};

    // ---- helpers -------------------------------------------------------------------------

    fn run(core: &mut Core, command: Command) -> Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn refused(core: &mut Core, command: Command) -> ValidationError {
        match core.execute(&author(1), command).unwrap_err() {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    /// The command that undoes `done`.
    fn inverse(done: &Executed) -> Command {
        done.inverse
            .clone()
            .unwrap_or_else(|| panic!("no inverse for {done:?}"))
    }

    /// A workspace with the project `ALPHA`, an epic with three tasks, a subtask below the second
    /// task, a loose task, a person, and two custom fields enabled for the project.
    struct Fixture {
        _tmp: TempDir,
        dir: PathBuf,
        core: Core,
        alpha: NodeId,
        epic: NodeId,
        tasks: [NodeId; 3],
        subtask: NodeId,
        loose: NodeId,
        bob: PersonId,
        /// A single select field with the options `A` and `B`.
        pick: FieldId,
        /// A text field.
        note: FieldId,
    }

    fn created_field(done: &Executed) -> FieldId {
        match done.created.first() {
            Some(ChangedEntity::Field(field)) => *field,
            other => panic!("no created field: {other:?}"),
        }
    }

    fn fixture() -> Fixture {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&core, "ALPHA");
        run(&mut core, create_person(PersonKind::Human, "Bob"));
        let bob = person_id(&core, "Bob");
        let epic = make(&mut core, NodeKind::Epic, alpha, "Epic");
        let tasks = [
            make(&mut core, NodeKind::Task, epic, "Task 1"),
            make(&mut core, NodeKind::Task, epic, "Task 2"),
            make(&mut core, NodeKind::Task, epic, "Task 3"),
        ];
        let subtask = make(&mut core, NodeKind::Subtask, tasks[1], "Subtask");
        let loose = make(&mut core, NodeKind::Task, alpha, "Loose");
        let pick = created_field(&run(
            &mut core,
            Command::CreateField {
                name: "Pick".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["A".to_owned(), "B".to_owned()],
            },
        ));
        let note = created_field(&run(
            &mut core,
            Command::CreateField {
                name: "Note".to_owned(),
                field_type: FieldType::Text,
                options: Vec::new(),
            },
        ));
        for field in [pick, note] {
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: alpha,
                },
            );
        }
        Fixture {
            _tmp: tmp,
            dir,
            core,
            alpha,
            epic,
            tasks,
            subtask,
            loose,
            bob,
            pick,
            note,
        }
    }

    impl Fixture {
        fn workflow(&self) -> Workflow {
            list_workflows(&self.core, false).remove(0)
        }

        /// The live statuses of the project's workflow, in order.
        fn statuses(&self) -> Vec<StatusId> {
            self.workflow()
                .live_statuses()
                .iter()
                .map(|status| status.id)
                .collect()
        }

        fn option(&self, name: &str) -> String {
            match self
                .core
                .query(&Query::ListFields {
                    project: None,
                    include_deleted: false,
                })
                .unwrap()
            {
                QueryResult::Fields(fields) => fields
                    .iter()
                    .find(|field| field.id == self.pick)
                    .and_then(|field| field.options.iter().find(|option| option.name == name))
                    .map(|option| option.id.to_string())
                    .unwrap(),
                other => panic!("not fields: {other:?}"),
            }
        }
    }

    fn move_to(id: NodeId, new_parent: NodeId, after: Option<NodeId>) -> Command {
        Command::MoveItem {
            id,
            new_parent,
            after,
        }
    }

    fn reorder(id: NodeId, lower: Option<NodeId>, upper: Option<NodeId>) -> Command {
        Command::ReorderItem {
            id,
            between: (lower, upper),
        }
    }

    fn set_field(item: NodeId, field: FieldId, value: Option<Value>) -> Command {
        Command::SetFieldValue { item, field, value }
    }

    fn describe(id: NodeId, text: &str) -> Command {
        Command::SetDescription {
            id,
            text: text.to_owned(),
        }
    }

    fn batch(commands: Vec<Command>) -> Command {
        Command::Batch { commands }
    }

    // ---- comparing documents ---------------------------------------------------------------

    /// What a document may differ in after a command and its inverse have run, and still count as
    /// the document it was.
    #[derive(Default)]
    struct Tolerated {
        /// Items the command created. An inverse of a creation deletes the item, which stays in
        /// the document as a tombstone (nodes are never removed), and the project's item counter
        /// stays where the creation left it (a key is never given twice), so these nodes and that
        /// many numbers of their project's counter are left out of the comparison.
        created: BTreeSet<String>,
        /// Items the command deleted or restored. The inverse of a restore is a new deletion, and
        /// a deletion that follows a restore is a new one: the tombstone of such an item names
        /// the time and person of the last deletion, so for these items whether `deleted_at` and
        /// `deleted_by` are there is compared and their values are not.
        retombed: BTreeSet<String>,
    }

    impl Tolerated {
        fn of(command: &Command, done: &Executed) -> Self {
            let mut found = Self::default();
            found.collect_created(done);
            found.collect_targets(command);
            found
        }

        fn collect_created(&mut self, done: &Executed) {
            for entity in &done.created {
                if let ChangedEntity::Item(id) = entity {
                    self.created.insert(id.to_string());
                }
            }
        }

        fn collect_targets(&mut self, command: &Command) {
            match command {
                Command::DeleteItem { id } | Command::RestoreItem { id } => {
                    self.retombed.insert(id.to_string());
                }
                Command::Batch { commands } => {
                    for inner in commands {
                        self.collect_targets(inner);
                    }
                }
                _ => {}
            }
        }
    }

    /// `export` (a canonical export of a document) without what no undo restores, and with the
    /// order of the items by rank in the place of their rank values.
    ///
    /// Left out: the audit fields `updated_at` and `updated_by` of every node (an inverse is an
    /// edit, which stamps them); the `rank` of every node, which is replaced by the order of the
    /// project's items by `(rank, id)`, so that two documents whose items sit in the same flat
    /// order are equal whatever the rank values are; and what `Tolerated` names. A custom field
    /// value that was cleared is stored as `null` where it was absent before it was set: the two
    /// read the same (`FieldRead::Empty`), so `null` entries of a node's `fields` are dropped. A
    /// description set back to the empty text is an empty text container where the node had none:
    /// both read as the empty description, so an empty `description` is dropped.
    fn comparable(export: &Value, tolerated: &Tolerated) -> Value {
        let mut export = export.clone();
        let roots = export["tree"].as_array_mut().expect("a tree");
        for root in roots {
            let mut removed = 0;
            prune_created(root, tolerated, &mut removed);
            if removed > 0 {
                let meta = &mut root["meta"];
                let counter = meta["next_item_number"].as_u64().expect("a counter");
                meta["next_item_number"] = Value::from(counter - removed);
            }
            let mut ranked = Vec::new();
            collect_ranks(root, &mut ranked);
            ranked.sort();
            strip(root, tolerated);
            root["meta"]["items_by_rank"] =
                Value::from(ranked.into_iter().map(|(_, id)| id).collect::<Vec<_>>());
        }
        export
    }

    fn id_of(node: &Value) -> String {
        node["meta"]["id"].as_str().expect("an id").to_owned()
    }

    fn prune_created(node: &mut Value, tolerated: &Tolerated, removed: &mut u64) {
        let children = node["children"].as_array_mut().expect("children");
        children.retain(|child| {
            if !tolerated.created.contains(&id_of(child)) {
                return true;
            }
            assert!(
                child["meta"].get("deleted_at").is_some(),
                "a created item the inverse left alive: {}",
                id_of(child)
            );
            count_created(child, tolerated, removed);
            false
        });
        for child in children {
            prune_created(child, tolerated, removed);
        }
    }

    fn count_created(node: &Value, tolerated: &Tolerated, removed: &mut u64) {
        assert!(
            tolerated.created.contains(&id_of(node)),
            "an item the command did not create is below one it did: {}",
            id_of(node)
        );
        *removed += 1;
        for child in node["children"].as_array().expect("children") {
            count_created(child, tolerated, removed);
        }
    }

    fn collect_ranks(node: &Value, ranked: &mut Vec<(String, String)>) {
        for child in node["children"].as_array().expect("children") {
            let rank = child["meta"]["rank"].as_str().expect("a rank").to_owned();
            ranked.push((rank, id_of(child)));
            collect_ranks(child, ranked);
        }
    }

    fn strip(node: &mut Value, tolerated: &Tolerated) {
        let retombed = tolerated.retombed.contains(&id_of(node));
        if let Some(meta) = node["meta"].as_object_mut() {
            meta.remove("updated_at");
            meta.remove("updated_by");
            meta.remove("rank");
            if retombed {
                for key in ["deleted_at", "deleted_by"] {
                    if let Some(value) = meta.get_mut(key) {
                        *value = Value::from("a deletion");
                    }
                }
            }
            if let Some(fields) = meta.get_mut("fields").and_then(Value::as_object_mut) {
                fields.retain(|_, value| !value.is_null());
            }
            if meta.get("description").and_then(Value::as_str) == Some("") {
                meta.remove("description");
            }
        }
        for child in node["children"].as_array_mut().expect("children") {
            strip(child, tolerated);
        }
    }

    /// The first place two JSON values differ, as a path and the two values.
    fn first_difference(a: &Value, b: &Value, path: &str) -> Option<String> {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for key in x.keys().chain(y.keys()) {
                    let at = format!("{path}/{key}");
                    match (x.get(key), y.get(key)) {
                        (Some(left), Some(right)) => {
                            if let Some(found) = first_difference(left, right, &at) {
                                return Some(found);
                            }
                        }
                        (left, right) => return Some(format!("{at}: {left:?} against {right:?}")),
                    }
                }
                None
            }
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                x.iter().zip(y).enumerate().find_map(|(at, (left, right))| {
                    first_difference(left, right, &format!("{path}[{at}]"))
                })
            }
            _ if a == b => None,
            _ => Some(format!("{path}: {a} against {b}")),
        }
    }

    /// Fails when the documents differ, naming where.
    fn same_document(before: &Value, after: &Value, tolerated: &Tolerated) -> Result<(), String> {
        let (before, after) = (comparable(before, tolerated), comparable(after, tolerated));
        first_difference(&before, &after, "").map_or(Ok(()), Err)
    }

    fn assert_same(before: &Value, after: &Value, tolerated: &Tolerated, what: &str) {
        if let Err(difference) = same_document(before, after, tolerated) {
            panic!("{what}: {difference}");
        }
    }

    fn export(core: &Core) -> Value {
        core.canonical_export().unwrap()
    }

    /// Executes `command`, then its inverse, and checks the document is as it was before.
    /// Returns what the inverse returned.
    fn undo(core: &mut Core, command: Command) -> (Executed, Executed) {
        let before = export(core);
        let name = command.name();
        let mut tolerated = Tolerated::default();
        tolerated.collect_targets(&command);
        let done = run(core, command);
        tolerated.collect_created(&done);
        let undone = run(core, inverse(&done));
        assert_same(&before, &export(core), &tolerated, name);
        (done, undone)
    }

    /// The IDs of the commands the history of the workspace names.
    fn command_ids(core: &Core) -> BTreeSet<String> {
        match core
            .query(&Query::Activity {
                since: None,
                page: Page {
                    limit: keel_core::MAX_PAGE_LIMIT,
                    offset: 0,
                },
            })
            .unwrap()
        {
            QueryResult::History(page) => page
                .entries
                .iter()
                .map(|entry| entry.command_id.to_string())
                .collect(),
            other => panic!("not history: {other:?}"),
        }
    }

    fn events_seen(sub: &keel_core::Subscription) -> usize {
        let mut seen = 0;
        while sub.try_recv().is_some() {
            seen += 1;
        }
        seen
    }

    // ---- what each command's inverse is ----------------------------------------------------

    #[test]
    fn the_inverse_of_each_item_command_is_the_command_that_puts_back_what_it_changed() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let statuses = f.statuses();

        // CreateItem -> DeleteItem of the created item.
        let created = run(&mut f.core, create_item(NodeKind::Task, f.epic, "Created"));
        let new = created_item(&created);
        assert_eq!(inverse(&created), Command::DeleteItem { id: new });
        // DeleteItem -> RestoreItem, RestoreItem -> DeleteItem.
        let deleted = run(&mut f.core, Command::DeleteItem { id: new });
        assert_eq!(inverse(&deleted), Command::RestoreItem { id: new });
        let restored = run(&mut f.core, Command::RestoreItem { id: new });
        assert_eq!(inverse(&restored), Command::DeleteItem { id: new });

        // UpdateItem -> UpdateItem with the old values of the parts it changed.
        let date = "2026-03-04".parse().unwrap();
        let first = run(
            &mut f.core,
            Command::UpdateItem {
                id: t1,
                title: Some("Retitled".to_owned()),
                start_date: Patch::Set(date),
                due_date: Patch::Keep,
                priority: Patch::Set(Priority::High),
            },
        );
        assert_eq!(
            inverse(&first),
            Command::UpdateItem {
                id: t1,
                title: Some("Task 1".to_owned()),
                start_date: Patch::Clear,
                due_date: Patch::Keep,
                priority: Patch::Clear,
            }
        );
        // A part that is set to what it holds is not part of the inverse.
        let second = run(
            &mut f.core,
            Command::UpdateItem {
                id: t1,
                title: Some("Retitled".to_owned()),
                start_date: Patch::Clear,
                due_date: Patch::Keep,
                priority: Patch::Set(Priority::Low),
            },
        );
        assert_eq!(
            inverse(&second),
            Command::UpdateItem {
                id: t1,
                title: None,
                start_date: Patch::Set(date),
                due_date: Patch::Keep,
                priority: Patch::Set(Priority::High),
            }
        );

        // SetDescription -> SetDescription with the old text.
        let described = run(&mut f.core, describe(t1, "one"));
        assert_eq!(inverse(&described), describe(t1, ""));
        let described = run(&mut f.core, describe(t1, "two"));
        assert_eq!(inverse(&described), describe(t1, "one"));

        // SetStatus -> SetStatus with the old stored status.
        let moved = run(
            &mut f.core,
            Command::SetStatus {
                id: t1,
                status: statuses[1],
            },
        );
        assert_eq!(
            inverse(&moved),
            Command::SetStatus {
                id: t1,
                status: statuses[0]
            }
        );

        // SetAssignees -> SetAssignees with the old set.
        let assigned = run(
            &mut f.core,
            Command::SetAssignees {
                id: t1,
                persons: BTreeSet::from([f.bob]),
            },
        );
        assert_eq!(
            inverse(&assigned),
            Command::SetAssignees {
                id: t1,
                persons: BTreeSet::new()
            }
        );

        // SetFieldValue -> the old value, or a clear when there was none.
        let set = run(&mut f.core, set_field(t1, f.note, Some("x".into())));
        assert_eq!(inverse(&set), set_field(t1, f.note, None));
        let over = run(&mut f.core, set_field(t1, f.note, Some("y".into())));
        assert_eq!(inverse(&over), set_field(t1, f.note, Some("x".into())));
        let cleared = run(&mut f.core, set_field(t1, f.note, None));
        assert_eq!(inverse(&cleared), set_field(t1, f.note, Some("y".into())));

        // MoveItem -> MoveItem to the old parent after the old previous sibling.
        let moved = run(&mut f.core, move_to(t2, f.epic, Some(t3)));
        assert_eq!(inverse(&moved), move_to(t2, f.epic, Some(t1)));
        let moved = run(&mut f.core, move_to(t3, f.alpha, None));
        assert_eq!(inverse(&moved), move_to(t3, f.epic, Some(t1)));

        // ReorderItem -> ReorderItem between the old neighbours by rank.
        let before = (
            item(&f.core, t3).rank,
            item(&f.core, f.subtask).rank,
            item(&f.core, f.loose).rank,
        );
        assert!(before.0 < before.1 && before.1 < before.2);
        let reordered = run(&mut f.core, reorder(t3, Some(f.loose), None));
        // `t3` was between the subtask and the loose task: those are the neighbours that count.
        let neighbours = match inverse(&reordered) {
            Command::ReorderItem { id, between } => {
                assert_eq!(id, t3);
                between
            }
            other => panic!("not a reorder: {other:?}"),
        };
        let rank_of = |id| item(&f.core, id).rank;
        let (lower, upper) = (neighbours.0.unwrap(), neighbours.1.unwrap());
        assert!(rank_of(lower) < before.0 && before.0 < rank_of(upper));

        // Batch -> Batch of the inverses in the opposite order.
        let batched = run(
            &mut f.core,
            batch(vec![
                retitle(t2, "B1"),
                describe(t2, "d"),
                retitle(t3, "B2"),
            ]),
        );
        assert_eq!(
            inverse(&batched),
            batch(vec![
                retitle(t3, "Task 3"),
                describe(t2, ""),
                retitle(t2, "Task 2")
            ])
        );
    }

    #[test]
    fn a_command_that_changes_nothing_has_no_inverse() {
        let mut f = fixture();
        let [t1, t2, _] = f.tasks;
        let status = f.statuses()[0];
        run(&mut f.core, describe(t1, "text"));
        run(&mut f.core, set_field(t1, f.note, Some("v".into())));
        let version = f.core.version().unwrap();
        let export_before = export(&f.core);
        for same in [
            retitle(t1, "Task 1"),
            describe(t1, "text"),
            Command::SetStatus { id: t1, status },
            Command::SetAssignees {
                id: t1,
                persons: BTreeSet::new(),
            },
            set_field(t1, f.note, Some("v".into())),
            set_field(t2, f.note, None),
            // Where `t2` already is.
            move_to(t2, f.epic, Some(t1)),
            // Between the neighbours it already has.
            reorder(t1, None, Some(t2)),
            batch(vec![retitle(t1, "Task 1"), describe(t1, "text")]),
        ] {
            let name = same.name();
            let done = run(&mut f.core, same);
            assert_eq!(done.change, None, "{name} changed something");
            assert_eq!(done.inverse, None, "{name} has an inverse");
        }
        assert_eq!(f.core.version().unwrap(), version);
        assert_eq!(export(&f.core), export_before);
    }

    #[test]
    fn a_command_of_another_family_has_no_inverse_yet() {
        let mut f = fixture();
        let done = run(&mut f.core, create_person(PersonKind::Agent, "Claude"));
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
        // A batch that holds one is not undone by half of it.
        let mixed = run(
            &mut f.core,
            batch(vec![
                retitle(f.tasks[0], "Mixed"),
                create_person(PersonKind::Agent, "Codex"),
            ]),
        );
        assert!(mixed.change.is_some());
        assert_eq!(mixed.inverse, None);
    }

    // ---- the criteria ----------------------------------------------------------------------

    #[test]
    fn redo() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let statuses = f.statuses();
        let a = f.option("A");
        let commands = vec![
            retitle(t1, "Retitled"),
            describe(t1, "text"),
            Command::SetStatus {
                id: t1,
                status: statuses[1],
            },
            Command::SetAssignees {
                id: t1,
                persons: BTreeSet::from([f.bob]),
            },
            set_field(t1, f.pick, Some(a.into())),
            move_to(t3, f.alpha, None),
            move_to(t2, f.epic, Some(t3)),
            reorder(t3, Some(f.loose), None),
            Command::DeleteItem { id: f.epic },
            create_item(NodeKind::Task, f.epic, "Created"),
            batch(vec![
                retitle(t1, "Batch"),
                create_item(NodeKind::Task, f.alpha, "In a batch"),
                describe(t1, "batch text"),
            ]),
        ];
        for command in commands {
            let name = command.name();
            let start = export(&f.core);
            let done = run(&mut f.core, command.clone());
            let forward = export(&f.core);
            let undone = run(&mut f.core, inverse(&done));
            let redone = run(&mut f.core, inverse(&undone));
            // The re-applied change leaves the document as the command left it, apart from the
            // audit fields and rank values `comparable` leaves out and the time and person of a
            // deletion made again.
            let redo_tolerated = Tolerated {
                retombed: Tolerated::of(&command, &done).retombed,
                ..Tolerated::default()
            };
            assert_same(
                &forward,
                &export(&f.core),
                &redo_tolerated,
                &format!("redo of {name}"),
            );
            // And the redo is itself undone by the inverse it returns.
            let again = run(&mut f.core, inverse(&redone));
            assert_same(
                &start,
                &export(&f.core),
                &Tolerated::of(&command, &done),
                &format!("undo of the redo of {name}"),
            );
            // The workspace is as it started, so the next command meets the same one.
            assert!(again.inverse.is_some());
        }
    }

    #[test]
    fn redo_of_a_creation_restores_the_item_it_created() {
        let mut f = fixture();
        let done = run(&mut f.core, create_item(NodeKind::Task, f.epic, "Created"));
        let new = created_item(&done);
        let undone = run(&mut f.core, inverse(&done));
        assert!(get_item(&f.core, new, false).is_none());
        let redo = inverse(&undone);
        // The redo is not a second creation: it brings the same item back, with the same key.
        assert_eq!(redo, Command::RestoreItem { id: new });
        let key = item(&f.core, f.tasks[0]).key.to_string();
        run(&mut f.core, redo);
        let back = item(&f.core, new);
        assert_eq!(back.title, "Created");
        assert_ne!(back.key.to_string(), key);
        assert_eq!(
            children(&f.core, f.epic, false)
                .iter()
                .filter(|node| node.title == "Created")
                .count(),
            1
        );
    }

    #[test]
    fn inverse_after_concurrent_delete_is_refused() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        run(&mut base, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&base, "ALPHA");
        let task = make(&mut base, NodeKind::Task, alpha, "Task");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let mut a = Core::open(&a_dir, config(1, 11)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 22)).unwrap();

        // A edits the item; B deletes it, without having seen the edit.
        let edited = a.execute(&author(1), retitle(task, "Edited")).unwrap();
        let undo = inverse(&edited);
        b.execute(&author(2), Command::DeleteItem { id: task })
            .unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();
        b.import_updates(&for_b).unwrap();

        let subscription = a.subscribe();
        let version = a.version().unwrap();
        let held = export(&a);
        let entries = |core: &Core| -> HistoryPage {
            match core
                .query(&Query::History {
                    entity: HistoryEntity::Node(task),
                    page: Page::default(),
                })
                .unwrap()
            {
                QueryResult::History(page) => page,
                other => panic!("not history: {other:?}"),
            }
        };
        let history = entries(&a);
        match a.execute(&author(1), undo).unwrap_err() {
            KeelError::Validation(ValidationError::EntityDeleted { entity, id }) => {
                assert_eq!(entity, "item");
                assert_eq!(id, task.to_string());
            }
            other => panic!("not a refusal of an edit of a deleted item: {other:?}"),
        }
        assert_eq!(a.version().unwrap(), version, "the refusal wrote");
        assert_eq!(export(&a), held);
        assert_eq!(entries(&a), history, "the refusal left a history entry");
        assert_eq!(events_seen(&subscription), 0, "the refusal sent an event");
        assert!(a.index_is_current());
        assert_eq!(
            a.index_dump().unwrap(),
            Some(a.rebuilt_index_dump().unwrap())
        );
    }

    #[test]
    fn undo_is_attributed() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        run(&mut base, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&base, "ALPHA");
        let task = make(&mut base, NodeKind::Task, alpha, "Task");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let earlier = keel_core::SteppingClock::new(
            keel_core::Timestamp::from_millis(1_770_000_000_000),
            1_000,
        );
        let mut a = Core::open(&a_dir, config(1, 11).with_clock(earlier)).unwrap();
        // The person who undoes writes through another client than the one who edited.
        let undoer = AuthorContext::new(person(2), Client::Mcp);
        let later = config_for(undoer, 22).with_clock(keel_core::SteppingClock::new(
            keel_core::Timestamp::from_millis(1_780_000_000_000),
            1_000,
        ));
        let mut b = Core::open(&b_dir, later).unwrap();

        let edited = a.execute(&author(1), retitle(task, "Edited")).unwrap();
        let blob = a.export_updates_since(&b.version().unwrap()).unwrap();
        b.import_updates(&blob).unwrap();
        let undone = b.execute(&undoer, inverse(&edited)).unwrap();
        assert_eq!(item(&b, task).title, "Task");

        let page = match b
            .query(&Query::History {
                entity: HistoryEntity::Node(task),
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => page,
            other => panic!("not history: {other:?}"),
        };
        let commands: Vec<&str> = page.entries.iter().map(|e| e.command.as_str()).collect();
        assert_eq!(commands, ["update_item", "update_item", "create_item"]);
        let undo_entry = &page.entries[0];
        assert_eq!(undo_entry.command_id, undone.command_id);
        assert_eq!(undo_entry.author, person(2));
        assert_eq!(undo_entry.client, Client::Mcp);
        // The command it undoes keeps its own author and client.
        let edit_entry = &page.entries[1];
        assert_eq!(edit_entry.command_id, edited.command_id);
        assert_eq!(edit_entry.author, person(1));
        assert_eq!(edit_entry.client, Client::Cli);
        // The inverse is a commit of its own, not a rewrite of the edit's.
        assert_ne!(undone.command_id, edited.command_id);
        assert_ne!(undone.change, edited.change);
        // It returned its own inverse, which redoes the edit.
        assert_eq!(undone.inverse, Some(retitle_back(task, "Edited")));
    }

    fn retitle_back(id: NodeId, title: &str) -> Command {
        Command::UpdateItem {
            id,
            title: Some(title.to_owned()),
            start_date: Patch::Keep,
            due_date: Patch::Keep,
            priority: Patch::Keep,
        }
    }

    #[test]
    fn batch_inverse_is_one_commit() {
        let mut f = fixture();
        let [t1, t2, _] = f.tasks;
        let before = export(&f.core);
        let done = run(
            &mut f.core,
            batch(vec![
                retitle(t1, "One"),
                describe(t2, "two"),
                create_item(NodeKind::Task, f.epic, "Three"),
                Command::SetAssignees {
                    id: t1,
                    persons: BTreeSet::from([f.bob]),
                },
            ]),
        );
        let undo = inverse(&done);
        let Command::Batch { commands } = &undo else {
            panic!("not a batch: {undo:?}");
        };
        assert_eq!(commands.len(), 4);
        let version = f.core.version().unwrap();
        let events = f.core.subscribe();
        let known = command_ids(&f.core);
        let undone = run(&mut f.core, undo);
        // One commit, which carries one command ID, and one event.
        assert_ne!(f.core.version().unwrap(), version);
        let now = command_ids(&f.core);
        assert_eq!(now.len(), known.len() + 1, "more than one commit");
        assert!(now.contains(&undone.command_id.to_string()));
        let change = undone.change.expect("the inverse made a commit");
        assert_ne!(Some(change), done.change);
        assert_eq!(events_seen(&events), 1);
        drop(f.core);
        let metas = crate::common::commit_metas(&f.dir, author(1), &[&done, &undone]);
        assert_eq!(metas[0].command, "batch");
        assert_eq!(metas[1].command, "batch");
        assert_eq!(metas[1].command_id, undone.command_id);
        // Opening it again to compare: the batch undid every command.
        let reopened = Core::open(&f.dir, config(1, 700)).unwrap();
        assert_same(
            &before,
            &export(&reopened),
            &Tolerated::of(
                &batch(vec![create_item(NodeKind::Task, f.epic, "Three")]),
                &done,
            ),
            "batch",
        );
        // And the inverse of the inverse is one batch again.
        assert!(matches!(undone.inverse, Some(Command::Batch { .. })));
    }

    #[test]
    fn status_inverse_respects_allow_list() {
        let mut f = fixture();
        let [t1, ..] = f.tasks;
        let flow = f.workflow();
        let statuses = f.statuses();
        let (todo, doing) = (statuses[0], statuses[1]);
        // Only the move forward is allowed.
        run(
            &mut f.core,
            Command::SetTransitions {
                workflow: flow.id,
                transitions: Some(vec![(todo, doing)]),
            },
        );
        let done = run(
            &mut f.core,
            Command::SetStatus {
                id: t1,
                status: doing,
            },
        );
        let undo = inverse(&done);
        assert_eq!(
            undo,
            Command::SetStatus {
                id: t1,
                status: todo
            }
        );
        let version = f.core.version().unwrap();
        let held = export(&f.core);
        let events = f.core.subscribe();
        // The move back is not on the list, so the undo is refused, as the same move would be for
        // anyone.
        assert!(matches!(
            refused(&mut f.core, undo),
            ValidationError::Workflow(WorkflowError::TransitionNotAllowed { .. })
        ));
        assert_eq!(f.core.version().unwrap(), version);
        assert_eq!(export(&f.core), held);
        assert_eq!(events_seen(&events), 0);
        assert_eq!(item(&f.core, t1).status, Some(doing));
    }

    #[test]
    fn an_inverse_that_no_longer_fits_is_refused_and_writes_nothing() {
        let mut f = fixture();
        let [t1, t2, _] = f.tasks;
        let statuses = f.statuses();
        run(
            &mut f.core,
            Command::SetAssignees {
                id: t2,
                persons: BTreeSet::from([f.bob]),
            },
        );
        let assigned = run(
            &mut f.core,
            Command::SetAssignees {
                id: t2,
                persons: BTreeSet::new(),
            },
        );
        run(
            &mut f.core,
            Command::SetStatus {
                id: t1,
                status: statuses[1],
            },
        );
        let moved = run(
            &mut f.core,
            Command::SetStatus {
                id: t1,
                status: statuses[2],
            },
        );
        let titled = run(&mut f.core, retitle(t1, "Edited"));
        // Bob is deleted, the status the item came from is deleted, and the item itself is deleted.
        run(&mut f.core, Command::DeletePerson { id: f.bob });
        run(
            &mut f.core,
            Command::DeleteStatus {
                status: statuses[1],
                move_items_to: statuses[2],
            },
        );
        let held = export(&f.core);
        let version = f.core.version().unwrap();
        let events = f.core.subscribe();
        for done in [&assigned, &moved] {
            refused(&mut f.core, inverse(done));
        }
        run(&mut f.core, Command::DeleteItem { id: t1 });
        let held_after_delete = export(&f.core);
        assert!(matches!(
            refused(&mut f.core, inverse(&titled)),
            ValidationError::EntityDeleted { .. }
        ));
        assert_eq!(export(&f.core), held_after_delete);
        assert_ne!(held, held_after_delete);
        assert_ne!(f.core.version().unwrap(), version);
        // Refused: nothing but the deletion made an event.
        assert_eq!(events_seen(&events), 1);
    }

    // ---- delete and restore ----------------------------------------------------------------

    fn is_live(core: &Core, id: NodeId) -> bool {
        get_item(core, id, true).is_some_and(|found| found.node.is_live())
    }

    #[test]
    fn the_inverse_of_a_delete_brings_back_what_it_deleted_and_nothing_deleted_before() {
        let mut f = fixture();
        let [t1, t2, _] = f.tasks;
        // The subtask is deleted on its own first.
        run(&mut f.core, Command::DeleteItem { id: f.subtask });
        let before = export(&f.core);
        let done = run(&mut f.core, Command::DeleteItem { id: f.epic });
        assert!(!is_live(&f.core, t1) && !is_live(&f.core, t2));
        let undone = run(&mut f.core, inverse(&done));
        assert!(is_live(&f.core, f.epic) && is_live(&f.core, t1) && is_live(&f.core, t2));
        assert!(
            !is_live(&f.core, f.subtask),
            "an item deleted before the epic came back"
        );
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::default(),
            "delete and undo",
        );
        assert_eq!(undone.inverse, Some(Command::DeleteItem { id: f.epic }));
    }

    #[test]
    fn the_inverse_of_a_restore_deletes_what_the_restore_brought_back() {
        let mut f = fixture();
        let [t1, t2, _] = f.tasks;
        run(&mut f.core, Command::DeleteItem { id: f.subtask });
        run(&mut f.core, Command::DeleteItem { id: f.epic });
        let before = export(&f.core);
        let (done, _) = undo(&mut f.core, Command::RestoreItem { id: f.epic });
        // The restore brought back the epic and its tasks, not the subtask that was deleted on
        // its own; the undo deleted them again and left the subtask as it was.
        assert_eq!(done.inverse, Some(Command::DeleteItem { id: f.epic }));
        assert!(!is_live(&f.core, f.epic));
        assert!(!is_live(&f.core, t1) && !is_live(&f.core, t2));
        assert!(!is_live(&f.core, f.subtask));
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated {
                retombed: BTreeSet::from([f.epic.to_string()]),
                ..Tolerated::default()
            },
            "restore and undo",
        );
    }

    #[test]
    fn the_inverse_of_a_restore_deletes_again_what_was_live_below_the_deleted_item() {
        let mut f = fixture();
        let [_, t2, _] = f.tasks;
        // The epic is deleted with everything below it, then `t2` is restored on its own: it is
        // live below a deleted epic, and its subtask is still deleted with the epic.
        run(&mut f.core, Command::DeleteItem { id: f.epic });
        run(&mut f.core, Command::RestoreItem { id: t2 });
        assert!(is_live(&f.core, t2) && !is_live(&f.core, f.subtask));
        let before = export(&f.core);
        let done = run(&mut f.core, Command::RestoreItem { id: f.epic });
        assert!(is_live(&f.core, f.subtask));
        // Deleting the epic marks `t2` and the subtask; `t2` is restored again in the same
        // batch, so the state is the one before the restore.
        assert_eq!(
            inverse(&done),
            batch(vec![
                Command::DeleteItem { id: f.epic },
                Command::RestoreItem { id: t2 },
            ])
        );
        run(&mut f.core, inverse(&done));
        assert!(!is_live(&f.core, f.epic));
        assert!(is_live(&f.core, t2), "an item live before the restore died");
        assert!(!is_live(&f.core, f.subtask));
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated {
                retombed: BTreeSet::from([f.epic.to_string(), t2.to_string()]),
                ..Tolerated::default()
            },
            "restore and undo",
        );
    }

    #[test]
    fn restoring_a_node_that_an_ancestors_deletion_marked_has_no_inverse() {
        let mut f = fixture();
        run(&mut f.core, Command::DeleteItem { id: f.epic });
        // The task holds the epic's mark. Deleting it again would write a tombstone of its own,
        // which the epic's restore no longer clears, so no command puts the mark back.
        let done = run(&mut f.core, Command::RestoreItem { id: f.tasks[0] });
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
    }

    /// Writes below the command layer what a merge leaves and no command writes. The folder is
    /// reopened afterwards.
    fn plant(f: &mut Fixture, write: impl FnOnce(&mut keel_store::WorkspaceDoc)) {
        let dir = f.dir.clone();
        let placeholder = Core::open(&dir, config(1, 1)).unwrap();
        drop(std::mem::replace(&mut f.core, placeholder));
        {
            let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
            let meta = keel_domain::CommitMeta::new(
                "01900000-0000-7000-8000-00000000b001"
                    .parse::<keel_domain::CommandId>()
                    .unwrap(),
                author(1),
                "plant",
                keel_core::Timestamp::from_millis(1_770_000_000_000),
            );
            store
                .command(&meta, |doc| {
                    write(doc);
                    Ok(())
                })
                .unwrap();
        }
        f.core = Core::open(&dir, config(1, 701)).unwrap();
    }

    #[test]
    fn deleting_an_item_that_a_stale_mark_names_has_no_inverse() {
        let mut f = fixture();
        let (epic, loose) = (f.epic, f.loose);
        // The loose task is deleted with a mark that names the epic, which is live: what a merge
        // leaves when the epic was restored while the task was marked.
        run(&mut f.core, Command::DeleteItem { id: loose });
        plant(&mut f, |doc| doc.set_mark(loose, epic).unwrap());
        let done = run(&mut f.core, Command::DeleteItem { id: epic });
        assert!(done.change.is_some());
        // A restore of the epic would clear the mark of the loose task as well.
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn restoring_an_item_that_unmarks_a_node_outside_its_subtree_has_no_inverse() {
        let mut f = fixture();
        let (epic, loose) = (f.epic, f.loose);
        run(&mut f.core, Command::DeleteItem { id: epic });
        run(&mut f.core, Command::DeleteItem { id: loose });
        // The loose task, which is not below the epic, holds the epic's mark.
        plant(&mut f, |doc| {
            doc.clear_tombstone(loose).unwrap();
            doc.set_mark(loose, epic).unwrap();
        });
        let done = run(&mut f.core, Command::RestoreItem { id: epic });
        assert!(is_live(&f.core, loose));
        // Deleting the epic again would not mark it, so the restore cannot be undone.
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn restoring_an_item_whose_subtree_holds_an_own_deleted_marked_node_has_no_inverse() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        run(&mut base, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&base, "ALPHA");
        let epic = make(&mut base, NodeKind::Epic, alpha, "Epic");
        let task = make(&mut base, NodeKind::Task, epic, "Task");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let mut a = Core::open(&a_dir, config(1, 11)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 22)).unwrap();

        // A deletes the task; B deletes the epic without having seen that, which marks the task.
        a.execute(&author(1), Command::DeleteItem { id: task })
            .unwrap();
        b.execute(&author(2), Command::DeleteItem { id: epic })
            .unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();
        b.import_updates(&for_b).unwrap();
        assert_eq!(export(&a), export(&b));

        // The task holds its own tombstone and the epic's mark. The restore clears the mark, and
        // a deletion of the epic marks only live nodes, so nothing puts the mark back.
        let done = a
            .execute(&author(1), Command::RestoreItem { id: epic })
            .unwrap();
        assert!(done.change.is_some());
        assert!(!is_live(&a, task), "the task was deleted on its own");
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn restoring_an_item_with_a_live_node_below_it_that_a_mark_names_has_no_inverse() {
        let mut f = fixture();
        let (epic, task, subtask) = (f.epic, f.tasks[1], f.subtask);
        // The task is live below the deleted epic, and the subtask below it holds a mark that
        // names the task (a state a merge can leave). The inverse would restore the task after
        // deleting the epic, which clears that mark as well.
        run(&mut f.core, Command::DeleteItem { id: epic });
        run(&mut f.core, Command::RestoreItem { id: task });
        plant(&mut f, |doc| doc.set_mark(subtask, task).unwrap());
        let done = run(&mut f.core, Command::RestoreItem { id: epic });
        assert!(is_live(&f.core, task));
        assert_eq!(done.inverse, None);
    }

    // ---- moves and reorders ----------------------------------------------------------------

    #[test]
    fn a_move_is_undone_to_the_place_it_left() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        // From the middle to another parent, and back.
        undo(&mut f.core, move_to(t2, f.alpha, Some(f.loose)));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        // From the last place.
        undo(&mut f.core, move_to(t3, f.alpha, None));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        // Within one parent, past a deleted sibling.
        run(&mut f.core, Command::DeleteItem { id: t2 });
        undo(&mut f.core, move_to(t3, f.epic, Some(t1)));
        assert_eq!(
            children(&f.core, f.epic, true)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            [t1, t2, t3]
        );
    }

    #[test]
    fn the_first_of_several_siblings_has_no_move_inverse() {
        let mut f = fixture();
        let [t1, ..] = f.tasks;
        // `MoveItem` puts an item after a sibling or last, never first, so no command puts `t1`
        // back before `t2`.
        let done = run(&mut f.core, move_to(t1, f.alpha, None));
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
        // An only child goes back: first and last are the same place.
        let only = f.subtask;
        let done = run(&mut f.core, move_to(only, f.tasks[2], None));
        assert_eq!(inverse(&done), move_to(only, f.tasks[1], None));
    }

    #[test]
    fn a_move_inside_a_batch_is_undone_from_the_tree_the_batch_had_left() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        // `t3` goes after `t1`, then to the project: the second move saw `t3` right after `t1`,
        // where the document has it right after `t2`.
        let before = export(&f.core);
        let done = run(
            &mut f.core,
            batch(vec![
                move_to(t3, f.epic, Some(t1)),
                move_to(t3, f.alpha, Some(f.loose)),
            ]),
        );
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2]);
        assert_eq!(
            inverse(&done),
            batch(vec![
                move_to(t3, f.epic, Some(t1)),
                move_to(t3, f.epic, Some(t2)),
            ])
        );
        run(&mut f.core, inverse(&done));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::default(),
            "batch of moves",
        );
    }

    #[test]
    fn a_reorder_is_undone_between_the_neighbours_it_left_in_the_order_of_every_item() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let order = |core: &Core| -> Vec<NodeId> {
            let mut all = vec![f.epic, t1, t2, t3, f.subtask, f.loose];
            all.sort_by_key(|id| (item(core, *id).rank, *id));
            all
        };
        let before = order(&f.core);
        for (id, lower, upper) in [
            (t2, Some(f.loose), None),
            (t3, None, Some(f.epic)),
            (f.epic, Some(t1), Some(t2)),
            (f.loose, None, Some(t1)),
        ] {
            let (done, _) = undo(&mut f.core, reorder(id, lower, upper));
            assert!(done.change.is_some(), "reorder of {id} changed nothing");
            assert_eq!(order(&f.core), before);
        }
    }

    // ---- field values ----------------------------------------------------------------------

    #[test]
    fn a_field_value_that_was_absent_is_undone_by_clearing_it() {
        let mut f = fixture();
        let [t1, ..] = f.tasks;
        let before = export(&f.core);
        let done = run(&mut f.core, set_field(t1, f.note, Some("hello".into())));
        assert_eq!(inverse(&done), set_field(t1, f.note, None));
        run(&mut f.core, inverse(&done));
        // Cleared, not written as an empty text.
        let node = item(&f.core, t1);
        assert!(
            node.field_values
                .get(&f.note)
                .is_none_or(serde_json::Value::is_null)
        );
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::default(),
            "set a value",
        );
        // A value that was held comes back as it was.
        run(&mut f.core, set_field(t1, f.note, Some("one".into())));
        undo(&mut f.core, set_field(t1, f.note, Some("two".into())));
        undo(&mut f.core, set_field(t1, f.note, None));
        assert_eq!(
            item(&f.core, t1).field_values.get(&f.note),
            Some(&keel_core::FieldValue::Text("one".to_owned()).to_json())
        );
    }

    // ---- batches -----------------------------------------------------------------------------

    #[test]
    fn a_batch_that_sets_a_part_twice_is_undone_to_the_first_value_last() {
        let mut f = fixture();
        let [t1, ..] = f.tasks;
        let done = run(
            &mut f.core,
            batch(vec![retitle(t1, "First"), retitle(t1, "Second")]),
        );
        // The second edit's inverse restores what the first left; the first's restores the
        // original, and runs last.
        assert_eq!(
            inverse(&done),
            batch(vec![retitle(t1, "First"), retitle(t1, "Task 1")])
        );
        run(&mut f.core, inverse(&done));
        assert_eq!(item(&f.core, t1).title, "Task 1");
        // Other parts, in a batch that edits one item and then another.
        let [_, t2, _] = f.tasks;
        undo(
            &mut f.core,
            batch(vec![
                describe(t1, "a"),
                describe(t2, "b"),
                describe(t1, "c"),
                set_field(t1, f.note, Some("x".into())),
                set_field(t1, f.note, Some("y".into())),
            ]),
        );
    }

    /// The ID the first item a fresh fixture creates under `parent_of` gets. The IDs of a core come
    /// from a seeded source, so a second fixture built by the same steps gives the same ID to the
    /// item it creates first, which lets a batch name an item an earlier command of it creates.
    fn next_item_id(make_command: impl FnOnce(&Fixture) -> Command) -> NodeId {
        let mut fresh = fixture();
        let command = make_command(&fresh);
        created_item(&run(&mut fresh.core, command))
    }

    #[test]
    fn a_batch_that_creates_an_item_and_edits_it_is_undone_by_deleting_it() {
        let make_command = |f: &Fixture| create_item(NodeKind::Task, f.epic, "Made");
        let new = next_item_id(make_command);
        let mut f = fixture();
        let before = export(&f.core);
        let command = batch(vec![
            make_command(&f),
            retitle(new, "Edited"),
            describe(new, "text"),
            set_field(new, f.note, Some("value".into())),
            retitle(new, "Edited again"),
        ]);
        let done = run(&mut f.core, command.clone());
        assert_eq!(created_item(&done), new);
        // Each command's inverse is read from the draft the commands before it left: the last
        // edit goes back to the first edit's title, the first goes back to the title the item was
        // created with, and the creation is undone last.
        assert_eq!(
            inverse(&done),
            batch(vec![
                retitle(new, "Edited"),
                set_field(new, f.note, None),
                describe(new, ""),
                retitle(new, "Made"),
                Command::DeleteItem { id: new },
            ])
        );
        let undone = run(&mut f.core, inverse(&done));
        assert!(!is_live(&f.core, new));
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::of(&command, &done),
            "create and edit",
        );
        // The redo brings the item back as the batch left it.
        run(&mut f.core, inverse(&undone));
        let back = item(&f.core, new);
        assert_eq!(back.title, "Edited again");
        assert_eq!(get_item(&f.core, new, false).unwrap().description, "text");
        assert!(back.field_values.contains_key(&f.note));
    }

    #[test]
    fn a_batch_that_creates_and_then_deletes_the_item_is_undone() {
        let make_command = |f: &Fixture| create_item(NodeKind::Task, f.epic, "Made");
        let new = next_item_id(make_command);
        let mut f = fixture();
        let before = export(&f.core);
        let command = batch(vec![make_command(&f), Command::DeleteItem { id: new }]);
        let done = run(&mut f.core, command.clone());
        assert!(!is_live(&f.core, new));
        assert_eq!(
            inverse(&done),
            batch(vec![
                Command::RestoreItem { id: new },
                Command::DeleteItem { id: new },
            ])
        );
        run(&mut f.core, inverse(&done));
        assert!(!is_live(&f.core, new));
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::of(&command, &done),
            "create and delete",
        );
    }

    #[test]
    fn a_batch_that_creates_under_an_item_and_deletes_it_is_undone() {
        let mut f = fixture();
        let epic = f.epic;
        // The batch deletes the epic after creating a task below it, so the new task is marked
        // by the deletion. Its inverse restores the epic and then deletes what was created.
        let command = batch(vec![
            create_item(NodeKind::Task, epic, "New"),
            Command::DeleteItem { id: epic },
        ]);
        let before = export(&f.core);
        let done = run(&mut f.core, command.clone());
        assert!(!is_live(&f.core, epic));
        let undo = inverse(&done);
        run(&mut f.core, undo);
        assert!(is_live(&f.core, epic));
        assert_same(
            &before,
            &export(&f.core),
            &Tolerated::of(&command, &done),
            "create and delete",
        );
    }

    // ---- the property ------------------------------------------------------------------------

    /// What a kind of command reached: commands accepted that returned an inverse, undone, and
    /// inverses the document refused.
    #[derive(Default, Debug, Clone, Copy)]
    struct Tally {
        accepted: u64,
        undone: u64,
        redone: u64,
        refused: u64,
        without: u64,
    }

    static TALLY: Mutex<BTreeMap<&'static str, Tally>> = Mutex::new(BTreeMap::new());

    fn tally(label: &'static str, update: impl FnOnce(&mut Tally)) {
        update(TALLY.lock().unwrap().entry(label).or_default());
    }

    /// The item commands of the generator, by the selector that picks them.
    const ITEM_KINDS: [u8; 10] = [8, 9, 10, 11, 12, 13, 14, 15, 16, 38];

    /// A random item command, or a batch of them, from four selector bytes; the label it is
    /// tallied under.
    fn item_command(
        world: &crate::support::generator::World,
        counter: &mut u32,
        trial: [u8; 4],
    ) -> Option<(&'static str, Command)> {
        let [kind, b, c, d] = trial;
        let single = |kind: u8| ITEM_KINDS[usize::from(kind) % ITEM_KINDS.len()];
        match usize::from(kind) % (ITEM_KINDS.len() + 2) {
            // A restore of an item somebody deleted, not of one a deletion above it marked
            // (random items are mostly those): half the time it is aimed at the former.
            8 if b % 2 == 0 => {
                let deleted: Vec<_> = world
                    .nodes
                    .iter()
                    .filter(|(node, _)| node.tombstone.is_some_and(|t| t.cascaded_from.is_none()))
                    .collect();
                let (target, _) = pick(&deleted, c)?;
                Some(("restore_item", Command::RestoreItem { id: target.id }))
            }
            // A move to a parent the hierarchy allows: the generator's own moves mostly aim at
            // a parent that does not fit and are refused.
            5 if b % 4 != 0 => {
                let live: Vec<&Node> = world
                    .nodes
                    .iter()
                    .map(|(node, _)| node)
                    .filter(|node| node.is_live() && !world.hidden(node.id))
                    .collect();
                let moving = *pick(&live, c)?;
                let inside = |mut at: NodeId| loop {
                    if at == moving.id {
                        return true;
                    }
                    match world.parent_of(at) {
                        Some(up) => at = up,
                        None => return false,
                    }
                };
                let project = world.project_of(moving.id)?.id;
                let parents: Vec<&Node> = world
                    .everything()
                    .into_iter()
                    .filter(|node| {
                        node.is_live()
                            && !world.hidden(node.id)
                            && !inside(node.id)
                            && allowed_parent(moving.kind, node.kind)
                            && world.project_of(node.id).map(|p| p.id) == Some(project)
                    })
                    .collect();
                let parent = *pick(&parents, d)?;
                let siblings: Vec<&Node> = world
                    .nodes
                    .iter()
                    .filter(|(node, up)| *up == parent.id && node.id != moving.id)
                    .map(|(node, _)| node)
                    .collect();
                let after = if b % 4 == 1 {
                    None
                } else {
                    pick(&siblings, d.wrapping_add(b)).map(|node| node.id)
                };
                Some((
                    "move_item",
                    Command::MoveItem {
                        id: moving.id,
                        new_parent: parent.id,
                        after,
                    },
                ))
            }
            at @ 0..=9 => {
                let made = command(world, counter, [ITEM_KINDS[at], b, c, d])?;
                let label = made.name();
                Some((label, made))
            }
            10 => {
                // Two or three item commands, aimed at the same document: they often name the
                // same item, so a part is set twice.
                let mut members = vec![
                    command(world, counter, [single(b), c, d, kind])?,
                    command(world, counter, [single(c), b, kind, d])?,
                ];
                if d % 2 == 0 {
                    members.extend(command(world, counter, [single(d), kind, c, b]));
                }
                Some(("batch", Command::Batch { commands: members }))
            }
            _ => {
                // The generator's batch of creations under one parent, a deletion and a restore.
                let made = command(world, counter, [39, b, c, d | 1])?;
                Some(("batch_creating", made))
            }
        }
    }

    /// One workspace: some random commands of every family, then each trial, which is an item
    /// command that is executed, undone, and redone when it returned an inverse.
    fn check_case(prefix: &[[u8; 4]], trials: &[[u8; 4]]) -> Result<(), String> {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        seed(&mut core);
        let mut counter = 0;
        for op in prefix {
            if let Some(next) = command(&world(&core), &mut counter, *op) {
                // Refused commands are part of the generator.
                let _ = core.execute(&author(1), next);
            }
        }
        for trial in trials {
            let Some((label, next)) = item_command(&world(&core), &mut counter, *trial) else {
                continue;
            };
            let before = export(&core);
            let Ok(done) = core.execute(&author(1), next.clone()) else {
                if export(&core) != before {
                    return Err(format!("{label}: a refused command wrote"));
                }
                continue;
            };
            if done.change.is_none() {
                if done.inverse.is_some() {
                    return Err(format!(
                        "{label}: a command that changed nothing has an inverse"
                    ));
                }
                continue;
            }
            let forward = export(&core);
            let Some(undo) = done.inverse.clone() else {
                tally(label, |t| t.without += 1);
                if matches!(
                    label,
                    "create_item"
                        | "update_item"
                        | "set_description"
                        | "set_status"
                        | "set_assignees"
                ) {
                    return Err(format!("{label}: no inverse for {next:?}"));
                }
                continue;
            };
            tally(label, |t| t.accepted += 1);
            let tolerated = Tolerated::of(&next, &done);
            match core.execute(&author(1), undo.clone()) {
                Ok(undone) => {
                    same_document(&before, &export(&core), &tolerated)
                        .map_err(|why| format!("{label}: {next:?} then {undo:?}: {why}"))?;
                    tally(label, |t| t.undone += 1);
                    if let Some(redo) = undone.inverse {
                        core.execute(&author(1), redo.clone())
                            .map_err(|why| format!("{label}: the redo {redo:?} failed: {why}"))?;
                        let redone = Tolerated {
                            created: BTreeSet::new(),
                            ..Tolerated::of(&next, &done)
                        };
                        same_document(&forward, &export(&core), &redone)
                            .map_err(|why| format!("{label}: redo of {next:?}: {why}"))?;
                        tally(label, |t| t.redone += 1);
                    }
                }
                Err(KeelError::Validation(why))
                    if matches!(
                        label,
                        "set_status" | "set_field_value" | "batch" | "batch_creating"
                    ) || (label == "set_assignees"
                        && matches!(why, ValidationError::Node(NodeError::UnknownAssignee(_)))) =>
                {
                    // The workflow's allow-list, a required field or a status or person deleted
                    // since: the rules the command was held to refuse the move back, and nothing
                    // is written.
                    if export(&core) != forward {
                        return Err(format!("{label}: a refused inverse wrote"));
                    }
                    tally(label, |t| t.refused += 1);
                }
                Err(other) => {
                    return Err(format!(
                        "{label}: the inverse {undo:?} of {next:?} failed: {other:?}"
                    ));
                }
            }
        }
        if !core.index_is_current() {
            return Err("the index is not current".to_owned());
        }
        if core.index_dump().map_err(|e| e.to_string())?
            != Some(core.rebuilt_index_dump().map_err(|e| e.to_string())?)
        {
            return Err("the index differs from a rebuild".to_owned());
        }
        Ok(())
    }

    /// How many workspaces `inverse_restores_state` runs: 40, or the whole number in
    /// `PROPTEST_CASES` (a value that is not a whole number above 0 is an error).
    fn cases() -> u32 {
        match std::env::var("PROPTEST_CASES") {
            Err(std::env::VarError::NotPresent) => 40,
            Err(error) => panic!("PROPTEST_CASES: {error}"),
            Ok(text) => match text.trim().parse::<u32>() {
                Ok(count) if count > 0 => count,
                _ => panic!("PROPTEST_CASES must be a whole number above 0, not {text:?}"),
            },
        }
    }

    /// The labels the property tallies, and the least number of each that must have been
    /// executed, undone and compared in a run of 40 cases; the bound scales with the case count.
    const KINDS: [(&str, u64); 12] = [
        ("create_item", 40),
        ("update_item", 50),
        ("set_description", 50),
        ("set_status", 25),
        ("set_assignees", 30),
        ("set_field_value", 15),
        ("move_item", 15),
        ("reorder_item", 12),
        ("delete_item", 40),
        ("restore_item", 25),
        ("batch", 12),
        ("batch_creating", 20),
    ];

    #[test]
    fn inverse_restores_state() {
        let count = cases();
        let cases = u64::from(count);
        let mut runner = TestRunner::new(Config {
            cases: count,
            failure_persistence: None,
            ..Config::default()
        });
        let strategy = (
            proptest::collection::vec(any::<[u8; 4]>(), 0..14),
            proptest::collection::vec(any::<[u8; 4]>(), 40..56),
        );
        TALLY.lock().unwrap().clear();
        let result = runner.run(&strategy, |(prefix, trials)| {
            check_case(&prefix, &trials).map_err(TestCaseError::fail)
        });
        let tallies = TALLY.lock().unwrap().clone();
        eprintln!("inverse_restores_state, {cases} cases: {tallies:#?}");
        if let Err(failure) = result {
            panic!("{failure}");
        }
        if cases < 16 {
            return;
        }
        let mut missing = Vec::new();
        for (label, least) in KINDS {
            let found = tallies.get(label).copied().unwrap_or_default();
            let least = (least * cases / 40).max(1);
            if found.undone < least {
                missing.push(format!(
                    "{label}: {} compared of {} accepted, at least {least}",
                    found.undone, found.accepted
                ));
            }
        }
        assert!(
            missing.is_empty(),
            "kinds the property did not reach: {missing:?}"
        );
    }

    /// Undo and redo of each kind of command in the ways the random property rarely reaches are
    /// tests above; this one runs the same item commands on one fixed workspace in a row and
    /// undoes them all in reverse, which shows an inverse is computed from the state its command
    /// left and not from a snapshot.
    #[test]
    fn a_run_of_commands_is_undone_in_reverse_order() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let statuses = f.statuses();
        let start = export(&f.core);
        let commands = vec![
            retitle(t1, "A"),
            retitle(t1, "B"),
            describe(t2, "text"),
            Command::SetStatus {
                id: t3,
                status: statuses[1],
            },
            move_to(t3, f.alpha, Some(f.loose)),
            set_field(t1, f.note, Some("v".into())),
            Command::SetAssignees {
                id: t2,
                persons: BTreeSet::from([f.bob]),
            },
            reorder(t2, Some(f.loose), None),
            Command::DeleteItem { id: t2 },
            Command::RestoreItem { id: t2 },
            Command::DeleteItem { id: f.epic },
        ];
        let mut undos = Vec::new();
        let mut tolerated = Tolerated::default();
        for command in &commands {
            let done = run(&mut f.core, command.clone());
            tolerated.collect_targets(command);
            undos.push(inverse(&done));
        }
        for undo in undos.into_iter().rev() {
            run(&mut f.core, undo);
        }
        assert_same(&start, &export(&f.core), &tolerated, "a run of commands");
    }
}

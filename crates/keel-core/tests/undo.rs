//! Undo: `Executed::inverse` is the command that brings back what a command changed. It is an
//! ordinary command: checked against the document as it is when it runs, written as whoever runs
//! it, shown in history under its own name, and it returns its own inverse (redo).
//!
//! `inverse_restores_state` runs random commands of every family that has inverses, singly and in
//! batches, over the random workspaces of the generators, executes each command's inverse and
//! compares the document with the one before the command, apart from the differences
//! `comparable` names. `every_command_declares_its_inverse` runs one command of every kind.
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines, clippy::many_single_char_names)]

mod common;
mod support;

mod undo {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Mutex;

    use keel_core::{
        AuthorContext, ChangedEntity, Client, ColumnKey, Command, Core, Direction, Executed,
        FieldDef, FieldError, FieldType, Filter, GroupKey, HistoryEntity, HistoryPage, IdSourceExt,
        KeelError, NewStatus, Node, NodeId, NodeKind, OptionId, Page, Patch, Person, PersonId,
        PersonKind, Place, Predicate, Priority, Query, QueryResult, SavedView, SeededIdSource,
        SortKey, SortSpec, StatusCategory, ValidationError, ViewId, ViewKind, ViewScope, Workflow,
        WorkflowError, allowed_parent,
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
    use crate::support::generator::{World, command, pick, seed, world};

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
        tmp: TempDir,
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
            tmp,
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
    #[derive(Default, Clone)]
    struct Tolerated {
        /// Entities the command created: items, projects, people, fields, field options and
        /// views. An inverse of a creation deletes the entity, which stays in the document as a
        /// tombstone (nothing is removed), and the item counter of a project stays where the
        /// creation left it (a key is never given twice), so these entities, and that many
        /// numbers of their project's counter, are left out of the comparison. Each must have
        /// been left deleted.
        created: BTreeSet<String>,
        /// Entities the command deleted or restored. The inverse of a restore is a new deletion,
        /// and a deletion that follows a restore is a new one: the tombstone of such an entity
        /// names the time and person of the last deletion, so for these entities whether
        /// `deleted_at` and `deleted_by` are there is compared and their values are not.
        retombed: BTreeSet<String>,
        /// Entities other than nodes (the workspace, people, workflows, fields, views) that the
        /// command or its inverse wrote. A write stamps their audit fields `updated_at` and
        /// `updated_by`, so for these entities those two are left out. (Those of every node are
        /// left out.)
        touched: BTreeSet<String>,
        /// The digests of the attachments the command added or removed: putting one back writes a
        /// new reference, after the node's others, so who added it, when, and where it stands in
        /// the list are left out for these.
        reattached: BTreeSet<String>,
    }

    /// The ID of the entity a change event names, as text. A value a type change cleared is not an
    /// entity.
    fn entity_id(entity: &ChangedEntity) -> Option<String> {
        match entity {
            ChangedEntity::Workspace(id) => Some(id.to_string()),
            ChangedEntity::Person(id) => Some(id.to_string()),
            ChangedEntity::Workflow(id) => Some(id.to_string()),
            ChangedEntity::Status(id) => Some(id.to_string()),
            ChangedEntity::Project(id) | ChangedEntity::Item(id) => Some(id.to_string()),
            ChangedEntity::Field(id) => Some(id.to_string()),
            ChangedEntity::FieldOption(id) => Some(id.to_string()),
            ChangedEntity::View(id) => Some(id.to_string()),
            ChangedEntity::Dependency(id) => Some(id.to_string()),
            _ => None,
        }
    }

    impl Tolerated {
        fn of(command: &Command, done: &Executed) -> Self {
            let mut found = Self::default();
            found.collect_created(done);
            found.collect_targets(command);
            found
        }

        /// Notes what `done` created and wrote.
        fn collect_created(&mut self, done: &Executed) {
            self.collect_changed(done);
            self.created
                .extend(done.created.iter().filter_map(entity_id));
        }

        /// Notes what `done` wrote.
        fn collect_changed(&mut self, done: &Executed) {
            self.touched
                .extend(done.changed.iter().filter_map(entity_id));
        }

        /// The same, and what `done` wrote too.
        fn and(mut self, done: &Executed) -> Self {
            self.collect_changed(done);
            self
        }

        fn collect_targets(&mut self, command: &Command) {
            match command {
                Command::DeleteItem { id }
                | Command::RestoreItem { id }
                | Command::DeleteProject { id }
                | Command::RestoreProject { id } => {
                    self.retombed.insert(id.to_string());
                }
                Command::DeletePerson { id } | Command::RestorePerson { id } => {
                    self.retombed.insert(id.to_string());
                }
                Command::DeleteField { field } | Command::RestoreField { field } => {
                    self.retombed.insert(field.to_string());
                }
                Command::DeleteView { id } | Command::RestoreView { id } => {
                    self.retombed.insert(id.to_string());
                }
                Command::AddAttachment { sha256, .. }
                | Command::RemoveAttachment { sha256, .. } => {
                    self.reattached.insert(sha256.to_string());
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
    /// order of the entries by rank in the place of their rank values.
    ///
    /// Left out: the audit fields `updated_at` and `updated_by` of every node and of the other
    /// entities `Tolerated::touched` names (an inverse is an edit, which stamps them); the `rank`
    /// of every node, status, field option and view, which is replaced by the order of the
    /// entries of its list by `(rank, id)` (the project's items, the statuses of a workflow, the
    /// options of a field, the views of a scope, deleted ones included), so that two documents
    /// whose entries sit in the same order are equal whatever the rank values are; and what
    /// `Tolerated` names. A custom field value that was cleared is stored as `null` where it was
    /// absent before it was set: the two read the same (`FieldRead::Empty`), so `null` entries of
    /// a node's `fields` are dropped. A description set back to the empty text is an empty text
    /// container where the node had none: both read as the empty description, so an empty
    /// `description` is dropped.
    fn comparable(export: &Value, tolerated: &Tolerated) -> Value {
        let mut export = export.clone();
        prune_entities(&mut export, tolerated);
        live_pairs(&mut export);
        let roots = export["tree"].as_array_mut().expect("a tree");
        roots.retain(|root| {
            if !tolerated.created.contains(&id_of(root)) {
                return true;
            }
            assert!(
                root["meta"].get("deleted_at").is_some(),
                "a created project the inverse left alive: {}",
                id_of(root)
            );
            let mut removed = 0;
            count_created(root, tolerated, &mut removed);
            false
        });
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
        strip_entities(&mut export, tolerated);
        export
    }

    fn id_of(node: &Value) -> String {
        node["meta"]["id"].as_str().expect("an id").to_owned()
    }

    /// Replaces the `dependencies` map by the pairs of items that a live row names, in order. An
    /// inverse never writes the row it undoes: a removal puts the pair back as a new row and an
    /// addition is undone by a tombstone on its row, so two documents that hold the same live
    /// pairs read the same (`Query::ListDependencies` lists a pair once). What the tombstones
    /// are is checked by the tests of the dependency commands.
    fn live_pairs(export: &mut Value) {
        let pairs: BTreeSet<String> = export["dependencies"]
            .as_object()
            .into_iter()
            .flat_map(|rows| rows.values())
            .filter(|row| row.get("deleted_at").is_none())
            .map(|row| format!("{} -> {}", row["from"], row["to"]))
            .collect();
        export["dependencies"] = Value::from(pairs.into_iter().collect::<Vec<_>>());
    }

    /// Removes the people, fields, field options and views the command created, which the
    /// inverse left deleted.
    fn prune_entities(export: &mut Value, tolerated: &Tolerated) {
        for list in ["people", "fields", "views"] {
            let Some(entries) = export[list].as_object_mut() else {
                continue;
            };
            entries.retain(|id, entry| {
                if !tolerated.created.contains(id) {
                    return true;
                }
                assert!(
                    entry.get("deleted_at").is_some(),
                    "a created entry of {list} the inverse left alive: {id}"
                );
                false
            });
        }
        let Some(fields) = export["fields"].as_object_mut() else {
            return;
        };
        for (field, entry) in fields {
            let Some(options) = entry["options"].as_object_mut() else {
                continue;
            };
            options.retain(|id, option| {
                if !tolerated.created.contains(id) {
                    return true;
                }
                assert!(
                    option.get("deleted_at").is_some(),
                    "a created option of {field} the inverse left alive: {id}"
                );
                false
            });
        }
    }

    /// The audit fields of the entities the command wrote, the tombstones of those it deleted or
    /// restored, and the ranks of the lists, as `comparable` says.
    fn strip_entities(export: &mut Value, tolerated: &Tolerated) {
        for list in ["people", "workflows", "fields", "views"] {
            let Some(entries) = export[list].as_object_mut() else {
                continue;
            };
            for (id, entry) in entries {
                let Some(entry) = entry.as_object_mut() else {
                    continue;
                };
                if tolerated.touched.contains(id) {
                    entry.remove("updated_at");
                    entry.remove("updated_by");
                }
                if tolerated.retombed.contains(id) {
                    for key in ["deleted_at", "deleted_by"] {
                        if let Some(value) = entry.get_mut(key) {
                            *value = Value::from("a deletion");
                        }
                    }
                }
            }
        }
        let workspace = export["meta"]["workspace_id"].as_str().map(str::to_owned);
        if workspace.is_some_and(|id| tolerated.touched.contains(&id))
            && let Some(meta) = export["meta"].as_object_mut()
        {
            meta.remove("updated_at");
            meta.remove("updated_by");
        }
        // The statuses of each workflow and the options of each field by rank, then ID.
        for (list, inner, order) in [
            ("workflows", "statuses", "statuses_order"),
            ("fields", "options", "options_order"),
        ] {
            let Some(entries) = export[list].as_object_mut() else {
                continue;
            };
            for entry in entries.values_mut() {
                let Some(parts) = entry[inner].as_object_mut() else {
                    continue;
                };
                let mut ranked: Vec<(String, String)> = parts
                    .iter_mut()
                    .map(|(id, part)| {
                        let rank = part
                            .as_object_mut()
                            .and_then(|part| part.remove("rank"))
                            .and_then(|rank| rank.as_str().map(str::to_owned))
                            .expect("a rank");
                        (rank, id.clone())
                    })
                    .collect();
                ranked.sort();
                entry[order] =
                    Value::from(ranked.into_iter().map(|(_, id)| id).collect::<Vec<_>>());
            }
        }
        // The views of each scope by rank, then ID.
        if let Some(views) = export["views"].as_object_mut() {
            let mut ranked: Vec<(String, String, String)> = views
                .iter_mut()
                .map(|(id, view)| {
                    let rank = view
                        .as_object_mut()
                        .and_then(|view| view.remove("rank"))
                        .and_then(|rank| rank.as_str().map(str::to_owned))
                        .expect("a rank");
                    let scope = view["scope"].as_str().expect("a scope").to_owned();
                    (scope, rank, id.clone())
                })
                .collect();
            ranked.sort();
            export["views_order"] = Value::from(
                ranked
                    .into_iter()
                    .map(|(scope, _, id)| format!("{scope} {id}"))
                    .collect::<Vec<_>>(),
            );
        }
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
            read_enabled_fields(meta);
            if meta.get("description").and_then(Value::as_str) == Some("") {
                meta.remove("description");
            }
            if let Some(list) = meta.get_mut("attachments").and_then(Value::as_array_mut) {
                let mut reattached = false;
                for entry in list.iter_mut().filter_map(Value::as_object_mut) {
                    let digest = entry["sha256"].as_str().expect("a digest");
                    if tolerated.reattached.contains(digest) {
                        reattached = true;
                        entry.remove("added_at");
                        entry.remove("added_by");
                    }
                }
                if reattached {
                    list.sort_by_key(|entry| entry["sha256"].to_string());
                }
            }
        }
        for child in node["children"].as_array_mut().expect("children") {
            strip(child, tolerated);
        }
    }

    /// Puts a project's enabled fields, as they read, in place of what stores them: those of
    /// `field_ids` without an entry, then those `field_states` gives a rank, by rank and ID. A
    /// disabled field keeps an entry, and enabling it again gives it a rank of its own, so what
    /// an inverse restores is the list, not the map.
    fn read_enabled_fields(meta: &mut serde_json::Map<String, Value>) {
        let listed = meta.remove("field_ids");
        let states = meta.remove("field_states");
        let states = states.as_ref().and_then(Value::as_object);
        let mut enabled: Vec<Value> = listed
            .iter()
            .flat_map(|list| list.as_array().expect("a list"))
            .filter(|field| {
                let field = field.as_str().expect("an ID");
                !states.is_some_and(|states| states.contains_key(field))
            })
            .cloned()
            .collect();
        let mut ranked: Vec<(&str, &String)> = states
            .into_iter()
            .flatten()
            .filter_map(|(field, state)| Some((state.as_str()?, field)))
            .collect();
        ranked.sort_unstable();
        enabled.extend(
            ranked
                .into_iter()
                .map(|(_, field)| Value::from(field.as_str())),
        );
        if !enabled.is_empty() {
            meta.insert("enabled_fields".to_owned(), Value::Array(enabled));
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
        tolerated.collect_changed(&undone);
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

    // ---- the criteria ----------------------------------------------------------------------

    /// Executes `command`, its inverse, the inverse's inverse (the redo) and the redo's inverse,
    /// and checks the document after each.
    fn check_redo(f: &mut Fixture, command: &Command) {
        let name = command.name();
        let start = export(&f.core);
        let done = run(&mut f.core, command.clone());
        let forward = export(&f.core);
        let undone = run(&mut f.core, inverse(&done));
        let redone = run(&mut f.core, inverse(&undone));
        // The re-applied change leaves the document as the command left it, apart from the
        // audit fields and rank values `comparable` leaves out and the time and person of a
        // deletion made again.
        let mut redo_tolerated = Tolerated::of(command, &done).and(&undone).and(&redone);
        redo_tolerated.created.clear();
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
            &Tolerated::of(command, &done)
                .and(&undone)
                .and(&redone)
                .and(&again),
            &format!("undo of the redo of {name}"),
        );
        // The workspace is as it started, so the next command meets the same one.
        assert!(again.inverse.is_some());
    }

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
            check_redo(&mut f, &command);
        }
    }

    /// The same for every kind of command, each from a workspace that has what it needs.
    /// `add_field_option` is not here: its inverse is a deletion of an option, which returns no
    /// inverse, so it has no redo; nor are the kinds that have no inverse.
    #[test]
    fn redo_in_every_kind_of_command() {
        for &name in Command::NAMES {
            let mut f = fixture();
            let command = representative(&mut f, name);
            if command.without_inverse().is_some() || name == "add_field_option" {
                continue;
            }
            check_redo(&mut f, &command);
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
    fn the_first_of_several_siblings_is_moved_back_to_the_first_place() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        // To another parent, and back to the front of the old one.
        let (done, _) = undo(&mut f.core, move_to(t1, f.alpha, None));
        assert!(done.change.is_some());
        assert_eq!(inverse(&done), move_to_place(t1, f.epic, Place::First));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        // Within the parent, to the last place and to the first one of another parent.
        let (done, _) = undo(&mut f.core, move_to(t1, f.epic, None));
        assert_eq!(inverse(&done), move_to_place(t1, f.epic, Place::First));
        let (done, _) = undo(&mut f.core, move_to_place(t1, f.alpha, Place::First));
        assert_eq!(inverse(&done), move_to_place(t1, f.epic, Place::First));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        // With a deleted sibling in front of it, it goes back right after that sibling.
        run(&mut f.core, Command::DeleteItem { id: t1 });
        let (done, _) = undo(&mut f.core, move_to_place(t2, f.alpha, Place::First));
        assert_eq!(inverse(&done), move_to(t2, f.epic, Some(t1)));
        // An only child goes back: first and last are the same place.
        let only = f.subtask;
        let done = run(&mut f.core, move_to(only, f.tasks[2], None));
        assert_eq!(
            inverse(&done),
            move_to_place(only, f.tasks[1], Place::First)
        );
    }

    #[test]
    fn a_batch_of_two_first_moves_is_undone_to_the_old_order() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let before = export(&f.core);
        let done = run(
            &mut f.core,
            batch(vec![
                move_to_place(t2, f.epic, Place::First),
                move_to_place(t3, f.epic, Place::First),
            ]),
        );
        assert_eq!(child_ids(&f.core, f.epic), [t3, t2, t1]);
        // The first move saw `t2` after `t1`; the second saw `t3` after `t1` as well, because
        // the first had put `t2` in front.
        assert_eq!(
            inverse(&done),
            batch(vec![
                move_to(t3, f.epic, Some(t1)),
                move_to(t2, f.epic, Some(t1))
            ])
        );
        run(&mut f.core, inverse(&done));
        assert_eq!(child_ids(&f.core, f.epic), [t1, t2, t3]);
        assert_same(&before, &export(&f.core), &Tolerated::default(), "batch");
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

    // ---- the other families ----------------------------------------------------------------

    fn rename_workspace(name: &str) -> Command {
        Command::RenameWorkspace {
            name: name.to_owned(),
        }
    }

    fn workspace_name(core: &Core) -> String {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row.name,
            other => panic!("no workspace row: {other:?}"),
        }
    }

    fn created_person(done: &Executed) -> PersonId {
        match done.created.first() {
            Some(ChangedEntity::Person(id)) => *id,
            other => panic!("no created person: {other:?}"),
        }
    }

    fn created_project(done: &Executed) -> NodeId {
        match done.created.first() {
            Some(ChangedEntity::Project(id)) => *id,
            other => panic!("no created project: {other:?}"),
        }
    }

    fn created_view(done: &Executed) -> ViewId {
        match done.created.first() {
            Some(ChangedEntity::View(id)) => *id,
            other => panic!("no created view: {other:?}"),
        }
    }

    /// The option a command created last.
    fn created_option(done: &Executed) -> OptionId {
        done.created
            .iter()
            .rev()
            .find_map(|entity| match entity {
                ChangedEntity::FieldOption(id) => Some(*id),
                _ => None,
            })
            .expect("a created option")
    }

    fn new_view(name: &str) -> Command {
        Command::CreateView {
            name: name.to_owned(),
            kind: ViewKind::List,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        }
    }

    fn update_view(id: ViewId, filter: Patch<Filter>, group_by: Patch<GroupKey>) -> Command {
        Command::UpdateView {
            id,
            filter,
            sort: Patch::Keep,
            group_by,
            columns: Patch::Keep,
        }
    }

    fn high_priority() -> Filter {
        Filter::Predicate(Predicate::Priority {
            priorities: vec![Priority::High],
        })
    }

    fn views_of(core: &Core) -> Vec<SavedView> {
        match core
            .query(&Query::ListViews {
                scope: None,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Views(found) => found.views,
            other => panic!("not views: {other:?}"),
        }
    }

    fn fields_of(core: &Core) -> Vec<FieldDef> {
        match core
            .query(&Query::ListFields {
                project: None,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Fields(found) => found,
            other => panic!("not fields: {other:?}"),
        }
    }

    fn option_of(core: &Core, field: FieldId, name: &str) -> OptionId {
        fields_of(core)
            .iter()
            .find(|found| found.id == field)
            .and_then(|found| found.options.iter().find(|option| option.name == name))
            .map_or_else(|| panic!("no option {name}"), |option| option.id)
    }

    fn new_field(name: &str, field_type: FieldType, options: &[&str]) -> Command {
        Command::CreateField {
            name: name.to_owned(),
            field_type,
            options: options.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    /// Runs `command` and its inverse, checks the document is as it was, and says what the
    /// inverse is and what it returned.
    #[allow(clippy::needless_pass_by_value)]
    fn undone_by(
        core: &mut Core,
        command: Command,
        expected: Command,
        redo: Option<Command>,
    ) -> (Executed, Executed) {
        let name = command.name();
        let (done, undone) = undo(core, command);
        assert_eq!(inverse(&done), expected, "the inverse of {name}");
        assert_eq!(undone.inverse, redo, "the redo of {name}");
        (done, undone)
    }

    #[test]
    fn the_inverse_of_each_workspace_person_and_project_command_is_the_command_that_puts_back_what_it_changed()
     {
        let mut f = fixture();
        let named = workspace_name(&f.core);

        // RenameWorkspace -> RenameWorkspace with the old name.
        undone_by(
            &mut f.core,
            rename_workspace("Renamed"),
            rename_workspace(&named),
            Some(rename_workspace("Renamed")),
        );
        let same = run(&mut f.core, rename_workspace(&named));
        assert_eq!((same.change, same.inverse), (None, None));

        // CreatePerson -> DeletePerson, whose redo is RestorePerson.
        let (done, _) = undo(&mut f.core, create_person(PersonKind::Agent, "Claude"));
        let claude = created_person(&done);
        assert_eq!(inverse(&done), Command::DeletePerson { id: claude });
        let restored = run(&mut f.core, Command::RestorePerson { id: claude });
        assert_eq!(restored.inverse, Some(Command::DeletePerson { id: claude }));
        // UpdatePerson -> UpdatePerson with the old values, and a clear of the email it had none.
        let bob = person_id(&f.core, "Bob");
        let update = |name: &str, email: Option<&str>| Command::UpdatePerson {
            id: bob,
            display_name: name.to_owned(),
            email: email.map(str::to_owned),
        };
        undone_by(
            &mut f.core,
            update("Bobby", Some("bob@example.com")),
            update("Bob", None),
            Some(update("Bobby", Some("bob@example.com"))),
        );
        run(&mut f.core, update("Bobby", Some("bob@example.com")));
        undone_by(
            &mut f.core,
            update("Bobby", None),
            update("Bobby", Some("bob@example.com")),
            Some(update("Bobby", None)),
        );
        let same = run(&mut f.core, update("Bobby", Some("bob@example.com")));
        assert_eq!((same.change, same.inverse), (None, None));
        // DeletePerson <-> RestorePerson.
        undone_by(
            &mut f.core,
            Command::DeletePerson { id: bob },
            Command::RestorePerson { id: bob },
            Some(Command::DeletePerson { id: bob }),
        );
        run(&mut f.core, Command::DeletePerson { id: bob });
        undone_by(
            &mut f.core,
            Command::RestorePerson { id: bob },
            Command::DeletePerson { id: bob },
            Some(Command::RestorePerson { id: bob }),
        );

        // CreateProject -> DeleteProject, whose redo is RestoreProject.
        let (done, undone) = undo(&mut f.core, create_project("Beta", "BETA"));
        let beta = created_project(&done);
        assert_eq!(inverse(&done), Command::DeleteProject { id: beta });
        assert_eq!(undone.inverse, Some(Command::RestoreProject { id: beta }));
        // RenameProject -> RenameProject with the old name.
        let rename = |name: &str| Command::RenameProject {
            id: f.alpha,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename("Renamed"),
            rename("Alpha"),
            Some(rename("Renamed")),
        );
        let same = run(&mut f.core, rename("Alpha"));
        assert_eq!((same.change, same.inverse), (None, None));
        // DeleteProject <-> RestoreProject.
        undone_by(
            &mut f.core,
            Command::DeleteProject { id: f.alpha },
            Command::RestoreProject { id: f.alpha },
            Some(Command::DeleteProject { id: f.alpha }),
        );
        run(&mut f.core, Command::DeleteProject { id: f.alpha });
        undone_by(
            &mut f.core,
            Command::RestoreProject { id: f.alpha },
            Command::DeleteProject { id: f.alpha },
            Some(Command::RestoreProject { id: f.alpha }),
        );
    }

    #[test]
    fn the_inverse_of_each_workflow_command_is_the_command_that_puts_back_what_it_changed() {
        let mut f = fixture();
        let flow = f.workflow().id;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();

        // RenameWorkflow -> RenameWorkflow with the old name.
        let rename = |name: &str| Command::RenameWorkflow {
            id: flow,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename("Flow"),
            rename("Default"),
            Some(rename("Flow")),
        );
        let same = run(&mut f.core, rename("Default"));
        assert_eq!((same.change, same.inverse), (None, None));

        // RenameStatus -> RenameStatus with the old name.
        let rename_status = |name: &str| Command::RenameStatus {
            status: doing,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename_status("Working"),
            rename_status("In progress"),
            Some(rename_status("Working")),
        );

        // SetStatusCategory -> SetStatusCategory with the old category.
        let category = |category| Command::SetStatusCategory {
            status: doing,
            category,
        };
        undone_by(
            &mut f.core,
            category(StatusCategory::Todo),
            category(StatusCategory::InProgress),
            Some(category(StatusCategory::Todo)),
        );
        let same = run(&mut f.core, category(StatusCategory::InProgress));
        assert_eq!((same.change, same.inverse), (None, None));

        // ReorderStatus -> ReorderStatus between the live statuses right below and above it.
        let reorder = |status, between| Command::ReorderStatus { status, between };
        undone_by(
            &mut f.core,
            reorder(closed, (None, Some(todo))),
            reorder(closed, (Some(doing), None)),
            Some(reorder(closed, (None, Some(todo)))),
        );
        undone_by(
            &mut f.core,
            reorder(doing, (Some(closed), None)),
            reorder(doing, (Some(todo), Some(closed))),
            Some(reorder(doing, (Some(closed), None))),
        );

        // SetTransitions -> SetTransitions with the old allow-list: none allows every move, and
        // an empty one allows none.
        let allow = |transitions| Command::SetTransitions {
            workflow: flow,
            transitions,
        };
        undone_by(
            &mut f.core,
            allow(Some(vec![(todo, doing)])),
            allow(None),
            Some(allow(Some(vec![(todo, doing)]))),
        );
        run(&mut f.core, allow(Some(vec![(todo, doing)])));
        undone_by(
            &mut f.core,
            allow(Some(vec![(doing, closed), (todo, doing)])),
            allow(Some(vec![(todo, doing)])),
            Some(allow(Some(vec![(todo, doing), (doing, closed)]))),
        );
        undone_by(
            &mut f.core,
            allow(None),
            allow(Some(vec![(todo, doing)])),
            Some(allow(None)),
        );
        run(&mut f.core, allow(Some(Vec::new())));
        undone_by(
            &mut f.core,
            allow(None),
            allow(Some(Vec::new())),
            Some(allow(None)),
        );
        let same = run(&mut f.core, allow(Some(Vec::new())));
        assert_eq!((same.change, same.inverse), (None, None));
    }

    #[test]
    fn the_inverse_of_each_field_command_is_the_command_that_puts_back_what_it_changed() {
        let mut f = fixture();
        let (pick, note) = (f.pick, f.note);

        // CreateField -> DeleteField, whose redo is RestoreField.
        let (done, undone) = undo(&mut f.core, new_field("Estimate", FieldType::Number, &[]));
        let estimate = match done.created.first() {
            Some(ChangedEntity::Field(id)) => *id,
            other => panic!("no created field: {other:?}"),
        };
        assert_eq!(inverse(&done), Command::DeleteField { field: estimate });
        assert_eq!(
            undone.inverse,
            Some(Command::RestoreField { field: estimate })
        );
        run(&mut f.core, Command::RestoreField { field: estimate });

        // RenameField -> RenameField with the old name; SetFieldRequired -> the old flag.
        let rename = |name: &str| Command::RenameField {
            field: pick,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename("Choice"),
            rename("Pick"),
            Some(rename("Choice")),
        );
        let required = |required| Command::SetFieldRequired {
            field: note,
            required,
        };
        undone_by(
            &mut f.core,
            required(true),
            required(false),
            Some(required(true)),
        );
        let same = run(&mut f.core, required(false));
        assert_eq!((same.change, same.inverse), (None, None));

        // AddFieldOption -> DeleteFieldOption of the new option, which cannot be redone.
        let add = Command::AddFieldOption {
            field: pick,
            name: "C".to_owned(),
            after: None,
        };
        let before = export(&f.core);
        let (done, undone) = undo(&mut f.core, add);
        let option = created_option(&done);
        assert_eq!(
            inverse(&done),
            Command::DeleteFieldOption {
                field: pick,
                option
            }
        );
        assert_eq!(undone.inverse, None);
        // The option stays as a deleted one; nothing else of the field differs.
        let held = fields_of(&f.core)
            .into_iter()
            .find(|field| field.id == pick)
            .unwrap();
        assert!(held.option(option).is_some_and(|option| !option.is_live()));
        assert_ne!(before, export(&f.core));

        // RenameFieldOption -> RenameFieldOption with the old name.
        let (a, b) = (option_of(&f.core, pick, "A"), option_of(&f.core, pick, "B"));
        let rename_option = |name: &str| Command::RenameFieldOption {
            field: pick,
            option: a,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename_option("Alpha"),
            rename_option("A"),
            Some(rename_option("Alpha")),
        );
        // ReorderFieldOption -> ReorderFieldOption between the live options right below and above.
        let reorder = |option, between| Command::ReorderFieldOption {
            field: pick,
            option,
            between,
        };
        undone_by(
            &mut f.core,
            reorder(a, (Some(b), None)),
            reorder(a, (None, Some(b))),
            // The redo has none: `A` was then the last live option, with a deleted one after it.
            None,
        );
        // The option added and undone above is deleted and sits after `B`, so the last live
        // option has no inverse: where it would go back depends on the rank values.
        let last = run(&mut f.core, reorder(b, (None, Some(a))));
        assert!(last.change.is_some());
        assert_eq!(last.inverse, None);

        // DeleteField <-> RestoreField.
        undone_by(
            &mut f.core,
            Command::DeleteField { field: note },
            Command::RestoreField { field: note },
            Some(Command::DeleteField { field: note }),
        );
        run(&mut f.core, Command::DeleteField { field: note });
        undone_by(
            &mut f.core,
            Command::RestoreField { field: note },
            Command::DeleteField { field: note },
            Some(Command::RestoreField { field: note }),
        );
        run(&mut f.core, Command::RestoreField { field: note });

        // EnableFieldForProject <-> DisableFieldForProject.
        let enable = |field| Command::EnableFieldForProject {
            field,
            project: f.alpha,
        };
        let disable = |field| Command::DisableFieldForProject {
            field,
            project: f.alpha,
        };
        undone_by(
            &mut f.core,
            enable(estimate),
            disable(estimate),
            Some(enable(estimate)),
        );
        run(&mut f.core, enable(estimate));
        let same = run(&mut f.core, enable(estimate));
        assert_eq!((same.change, same.inverse), (None, None));
        // The field is the last of the project's list, where enabling puts it back.
        undone_by(
            &mut f.core,
            disable(estimate),
            enable(estimate),
            Some(disable(estimate)),
        );
        // A field in the middle of the list would come back at the end: no inverse.
        let middle = run(&mut f.core, disable(note));
        assert!(middle.change.is_some());
        assert_eq!(middle.inverse, None);
        let same = run(&mut f.core, disable(note));
        assert_eq!((same.change, same.inverse), (None, None));
    }

    /// The dependencies of the fixture's project as the pairs `(from, to)` they list, and how
    /// many rows the document holds in all, deleted ones included.
    fn dependencies_of(f: &Fixture) -> (Vec<(NodeId, NodeId)>, usize) {
        let ask = |include_deleted| match f
            .core
            .query(&Query::ListDependencies {
                project: f.alpha,
                include_deleted,
            })
            .unwrap()
        {
            QueryResult::Dependencies(found) => found.dependencies,
            other => panic!("not dependencies: {other:?}"),
        };
        let live = ask(false)
            .iter()
            .map(|row| (row.dependency.from, row.dependency.to))
            .collect();
        (live, ask(true).len())
    }

    #[test]
    fn the_inverse_of_each_dependency_command_is_the_command_that_puts_back_what_it_changed() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let add = |from, to| Command::AddDependency { from, to };
        let remove = |from, to| Command::RemoveDependency { from, to };

        // AddDependency -> RemoveDependency of the pair, whose redo is AddDependency. The row the
        // addition wrote is not removed from the document: it is deleted.
        let (done, undone) = undo(&mut f.core, add(t1, t2));
        assert_eq!(inverse(&done), remove(t1, t2));
        assert_eq!(undone.inverse, Some(add(t1, t2)));
        assert_eq!(dependencies_of(&f), (vec![], 1));
        // The redo writes a new row, and the pair is listed again.
        let redone = run(&mut f.core, add(t1, t2));
        assert_eq!(inverse(&redone), remove(t1, t2));
        assert_eq!(dependencies_of(&f), (vec![(t1, t2)], 2));

        // RemoveDependency -> AddDependency of the pair, whose redo is RemoveDependency.
        let (done, undone) = undo(&mut f.core, remove(t1, t2));
        assert_eq!(inverse(&done), add(t1, t2));
        assert_eq!(undone.inverse, Some(remove(t1, t2)));
        assert_eq!(dependencies_of(&f), (vec![(t1, t2)], 3));

        // A removal that changes nothing has no inverse.
        let nothing = run(&mut f.core, remove(t2, t3));
        assert_eq!((nothing.change, nothing.inverse), (None, None));

        // A batch is undone by the inverses in the opposite order.
        let both = batch(vec![add(t2, t3), remove(t1, t2)]);
        let (done, _) = undo(&mut f.core, both);
        assert_eq!(
            inverse(&done),
            batch(vec![add(t1, t2), remove(t2, t3)]),
            "the inverse of the removal is read from the state the addition before it left"
        );
        assert_eq!(dependencies_of(&f).0, [(t1, t2)]);

        // A removal has no inverse when adding the pair back would be refused in the state the
        // removal leaves: an end that is deleted.
        run(&mut f.core, Command::DeleteItem { id: t2 });
        let removed = run(&mut f.core, remove(t1, t2));
        assert!(removed.change.is_some());
        assert_eq!(removed.inverse, None);
    }

    #[test]
    fn a_batch_of_dependencies_is_undone_for_the_pairs_that_are_still_there_and_redone_for_those() {
        let mut f = fixture();
        let [t1, t2, t3] = f.tasks;
        let add = |from, to| Command::AddDependency { from, to };
        let done = run(
            &mut f.core,
            Command::Batch {
                commands: vec![add(t1, t2), add(t2, t3)],
            },
        );
        run(&mut f.core, Command::RemoveDependency { from: t1, to: t2 });
        // The batch's inverse removes both pairs: the first has no live row any more, and
        // removing what is not there is not an error.
        let undone = run(&mut f.core, inverse(&done));
        assert!(undone.change.is_some());
        assert_eq!(dependencies_of(&f).0, []);
        // The redo adds the pair the undo removed.
        run(&mut f.core, inverse(&undone));
        assert_eq!(dependencies_of(&f).0, [(t2, t3)]);
    }

    #[test]
    fn the_inverse_of_each_view_command_is_the_command_that_puts_back_what_it_changed() {
        let mut f = fixture();

        // CreateView -> DeleteView, whose redo is RestoreView.
        let (done, undone) = undo(&mut f.core, new_view("First"));
        let first = created_view(&done);
        assert_eq!(inverse(&done), Command::DeleteView { id: first });
        assert_eq!(undone.inverse, Some(Command::RestoreView { id: first }));
        run(&mut f.core, Command::RestoreView { id: first });
        let second = created_view(&run(&mut f.core, new_view("Second")));
        let third = created_view(&run(&mut f.core, new_view("Third")));

        // RenameView -> RenameView with the old name.
        let rename = |name: &str| Command::RenameView {
            id: first,
            name: name.to_owned(),
        };
        undone_by(
            &mut f.core,
            rename("Renamed"),
            rename("First"),
            Some(rename("Renamed")),
        );
        let same = run(&mut f.core, rename("First"));
        assert_eq!((same.change, same.inverse), (None, None));

        // UpdateView -> UpdateView that sets back each part that changed, and only those.
        undone_by(
            &mut f.core,
            update_view(
                first,
                Patch::Set(high_priority()),
                Patch::Set(GroupKey::Status),
            ),
            update_view(first, Patch::Set(Filter::default()), Patch::Clear),
            Some(update_view(
                first,
                Patch::Set(high_priority()),
                Patch::Set(GroupKey::Status),
            )),
        );
        run(
            &mut f.core,
            update_view(
                first,
                Patch::Set(high_priority()),
                Patch::Set(GroupKey::Status),
            ),
        );
        undone_by(
            &mut f.core,
            update_view(first, Patch::Clear, Patch::Clear),
            update_view(
                first,
                Patch::Set(high_priority()),
                Patch::Set(GroupKey::Status),
            ),
            Some(update_view(
                first,
                Patch::Set(Filter::default()),
                Patch::Clear,
            )),
        );
        // A part that is set to what it holds is not part of the inverse, so it does not
        // overwrite a later edit of it.
        undone_by(
            &mut f.core,
            update_view(
                first,
                Patch::Set(high_priority()),
                Patch::Set(GroupKey::Priority),
            ),
            update_view(first, Patch::Keep, Patch::Set(GroupKey::Status)),
            Some(update_view(
                first,
                Patch::Keep,
                Patch::Set(GroupKey::Priority),
            )),
        );
        let sorted = Command::UpdateView {
            id: first,
            filter: Patch::Keep,
            sort: Patch::Set(vec![SortSpec {
                key: SortKey::Title,
                direction: Direction::Ascending,
            }]),
            group_by: Patch::Keep,
            columns: Patch::Set(vec![ColumnKey::Title]),
        };
        let (done, _) = undo(&mut f.core, sorted);
        assert_eq!(
            inverse(&done),
            Command::UpdateView {
                id: first,
                filter: Patch::Keep,
                sort: Patch::Set(Vec::new()),
                group_by: Patch::Keep,
                columns: Patch::Set(Vec::new()),
            }
        );
        let same = run(&mut f.core, update_view(first, Patch::Keep, Patch::Keep));
        assert_eq!((same.change, same.inverse), (None, None));

        // ReorderView -> ReorderView between the live views right below and above it.
        let reorder = |id, between| Command::ReorderView { id, between };
        undone_by(
            &mut f.core,
            reorder(third, (None, Some(first))),
            reorder(third, (Some(second), None)),
            Some(reorder(third, (None, Some(first)))),
        );
        undone_by(
            &mut f.core,
            reorder(first, (Some(third), None)),
            reorder(first, (None, Some(second))),
            Some(reorder(first, (Some(third), None))),
        );
        let same = run(&mut f.core, reorder(second, (Some(first), Some(third))));
        assert_eq!((same.change, same.inverse), (None, None));

        // DeleteView <-> RestoreView.
        undone_by(
            &mut f.core,
            Command::DeleteView { id: second },
            Command::RestoreView { id: second },
            Some(Command::DeleteView { id: second }),
        );
        run(&mut f.core, Command::DeleteView { id: second });
        undone_by(
            &mut f.core,
            Command::RestoreView { id: second },
            Command::DeleteView { id: second },
            Some(Command::RestoreView { id: second }),
        );
    }

    #[test]
    fn the_commands_that_cannot_be_undone_return_no_inverse_and_say_why() {
        let mut f = fixture();
        let flow = f.workflow().id;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let other = run(
            &mut f.core,
            Command::CreateWorkflow {
                name: "Other".to_owned(),
                statuses: vec![
                    NewStatus {
                        name: "Open".to_owned(),
                        category: StatusCategory::Todo,
                        color: "gray".to_owned(),
                    },
                    NewStatus {
                        name: "Closed".to_owned(),
                        category: StatusCategory::Done,
                        color: "green".to_owned(),
                    },
                ],
            },
        );
        assert!(other.change.is_some());
        assert_eq!(other.inverse, None);
        let created = list_workflows(&f.core, false)
            .into_iter()
            .find(|workflow| workflow.name == "Other")
            .unwrap();
        let [open, shut]: [StatusId; 2] = created
            .live_statuses()
            .iter()
            .map(|status| status.id)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let mapping = BTreeMap::from([(todo, open), (doing, open), (closed, shut)]);
        let a = f.option("A").parse::<OptionId>().unwrap();
        for command in [
            Command::AddStatus {
                workflow: flow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: None,
            },
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
            Command::SetProjectWorkflow {
                project: f.alpha,
                workflow: created.id,
                mapping,
            },
            Command::SetProjectKeyPrefix {
                project: f.alpha,
                key_prefix: "OTHER".to_owned(),
            },
            Command::ChangeFieldType {
                field: f.note,
                new_type: FieldType::Url,
            },
            Command::DeleteFieldOption {
                field: f.pick,
                option: a,
            },
        ] {
            let reason = command.without_inverse();
            assert!(
                reason.is_some_and(|reason| !reason.is_empty()),
                "{command:?}"
            );
            let name = command.name();
            let done = run(&mut f.core, command);
            assert!(done.change.is_some(), "{name} changed nothing");
            assert_eq!(done.inverse, None, "{name} has an inverse");
        }
        // The one that can change nothing needs none either.
        let same = run(
            &mut f.core,
            Command::ChangeFieldType {
                field: f.note,
                new_type: FieldType::Url,
            },
        );
        assert_eq!((same.change, same.inverse), (None, None));

        // A batch that holds one has none, but its members that have are not affected.
        let held = run(&mut f.core, retitle(f.tasks[0], "Held"));
        assert!(held.inverse.is_some());
        let mixed = run(
            &mut f.core,
            batch(vec![
                retitle(f.tasks[0], "Mixed"),
                Command::AddStatus {
                    workflow: flow,
                    name: "Another".to_owned(),
                    category: StatusCategory::InProgress,
                    color: "blue".to_owned(),
                    after: None,
                },
            ]),
        );
        assert!(mixed.change.is_some());
        assert_eq!(mixed.inverse, None);
    }

    // ---- batches of the other families ---------------------------------------------------------

    /// What a batch of `commands` creates in a fresh fixture: a batch that starts with the same
    /// commands creates the same IDs, as for items.
    fn predicted(commands: &[Command]) -> Vec<ChangedEntity> {
        let mut fresh = fixture();
        run(&mut fresh.core, batch(commands.to_vec())).created
    }

    #[test]
    fn a_batch_that_creates_an_entity_and_changes_it_is_undone_by_deleting_it() {
        // A person.
        let claude = Command::CreatePerson {
            kind: PersonKind::Agent,
            display_name: "Claude".to_owned(),
            email: None,
        };
        let ChangedEntity::Person(new) = predicted(std::slice::from_ref(&claude))[0] else {
            panic!("no person")
        };
        let update = |name: &str, email: Option<&str>| Command::UpdatePerson {
            id: new,
            display_name: name.to_owned(),
            email: email.map(str::to_owned),
        };
        let mut f = fixture();
        let (done, _) = undo(
            &mut f.core,
            batch(vec![
                claude,
                update("Claude 2", Some("c@example.com")),
                update("Claude 3", None),
            ]),
        );
        assert_eq!(created_person(&done), new);
        assert_eq!(
            inverse(&done),
            batch(vec![
                update("Claude 2", Some("c@example.com")),
                update("Claude", None),
                Command::DeletePerson { id: new },
            ])
        );

        // A project, with an item created in it and a rename of it before and after.
        let beta = create_project("Beta", "BETA");
        let ChangedEntity::Project(new) = predicted(std::slice::from_ref(&beta))[0] else {
            panic!("no project")
        };
        let rename = |name: &str| Command::RenameProject {
            id: new,
            name: name.to_owned(),
        };
        let mut f = fixture();
        let (done, undone) = undo(
            &mut f.core,
            batch(vec![
                beta,
                rename("Beta 2"),
                create_item(NodeKind::Task, new, "Made"),
                rename("Beta 3"),
            ]),
        );
        assert_eq!(created_project(&done), new);
        let made = done
            .created
            .iter()
            .find_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            })
            .expect("a created item");
        assert_eq!(
            inverse(&done),
            batch(vec![
                rename("Beta 2"),
                Command::DeleteItem { id: made },
                rename("Beta"),
                Command::DeleteProject { id: new },
            ])
        );
        // The redo brings the project and its item back as the batch left them.
        run(&mut f.core, inverse(&undone));
        assert_eq!(item(&f.core, made).title, "Made");
        assert_eq!(
            crate::common::project(&f.core, new)
                .map(|project| (project.title.clone(), project.is_live())),
            Some(("Beta 3".to_owned(), true))
        );

        // A field, with an option added, a rename, a flag and the project it is enabled for.
        let size = new_field("Size", FieldType::SingleSelect, &["S"]);
        let ChangedEntity::Field(new) = predicted(std::slice::from_ref(&size))[0] else {
            panic!("no field")
        };
        let mut f = fixture();
        let alpha = f.alpha;
        let commands = vec![
            size,
            Command::AddFieldOption {
                field: new,
                name: "M".to_owned(),
                after: None,
            },
            Command::RenameField {
                field: new,
                name: "Sizes".to_owned(),
            },
            Command::EnableFieldForProject {
                field: new,
                project: alpha,
            },
            Command::SetFieldRequired {
                field: new,
                required: true,
            },
        ];
        let (done, undone) = undo(&mut f.core, batch(commands));
        let medium = created_option(&done);
        assert_eq!(
            inverse(&done),
            batch(vec![
                Command::SetFieldRequired {
                    field: new,
                    required: false,
                },
                Command::DisableFieldForProject {
                    field: new,
                    project: alpha,
                },
                Command::RenameField {
                    field: new,
                    name: "Size".to_owned(),
                },
                Command::DeleteFieldOption {
                    field: new,
                    option: medium,
                },
                Command::DeleteField { field: new },
            ])
        );
        // The undo holds the deletion of an option, which returns no inverse, so it has no redo.
        assert_eq!(undone.inverse, None);

        // Two views, one of them renamed, updated twice, and the other put before it.
        let created = predicted(&[new_view("A"), new_view("B")]);
        let (ChangedEntity::View(a), ChangedEntity::View(b)) = (created[0], created[1]) else {
            panic!("no views")
        };
        let mut f = fixture();
        let (done, _) = undo(
            &mut f.core,
            batch(vec![
                new_view("A"),
                new_view("B"),
                Command::RenameView {
                    id: a,
                    name: "A 2".to_owned(),
                },
                update_view(a, Patch::Set(high_priority()), Patch::Set(GroupKey::Status)),
                update_view(a, Patch::Clear, Patch::Keep),
                Command::ReorderView {
                    id: b,
                    between: (None, Some(a)),
                },
            ]),
        );
        assert_eq!(created_view(&done), a);
        assert_eq!(
            inverse(&done),
            batch(vec![
                Command::ReorderView {
                    id: b,
                    between: (Some(a), None),
                },
                update_view(a, Patch::Set(high_priority()), Patch::Keep),
                update_view(a, Patch::Set(Filter::default()), Patch::Clear),
                Command::RenameView {
                    id: a,
                    name: "A".to_owned(),
                },
                Command::DeleteView { id: b },
                Command::DeleteView { id: a },
            ])
        );
    }

    #[test]
    fn a_batch_that_changes_a_part_twice_is_undone_to_the_first_value_last_in_every_family() {
        let mut f = fixture();
        let flow = f.workflow().id;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let named = workspace_name(&f.core);
        let first = created_view(&run(&mut f.core, new_view("V1")));
        let second = created_view(&run(&mut f.core, new_view("V2")));
        let (pick, note, bob, alpha) = (f.pick, f.note, f.bob, f.alpha);
        let (a, b) = (option_of(&f.core, pick, "A"), option_of(&f.core, pick, "B"));
        let extra = created_field(&run(&mut f.core, new_field("Extra", FieldType::Text, &[])));

        let person = |name: &str| Command::UpdatePerson {
            id: bob,
            display_name: name.to_owned(),
            email: None,
        };
        let project = |name: &str| Command::RenameProject {
            id: alpha,
            name: name.to_owned(),
        };
        let workflow = |name: &str| Command::RenameWorkflow {
            id: flow,
            name: name.to_owned(),
        };
        let status = |name: &str| Command::RenameStatus {
            status: doing,
            name: name.to_owned(),
        };
        let category = |category| Command::SetStatusCategory {
            status: doing,
            category,
        };
        let allow = |transitions| Command::SetTransitions {
            workflow: flow,
            transitions,
        };
        let reorder_status = |status, between| Command::ReorderStatus { status, between };
        let field = |name: &str| Command::RenameField {
            field: pick,
            name: name.to_owned(),
        };
        let required = |required| Command::SetFieldRequired {
            field: note,
            required,
        };
        let option = |name: &str| Command::RenameFieldOption {
            field: pick,
            option: a,
            name: name.to_owned(),
        };
        let reorder_option = |option, between| Command::ReorderFieldOption {
            field: pick,
            option,
            between,
        };
        let view = |name: &str| Command::RenameView {
            id: first,
            name: name.to_owned(),
        };
        let reorder_view = |id, between| Command::ReorderView { id, between };
        let enable = Command::EnableFieldForProject {
            field: extra,
            project: alpha,
        };
        let disable = Command::DisableFieldForProject {
            field: extra,
            project: alpha,
        };

        // Each batch and what undoes it: the commands in the opposite order, each putting back
        // what the command before it in the batch left.
        let cases: Vec<(Vec<Command>, Vec<Command>)> = vec![
            (
                vec![rename_workspace("One"), rename_workspace("Two")],
                vec![rename_workspace("One"), rename_workspace(&named)],
            ),
            (
                vec![person("B1"), person("B2")],
                vec![person("B1"), person("Bob")],
            ),
            (
                vec![project("P1"), project("P2")],
                vec![project("P1"), project("Alpha")],
            ),
            (
                vec![workflow("W1"), workflow("W2")],
                vec![workflow("W1"), workflow("Default")],
            ),
            (
                vec![status("S1"), status("S2")],
                vec![status("S1"), status("In progress")],
            ),
            (
                vec![
                    category(StatusCategory::Todo),
                    category(StatusCategory::Done),
                ],
                vec![
                    category(StatusCategory::Todo),
                    category(StatusCategory::InProgress),
                ],
            ),
            (
                vec![
                    allow(Some(vec![(todo, doing)])),
                    allow(Some(vec![(doing, closed)])),
                ],
                vec![allow(Some(vec![(todo, doing)])), allow(None)],
            ),
            (
                vec![
                    reorder_status(closed, (None, Some(todo))),
                    reorder_status(doing, (None, Some(closed))),
                ],
                vec![
                    reorder_status(doing, (Some(todo), None)),
                    reorder_status(closed, (Some(doing), None)),
                ],
            ),
            (
                vec![field("F1"), field("F2")],
                vec![field("F1"), field("Pick")],
            ),
            (
                vec![required(true), required(false), required(true)],
                vec![required(false), required(true), required(false)],
            ),
            (
                vec![option("O1"), option("O2")],
                vec![option("O1"), option("A")],
            ),
            (
                vec![
                    reorder_option(b, (None, Some(a))),
                    reorder_option(a, (None, Some(b))),
                ],
                vec![
                    reorder_option(a, (Some(b), None)),
                    reorder_option(b, (Some(a), None)),
                ],
            ),
            (
                vec![enable.clone(), disable.clone(), enable.clone()],
                vec![disable.clone(), enable, disable],
            ),
            (vec![view("N1"), view("N2")], vec![view("N1"), view("V1")]),
            (
                vec![
                    update_view(first, Patch::Set(high_priority()), Patch::Keep),
                    update_view(
                        first,
                        Patch::Set(Filter::default()),
                        Patch::Set(GroupKey::Status),
                    ),
                ],
                vec![
                    update_view(first, Patch::Set(high_priority()), Patch::Clear),
                    update_view(first, Patch::Set(Filter::default()), Patch::Keep),
                ],
            ),
            (
                vec![
                    reorder_view(second, (None, Some(first))),
                    reorder_view(first, (None, Some(second))),
                ],
                vec![
                    reorder_view(first, (Some(second), None)),
                    reorder_view(second, (Some(first), None)),
                ],
            ),
            (
                vec![
                    Command::DeletePerson { id: bob },
                    Command::RestorePerson { id: bob },
                    Command::DeletePerson { id: bob },
                ],
                vec![
                    Command::RestorePerson { id: bob },
                    Command::DeletePerson { id: bob },
                    Command::RestorePerson { id: bob },
                ],
            ),
            (
                vec![
                    Command::DeleteView { id: second },
                    Command::RestoreView { id: second },
                ],
                vec![
                    Command::DeleteView { id: second },
                    Command::RestoreView { id: second },
                ],
            ),
        ];
        for (commands, undoing) in cases {
            let name = commands[0].name();
            let (done, _) = undo(&mut f.core, batch(commands));
            assert_eq!(inverse(&done), batch(undoing), "{name}");
        }
    }

    #[test]
    fn a_batch_of_several_families_is_undone_and_one_that_holds_a_command_with_no_inverse_is_not() {
        let mut f = fixture();
        let flow = f.workflow().id;
        let t1 = f.tasks[0];
        let view = created_view(&run(&mut f.core, new_view("V")));
        let commands = vec![
            retitle(t1, "Mixed"),
            Command::RenameView {
                id: view,
                name: "Renamed".to_owned(),
            },
            Command::RenameField {
                field: f.pick,
                name: "Choice".to_owned(),
            },
            Command::RenameProject {
                id: f.alpha,
                name: "Renamed".to_owned(),
            },
            create_person(PersonKind::Agent, "Claude"),
            // A command that changes nothing needs no inverse and does not spoil the batch's.
            Command::RenameWorkflow {
                id: flow,
                name: "Default".to_owned(),
            },
            Command::RenameWorkflow {
                id: flow,
                name: "Flow".to_owned(),
            },
        ];
        let (done, _) = undo(&mut f.core, batch(commands));
        let Some(Command::Batch { commands: undoing }) = &done.inverse else {
            panic!("not a batch: {:?}", done.inverse);
        };
        assert_eq!(undoing.len(), 6);

        let with_listed = run(
            &mut f.core,
            batch(vec![
                Command::RenameView {
                    id: view,
                    name: "Again".to_owned(),
                },
                Command::CreateWorkflow {
                    name: "Other".to_owned(),
                    statuses: vec![
                        NewStatus {
                            name: "Open".to_owned(),
                            category: StatusCategory::Todo,
                            color: "gray".to_owned(),
                        },
                        NewStatus {
                            name: "Closed".to_owned(),
                            category: StatusCategory::Done,
                            color: "green".to_owned(),
                        },
                    ],
                },
            ]),
        );
        assert!(with_listed.change.is_some());
        assert_eq!(with_listed.inverse, None);
    }

    // ---- states with no inverse --------------------------------------------------------------

    #[test]
    fn a_reorder_of_an_entry_whose_rank_another_entry_holds_has_no_inverse() {
        // A status.
        let mut f = fixture();
        let flow = f.workflow().id;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();
        plant(&mut f, |doc| {
            let mut workflow = doc.get_workflow(flow).unwrap().unwrap();
            let shared = workflow.status(doing).unwrap().rank.clone();
            workflow
                .statuses
                .iter_mut()
                .find(|status| status.id == closed)
                .unwrap()
                .rank = shared;
            doc.put_workflow(&workflow).unwrap();
        });
        let moved = run(
            &mut f.core,
            Command::ReorderStatus {
                status: closed,
                between: (None, Some(todo)),
            },
        );
        assert!(moved.change.is_some());
        assert_eq!(moved.inverse, None);

        // An option.
        let mut f = fixture();
        let field = f.pick;
        let (a, b) = (
            option_of(&f.core, field, "A"),
            option_of(&f.core, field, "B"),
        );
        plant(&mut f, |doc| {
            let mut held = doc.get_field(field).unwrap().unwrap();
            let shared = held.option(a).unwrap().rank.clone();
            held.options
                .iter_mut()
                .find(|option| option.id == b)
                .unwrap()
                .rank = shared;
            doc.put_field(&held).unwrap();
        });
        let moved = run(
            &mut f.core,
            Command::ReorderFieldOption {
                field,
                option: b,
                between: (None, Some(a)),
            },
        );
        assert!(moved.change.is_some());
        assert_eq!(moved.inverse, None);

        // A view.
        let mut f = fixture();
        let first = created_view(&run(&mut f.core, new_view("First")));
        let second = created_view(&run(&mut f.core, new_view("Second")));
        plant(&mut f, |doc| {
            let mut held = doc.get_view(second).unwrap().unwrap();
            held.rank = doc.get_view(first).unwrap().unwrap().rank;
            doc.put_view(&held).unwrap();
        });
        let moved = run(
            &mut f.core,
            Command::ReorderView {
                id: second,
                between: (None, Some(first)),
            },
        );
        assert!(moved.change.is_some());
        assert_eq!(moved.inverse, None);
    }

    /// The first four of a list, the second and the third deleted: moving the fourth to the front
    /// would be undone by putting it right after the first, which sorts it before the deleted
    /// third where it sorted after it. With nothing deleted the same move has an inverse.
    #[test]
    fn a_reorder_that_the_old_neighbours_would_put_on_the_other_side_of_a_deleted_entry_has_no_inverse()
     {
        // Statuses A (todo), B, C and D (done) of a workflow of their own.
        let four_statuses = |f: &mut Fixture| -> [StatusId; 4] {
            run(
                &mut f.core,
                Command::CreateWorkflow {
                    name: "Four".to_owned(),
                    statuses: ["A", "B", "C", "D"]
                        .iter()
                        .enumerate()
                        .map(|(at, name)| NewStatus {
                            name: (*name).to_owned(),
                            category: match at {
                                0 => StatusCategory::Todo,
                                3 => StatusCategory::Done,
                                _ => StatusCategory::InProgress,
                            },
                            color: "gray".to_owned(),
                        })
                        .collect(),
                },
            );
            let found = list_workflows(&f.core, false)
                .into_iter()
                .find(|workflow| workflow.name == "Four")
                .unwrap();
            found
                .live_statuses()
                .iter()
                .map(|status| status.id)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        };
        let mut kept = fixture();
        let [a, _, c, d] = four_statuses(&mut kept);
        let done = run(
            &mut kept.core,
            Command::ReorderStatus {
                status: d,
                between: (None, Some(a)),
            },
        );
        assert_eq!(
            done.inverse,
            Some(Command::ReorderStatus {
                status: d,
                between: (Some(c), None),
            })
        );
        let mut f = fixture();
        let [a, b, c, d] = four_statuses(&mut f);
        for status in [b, c] {
            run(
                &mut f.core,
                Command::DeleteStatus {
                    status,
                    move_items_to: a,
                },
            );
        }
        let done = run(
            &mut f.core,
            Command::ReorderStatus {
                status: d,
                between: (None, Some(a)),
            },
        );
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);

        // Options A, B, C and D of a field.
        let four_options = |f: &mut Fixture| {
            let field = created_field(&run(
                &mut f.core,
                new_field("Four", FieldType::SingleSelect, &["A", "B", "C", "D"]),
            ));
            let [a, b, c, d] = ["A", "B", "C", "D"].map(|name| option_of(&f.core, field, name));
            (field, [a, b, c, d])
        };
        let mut kept = fixture();
        let (field, [a, _, c, d]) = four_options(&mut kept);
        let done = run(
            &mut kept.core,
            Command::ReorderFieldOption {
                field,
                option: d,
                between: (None, Some(a)),
            },
        );
        assert_eq!(
            done.inverse,
            Some(Command::ReorderFieldOption {
                field,
                option: d,
                between: (Some(c), None),
            })
        );
        let mut f = fixture();
        let (field, [a, b, c, d]) = four_options(&mut f);
        for option in [b, c] {
            run(&mut f.core, Command::DeleteFieldOption { field, option });
        }
        let done = run(
            &mut f.core,
            Command::ReorderFieldOption {
                field,
                option: d,
                between: (None, Some(a)),
            },
        );
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);

        // Views A, B, C and D.
        let four_views = |f: &mut Fixture| {
            ["A", "B", "C", "D"].map(|name| created_view(&run(&mut f.core, new_view(name))))
        };
        let mut kept = fixture();
        let [a, _, c, d] = four_views(&mut kept);
        let done = run(
            &mut kept.core,
            Command::ReorderView {
                id: d,
                between: (None, Some(a)),
            },
        );
        assert_eq!(
            done.inverse,
            Some(Command::ReorderView {
                id: d,
                between: (Some(c), None),
            })
        );
        let mut f = fixture();
        let [a, b, c, d] = four_views(&mut f);
        for id in [b, c] {
            run(&mut f.core, Command::DeleteView { id });
        }
        let done = run(
            &mut f.core,
            Command::ReorderView {
                id: d,
                between: (None, Some(a)),
            },
        );
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
    }

    // ---- reorders in lists with deleted entries ----------------------------------------------

    type Reorder<I> = Box<dyn Fn(I, (Option<I>, Option<I>)) -> Command>;
    type Order<I> = Box<dyn Fn(&Core) -> Vec<I>>;

    /// A list of seven entries, `0` to `6` in order, that a reorder moves in: the statuses of a
    /// workflow, the options of a field or the views of the workspace.
    struct List<I> {
        f: Fixture,
        ids: Vec<I>,
        delete: Box<dyn Fn(I) -> Command>,
        reorder: Reorder<I>,
        /// Every entry of the list, deleted ones included, in the order the readers give them.
        order: Order<I>,
    }

    fn status_list() -> List<StatusId> {
        let mut f = fixture();
        run(
            &mut f.core,
            Command::CreateWorkflow {
                name: "Seven".to_owned(),
                statuses: (0..7)
                    .map(|at| NewStatus {
                        name: format!("S{at}"),
                        category: match at {
                            0 | 1 => StatusCategory::Todo,
                            5 | 6 => StatusCategory::Done,
                            _ => StatusCategory::InProgress,
                        },
                        color: "gray".to_owned(),
                    })
                    .collect(),
            },
        );
        let seven = |core: &Core| {
            list_workflows(core, true)
                .into_iter()
                .find(|workflow| workflow.name == "Seven")
                .unwrap()
        };
        let ids: Vec<StatusId> = seven(&f.core)
            .live_statuses()
            .iter()
            .map(|status| status.id)
            .collect();
        let keep = ids[1];
        List {
            f,
            ids,
            delete: Box::new(move |status| Command::DeleteStatus {
                status,
                move_items_to: keep,
            }),
            reorder: Box::new(|status, between| Command::ReorderStatus { status, between }),
            order: Box::new(move |core| {
                let mut all = seven(core).statuses;
                all.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                all.iter().map(|status| status.id).collect()
            }),
        }
    }

    fn option_list() -> List<OptionId> {
        let mut f = fixture();
        let names: Vec<String> = (0..7).map(|at| format!("O{at}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let field = created_field(&run(
            &mut f.core,
            new_field("Seven", FieldType::SingleSelect, &names),
        ));
        let ids: Vec<OptionId> = names
            .iter()
            .map(|name| option_of(&f.core, field, name))
            .collect();
        List {
            f,
            ids,
            delete: Box::new(move |option| Command::DeleteFieldOption { field, option }),
            reorder: Box::new(move |option, between| Command::ReorderFieldOption {
                field,
                option,
                between,
            }),
            order: Box::new(move |core| {
                let mut all = fields_of(core)
                    .into_iter()
                    .find(|found| found.id == field)
                    .unwrap()
                    .options;
                all.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                all.iter().map(|option| option.id).collect()
            }),
        }
    }

    fn view_list() -> List<ViewId> {
        let mut f = fixture();
        let ids: Vec<ViewId> = (0..7)
            .map(|at| created_view(&run(&mut f.core, new_view(&format!("V{at}")))))
            .collect();
        List {
            f,
            ids,
            delete: Box::new(|id| Command::DeleteView { id }),
            reorder: Box::new(|id, between| Command::ReorderView { id, between }),
            order: Box::new(|core| {
                let mut all = views_of(core);
                all.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                all.iter().map(|view| view.id).collect()
            }),
        }
    }

    /// The entries deleted, two reorders (the entry, then the entries it goes between, by
    /// position), and whether the inverses are returned.
    type Between = (Option<usize>, Option<usize>);
    type Reorders = [(usize, Between); 2];

    /// Each case moves two entries behind the fifth; the inverse of the second runs first, and
    /// gives its entry another rank value than it had, in the same place.
    const REORDER_CASES: [(&str, &[usize], Reorders, bool); 4] = [
        // Deleted entries sit between the neighbours of both: the old places depend on rank
        // values, so there is no inverse.
        (
            "deleted entries in the gaps",
            &[0, 3, 6],
            [(2, (Some(5), None)), (1, (Some(5), None))],
            false,
        ),
        // The deleted entry is after every entry the reorders name and in none of the gaps the
        // entries left: both have inverses, which put every entry back, deleted ones too.
        (
            "a deleted entry past the end",
            &[6],
            [(2, (Some(5), None)), (1, (Some(5), None))],
            true,
        ),
        // The entries were the last live ones, with a deleted entry after them.
        (
            "last entries with a deleted one after them",
            &[6],
            [(5, (None, Some(0))), (4, (None, Some(0)))],
            false,
        ),
        // The entries were the first live ones, with a deleted entry before them.
        (
            "first entries with a deleted one before them",
            &[0],
            [(1, (Some(5), None)), (2, (Some(5), None))],
            false,
        ),
    ];

    /// Runs the cases of `REORDER_CASES` on lists made by `make`, the two reorders as one batch or
    /// as two commands, and undoes them, the later one first: the list with its deleted entries
    /// is then in the order it was in, or a reorder returned no inverse, as the case says.
    fn check_reorders<I: Copy + PartialEq + std::fmt::Debug>(
        make: impl Fn() -> List<I>,
        batched: bool,
    ) {
        for (name, deleted, reorders, available) in REORDER_CASES {
            let mut list = make();
            for &at in deleted {
                run(&mut list.f.core, (list.delete)(list.ids[at]));
            }
            let before = (list.order)(&list.f.core);
            let commands: Vec<Command> = reorders
                .iter()
                .map(|&(entry, (lower, upper))| {
                    (list.reorder)(
                        list.ids[entry],
                        (lower.map(|at| list.ids[at]), upper.map(|at| list.ids[at])),
                    )
                })
                .collect();
            let inverses: Vec<Option<Command>> = if batched {
                let done = run(&mut list.f.core, batch(commands));
                vec![done.inverse]
            } else {
                commands
                    .into_iter()
                    .map(|command| run(&mut list.f.core, command).inverse)
                    .collect()
            };
            assert_ne!((list.order)(&list.f.core), before, "{name}: nothing moved");
            for inverse in &inverses {
                assert_eq!(inverse.is_some(), available, "{name}: {inverse:?}");
            }
            if available {
                for inverse in inverses.into_iter().rev() {
                    run(&mut list.f.core, inverse.unwrap());
                }
                assert_eq!((list.order)(&list.f.core), before, "{name}");
            }
        }
    }

    #[test]
    fn a_batch_of_two_status_reorders_is_undone_to_the_order_of_every_status_or_has_no_inverse() {
        check_reorders(status_list, true);
    }

    #[test]
    fn two_status_reorders_are_undone_one_at_a_time_to_the_order_of_every_status_or_have_no_inverse()
     {
        check_reorders(status_list, false);
    }

    #[test]
    fn a_batch_of_two_option_reorders_is_undone_to_the_order_of_every_option_or_has_no_inverse() {
        check_reorders(option_list, true);
    }

    #[test]
    fn two_option_reorders_are_undone_one_at_a_time_to_the_order_of_every_option_or_have_no_inverse()
     {
        check_reorders(option_list, false);
    }

    #[test]
    fn a_batch_of_two_view_reorders_is_undone_to_the_order_of_every_view_or_has_no_inverse() {
        check_reorders(view_list, true);
    }

    #[test]
    fn two_view_reorders_are_undone_one_at_a_time_to_the_order_of_every_view_or_have_no_inverse() {
        check_reorders(view_list, false);
    }

    #[test]
    fn a_view_reorder_has_no_inverse_while_a_row_of_the_views_cannot_be_read() {
        let mut f = fixture();
        let first = created_view(&run(&mut f.core, new_view("First")));
        let second = created_view(&run(&mut f.core, new_view("Second")));
        // Another writer left a row in `views` that holds a name and nothing else.
        let half: ViewId = SeededIdSource::new(77).next_id();
        let meta = keel_domain::CommitMeta::new(
            SeededIdSource::new(78).next_id(),
            AuthorContext::new(person(1), Client::Mcp),
            "foreign_edit",
            keel_core::Timestamp::from_millis(1_790_000_000_000),
        );
        let full = f
            .core
            .export_updates_since(&keel_core::Version::empty())
            .unwrap();
        let blob = keel_store::test_support::foreign_update(
            &full,
            0xF00D,
            keel_store::test_support::ForeignEdit::HalfView(half),
            Some(&meta.to_message()),
        )
        .unwrap();
        assert!(f.core.import_updates(&blob).unwrap().changed);
        // The row may be a view of this scope, with a rank in the gap, so the reorder cannot say
        // where the view was; the command itself is accepted.
        let moved = run(
            &mut f.core,
            Command::ReorderView {
                id: second,
                between: (None, Some(first)),
            },
        );
        assert!(moved.change.is_some());
        assert_eq!(moved.inverse, None);
        // The other view commands name the view they read and are not affected.
        let renamed = run(
            &mut f.core,
            Command::RenameView {
                id: first,
                name: "Renamed".to_owned(),
            },
        );
        assert_eq!(
            renamed.inverse,
            Some(Command::RenameView {
                id: first,
                name: "First".to_owned(),
            })
        );
    }

    #[test]
    fn replacing_an_allow_list_that_cannot_be_set_again_has_no_inverse() {
        // One that names a deleted status.
        let mut f = fixture();
        let flow = f.workflow().id;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let allow = |transitions| Command::SetTransitions {
            workflow: flow,
            transitions,
        };
        run(&mut f.core, allow(Some(vec![(todo, doing)])));
        run(
            &mut f.core,
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
        );
        let replaced = run(&mut f.core, allow(Some(vec![(todo, closed)])));
        assert!(replaced.change.is_some());
        assert_eq!(replaced.inverse, None);

        // One that is stored out of order, and one that lists a pair twice.
        for stored in [
            vec![(doing, closed), (todo, doing)],
            vec![(todo, doing), (todo, doing)],
        ] {
            let mut f = fixture();
            plant(&mut f, |doc| {
                let mut workflow = doc.get_workflow(flow).unwrap().unwrap();
                workflow.transitions = Some(stored.clone());
                doc.put_workflow(&workflow).unwrap();
            });
            let cleared = run(&mut f.core, allow(None));
            assert!(cleared.change.is_some());
            assert_eq!(cleared.inverse, None, "{stored:?}");
        }
    }

    // ---- refusals ------------------------------------------------------------------------------

    /// Executes `command`, which the document refuses with an error `accepts` says is the one that
    /// is meant, and checks that nothing was written: the version, the document, the history and
    /// the index are as they were, and no event was sent.
    fn refused_without_writing(
        core: &mut Core,
        command: Command,
        accepts: impl FnOnce(&ValidationError) -> bool,
    ) {
        let version = core.version().unwrap();
        let held = export(core);
        let known = command_ids(core);
        let subscription = core.subscribe();
        let named = format!("{command:?}");
        let error = refused(core, command);
        assert!(accepts(&error), "{named} was refused with {error:?}");
        assert_eq!(core.version().unwrap(), version, "the refusal wrote");
        assert_eq!(export(core), held);
        assert_eq!(command_ids(core), known, "the refusal left a history entry");
        assert_eq!(events_seen(&subscription), 0, "the refusal sent an event");
        assert!(core.index_is_current());
        assert_eq!(
            core.index_dump().unwrap(),
            Some(core.rebuilt_index_dump().unwrap())
        );
    }

    fn is_duplicate_field_name(error: &ValidationError) -> bool {
        matches!(error, ValidationError::Field(FieldError::DuplicateName(_)))
    }

    #[test]
    fn restore_field_inverse_refused_when_name_taken() {
        let mut f = fixture();
        let size = created_field(&run(&mut f.core, new_field("Size", FieldType::Number, &[])));
        let deleted = run(&mut f.core, Command::DeleteField { field: size });
        let undo = inverse(&deleted);
        assert_eq!(undo, Command::RestoreField { field: size });
        // Another live field took the name, ignoring case and surrounding spaces.
        run(&mut f.core, new_field(" size ", FieldType::Text, &[]));
        refused_without_writing(&mut f.core, undo, is_duplicate_field_name);
        assert!(
            fields_of(&f.core)
                .iter()
                .any(|field| field.id == size && !field.is_live())
        );

        // The same when the other field got the name by a rename.
        let mut f = fixture();
        let size = created_field(&run(&mut f.core, new_field("Size", FieldType::Number, &[])));
        let deleted = run(&mut f.core, Command::DeleteField { field: size });
        let other = created_field(&run(&mut f.core, new_field("Other", FieldType::Text, &[])));
        run(
            &mut f.core,
            Command::RenameField {
                field: other,
                name: "Size".to_owned(),
            },
        );
        refused_without_writing(&mut f.core, inverse(&deleted), is_duplicate_field_name);
        // Once the name is free again the same inverse is accepted.
        run(
            &mut f.core,
            Command::RenameField {
                field: other,
                name: "Other".to_owned(),
            },
        );
        run(&mut f.core, inverse(&deleted));
        assert!(
            fields_of(&f.core)
                .iter()
                .any(|field| field.id == size && field.is_live())
        );
    }

    #[test]
    fn a_rename_inverse_is_refused_when_another_live_entity_took_the_old_name() {
        // A field.
        let mut f = fixture();
        let renamed = run(
            &mut f.core,
            Command::RenameField {
                field: f.pick,
                name: "Choice".to_owned(),
            },
        );
        run(&mut f.core, new_field("Pick", FieldType::Text, &[]));
        refused_without_writing(&mut f.core, inverse(&renamed), is_duplicate_field_name);

        // A status of the workflow.
        let mut f = fixture();
        let [todo, doing, _]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let renamed = run(
            &mut f.core,
            Command::RenameStatus {
                status: doing,
                name: "Working".to_owned(),
            },
        );
        run(
            &mut f.core,
            Command::RenameStatus {
                status: todo,
                name: "In progress".to_owned(),
            },
        );
        refused_without_writing(&mut f.core, inverse(&renamed), |error| {
            matches!(
                error,
                ValidationError::Workflow(WorkflowError::DuplicateStatusName(_))
            )
        });
        assert_eq!(
            f.workflow().status(doing).map(|status| status.name.clone()),
            Some("Working".to_owned())
        );
    }

    #[test]
    fn a_deleted_project_keeps_its_key_prefix_so_the_inverse_of_a_deletion_is_never_refused_for_it()
    {
        let mut f = fixture();
        let deleted = run(&mut f.core, Command::DeleteProject { id: f.alpha });
        let restoring = inverse(&deleted);
        // The prefix stays reserved: no live project takes it in between.
        refused_without_writing(&mut f.core, create_project("Another", "ALPHA"), |error| {
            matches!(error, ValidationError::KeyPrefixTaken(_))
        });
        run(&mut f.core, restoring);
        assert!(crate::common::project(&f.core, f.alpha).is_some_and(|project| project.is_live()));

        // A project that was created and undone keeps its prefix as well, so its redo is the
        // restoration of the same project.
        let (done, undone) = undo(&mut f.core, create_project("Beta", "BETA"));
        refused_without_writing(&mut f.core, create_project("Again", "BETA"), |error| {
            matches!(error, ValidationError::KeyPrefixTaken(_))
        });
        run(&mut f.core, inverse(&undone));
        let beta = created_project(&done);
        assert!(crate::common::project(&f.core, beta).is_some_and(|project| project.is_live()));
    }

    #[test]
    fn a_name_that_is_not_unique_does_not_refuse_the_inverse_of_a_rename() {
        let mut f = fixture();
        // A view.
        let view = created_view(&run(&mut f.core, new_view("First")));
        let renamed = run(
            &mut f.core,
            Command::RenameView {
                id: view,
                name: "Renamed".to_owned(),
            },
        );
        run(&mut f.core, new_view("First"));
        run(&mut f.core, inverse(&renamed));
        assert!(
            views_of(&f.core)
                .iter()
                .any(|found| found.id == view && found.name == "First")
        );

        // A project.
        let renamed = run(
            &mut f.core,
            Command::RenameProject {
                id: f.alpha,
                name: "Renamed".to_owned(),
            },
        );
        run(&mut f.core, create_project("Alpha", "OTHER"));
        run(&mut f.core, inverse(&renamed));
        assert_eq!(
            crate::common::project(&f.core, f.alpha).map(|project| project.title),
            Some("Alpha".to_owned())
        );

        // A workflow.
        let flow = f.workflow().id;
        let renamed = run(
            &mut f.core,
            Command::RenameWorkflow {
                id: flow,
                name: "Renamed".to_owned(),
            },
        );
        run(
            &mut f.core,
            Command::CreateWorkflow {
                name: "Default".to_owned(),
                statuses: vec![
                    NewStatus {
                        name: "Open".to_owned(),
                        category: StatusCategory::Todo,
                        color: "gray".to_owned(),
                    },
                    NewStatus {
                        name: "Closed".to_owned(),
                        category: StatusCategory::Done,
                        color: "green".to_owned(),
                    },
                ],
            },
        );
        run(&mut f.core, inverse(&renamed));
        assert_eq!(f.workflow().name, "Default");

        // An option of a field.
        let a = option_of(&f.core, f.pick, "A");
        let renamed = run(
            &mut f.core,
            Command::RenameFieldOption {
                field: f.pick,
                option: a,
                name: "Renamed".to_owned(),
            },
        );
        run(
            &mut f.core,
            Command::AddFieldOption {
                field: f.pick,
                name: "A".to_owned(),
                after: None,
            },
        );
        run(&mut f.core, inverse(&renamed));
        let held = fields_of(&f.core)
            .into_iter()
            .find(|field| field.id == f.pick)
            .unwrap();
        assert_eq!(held.option(a).map(|option| option.name.as_str()), Some("A"));

        // A person.
        let renamed = run(
            &mut f.core,
            Command::UpdatePerson {
                id: f.bob,
                display_name: "Renamed".to_owned(),
                email: None,
            },
        );
        run(&mut f.core, create_person(PersonKind::Human, "Bob"));
        run(&mut f.core, inverse(&renamed));
    }

    #[test]
    fn an_inverse_that_names_an_entity_deleted_since_is_refused_and_writes_nothing() {
        let entity_deleted =
            |error: &ValidationError| matches!(error, ValidationError::EntityDeleted { .. });
        let mut f = fixture();
        let [todo, doing, _]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let view = created_view(&run(&mut f.core, new_view("View")));
        let a = option_of(&f.core, f.pick, "A");
        let extra = created_field(&run(&mut f.core, new_field("Extra", FieldType::Text, &[])));

        // Each edit, and what deletes what it edited. The project goes last: deleting it would
        // refuse the edits that name it.
        let edits = vec![
            (
                Command::UpdatePerson {
                    id: f.bob,
                    display_name: "Renamed".to_owned(),
                    email: None,
                },
                Command::DeletePerson { id: f.bob },
            ),
            (
                Command::RenameStatus {
                    status: doing,
                    name: "Working".to_owned(),
                },
                Command::DeleteStatus {
                    status: doing,
                    move_items_to: todo,
                },
            ),
            (
                Command::RenameField {
                    field: f.note,
                    name: "Memo".to_owned(),
                },
                Command::DeleteField { field: f.note },
            ),
            (
                Command::RenameFieldOption {
                    field: f.pick,
                    option: a,
                    name: "Alpha".to_owned(),
                },
                Command::DeleteFieldOption {
                    field: f.pick,
                    option: a,
                },
            ),
            (
                Command::EnableFieldForProject {
                    field: extra,
                    project: f.alpha,
                },
                Command::DeleteField { field: extra },
            ),
            (
                Command::RenameView {
                    id: view,
                    name: "Renamed".to_owned(),
                },
                Command::DeleteView { id: view },
            ),
            (
                Command::RenameProject {
                    id: f.alpha,
                    name: "Renamed".to_owned(),
                },
                Command::DeleteProject { id: f.alpha },
            ),
        ];
        for (edit, deletion) in edits {
            let undo = inverse(&run(&mut f.core, edit));
            run(&mut f.core, deletion);
            refused_without_writing(&mut f.core, undo, entity_deleted);
        }
    }

    // ---- attribution ---------------------------------------------------------------------------

    #[test]
    fn undo_is_attributed_in_every_family() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        run(&mut base, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&base, "ALPHA");
        run(&mut base, create_person(PersonKind::Human, "Bob"));
        let bob = person_id(&base, "Bob");
        let pick = created_field(&run(&mut base, new_field("Pick", FieldType::Text, &[])));
        let view = created_view(&run(&mut base, new_view("View")));
        let flow = list_workflows(&base, false).remove(0).id;
        let workspace = match base.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row.id,
            other => panic!("no workspace: {other:?}"),
        };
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

        let families = vec![
            (
                HistoryEntity::Workspace(workspace),
                rename_workspace("Renamed"),
            ),
            (
                HistoryEntity::Person(bob),
                Command::UpdatePerson {
                    id: bob,
                    display_name: "Bobby".to_owned(),
                    email: None,
                },
            ),
            (
                HistoryEntity::Node(alpha),
                Command::RenameProject {
                    id: alpha,
                    name: "Renamed".to_owned(),
                },
            ),
            (
                HistoryEntity::Workflow(flow),
                Command::RenameWorkflow {
                    id: flow,
                    name: "Renamed".to_owned(),
                },
            ),
            (
                HistoryEntity::Field(pick),
                Command::RenameField {
                    field: pick,
                    name: "Renamed".to_owned(),
                },
            ),
            (
                HistoryEntity::View(view),
                Command::RenameView {
                    id: view,
                    name: "Renamed".to_owned(),
                },
            ),
        ];
        for (entity, edit) in families {
            let name = edit.name();
            let edited = a.execute(&author(1), edit).unwrap();
            let sent = a.export_updates_since(&b.version().unwrap()).unwrap();
            b.import_updates(&sent).unwrap();
            let reverting = inverse(&edited);
            let undone = b.execute(&undoer, reverting.clone()).unwrap();
            let page = match b
                .query(&Query::History {
                    entity,
                    page: Page::default(),
                })
                .unwrap()
            {
                QueryResult::History(page) => page,
                other => panic!("not history: {other:?}"),
            };
            let entry = |id: keel_core::CommandId| {
                page.entries
                    .iter()
                    .find(|entry| entry.command_id == id)
                    .unwrap_or_else(|| panic!("{name}: no history entry for {id}"))
            };
            // The undo is a command of its own, under its own name, by the person and client that
            // ran it.
            let undo_entry = entry(undone.command_id);
            assert_eq!(undo_entry.command, reverting.name(), "{name}");
            assert_eq!(undo_entry.author, person(2), "{name}");
            assert_eq!(undo_entry.client, Client::Mcp, "{name}");
            // The command it undoes keeps its own author and client.
            let edit_entry = entry(edited.command_id);
            assert_eq!(edit_entry.command, name);
            assert_eq!(edit_entry.author, person(1), "{name}");
            assert_eq!(edit_entry.client, Client::Cli, "{name}");
            assert_ne!(undone.command_id, edited.command_id);
            assert_ne!(undone.change, edited.change);
        }
    }

    // ---- every command declares its inverse -----------------------------------------------------

    /// Stores a file and returns the command that attaches it to `node`.
    fn attachment(f: &mut Fixture, node: NodeId) -> Command {
        let path = f.tmp.path("spec.txt");
        std::fs::write(&path, b"spec").unwrap();
        let blob = f.core.store_blob(&path).unwrap();
        Command::AddAttachment {
            node,
            sha256: blob.sha256,
            file_name: blob.file_name,
            media_type: blob.media_type,
        }
    }

    /// A command of the kind `name` that changes something on a fresh fixture, after the
    /// commands it needs have run on it.
    fn representative(f: &mut Fixture, name: &str) -> Command {
        let [t1, t2, t3] = f.tasks;
        let [todo, doing, closed]: [StatusId; 3] = f.statuses().try_into().unwrap();
        let flow = f.workflow().id;
        let (alpha, bob, pick, note) = (f.alpha, f.bob, f.pick, f.note);
        let a = option_of(&f.core, pick, "A");
        let b = option_of(&f.core, pick, "B");
        let open_and_closed = || {
            vec![
                NewStatus {
                    name: "Open".to_owned(),
                    category: StatusCategory::Todo,
                    color: "gray".to_owned(),
                },
                NewStatus {
                    name: "Closed".to_owned(),
                    category: StatusCategory::Done,
                    color: "green".to_owned(),
                },
            ]
        };
        match name {
            "rename_workspace" => rename_workspace("Renamed"),
            "create_person" => create_person(PersonKind::Agent, "Claude"),
            "update_person" => Command::UpdatePerson {
                id: bob,
                display_name: "Bobby".to_owned(),
                email: None,
            },
            "delete_person" => Command::DeletePerson { id: bob },
            "restore_person" => {
                run(&mut f.core, Command::DeletePerson { id: bob });
                Command::RestorePerson { id: bob }
            }
            "create_project" => create_project("Beta", "BETA"),
            "rename_project" => Command::RenameProject {
                id: alpha,
                name: "Renamed".to_owned(),
            },
            "delete_project" => Command::DeleteProject { id: alpha },
            "restore_project" => {
                run(&mut f.core, Command::DeleteProject { id: alpha });
                Command::RestoreProject { id: alpha }
            }
            "set_project_key_prefix" => Command::SetProjectKeyPrefix {
                project: alpha,
                key_prefix: "OTHER".to_owned(),
            },
            "create_item" => create_item(NodeKind::Task, f.epic, "Created"),
            "update_item" => retitle(t1, "Retitled"),
            "set_description" => describe(t1, "text"),
            "set_status" => Command::SetStatus {
                id: t1,
                status: doing,
            },
            "set_assignees" => Command::SetAssignees {
                id: t1,
                persons: BTreeSet::from([bob]),
            },
            "move_item" => move_to(t2, f.epic, Some(t3)),
            "reorder_item" => reorder(t3, Some(f.loose), None),
            "delete_item" => Command::DeleteItem { id: t1 },
            "restore_item" => {
                run(&mut f.core, Command::DeleteItem { id: t1 });
                Command::RestoreItem { id: t1 }
            }
            "create_workflow" => Command::CreateWorkflow {
                name: "Other".to_owned(),
                statuses: open_and_closed(),
            },
            "rename_workflow" => Command::RenameWorkflow {
                id: flow,
                name: "Renamed".to_owned(),
            },
            "add_status" => Command::AddStatus {
                workflow: flow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: None,
            },
            "rename_status" => Command::RenameStatus {
                status: doing,
                name: "Working".to_owned(),
            },
            "reorder_status" => Command::ReorderStatus {
                status: closed,
                between: (None, Some(todo)),
            },
            "set_status_category" => Command::SetStatusCategory {
                status: doing,
                category: StatusCategory::Todo,
            },
            "set_transitions" => Command::SetTransitions {
                workflow: flow,
                transitions: Some(vec![(todo, doing)]),
            },
            "delete_status" => Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
            "set_project_workflow" => {
                run(
                    &mut f.core,
                    Command::CreateWorkflow {
                        name: "Other".to_owned(),
                        statuses: open_and_closed(),
                    },
                );
                let other = list_workflows(&f.core, false)
                    .into_iter()
                    .find(|workflow| workflow.name == "Other")
                    .unwrap();
                let statuses: Vec<StatusId> = other
                    .live_statuses()
                    .iter()
                    .map(|status| status.id)
                    .collect();
                Command::SetProjectWorkflow {
                    project: alpha,
                    workflow: other.id,
                    mapping: BTreeMap::from([
                        (todo, statuses[0]),
                        (doing, statuses[0]),
                        (closed, statuses[1]),
                    ]),
                }
            }
            "create_field" => new_field("Size", FieldType::Number, &[]),
            "rename_field" => Command::RenameField {
                field: pick,
                name: "Choice".to_owned(),
            },
            "set_field_required" => Command::SetFieldRequired {
                field: note,
                required: true,
            },
            "add_field_option" => Command::AddFieldOption {
                field: pick,
                name: "C".to_owned(),
                after: None,
            },
            "rename_field_option" => Command::RenameFieldOption {
                field: pick,
                option: a,
                name: "Alpha".to_owned(),
            },
            "reorder_field_option" => Command::ReorderFieldOption {
                field: pick,
                option: b,
                between: (None, Some(a)),
            },
            "delete_field_option" => Command::DeleteFieldOption {
                field: pick,
                option: a,
            },
            "change_field_type" => Command::ChangeFieldType {
                field: note,
                new_type: FieldType::Url,
            },
            "delete_field" => Command::DeleteField { field: note },
            "restore_field" => {
                run(&mut f.core, Command::DeleteField { field: note });
                Command::RestoreField { field: note }
            }
            "enable_field_for_project" => {
                let extra =
                    created_field(&run(&mut f.core, new_field("Extra", FieldType::Text, &[])));
                Command::EnableFieldForProject {
                    field: extra,
                    project: alpha,
                }
            }
            "disable_field_for_project" => Command::DisableFieldForProject {
                field: note,
                project: alpha,
            },
            "set_field_value" => set_field(t1, note, Some("x".into())),
            "create_view" => new_view("View"),
            "rename_view" => {
                let view = created_view(&run(&mut f.core, new_view("View")));
                Command::RenameView {
                    id: view,
                    name: "Renamed".to_owned(),
                }
            }
            "update_view" => {
                let view = created_view(&run(&mut f.core, new_view("View")));
                update_view(view, Patch::Set(high_priority()), Patch::Keep)
            }
            "reorder_view" => {
                let first = created_view(&run(&mut f.core, new_view("First")));
                let second = created_view(&run(&mut f.core, new_view("Second")));
                Command::ReorderView {
                    id: second,
                    between: (None, Some(first)),
                }
            }
            "delete_view" => {
                let view = created_view(&run(&mut f.core, new_view("View")));
                Command::DeleteView { id: view }
            }
            "restore_view" => {
                let view = created_view(&run(&mut f.core, new_view("View")));
                run(&mut f.core, Command::DeleteView { id: view });
                Command::RestoreView { id: view }
            }
            "add_attachment" => attachment(f, t1),
            "remove_attachment" => {
                let add = attachment(f, t1);
                let Command::AddAttachment { sha256, .. } = &add else {
                    panic!("not an addition: {add:?}");
                };
                let sha256 = sha256.clone();
                run(&mut f.core, add);
                Command::RemoveAttachment { node: t1, sha256 }
            }
            "add_dependency" => Command::AddDependency { from: t1, to: t2 },
            "remove_dependency" => {
                run(&mut f.core, Command::AddDependency { from: t1, to: t2 });
                Command::RemoveDependency { from: t1, to: t2 }
            }
            "batch" => batch(vec![retitle(t1, "Batched"), describe(t2, "text")]),
            other => panic!("no representative command for {other}: add one to this table"),
        }
    }

    /// Every kind of command either returns an inverse that undoes it, or is named by
    /// `Command::without_inverse` and returns none. A kind added to `Command` does not compile
    /// until `command_table!` lists it, which says which of the two it is; this test has no
    /// representative of it until one is added to `representative`, and then holds the planner to
    /// what the table says.
    #[test]
    fn every_command_declares_its_inverse() {
        let mut without = Vec::new();
        for &name in Command::NAMES {
            let mut f = fixture();
            let command = representative(&mut f, name);
            assert_eq!(command.name(), name, "the representative of {name}");
            if let Some(reason) = command.without_inverse() {
                assert!(!reason.is_empty(), "{name} gives no reason");
                let done = run(&mut f.core, command);
                assert!(done.change.is_some(), "{name} changed nothing");
                assert_eq!(done.inverse, None, "{name} is listed and has an inverse");
                without.push(name);
            } else {
                // `undo` runs the inverse and compares the document with the one before.
                let (done, _) = undo(&mut f.core, command);
                assert!(done.inverse.is_some(), "{name} is not listed and has none");
            }
        }
        // The kinds the item documents as not invertible.
        assert_eq!(
            without,
            [
                "set_project_key_prefix",
                "create_workflow",
                "add_status",
                "delete_status",
                "set_project_workflow",
                "delete_field_option",
                "change_field_type",
            ]
        );
        let unique: BTreeSet<&str> = Command::NAMES.iter().copied().collect();
        assert_eq!(unique.len(), Command::NAMES.len());
    }

    // ---- the property ------------------------------------------------------------------------

    /// What a kind of command reached: commands accepted that returned an inverse, undone, redone
    /// and inverses the document refused, commands accepted that returned none, and deletions left
    /// as they are.
    #[derive(Default, Debug, Clone, Copy)]
    struct Tally {
        kept: u64,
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

    /// The kinds of command the generator makes, by its selector: every kind but the batch, which
    /// the selector 39 makes.
    const SELECTORS: usize = 46;

    fn selector(at: usize) -> u8 {
        u8::try_from(if at < 39 { at } else { at + 1 }).unwrap()
    }

    /// The kinds a trial is aimed at more often than the others, because most of the commands the
    /// generator makes of them change nothing or are refused: the selector of each, once for every
    /// extra pick. The last is `set_project_key_prefix`, which has one pick of its own: it
    /// returns no inverse, so the property only has to reach it.
    const OFTEN: [u8; 24] = [
        31, 31, 31, 44, 44, 38, 38, 38, 13, 14, 14, 16, 16, 11, 37, 41, 48, 49, 46, 46, 45, 12, 29,
        47,
    ];

    /// The attachment commands, which the trials reach with half the picks of the other kinds:
    /// their inverses depend on little of the workspace.
    const ATTACHMENTS: [u8; 2] = [50, 51];

    /// How many picks a trial's first byte is spread over: a divisor of 256, so that every pick
    /// is as likely as the others. Every kind of `SELECTORS` has four, each entry of `OFTEN` two
    /// more, each of `ATTACHMENTS` one, and the rest are the shapes of batch.
    const PICKS: usize = 256;

    /// The first pick after those of `SELECTORS`, and after those of `OFTEN`.
    const OFTEN_AT: usize = 4 * SELECTORS;
    const ATTACHMENTS_AT: usize = OFTEN_AT + 2 * OFTEN.len();
    const SHAPES_AT: usize = ATTACHMENTS_AT + ATTACHMENTS.len();

    /// The shapes of batch the picks left after the kinds' are spread over (see `trial_command`):
    /// `batch_creating` is refused most often, so it has the most.
    const SHAPES: [usize; 11] = [1, 2, 0, 3, 1, 2, 0, 3, 1, 2, 0];

    /// The selector of the command the byte `at` picks among the kinds and the extra picks.
    fn picked(at: usize) -> u8 {
        if at < OFTEN_AT {
            selector(at % SELECTORS)
        } else if at < ATTACHMENTS_AT {
            OFTEN[(at - OFTEN_AT) % OFTEN.len()]
        } else {
            ATTACHMENTS[at - ATTACHMENTS_AT]
        }
    }

    /// The selectors of the kinds `Command::without_inverse` names: `create_workflow`,
    /// `add_status`, `delete_status`, `set_project_workflow`, `delete_field_option`,
    /// `change_field_type` and `set_project_key_prefix`.
    const WITHOUT_INVERSE: [u8; 7] = [17, 19, 24, 25, 32, 33, 47];

    /// The item commands of the generator, by the selector that picks them.
    const ITEM_KINDS: [u8; 10] = [8, 9, 10, 11, 12, 13, 14, 15, 16, 38];

    /// The kinds that have an inverse in some states and none in others, which the property
    /// accepts a command of without one. Every other kind that has an inverse always returns one
    /// for a command that changed something.
    const MAY_LACK: [&str; 13] = [
        "move_item",
        "reorder_item",
        "set_field_value",
        "delete_item",
        "restore_item",
        "reorder_status",
        "set_transitions",
        "reorder_field_option",
        "disable_field_for_project",
        "reorder_view",
        "set_status",
        "set_assignees",
        "remove_dependency",
    ];

    /// `world` with the entities a kind of command cannot be aimed at left out, so that the
    /// generator's pick of one is not mostly refused: a deleted person or project or view for the
    /// commands that edit a live one, the live ones for those that restore, the fields that have
    /// no options for the commands that edit options.
    fn narrowed(world: &World, selector: u8) -> World {
        let mut copy = World {
            people: world.people.clone(),
            projects: world.projects.clone(),
            nodes: world.nodes.clone(),
            workflows: world.workflows.clone(),
            fields: world.fields.clone(),
            views: world.views.clone(),
            dependencies: world.dependencies.clone(),
        };
        match selector {
            1 => copy.people.retain(Person::is_live),
            5 | 6 | 36 | 37 | 47 => copy.projects.retain(Node::is_live),
            7 => copy.projects.retain(|project| !project.is_live()),
            29..=31 => copy.fields.retain(|field| field.field_type.has_options()),
            42 | 43 | 45 => copy.views.retain(SavedView::is_live),
            _ => {}
        }
        copy
    }

    /// Two entries of one list, the views of a scope, the options of a field or the statuses of a
    /// workflow, each moved into a gap among the others, as one batch. The lists have deleted
    /// entries (the commands that delete are not undone), which the gaps often hold.
    fn reorder_batch(world: &World, [b, c, d]: [u8; 3]) -> Option<Command> {
        fn two_reorders<I: Copy>(
            live: &[I],
            [c, d, e]: [u8; 3],
            make: impl Fn(I, (Option<I>, Option<I>)) -> Command,
        ) -> Option<Command> {
            if live.len() < 4 {
                return None;
            }
            let first = usize::from(c) % live.len();
            // Half the time the entry next to it, which is a neighbour the first reorder names.
            let second = if e % 2 == 0 {
                (first + 1) % live.len()
            } else {
                (first + 1 + usize::from(d) % (live.len() - 1)) % live.len()
            };
            let others: Vec<I> = live
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != first && *at != second)
                .map(|(_, id)| *id)
                .collect();
            let gap = |byte: u8| {
                let at = usize::from(byte) % (others.len() + 1);
                (
                    at.checked_sub(1).map(|before| others[before]),
                    others.get(at).copied(),
                )
            };
            // Often into the same gap, behind the same entry.
            let into = gap(d.wrapping_add(e / 2));
            let then = if e % 4 < 2 {
                into
            } else {
                gap(c.wrapping_mul(5) ^ d)
            };
            Some(Command::Batch {
                commands: vec![make(live[first], into), make(live[second], then)],
            })
        }
        match b % 3 {
            0 => {
                let views = world.live_views();
                let scope = pick(&views, c)?.scope;
                let mut live: Vec<&SavedView> = views
                    .into_iter()
                    .filter(|view| view.scope == scope)
                    .collect();
                live.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                let ids: Vec<ViewId> = live.iter().map(|view| view.id).collect();
                two_reorders(&ids, [c, d, b], |id, between| Command::ReorderView {
                    id,
                    between,
                })
            }
            1 => {
                let fields: Vec<&FieldDef> = world
                    .live_fields()
                    .into_iter()
                    .filter(|field| field.field_type.has_options())
                    .collect();
                let field = *pick(&fields, c)?;
                let mut live = field.live_options();
                live.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                let ids: Vec<OptionId> = live.iter().map(|option| option.id).collect();
                two_reorders(&ids, [c, d, b], |option, between| {
                    Command::ReorderFieldOption {
                        field: field.id,
                        option,
                        between,
                    }
                })
            }
            _ => {
                let flows = world.live_workflows();
                let flow = *pick(&flows, c)?;
                let mut live = flow.live_statuses();
                live.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                let ids: Vec<StatusId> = live.iter().map(|status| status.id).collect();
                two_reorders(&ids, [c, d, b], |status, between| Command::ReorderStatus {
                    status,
                    between,
                })
            }
        }
    }

    /// A random command, or a batch of them, from four selector bytes; the label it is tallied
    /// under: the command's name, or `batch` (two or three item commands), `batch_creating`
    /// (creations, a deletion and a restore), `batch_mixed` (commands of any family that has
    /// inverses) or `batch_reorders` (two reorders in one list).
    fn trial_command(
        world: &World,
        counter: &mut u32,
        trial: [u8; 4],
    ) -> Option<(&'static str, Command)> {
        let [kind, b, c, d] = trial;
        let item = |kind: u8| ITEM_KINDS[usize::from(kind) % ITEM_KINDS.len()];
        // The picks left after the kinds' are the shapes of batch, so that batches are not rarer
        // than the commands they are made of.
        let at = usize::from(kind) % PICKS;
        let shape = at
            .checked_sub(SHAPES_AT)
            .map(|slot| SHAPES[slot % SHAPES.len()]);
        if shape == Some(0) {
            // Two or three item commands, aimed at the same document: they often name the same
            // item, so a part is set twice.
            let mut members = vec![
                command(world, counter, [item(b), c, d, kind])?,
                command(world, counter, [item(c), b, kind, d])?,
            ];
            if d % 2 == 0 {
                members.extend(command(world, counter, [item(d), kind, c, b]));
            }
            return Some(("batch", Command::Batch { commands: members }));
        }
        if shape == Some(1) {
            // The generator's batch of creations under one parent, a deletion and a restore.
            return Some((
                "batch_creating",
                command(world, counter, [39, b, c, d | 1])?,
            ));
        }
        if shape == Some(3) {
            return Some(("batch_reorders", reorder_batch(world, [b, c, d])?));
        }
        if shape == Some(2) {
            // Two or three commands of any family that has inverses, which often name the same
            // entity.
            let kinds: Vec<u8> = (0..SELECTORS)
                .map(selector)
                .filter(|selector| !WITHOUT_INVERSE.contains(selector))
                .collect();
            let make = |chosen: u8, rest: [u8; 3], counter: &mut u32| {
                let chosen = kinds[usize::from(chosen) % kinds.len()];
                command(
                    &narrowed(world, chosen),
                    counter,
                    [chosen, rest[0], rest[1], rest[2]],
                )
            };
            let mut members = vec![
                make(b, [c, d, kind], counter)?,
                make(c, [d, kind, b], counter)?,
            ];
            if d % 2 == 0 {
                members.extend(make(d, [kind, b, c], counter));
            }
            return Some(("batch_mixed", Command::Batch { commands: members }));
        }
        match picked(at) {
            // A restore of an item somebody deleted, not of one a deletion above it marked
            // (random items are mostly those): half the time it is aimed at the former.
            16 if b % 2 == 0 => {
                let deleted: Vec<_> = world
                    .nodes
                    .iter()
                    .filter(|(node, _)| node.tombstone.is_some_and(|t| t.cascaded_from.is_none()))
                    .collect();
                let (target, _) = pick(&deleted, c)?;
                Some(("restore_item", Command::RestoreItem { id: target.id }))
            }
            // A view into a gap between two of the views of its scope that it is not in: the
            // generator's reorders are mostly into the place the view has or between views that
            // share a rank.
            44 => {
                let live = world.live_views();
                // Most scopes hold one view, which has nowhere to go.
                let shared: Vec<&SavedView> = live
                    .iter()
                    .copied()
                    .filter(|view| {
                        live.iter()
                            .filter(|other| other.scope == view.scope)
                            .count()
                            > 1
                    })
                    .collect();
                let view = *pick(&shared, c)?;
                let mut mates: Vec<&SavedView> = live
                    .iter()
                    .copied()
                    .filter(|other| other.id != view.id && other.scope == view.scope)
                    .collect();
                mates.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                let gap = usize::from(d) % (mates.len() + 1);
                Some((
                    "reorder_view",
                    Command::ReorderView {
                        id: view.id,
                        between: (
                            gap.checked_sub(1).map(|at| mates[at].id),
                            mates.get(gap).map(|other| other.id),
                        ),
                    },
                ))
            }
            // An option into a gap between two of the live options of its field that it is not
            // in, for the same reason.
            31 if b % 4 != 0 => {
                let fields: Vec<&FieldDef> = world
                    .live_fields()
                    .into_iter()
                    .filter(|field| field.field_type.has_options())
                    .collect();
                let field = *pick(&fields, c)?;
                let mut live = field.live_options();
                live.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                let option = pick(&live, d)?.id;
                let mates: Vec<OptionId> = live
                    .iter()
                    .map(|other| other.id)
                    .filter(|other| *other != option)
                    .collect();
                let gap = usize::from(d.wrapping_add(b)) % (mates.len() + 1);
                Some((
                    "reorder_field_option",
                    Command::ReorderFieldOption {
                        field: field.id,
                        option,
                        between: (
                            gap.checked_sub(1).map(|at| mates[at]),
                            mates.get(gap).copied(),
                        ),
                    },
                ))
            }
            // A move to a parent the hierarchy allows: the generator's own moves mostly aim at
            // a parent that does not fit and are refused.
            13 if b % 4 != 0 => {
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
                let place = if b % 4 == 1 {
                    Place::Last
                } else {
                    pick(&siblings, d.wrapping_add(b))
                        .map_or(Place::Last, |node| Place::After(node.id))
                };
                Some((
                    "move_item",
                    Command::MoveItem {
                        id: moving.id,
                        new_parent: parent.id,
                        place,
                    },
                ))
            }
            chosen => {
                let made = command(&narrowed(world, chosen), counter, [chosen, b, c, d])?;
                let label = made.name();
                Some((label, made))
            }
        }
    }

    /// One workspace: some random commands of every family, then each trial, which is a command
    /// or a batch that is executed, undone, and redone when it returned an inverse.
    fn check_case(prefix: &[[u8; 4]], trials: &[[u8; 4]]) -> Result<(), String> {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        seed(&mut core);
        // A view can only be moved past another of its scope, and the trials delete views about as
        // readily as they create them: without these, most workspaces never reorder one.
        for at in 1..=4 {
            run(&mut core, new_view(&format!("Seeded view {at}")));
        }
        let mut counter = 0;
        for op in prefix {
            if let Some(next) = command(&world(&core), &mut counter, *op) {
                // Refused commands are part of the generator.
                let _ = core.execute(&author(1), next);
            }
        }
        for trial in trials {
            let seen = world(&core);
            let Some((label, next)) = trial_command(&seen, &mut counter, *trial) else {
                continue;
            };
            let moved = moved_item(&core, &seen, &next);
            // A removal of a pair that has no dependency is a command that changes nothing, and
            // the undone dependencies leave the document none for it to remove: the pair is added
            // first (the core refuses it for a pair that has one already, and writes nothing), so
            // that a removal is a trial of its own and not a rare accident.
            if let Command::RemoveDependency { from, to } = &next {
                let _ = core.execute(
                    &author(1),
                    Command::AddDependency {
                        from: *from,
                        to: *to,
                    },
                );
            }
            // For the same reason, the content a removal names is attached first.
            if let Command::RemoveAttachment { node, sha256 } = &next {
                let _ = core.execute(
                    &author(1),
                    Command::AddAttachment {
                        node: *node,
                        sha256: sha256.clone(),
                        file_name: "trial.txt".to_owned(),
                        media_type: "text/plain".to_owned(),
                    },
                );
            }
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
            if next.without_inverse().is_some() {
                if done.inverse.is_some() {
                    return Err(format!("{label}: a command with no inverse returned one"));
                }
                tally(label, |t| {
                    t.accepted += 1;
                    t.without += 1;
                });
                continue;
            }
            let Some(undo) = done.inverse.clone() else {
                tally(label, |t| t.without += 1);
                if !MAY_LACK.contains(&label) && !label.starts_with("batch") {
                    return Err(format!("{label}: no inverse for {next:?}"));
                }
                // A move has none only for an item whose parent is deleted or shown nowhere.
                if matches!(moved, Some(Moved { shown: true, .. })) {
                    return Err(format!("{label}: no inverse for {next:?}"));
                }
                continue;
            };
            tally(label, |t| t.accepted += 1);
            // A deletion is now and then not undone, so that the commands that restore find
            // deleted entities to restore.
            if trial[1] % 3 == 0
                && matches!(
                    label,
                    "delete_person" | "delete_project" | "delete_field" | "delete_view"
                )
            {
                tally(label, |t| t.kept += 1);
                continue;
            }
            let mut tolerated = Tolerated::of(&next, &done);
            match core.execute(&author(1), undo.clone()) {
                Ok(undone) => {
                    tolerated.collect_changed(&undone);
                    same_document(&before, &export(&core), &tolerated)
                        .map_err(|why| format!("{label}: {next:?} then {undo:?}: {why}"))?;
                    tally(label, |t| t.undone += 1);
                    if matches!(moved, Some(Moved { first: true, .. })) {
                        tally(FIRST_MOVES, |t| t.undone += 1);
                    }
                    if let Some(redo) = undone.inverse {
                        let redone = core
                            .execute(&author(1), redo.clone())
                            .map_err(|why| format!("{label}: the redo {redo:?} failed: {why}"))?;
                        // What the command created is there again, as the command left it.
                        tolerated.created.clear();
                        tolerated.collect_changed(&redone);
                        same_document(&forward, &export(&core), &tolerated)
                            .map_err(|why| format!("{label}: redo of {next:?}: {why}"))?;
                        tally(label, |t| t.redone += 1);
                    }
                }
                Err(KeelError::Validation(_))
                    if matches!(
                        label,
                        "set_status"
                            | "set_field_value"
                            | "batch"
                            | "batch_creating"
                            | "batch_mixed"
                            | "batch_reorders"
                    ) =>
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

    /// What a move of the trial changes: the item it moves, as the document held it before.
    struct Moved {
        /// The item is live and shown, so the parent it is in is too, and the move has an inverse.
        shown: bool,
        /// The item is the first of several children of its parent, deleted ones counted.
        first: bool,
    }

    fn moved_item(core: &Core, world: &World, command: &Command) -> Option<Moved> {
        let Command::MoveItem { id, .. } = command else {
            return None;
        };
        let (node, parent) = world.nodes.iter().find(|(node, _)| node.id == *id)?;
        let siblings = children(core, *parent, true);
        Some(Moved {
            shown: node.is_live() && !world.hidden(*id),
            first: siblings.len() > 1 && siblings.first().is_some_and(|first| first.id == *id),
        })
    }

    /// The label the property tallies the moves of the first of several siblings under, which
    /// are undone to the first place.
    const FIRST_MOVES: &str = "move_item_first_of_several";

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
    /// Every kind that has an inverse is here on its own; a batch has four labels. The bounds are
    /// far enough below what the generator reaches that a correct run of 40 cases misses any of
    /// them less than once in 10,000 runs. A change to the picks, the length of a case or a bound
    /// has to keep that, which the counts of single cases show: a rare miss does not show in a few
    /// runs.
    const KINDS: [(&str, u64); 49] = [
        ("rename_workspace", 15),
        ("create_person", 20),
        ("update_person", 19),
        ("delete_person", 12),
        ("restore_person", 10),
        ("create_project", 21),
        ("rename_project", 10),
        ("delete_project", 10),
        ("restore_project", 8),
        ("create_item", 6),
        ("update_item", 8),
        ("set_description", 10),
        ("set_status", 5),
        ("set_assignees", 7),
        ("move_item", 5),
        (FIRST_MOVES, 3),
        ("reorder_item", 5),
        ("delete_item", 7),
        ("restore_item", 10),
        ("rename_workflow", 21),
        ("rename_status", 22),
        ("reorder_status", 7),
        ("set_status_category", 5),
        ("set_transitions", 9),
        ("create_field", 22),
        ("rename_field", 19),
        ("set_field_required", 8),
        ("add_field_option", 12),
        ("rename_field_option", 10),
        ("reorder_field_option", 7),
        ("delete_field", 8),
        ("restore_field", 5),
        ("enable_field_for_project", 8),
        ("disable_field_for_project", 4),
        ("set_field_value", 5),
        ("create_view", 46),
        ("rename_view", 9),
        ("update_view", 9),
        ("reorder_view", 9),
        ("delete_view", 11),
        ("restore_view", 12),
        ("add_dependency", 5),
        ("remove_dependency", 2),
        ("add_attachment", 4),
        ("remove_attachment", 2),
        ("batch", 5),
        ("batch_creating", 12),
        ("batch_mixed", 13),
        ("batch_reorders", 2),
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
            proptest::collection::vec(any::<[u8; 4]>(), 155..185),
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
        // The kinds that have no inverse were reached, and returned none.
        for label in [
            "create_workflow",
            "add_status",
            "delete_status",
            "set_project_workflow",
            "delete_field_option",
            "change_field_type",
            "set_project_key_prefix",
        ] {
            let found = tallies.get(label).copied().unwrap_or_default();
            assert!(
                found.without >= (cases / 40).max(1),
                "{label} was reached {} times",
                found.without
            );
        }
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

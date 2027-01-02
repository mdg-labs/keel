//! `Core::export_json`: the documented JSON of a workspace or of one project. The golden file
//! pins version 1 of the format; the other tests show what is left out, what one project takes
//! with it, that equal documents give equal bytes and that an export writes nothing. Every test
//! works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod export {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use keel_core::{
        AgentIdentity, ChangedEntity, Client, ColumnKey, Command, Core, Direction, ExportScope,
        FieldId, FieldType, Filter, GroupKey, IdSourceExt, KeelError, NewStatus, NodeId, NodeKind,
        OptionId, Patch, PersonId, PersonKind, Place, Predicate, Priority, Query, QueryResult,
        SeededIdSource, SortKey, SortSpec, StatusCategory, StatusId, Timestamp, ValidationError,
        Version, ViewId, ViewKind, ViewScope, WorkflowId, list_workspaces,
    };
    use keel_domain::{AttachmentRef, CommitMeta, FixedClock, WorkspaceId};
    use keel_store::test_support::{ForeignEdit, Migration, foreign_update};
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, copy_dir, create, create_item, create_person,
        create_project, created_item, list_workflows, person, project_id,
    };

    /// Version 1 of the format, the bytes `keel export json --include-deleted` writes for the
    /// workspace of [`golden_world`].
    const GOLDEN: &str = include_str!("golden/export-v1.json");

    const WHOLE: ExportScope = ExportScope {
        project: None,
        include_deleted: false,
    };

    const WHOLE_AND_DELETED: ExportScope = ExportScope {
        project: None,
        include_deleted: true,
    };

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn text(core: &Core, scope: ExportScope) -> String {
        let export = core.export_json(scope).unwrap();
        serde_json::to_string_pretty(&export).unwrap() + "\n"
    }

    fn json_of(core: &Core, scope: ExportScope) -> Value {
        serde_json::from_str(&text(core, scope)).unwrap()
    }

    fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
        value[key]
            .as_array()
            .unwrap_or_else(|| panic!("no {key} in {value}"))
    }

    /// The `name` (or `title`, or `display_name`) of each entry of a list, in its order.
    fn names<'a>(value: &'a Value, key: &str) -> Vec<&'a str> {
        list(value, key)
            .iter()
            .map(|entry| {
                ["name", "title", "display_name"]
                    .iter()
                    .find_map(|name| entry[name].as_str())
                    .unwrap()
            })
            .collect()
    }

    fn named<'a>(value: &'a Value, key: &str, name: &str) -> &'a Value {
        let at = names(value, key)
            .iter()
            .position(|found| *found == name)
            .unwrap_or_else(|| panic!("no {name} in {key} of {value}"));
        &value[key][at]
    }

    fn created<T>(done: &keel_core::Executed, pick: impl Fn(&ChangedEntity) -> Option<T>) -> T {
        done.created.iter().find_map(pick).unwrap()
    }

    fn new_person(core: &mut Core, name: &str) -> PersonId {
        let done = run(core, create_person(PersonKind::Human, name));
        created(&done, |entity| match entity {
            ChangedEntity::Person(id) => Some(*id),
            _ => None,
        })
    }

    fn new_project(core: &mut Core, name: &str, key: &str) -> NodeId {
        run(core, create_project(name, key));
        project_id(core, key)
    }

    fn new_item(core: &mut Core, kind: NodeKind, parent: NodeId, title: &str) -> NodeId {
        created_item(&run(core, create_item(kind, parent, title)))
    }

    fn new_field(core: &mut Core, name: &str, field_type: FieldType, options: &[&str]) -> FieldId {
        let done = run(
            core,
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|option| (*option).to_owned()).collect(),
            },
        );
        created(&done, |entity| match entity {
            ChangedEntity::Field(id) => Some(*id),
            _ => None,
        })
    }

    fn option(core: &Core, field: FieldId, name: &str) -> OptionId {
        let QueryResult::Fields(fields) = core
            .query(&Query::ListFields {
                project: None,
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("not fields");
        };
        fields
            .iter()
            .find(|found| found.id == field)
            .unwrap()
            .options
            .iter()
            .find(|found| found.name == name)
            .unwrap()
            .id
    }

    fn enable(core: &mut Core, field: FieldId, project: NodeId) {
        run(core, Command::EnableFieldForProject { field, project });
    }

    fn set_value(core: &mut Core, item: NodeId, field: FieldId, value: Value) {
        run(
            core,
            Command::SetFieldValue {
                item,
                field,
                value: Some(value),
            },
        );
    }

    fn status(core: &Core, name: &str) -> StatusId {
        list_workflows(core, false)[0]
            .statuses
            .iter()
            .find(|status| status.name == name)
            .unwrap()
            .id
    }

    fn new_view(
        core: &mut Core,
        name: &str,
        scope: ViewScope,
        filter: Filter,
        columns: Vec<ColumnKey>,
    ) -> ViewId {
        let done = run(
            core,
            Command::CreateView {
                name: name.to_owned(),
                kind: ViewKind::List,
                scope,
                filter,
                sort: Vec::new(),
                group_by: None,
                columns,
            },
        );
        created(&done, |entity| match entity {
            ChangedEntity::View(id) => Some(*id),
            _ => None,
        })
    }

    /// Adds an attachment below the command layer: the golden file pins a reference to content
    /// the store does not hold, which `Command::AddAttachment` refuses.
    fn attach(core: Core, dir: &Path, item: NodeId) -> Core {
        drop(core);
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        let meta = CommitMeta::new(
            SeededIdSource::new(900).next_id(),
            author(1),
            "attach",
            Timestamp::from_millis(1_761_000_000_000),
        );
        store
            .command(&meta, |doc| {
                let mut node = doc.get_node(item)?.unwrap();
                node.attachments = vec![
                    AttachmentRef::new(
                        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                        "plan.pdf",
                        12,
                        "application/pdf",
                        person(1),
                        Timestamp::from_millis(1_761_000_000_000),
                    )
                    .unwrap(),
                ];
                doc.put_node_fields(&node)
            })
            .unwrap();
        drop(store);
        Core::open(dir, config(1, 5)).unwrap()
    }

    /// A workspace that uses every part of the format: people, a workflow with an allow-list and
    /// a deleted status, fields of several types with a deleted option and a deleted field, a
    /// live and a deleted project, a tree with every kind of item, a cascading deletion, an
    /// attachment, a kept and a removed dependency and views of both scopes.
    fn golden_world(dir: &Path) -> Core {
        let mut core = create(dir);
        let ada = person(1);
        let bea = new_person(&mut core, "Bea");
        let gone = new_person(&mut core, "Gone person");

        let todo = status(&core, "To do");
        let doing = status(&core, "In progress");
        let done = status(&core, "Done");
        let workflow = list_workflows(&core, false)[0].id;
        let added = run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "violet".to_owned(),
                after: Some(doing),
            },
        );
        let review = created(&added, |entity| match entity {
            ChangedEntity::Status(id) => Some(*id),
            _ => None,
        });
        run(
            &mut core,
            Command::SetTransitions {
                workflow,
                transitions: Some(vec![(todo, doing), (doing, done), (doing, review)]),
            },
        );
        run(
            &mut core,
            Command::DeleteStatus {
                status: review,
                move_items_to: doing,
            },
        );

        let size = new_field(&mut core, "Size", FieldType::SingleSelect, &["S", "L"]);
        let owner = new_field(&mut core, "Owner", FieldType::Person, &[]);
        let points = new_field(&mut core, "Points", FieldType::Number, &[]);
        let legacy = new_field(&mut core, "Legacy", FieldType::Text, &[]);
        let large = option(&core, size, "L");

        let keel = new_project(&mut core, "Keel", "KEEL");
        let shelved = new_project(&mut core, "Shelved", "OLD");
        for field in [size, owner, points, legacy] {
            enable(&mut core, field, keel);
        }

        let epic = new_item(&mut core, NodeKind::Epic, keel, "Launch");
        let docs = new_item(&mut core, NodeKind::Task, epic, "Write docs");
        let review_docs = new_item(&mut core, NodeKind::Subtask, docs, "Review docs");
        let ship = new_item(&mut core, NodeKind::Task, keel, "Ship");
        let dropped = new_item(&mut core, NodeKind::Task, keel, "Dropped");
        new_item(&mut core, NodeKind::Subtask, dropped, "Dropped with it");
        new_item(&mut core, NodeKind::Task, shelved, "Shelved work");

        run(
            &mut core,
            Command::UpdateItem {
                id: docs,
                title: None,
                start_date: Patch::Set("2026-12-01".parse().unwrap()),
                due_date: Patch::Set("2026-12-24".parse().unwrap()),
                priority: Patch::Set(Priority::High),
            },
        );
        run(
            &mut core,
            Command::SetStatus {
                id: docs,
                status: doing,
            },
        );
        run(
            &mut core,
            Command::SetAssignees {
                id: docs,
                persons: BTreeSet::from([ada, bea]),
            },
        );
        run(
            &mut core,
            Command::SetAssignees {
                id: review_docs,
                persons: BTreeSet::from([gone]),
            },
        );
        run(
            &mut core,
            Command::SetDescription {
                id: docs,
                text: "# Docs\n\nGärten \"quoted\"".to_owned(),
            },
        );
        set_value(&mut core, docs, size, json!(large.to_string()));
        set_value(&mut core, docs, owner, json!(bea.to_string()));
        set_value(&mut core, docs, points, json!(2.5));
        set_value(&mut core, docs, legacy, json!("old note"));

        run(
            &mut core,
            Command::AddDependency {
                from: docs,
                to: ship,
            },
        );
        run(
            &mut core,
            Command::AddDependency {
                from: ship,
                to: review_docs,
            },
        );
        run(
            &mut core,
            Command::RemoveDependency {
                from: ship,
                to: review_docs,
            },
        );

        run(
            &mut core,
            Command::CreateView {
                name: "Mine".to_owned(),
                kind: ViewKind::Board,
                scope: ViewScope::Workspace,
                filter: Filter::Predicate(Predicate::Assignee { people: vec![ada] }),
                sort: vec![SortSpec {
                    key: SortKey::DueDate,
                    direction: Direction::Descending,
                }],
                group_by: Some(GroupKey::Custom { field: size }),
                columns: vec![ColumnKey::Title, ColumnKey::Custom { field: points }],
            },
        );
        new_view(
            &mut core,
            "Keel list",
            ViewScope::Project { project: keel },
            Filter::default(),
            Vec::new(),
        );
        let old_view = new_view(
            &mut core,
            "Old view",
            ViewScope::Workspace,
            Filter::default(),
            Vec::new(),
        );

        run(&mut core, Command::DeleteView { id: old_view });
        run(&mut core, Command::DeleteItem { id: dropped });
        run(&mut core, Command::DeleteProject { id: shelved });
        run(&mut core, Command::DeletePerson { id: gone });
        run(
            &mut core,
            Command::DeleteFieldOption {
                field: size,
                option: large,
            },
        );
        run(&mut core, Command::DeleteField { field: legacy });
        attach(core, dir, docs)
    }

    #[test]
    fn version_1_is_what_the_golden_file_holds() {
        let tmp = TempDir::new();
        let core = golden_world(&tmp.path("ws"));

        let export = text(&core, WHOLE_AND_DELETED);

        assert_eq!(export, GOLDEN);
        assert!(export.starts_with("{\n  \"format\": \"keel-export\",\n  \"version\": 1,\n"));
    }

    #[test]
    fn what_is_deleted_is_left_out_unless_asked_for() {
        let tmp = TempDir::new();
        let core = golden_world(&tmp.path("ws"));
        let live = json_of(&core, WHOLE);
        let all = json_of(&core, WHOLE_AND_DELETED);

        assert_eq!(names(&live, "projects"), ["Keel"]);
        assert_eq!(names(&all, "projects"), ["Keel", "Shelved"]);
        assert_eq!(names(&live, "people"), ["Bea", "Ada"]);
        assert_eq!(names(&all, "people"), ["Bea", "Gone person", "Ada"]);
        assert_eq!(names(&live, "fields"), ["Size", "Owner", "Points"]);
        assert_eq!(names(&all, "fields"), ["Size", "Owner", "Points", "Legacy"]);
        assert_eq!(names(&live, "views"), ["Mine", "Keel list"]);
        assert_eq!(names(&all, "views"), ["Mine", "Old view", "Keel list"]);
        assert_eq!(names(named(&live, "fields", "Size"), "options"), ["S"]);
        assert_eq!(names(named(&all, "fields", "Size"), "options"), ["S", "L"]);

        let keel = named(&live, "projects", "Keel");
        assert_eq!(names(keel, "items"), ["Launch", "Ship"]);
        let keel_all = named(&all, "projects", "Keel");
        assert_eq!(names(keel_all, "items"), ["Launch", "Ship", "Dropped"]);
        assert_eq!(list(keel, "enabled_fields").len(), 3);
        assert_eq!(list(keel_all, "enabled_fields").len(), 4);
        // The values of the deleted field leave with it; the value of a deleted option stays.
        let docs = |project: &Value| {
            named(named(project, "items", "Launch"), "items", "Write docs").clone()
        };
        assert_eq!(docs(keel)["field_values"].as_object().unwrap().len(), 3);
        assert_eq!(docs(keel_all)["field_values"].as_object().unwrap().len(), 4);

        // The removed dependency.
        assert_eq!(list(&live, "dependencies").len(), 1);
        assert_eq!(list(&all, "dependencies").len(), 2);
        assert_eq!(
            list(&all, "dependencies")[1]["deleted"]["deleted_by"],
            person(1).to_string()
        );

        // The deleted status, and the transition that names it.
        let statuses = |export: &Value| names(&export["workflows"][0], "statuses").join(", ");
        assert_eq!(statuses(&live), "To do, In progress, Done");
        assert_eq!(statuses(&all), "To do, In progress, Review, Done");
        assert_eq!(list(&live["workflows"][0], "transitions").len(), 2);

        // Every deleted entity says who deleted it and when.
        for deleted in [
            named(&all, "projects", "Shelved"),
            named(&all, "people", "Gone person"),
            named(&all, "fields", "Legacy"),
            named(&all, "views", "Old view"),
            named(named(&all, "fields", "Size"), "options", "L"),
            named(&all["workflows"][0], "statuses", "Review"),
            named(keel_all, "items", "Dropped"),
        ] {
            assert_eq!(
                deleted["deleted"]["deleted_by"],
                person(1).to_string(),
                "{deleted}"
            );
            assert!(deleted["deleted"]["deleted_at"].is_i64(), "{deleted}");
        }
        let cascaded = &named(keel_all, "items", "Dropped")["items"][0];
        assert_eq!(
            cascaded["deleted"]["cascaded_from"],
            named(keel_all, "items", "Dropped")["id"]
        );
        // Nothing of a deleted project is marked: its items are under it as they were.
        assert_eq!(
            names(named(&all, "projects", "Shelved"), "items"),
            ["Shelved work"]
        );
        assert!(!text(&core, WHOLE).contains("\"deleted_by\""));
    }

    #[test]
    fn a_project_names_its_attachments_as_an_item_does() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        let file = tmp.path("plan.txt");
        fs::write(&file, b"abc").unwrap();
        let blob = core.store_blob(&file).unwrap();
        for node in [keel, task] {
            run(
                &mut core,
                Command::AddAttachment {
                    node,
                    sha256: blob.sha256.clone(),
                    file_name: blob.file_name.clone(),
                    media_type: blob.media_type.clone(),
                },
            );
        }

        for project in [None, Some(keel)] {
            let export = json_of(
                &core,
                ExportScope {
                    project,
                    include_deleted: false,
                },
            );
            let references = |holder: &Value| {
                let mut found = list(holder, "attachments").to_vec();
                for reference in &mut found {
                    // Two commands added the two references, so their times differ.
                    let added_at = reference.as_object_mut().unwrap().remove("added_at");
                    assert!(added_at.unwrap().is_i64());
                }
                found
            };
            let of_project = references(&export["projects"][0]);
            assert_eq!(
                of_project,
                [json!({
                    "sha256": blob.sha256.to_string(),
                    "file_name": "plan.txt",
                    "size": 3,
                    "media_type": blob.media_type,
                    "added_by": person(1).to_string(),
                })]
            );
            assert_eq!(of_project, references(&export["projects"][0]["items"][0]));
        }
    }

    #[test]
    fn values_keel_reads_as_empty_are_left_out() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let points = new_field(&mut core, "Points", FieldType::Number, &[]);
        let memo = new_field(&mut core, "Note", FieldType::Text, &[]);
        let keel = new_project(&mut core, "Keel", "KEEL");
        enable(&mut core, points, keel);
        enable(&mut core, memo, keel);
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        set_value(&mut core, task, memo, json!("kept"));
        drop(core);
        let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
        let meta = CommitMeta::new(
            SeededIdSource::new(901).next_id(),
            author(1),
            "foreign",
            Timestamp::from_millis(5),
        );
        store
            .command(&meta, |doc| {
                let mut node = doc.get_node(task)?.unwrap();
                // Written as text for a field that is a number now.
                node.field_values
                    .insert(points, json!({"type": "text", "value": "3"}));
                doc.put_node_fields(&node)
            })
            .unwrap();
        drop(store);
        let core = Core::open(&dir, config(1, 5)).unwrap();

        let export = json_of(&core, WHOLE);

        assert_eq!(
            export["projects"][0]["items"][0]["field_values"],
            json!({memo.to_string(): {"type": "text", "value": "kept"}})
        );
    }

    #[test]
    fn a_live_item_under_a_deleted_one_is_where_the_queries_show_it() {
        let tmp = TempDir::new();
        let first = tmp.path("a");
        let mut a = create(&first);
        let keel = new_project(&mut a, "Keel", "KEEL");
        let epic = new_item(&mut a, NodeKind::Epic, keel, "Epic");
        drop(a);
        let second = tmp.path("b");
        copy_dir(&first, &second);
        let mut a = Core::open(&first, config(1, 100 + 7)).unwrap();
        let mut b = Core::open(&second, config(2, 100 + 8)).unwrap();
        run(&mut a, Command::DeleteItem { id: epic });
        b.execute(
            &author(2),
            create_item(NodeKind::Task, epic, "Made meanwhile"),
        )
        .unwrap();
        let from_b = b.export_updates_since(&Version::empty()).unwrap();
        assert!(a.import_updates(&from_b).unwrap().changed);

        let live = json_of(&a, WHOLE);
        let with_deleted = json_of(&a, WHOLE_AND_DELETED);

        assert_eq!(names(&live["projects"][0], "items"), ["Made meanwhile"]);
        let kept = named(&with_deleted["projects"][0], "items", "Epic");
        assert_eq!(names(kept, "items"), ["Made meanwhile"]);
    }

    /// Two projects that share nothing but the workspace: `Keel` uses the default workflow, the
    /// field `Size`, Bea and a view; `Ops` another workflow, the field `Cost` and Cem. Ada made
    /// all of it and Dee nothing.
    struct Two {
        core: Core,
        keel: NodeId,
        ops: NodeId,
    }

    fn two_projects(dir: &Path) -> Two {
        let mut core = create(dir);
        let bea = new_person(&mut core, "Bea");
        let cem = new_person(&mut core, "Cem");
        let dee = new_person(&mut core, "Dee");
        let flow = run(
            &mut core,
            Command::CreateWorkflow {
                name: "Ops flow".to_owned(),
                statuses: [
                    ("Open", StatusCategory::Todo),
                    ("Closed", StatusCategory::Done),
                ]
                .map(|(name, category)| NewStatus {
                    name: name.to_owned(),
                    category,
                    color: "gray".to_owned(),
                })
                .into(),
            },
        );
        let flow: WorkflowId = created(&flow, |entity| match entity {
            ChangedEntity::Workflow(id) => Some(*id),
            _ => None,
        });
        let size = new_field(&mut core, "Size", FieldType::Text, &[]);
        let cost = new_field(&mut core, "Cost", FieldType::Number, &[]);
        let reviewer = new_field(&mut core, "Reviewer", FieldType::Person, &[]);
        new_field(&mut core, "Unused", FieldType::Text, &[]);
        let keel = new_project(&mut core, "Keel", "KEEL");
        run(
            &mut core,
            Command::CreateProject {
                name: "Ops".to_owned(),
                key_prefix: "OPS".to_owned(),
                workflow: Some(flow),
            },
        );
        let ops = project_id(&core, "OPS");
        enable(&mut core, size, keel);
        enable(&mut core, cost, ops);
        for (project, assignee) in [(keel, bea), (ops, cem)] {
            let first = new_item(&mut core, NodeKind::Task, project, "First");
            let second = new_item(&mut core, NodeKind::Task, project, "Second");
            run(
                &mut core,
                Command::SetAssignees {
                    id: first,
                    persons: BTreeSet::from([assignee]),
                },
            );
            run(
                &mut core,
                Command::AddDependency {
                    from: first,
                    to: second,
                },
            );
        }
        // Dee and the field `Reviewer` are used by a view of `Keel` alone.
        new_view(
            &mut core,
            "Keel view",
            ViewScope::Project { project: keel },
            Filter::Predicate(Predicate::Assignee { people: vec![dee] }),
            vec![ColumnKey::Custom { field: reviewer }],
        );
        new_view(
            &mut core,
            "Ops view",
            ViewScope::Project { project: ops },
            Filter::default(),
            Vec::new(),
        );
        new_view(
            &mut core,
            "Everywhere",
            ViewScope::Workspace,
            Filter::default(),
            Vec::new(),
        );
        Two { core, keel, ops }
    }

    #[test]
    fn a_project_export_holds_that_project_and_what_it_uses() {
        let tmp = TempDir::new();
        let two = two_projects(&tmp.path("ws"));
        let of = |project| {
            json_of(
                &two.core,
                ExportScope {
                    project: Some(project),
                    include_deleted: false,
                },
            )
        };

        let keel = of(two.keel);
        assert_eq!(keel["workspace"]["name"], "Home");
        assert_eq!(names(&keel, "projects"), ["Keel"]);
        assert_eq!(names(&keel, "people"), ["Bea", "Dee", "Ada"]);
        assert_eq!(names(&keel, "fields"), ["Size", "Reviewer"]);
        assert_eq!(names(&keel, "views"), ["Keel view"]);
        assert_eq!(keel["workflows"].as_array().unwrap().len(), 1);
        assert_eq!(keel["workflows"][0]["id"], keel["projects"][0]["workflow"]);
        assert_eq!(list(&keel, "dependencies").len(), 1);

        let ops = of(two.ops);
        assert_eq!(names(&ops, "projects"), ["Ops"]);
        assert_eq!(names(&ops, "people"), ["Cem", "Ada"]);
        assert_eq!(names(&ops, "fields"), ["Cost"]);
        assert_eq!(names(&ops, "views"), ["Ops view"]);
        assert_eq!(names(&ops, "workflows"), ["Ops flow"]);
        assert_ne!(ops["dependencies"][0]["id"], keel["dependencies"][0]["id"]);

        let whole = json_of(&two.core, WHOLE);
        assert_eq!(list(&whole, "people").len(), 4);
        assert_eq!(list(&whole, "fields").len(), 4);
        assert_eq!(list(&whole, "workflows").len(), 2);
        assert_eq!(list(&whole, "dependencies").len(), 2);
        assert_eq!(
            names(&whole, "views"),
            ["Everywhere", "Keel view", "Ops view"]
        );
    }

    #[test]
    fn a_project_export_names_the_authors_of_the_people_it_takes() {
        let tmp = TempDir::new();
        // An agent opens a workspace of a data folder, so this one is in one.
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("ws");
        std::fs::create_dir_all(data.join("workspaces")).unwrap();
        let two = two_projects(&dir);
        let keel = two.keel;
        drop(two);
        // An agent adds Fay, whom Ada then assigns in `Keel`: nothing but Fay's row names the
        // agent.
        let workspace = list_workspaces(&data).unwrap().remove(0);
        let identity = AgentIdentity::new("Helper", Client::Cli).unwrap();
        let mut agent = Core::open_as_agent_with(&workspace, &identity, |config| {
            config.with_ids(SeededIdSource::new(600))
        })
        .unwrap();
        let author = agent.author();
        let added = agent
            .execute(&author, create_person(PersonKind::Human, "Fay"))
            .unwrap();
        let fay = created(&added, |entity| match entity {
            ChangedEntity::Person(id) => Some(*id),
            _ => None,
        });
        drop(agent);
        let mut core = Core::open(&dir, config(1, 601)).unwrap();
        let task = new_item(&mut core, NodeKind::Task, keel, "Third");
        run(
            &mut core,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([fay]),
            },
        );

        let export = json_of(
            &core,
            ExportScope {
                project: Some(keel),
                include_deleted: false,
            },
        );

        let found: BTreeSet<&str> = names(&export, "people").into_iter().collect();
        assert_eq!(
            found,
            BTreeSet::from(["Ada", "Bea", "Dee", "Fay", "Helper via CLI"])
        );
    }

    #[test]
    fn a_project_that_is_not_there_or_is_deleted_is_refused() {
        let tmp = TempDir::new();
        let mut two = two_projects(&tmp.path("ws"));
        run(&mut two.core, Command::DeleteProject { id: two.ops });
        let scope = |project, include_deleted| ExportScope {
            project: Some(project),
            include_deleted,
        };

        let unknown: NodeId = SeededIdSource::new(4_000).next_id();
        assert!(matches!(
            two.core.export_json(scope(unknown, true)),
            Err(KeelError::NotFound {
                entity: "project",
                ..
            })
        ));
        assert!(matches!(
            two.core.export_json(scope(two.ops, false)),
            Err(KeelError::Validation(ValidationError::EntityDeleted {
                entity: "project",
                ..
            }))
        ));
        let deleted = json_of(&two.core, scope(two.ops, true));
        assert_eq!(names(&deleted, "projects"), ["Ops"]);
        assert!(deleted["projects"][0]["deleted"]["deleted_at"].is_i64());
        assert_eq!(list(&deleted, "dependencies").len(), 1);
    }

    #[test]
    fn equal_documents_export_to_equal_bytes() {
        let tmp = TempDir::new();
        let first = tmp.path("a");
        drop(golden_world(&first));
        let second = tmp.path("b");
        copy_dir(&first, &second);
        let mut a = Core::open(&first, config(1, 201)).unwrap();
        let mut b = Core::open(&second, config(2, 202)).unwrap();
        let keel = project_id(&a, "KEEL");
        new_item(&mut a, NodeKind::Task, keel, "From a");
        for command in [
            create_item(NodeKind::Task, keel, "From b"),
            create_person(PersonKind::Human, "Eve"),
        ] {
            b.execute(&author(2), command).unwrap();
        }
        // Each takes in what the other wrote, in the opposite order.
        let from_a = a.export_updates_since(&Version::empty()).unwrap();
        let from_b = b.export_updates_since(&Version::empty()).unwrap();
        a.import_updates(&from_b).unwrap();
        b.import_updates(&from_a).unwrap();
        assert_eq!(
            a.canonical_export().unwrap(),
            b.canonical_export().unwrap(),
            "the two documents are equal"
        );

        for scope in [WHOLE, WHOLE_AND_DELETED] {
            let bytes = text(&a, scope);
            assert!(bytes.contains("From a") && bytes.contains("From b"));
            assert_eq!(bytes, text(&b, scope));
            assert_eq!(bytes, text(&a, scope));
            drop(b);
            b = Core::open(&second, config(2, 203)).unwrap();
            assert_eq!(bytes, text(&b, scope), "after a reopen");
        }
    }

    #[test]
    fn an_export_writes_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = golden_world(&dir);
        let keel = project_id(&core, "KEEL");
        let history = |core: &Core| {
            core.query(&Query::Activity {
                since: None,
                page: keel_core::Page::default(),
            })
            .unwrap()
        };
        let before = (core.version().unwrap(), history(&core), files(&dir));
        let events = core.subscribe();

        for scope in [
            WHOLE,
            WHOLE_AND_DELETED,
            ExportScope {
                project: Some(keel),
                include_deleted: true,
            },
        ] {
            core.export_json(scope).unwrap();
        }

        assert_eq!(core.version().unwrap(), before.0);
        assert_eq!(history(&core), before.1);
        assert_eq!(files(&dir), before.2);
        assert!(events.try_recv().is_none());
    }

    /// Every file of the folder but the lock files and SQLite's shared memory, which a read
    /// writes into.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                let name = path.to_string_lossy().into_owned();
                if path.is_dir() {
                    walk(&path, into);
                } else if path.extension().is_none_or(|ext| ext != "lock")
                    && !name.ends_with("-shm")
                {
                    into.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &mut found);
        found
    }

    const NEXT_SCHEMA: &[Migration] = &[Migration {
        from: CURRENT_SCHEMA_VERSION,
        to: CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-schema",
        apply: |_, _| Ok(()),
    }];

    #[test]
    fn a_workspace_of_a_newer_keel_exports() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let writable = golden_world(&dir);
        let expected = text(&writable, WHOLE_AND_DELETED);
        drop(writable);
        Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &ahead_of_this_build(NEXT_SCHEMA),
            &FixedClock::new(Timestamp::from_millis(1_762_000_000_000)),
        )
        .unwrap();

        let mut core = Core::open(&dir, config(1, 300)).unwrap();

        assert!(matches!(
            core.execute(&author(1), create_project("No", "NO")),
            Err(KeelError::ReadOnly { .. })
        ));
        assert_eq!(text(&core, WHOLE_AND_DELETED), expected);
    }

    #[test]
    fn a_workspace_an_older_build_holds_back_exports() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../keel-store/tests/fixtures/schema-v4.bin");
        let workspace: WorkspaceId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::create(&dir, workspace, &SeededIdSource::new(7), &clock).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
        // A process of an older build: the workspace lock and a peer slot, with no record of the
        // schema version it writes.
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), format!("app\n{}\n", person(1))).unwrap();
        let lock = |path: PathBuf| {
            File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)
                .unwrap()
        };
        let held = lock(dir.join("workspace.lock"));
        held.lock_shared().unwrap();
        let peer = lock(slot.join("peer.lock"));
        peer.lock().unwrap();

        let core = Core::open(&dir, config(1, 301)).unwrap();

        assert!(core.older_writer().is_some());
        let export = json_of(&core, WHOLE_AND_DELETED);
        assert_eq!(export["format"], "keel-export");
        assert_eq!(export["workspace"]["id"], workspace.to_string());
        assert_eq!(
            export["projects"].as_array().unwrap().len(),
            list_projects(&core)
        );
        assert_eq!(
            core.canonical_export().unwrap()["meta"]["schema_version"],
            4
        );
    }

    fn list_projects(core: &Core) -> usize {
        crate::common::projects(core, true).len()
    }

    #[test]
    fn a_view_and_a_dependency_that_cannot_be_read_are_listed() {
        let tmp = TempDir::new();
        let mut two = two_projects(&tmp.path("ws"));
        let view: ViewId = SeededIdSource::new(5_001).next_id();
        let dependency = SeededIdSource::new(5_002).next_id();
        for (writer, edit) in [
            (1, ForeignEdit::HalfView(view)),
            (2, ForeignEdit::HalfDependency(dependency, two.keel)),
        ] {
            let meta = CommitMeta::new(
                SeededIdSource::new(writer).next_id(),
                author(1),
                "foreign",
                Timestamp::from_millis(5),
            );
            let full = two.core.export_updates_since(&Version::empty()).unwrap();
            let blob =
                foreign_update(&full, 0xF00D + writer, edit, Some(&meta.to_message())).unwrap();
            assert!(two.core.import_updates(&blob).unwrap().changed);
        }

        for scope in [
            WHOLE,
            ExportScope {
                project: Some(two.ops),
                include_deleted: false,
            },
        ] {
            let export = json_of(&two.core, scope);
            let unreadable: Vec<(&str, &str)> = list(&export, "unreadable")
                .iter()
                .map(|entry| {
                    assert_ne!(entry["reason"].as_str().unwrap(), "");
                    (
                        entry["entity"].as_str().unwrap(),
                        entry["id"].as_str().unwrap(),
                    )
                })
                .collect();
            assert_eq!(
                unreadable,
                [
                    ("view", view.to_string().as_str()),
                    ("dependency", dependency.to_string().as_str()),
                ]
            );
            assert_ne!(list(&export, "views"), [] as [Value; 0]);
            assert_ne!(list(&export, "dependencies"), [] as [Value; 0]);
        }
    }

    #[test]
    fn a_place_among_siblings_is_the_order_of_the_items() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        new_item(&mut core, NodeKind::Task, keel, "Second");
        let mut first = create_item(NodeKind::Task, keel, "First");
        if let Command::CreateItem { place, .. } = &mut first {
            *place = Place::First;
        }
        run(&mut core, first);

        let export = json_of(&core, WHOLE);

        assert_eq!(names(&export["projects"][0], "items"), ["First", "Second"]);
        assert_eq!(export["projects"][0]["items"][0]["key"], "KEEL-2");
    }
}

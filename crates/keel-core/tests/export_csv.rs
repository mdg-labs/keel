//! `Core::export_csv`: a project's live items as the CSV `docs/export-format.md` documents. The
//! rows are read back with a CSV reader, and where the bytes are the contract they are compared
//! as bytes. Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod export_csv {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use keel_core::{
        ChangedEntity, Command, Core, CoreConfig, FieldId, FieldType, FixedClock, IdSourceExt,
        KeelError, LocalDate, NodeId, NodeKind, OptionId, Patch, PersonId, PersonKind, Place,
        Priority, Query, QueryResult, SeededIdSource, SeededPeerIds, StatusId, Timestamp,
        ValidationError, Version,
    };
    use keel_domain::{CommitMeta, WorkspaceId};
    use keel_store::test_support::Migration;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, copy_dir, create, create_item, create_person,
        create_project, created_item, first_person, list_workflows, person, project_id,
    };

    const BOM: &str = "\u{feff}";

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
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

    fn new_field(
        core: &mut Core,
        project: NodeId,
        name: &str,
        field_type: FieldType,
        options: &[&str],
    ) -> FieldId {
        let done = run(
            core,
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|option| (*option).to_owned()).collect(),
            },
        );
        let field = created(&done, |entity| match entity {
            ChangedEntity::Field(id) => Some(*id),
            _ => None,
        });
        run(core, Command::EnableFieldForProject { field, project });
        field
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

    fn assign(core: &mut Core, item: NodeId, persons: &[PersonId]) {
        run(
            core,
            Command::SetAssignees {
                id: item,
                persons: persons.iter().copied().collect::<BTreeSet<_>>(),
            },
        );
    }

    fn describe(core: &mut Core, item: NodeId, text: &str) {
        run(
            core,
            Command::SetDescription {
                id: item,
                text: text.to_owned(),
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

    /// The records of an export, the header first, as a CSV reader reads them after the byte
    /// order mark. A record of another width than the header is an error of the reader.
    fn records(csv: &str) -> Vec<Vec<String>> {
        let text = csv.strip_prefix(BOM).expect("a byte order mark");
        csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.as_bytes())
            .records()
            .map(|record| record.unwrap().iter().map(str::to_owned).collect())
            .collect()
    }

    /// Each row as an object of its cells by column name.
    fn rows(csv: &str) -> Vec<BTreeMap<String, String>> {
        let mut records = records(csv).into_iter();
        let header = records.next().unwrap();
        records
            .map(|row| header.iter().cloned().zip(row).collect())
            .collect()
    }

    fn column(csv: &str, name: &str) -> Vec<String> {
        rows(csv).iter().map(|row| row[name].clone()).collect()
    }

    /// A configuration whose every command happens at `millis`.
    fn at(millis: i64, seed: u64) -> CoreConfig {
        CoreConfig::new(author(1))
            .with_clock(FixedClock::new(Timestamp::from_millis(millis)))
            .with_ids(SeededIdSource::new(seed))
            .with_peer_ids(SeededPeerIds::new(seed))
    }

    #[test]
    fn a_row_per_item_with_every_column() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        // 2025-10-09T08:53:20.007Z.
        let mut core =
            Core::create(&dir, "Home", &first_person(), at(1_760_000_000_007, 100)).unwrap();
        let ada = person(1);
        let bea = new_person(&mut core, "Bea");
        let keel = new_project(&mut core, "Keel", "KEEL");
        let note = new_field(&mut core, keel, "Note", FieldType::Text, &[]);
        let points = new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let ready = new_field(&mut core, keel, "Ready on", FieldType::Date, &[]);
        let size = new_field(
            &mut core,
            keel,
            "Size",
            FieldType::SingleSelect,
            &["S", "L"],
        );
        let areas = new_field(
            &mut core,
            keel,
            "Areas",
            FieldType::MultiSelect,
            &["ui", "core"],
        );
        let owner = new_field(&mut core, keel, "Owner", FieldType::Person, &[]);
        let billed = new_field(&mut core, keel, "Billed", FieldType::Checkbox, &[]);
        let link = new_field(&mut core, keel, "Link", FieldType::Url, &[]);
        let large = option(&core, size, "L");
        let ui = option(&core, areas, "ui");
        let engine = option(&core, areas, "core");

        let epic = new_item(&mut core, NodeKind::Epic, keel, "Launch");
        let docs = new_item(&mut core, NodeKind::Task, epic, "Write docs");
        run(
            &mut core,
            Command::UpdateItem {
                id: docs,
                title: None,
                start_date: Patch::Set("2026-12-01".parse::<LocalDate>().unwrap()),
                due_date: Patch::Set("2026-12-24".parse::<LocalDate>().unwrap()),
                priority: Patch::Set(Priority::High),
            },
        );
        let doing = status(&core, "In progress");
        run(
            &mut core,
            Command::SetStatus {
                id: docs,
                status: doing,
            },
        );
        assign(&mut core, docs, &[bea, ada]);
        describe(&mut core, docs, "All of it");
        set_value(&mut core, docs, note, json!("by hand"));
        set_value(&mut core, docs, points, json!(2.5));
        set_value(&mut core, docs, ready, json!("2026-11-30"));
        set_value(&mut core, docs, size, json!(large.to_string()));
        set_value(
            &mut core,
            docs,
            areas,
            json!([ui.to_string(), engine.to_string()]),
        );
        set_value(&mut core, docs, owner, json!(bea.to_string()));
        set_value(&mut core, docs, billed, json!(false));
        set_value(&mut core, docs, link, json!("https://example.com/a"));
        drop(core);
        // The one later change: `updated_at` of the epic moves, `created_at` does not.
        let mut core = Core::open(&dir, at(1_760_086_400_000, 101)).unwrap();
        describe(&mut core, epic, "Soon");

        let csv = core.export_csv(keel).unwrap();

        let first = "2025-10-09T08:53:20.007Z";
        let later = "2025-10-10T08:53:20.000Z";
        let expected = [
            format!(
                "{BOM}key,title,type,parent,status,priority,assignees,start,due,Note,Points,\
                 Ready on,Size,Areas,Owner,Billed,Link,description,created_at,updated_at"
            ),
            format!("KEEL-1,Launch,epic,,To do,,,,,,,,,,,,,Soon,{first},{later}"),
            format!(
                "KEEL-2,Write docs,task,KEEL-1,In progress,high,Bea; Ada,2026-12-01,2026-12-24,\
                 by hand,2.5,2026-11-30,L,ui; core,Bea,false,https://example.com/a,All of it,\
                 {first},{first}"
            ),
        ];
        assert_eq!(csv, expected.join("\r\n") + "\r\n");
    }

    #[test]
    fn the_priority_column_holds_each_priority_and_is_empty_without_one() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        for priority in [
            None,
            Some(Priority::Low),
            Some(Priority::Medium),
            Some(Priority::High),
            Some(Priority::Urgent),
        ] {
            let task = new_item(&mut core, NodeKind::Task, keel, "Task");
            if let Some(priority) = priority {
                run(
                    &mut core,
                    Command::UpdateItem {
                        id: task,
                        title: None,
                        start_date: Patch::Keep,
                        due_date: Patch::Keep,
                        priority: Patch::Set(priority),
                    },
                );
            }
        }

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(
            column(&csv, "priority"),
            ["", "low", "medium", "high", "urgent"]
        );
    }

    #[test]
    fn rows_are_in_tree_order_and_only_the_live_items_of_the_project() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        let ops = new_project(&mut core, "Ops", "OPS");
        let second = new_item(&mut core, NodeKind::Epic, keel, "Second epic");
        let first = new_item(&mut core, NodeKind::Epic, keel, "First epic");
        let task = new_item(&mut core, NodeKind::Task, second, "Task of the second");
        new_item(&mut core, NodeKind::Subtask, task, "Subtask of it");
        new_item(&mut core, NodeKind::Task, first, "Task of the first");
        new_item(&mut core, NodeKind::Task, keel, "Loose task");
        new_item(&mut core, NodeKind::Task, ops, "Elsewhere");
        let gone = new_item(&mut core, NodeKind::Task, keel, "Deleted");
        new_item(&mut core, NodeKind::Subtask, gone, "Deleted with it");
        run(&mut core, Command::DeleteItem { id: gone });
        // A move changes the place among the siblings and not the rank.
        run(
            &mut core,
            Command::MoveItem {
                id: first,
                new_parent: keel,
                place: Place::First,
            },
        );

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(
            column(&csv, "title"),
            [
                "First epic",
                "Task of the first",
                "Second epic",
                "Task of the second",
                "Subtask of it",
                "Loose task",
            ]
        );
        assert_eq!(
            column(&csv, "parent"),
            ["", "KEEL-2", "", "KEEL-1", "KEEL-3", ""]
        );
        assert_eq!(
            column(&csv, "type"),
            ["epic", "task", "epic", "task", "subtask", "task"]
        );
    }

    #[test]
    fn a_live_item_under_a_deleted_one_names_the_parent_the_app_shows() {
        let tmp = TempDir::new();
        let first = tmp.path("a");
        let mut a = create(&first);
        let keel = new_project(&mut a, "Keel", "KEEL");
        let epic = new_item(&mut a, NodeKind::Epic, keel, "Epic");
        let task = new_item(&mut a, NodeKind::Task, epic, "Task");
        let loose = new_item(&mut a, NodeKind::Epic, keel, "Other epic");
        drop(a);
        let second = tmp.path("b");
        copy_dir(&first, &second);
        let mut a = Core::open(&first, config(1, 107)).unwrap();
        let mut b = Core::open(&second, config(2, 108)).unwrap();
        run(&mut a, Command::DeleteItem { id: task });
        run(&mut a, Command::DeleteItem { id: loose });
        for command in [
            create_item(NodeKind::Subtask, task, "Below the task"),
            create_item(NodeKind::Task, loose, "Below the other epic"),
        ] {
            b.execute(&author(2), command).unwrap();
        }
        let from_b = b.export_updates_since(&Version::empty()).unwrap();
        assert!(a.import_updates(&from_b).unwrap().changed);

        let csv = a.export_csv(keel).unwrap();

        assert_eq!(
            column(&csv, "title"),
            ["Epic", "Below the task", "Below the other epic"]
        );
        // The nearest live item above, and none when that is the project.
        assert_eq!(column(&csv, "parent"), ["", "KEEL-1", ""]);
    }

    #[test]
    fn every_item_of_a_project_beyond_one_page_has_a_row() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        let titles: Vec<String> = (0..=keel_core::MAX_PAGE_LIMIT)
            .map(|n| format!("Task {n}"))
            .collect();
        run(
            &mut core,
            Command::Batch {
                commands: titles
                    .iter()
                    .map(|title| create_item(NodeKind::Task, keel, title))
                    .collect(),
            },
        );

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(column(&csv, "title"), titles);
    }

    #[test]
    fn a_cell_a_spreadsheet_would_run_as_a_formula_gets_an_apostrophe() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let eve = new_person(&mut core, "@Eve");
        let keel = new_project(&mut core, "Keel", "KEEL");
        let formula = new_field(&mut core, keel, "=Total", FieldType::Text, &[]);
        let delta = new_field(&mut core, keel, "Delta", FieldType::Number, &[]);
        let pick = new_field(&mut core, keel, "Pick", FieldType::SingleSelect, &["+1"]);
        let plus = option(&core, pick, "+1");
        // Each title and what its cell holds.
        let cases = [
            ("=HYPERLINK(\"http://x\")", "'=HYPERLINK(\"http://x\")"),
            ("+49 170", "'+49 170"),
            ("-2 days", "'-2 days"),
            ("@home", "'@home"),
            // What begins with apostrophes before such a character gets one more, so that
            // taking one away gives back what was there.
            ("'=quoted", "''=quoted"),
            ("''-twice", "'''-twice"),
            // Neither of these is changed.
            ("'plain", "'plain"),
            ("a=b", "a=b"),
            (" =spaced", " =spaced"),
        ];
        for (title, _) in cases {
            new_item(&mut core, NodeKind::Task, keel, title);
        }
        let item = new_item(&mut core, NodeKind::Task, keel, "Values");
        assign(&mut core, item, &[eve]);
        set_value(&mut core, item, formula, json!("=1+1"));
        set_value(&mut core, item, delta, json!(-5));
        set_value(&mut core, item, pick, json!(plus.to_string()));
        describe(&mut core, item, "- [ ] a step");
        let tab = new_item(&mut core, NodeKind::Task, keel, "Tab");
        describe(&mut core, tab, "\t=1");
        let cr = new_item(&mut core, NodeKind::Task, keel, "Return");
        describe(&mut core, cr, "\r=1");

        let csv = core.export_csv(keel).unwrap();

        let header = &records(&csv)[0];
        assert_eq!(header[9..12], ["'=Total", "Delta", "Pick"]);
        let rows = rows(&csv);
        for (at, (title, cell)) in cases.iter().enumerate() {
            assert_eq!(rows[at]["title"], *cell, "{title:?}");
        }
        let values = &rows[cases.len()];
        assert_eq!(values["assignees"], "'@Eve");
        assert_eq!(values["'=Total"], "'=1+1");
        assert_eq!(values["Delta"], "'-5");
        assert_eq!(values["Pick"], "'+1");
        assert_eq!(values["description"], "'- [ ] a step");
        assert_eq!(rows[cases.len() + 1]["description"], "'\t=1");
        assert_eq!(rows[cases.len() + 2]["description"], "'\r=1");
    }

    #[test]
    fn commas_quotes_line_breaks_and_non_ascii_are_quoted_as_rfc_4180_has_it() {
        let tmp = TempDir::new();
        let mut core = Core::create(
            &tmp.path("ws"),
            "Home",
            &first_person(),
            at(1_760_000_000_000, 100),
        )
        .unwrap();
        let keel = new_project(&mut core, "Keel", "KEEL");
        let title = "Gärten, \"quoted\" and 漢字 🌱";
        let item = new_item(&mut core, NodeKind::Task, keel, title);
        let description = "Line one\nLine \"two\", still\r\nthree; Öl\rfour";
        describe(&mut core, item, description);

        let csv = core.export_csv(keel).unwrap();

        let time = "2025-10-09T08:53:20.000Z";
        assert_eq!(
            csv,
            format!(
                "{BOM}key,title,type,parent,status,priority,assignees,start,due,description,\
                 created_at,updated_at\r\nKEEL-1,\"Gärten, \"\"quoted\"\" and 漢字 🌱\",task,,To do,,,,,\
                 \"Line one\nLine \"\"two\"\", still\r\nthree; Öl\rfour\",{time},{time}\r\n"
            )
        );
        assert_eq!(column(&csv, "title"), [title]);
        assert_eq!(column(&csv, "description"), [description]);
    }

    #[test]
    fn an_empty_project_is_the_header_row_alone() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let gone = new_item(&mut core, NodeKind::Task, keel, "Deleted");
        run(&mut core, Command::DeleteItem { id: gone });

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(
            csv,
            format!(
                "{BOM}key,title,type,parent,status,priority,assignees,start,due,Points,\
                 description,created_at,updated_at\r\n"
            )
        );
    }

    #[test]
    fn only_the_fields_enabled_for_the_project_have_a_column_and_only_values_keel_reads() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let keel = new_project(&mut core, "Keel", "KEEL");
        let ops = new_project(&mut core, "Ops", "OPS");
        let points = new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let legacy = new_field(&mut core, keel, "Legacy", FieldType::Text, &[]);
        let memo = new_field(&mut core, keel, "Memo", FieldType::Text, &[]);
        new_field(&mut core, ops, "Elsewhere", FieldType::Text, &[]);
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        set_value(&mut core, task, legacy, json!("old"));
        set_value(&mut core, task, memo, json!("kept"));
        run(&mut core, Command::DeleteField { field: legacy });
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

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(records(&csv)[0][9..11], ["Points", "Memo"]);
        assert_eq!(records(&csv)[0].len(), 14);
        assert_eq!(column(&csv, "Points"), [""]);
        assert_eq!(column(&csv, "Memo"), ["kept"]);
    }

    #[test]
    fn a_deleted_person_or_option_is_still_written_by_name() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let gone = new_person(&mut core, "Gone person");
        let keel = new_project(&mut core, "Keel", "KEEL");
        let size = new_field(&mut core, keel, "Size", FieldType::SingleSelect, &["L"]);
        let owner = new_field(&mut core, keel, "Owner", FieldType::Person, &[]);
        let large = option(&core, size, "L");
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        assign(&mut core, task, &[gone]);
        set_value(&mut core, task, size, json!(large.to_string()));
        set_value(&mut core, task, owner, json!(gone.to_string()));
        run(&mut core, Command::DeletePerson { id: gone });
        run(
            &mut core,
            Command::DeleteFieldOption {
                field: size,
                option: large,
            },
        );

        let csv = core.export_csv(keel).unwrap();

        assert_eq!(column(&csv, "assignees"), ["Gone person"]);
        assert_eq!(column(&csv, "Owner"), ["Gone person"]);
        assert_eq!(column(&csv, "Size"), ["L"]);
    }

    #[test]
    fn a_project_that_is_not_there_or_is_deleted_is_refused() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let keel = new_project(&mut core, "Keel", "KEEL");
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");

        let unknown: NodeId = SeededIdSource::new(4_000).next_id();
        for id in [unknown, task] {
            assert!(matches!(
                core.export_csv(id),
                Err(KeelError::NotFound {
                    entity: "project",
                    ..
                })
            ));
        }
        run(&mut core, Command::DeleteProject { id: keel });
        assert!(matches!(
            core.export_csv(keel),
            Err(KeelError::Validation(ValidationError::EntityDeleted {
                entity: "project",
                ..
            }))
        ));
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

    /// A workspace with a described item in `Keel`.
    fn small(dir: &Path) -> (Core, NodeId) {
        let mut core = create(dir);
        let keel = new_project(&mut core, "Keel", "KEEL");
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        describe(&mut core, task, "Text");
        (core, keel)
    }

    #[test]
    fn an_export_writes_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (mut core, keel) = small(&dir);
        let history = |core: &Core| {
            core.query(&Query::Activity {
                since: None,
                page: keel_core::Page::default(),
            })
            .unwrap()
        };
        let before = (core.version().unwrap(), history(&core), files(&dir));
        let events = core.subscribe();

        core.export_csv(keel).unwrap();

        assert_eq!(core.version().unwrap(), before.0);
        assert_eq!(history(&core), before.1);
        assert_eq!(files(&dir), before.2);
        assert!(events.try_recv().is_none());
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
        let (writable, keel) = small(&dir);
        let expected = writable.export_csv(keel).unwrap();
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
        assert_eq!(core.export_csv(keel).unwrap(), expected);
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
        let projects = crate::common::projects(&core, false);
        assert!(!projects.is_empty(), "the fixture has a live project");
        for project in projects {
            let csv = core.export_csv(project.id).unwrap();
            assert_eq!(records(&csv)[0][0], "key");
        }
        assert_eq!(
            core.canonical_export().unwrap()["meta"]["schema_version"],
            4
        );
    }
}

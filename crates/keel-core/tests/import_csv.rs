//! `Core::plan_csv_import` and `Core::apply_csv_import`: a CSV file read into a plan that is
//! checked in full, and applied as one commit. The reading rules are in `docs/export-format.md`.
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod import_csv {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::{Path, PathBuf};

    use keel_core::{
        AgentIdentity, AuthorContext, ChangedEntity, Client, Command, Core, CsvColumnKind,
        CsvColumnMapping, CsvDelimiter, CsvFault, CsvImportOptions, CsvImportParent, CsvImportPlan,
        CsvPositionMapping, CsvProblem, FieldId, FieldType, FixedClock, HistoryEntry, IdSourceExt,
        KeelError, MAX_IMPORT_BYTES, MAX_IMPORT_COLUMNS, MAX_IMPORT_ROWS, NodeId, NodeKind,
        OptionId, Page, PersonId, PersonKind, Priority, Query, QueryResult, SeededIdSource,
        StatusCategory, StatusId, Timestamp, ValidationError, list_workspaces,
    };
    use keel_domain::WorkspaceId;
    use keel_store::test_support::Migration;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, ahead_of_this_build, author, commit_metas, config, copy_dir, create, create_item,
        create_person, create_project, created_item, list_workflows, person, project_id,
    };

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

    fn status(core: &Core, name: &str) -> StatusId {
        list_workflows(core, false)[0]
            .statuses
            .iter()
            .find(|status| status.name == name)
            .unwrap()
            .id
    }

    /// A workspace with the project `Keel` and the person `Bea` next to `Ada`.
    fn home(dir: &Path) -> (Core, NodeId) {
        let mut core = create(dir);
        new_person(&mut core, "Bea");
        let keel = new_project(&mut core, "Keel", "KEEL");
        (core, keel)
    }

    fn plan(core: &Core, project: NodeId, csv: &str) -> CsvImportPlan {
        plan_with(core, project, csv, &CsvImportOptions::default())
    }

    fn plan_with(
        core: &Core,
        project: NodeId,
        csv: &str,
        options: &CsvImportOptions,
    ) -> CsvImportPlan {
        core.plan_csv_import(project, csv.as_bytes(), options)
            .unwrap()
    }

    fn import(core: &mut Core, project: NodeId, csv: &str) -> keel_core::CsvImported {
        let plan = plan(core, project, csv);
        assert_eq!(plan.problems, [], "{csv}");
        core.apply_csv_import(&author(1), &plan).unwrap()
    }

    /// The refusal of a file that cannot be read as a table.
    fn refused(core: &Core, project: NodeId, csv: &[u8]) -> String {
        match core.plan_csv_import(project, csv, &CsvImportOptions::default()) {
            Err(KeelError::Validation(ValidationError::ImportFile(reason))) => reason,
            other => panic!("not a refusal of the file: {other:?}"),
        }
    }

    fn problem(row: u64, column: &str, reason: &str) -> CsvProblem {
        CsvProblem {
            row,
            column: Some(column.to_owned()),
            reason: reason.to_owned(),
            fault: None,
        }
    }

    /// A problem whose remedy each client words its own way.
    fn faulted(row: u64, column: &str, fault: CsvFault, reason: &str) -> CsvProblem {
        CsvProblem {
            fault: Some(fault),
            ..problem(row, column, reason)
        }
    }

    fn activity(core: &Core) -> Vec<HistoryEntry> {
        let QueryResult::History(page) = core
            .query(&Query::Activity {
                since: None,
                page: Page {
                    limit: keel_core::MAX_PAGE_LIMIT,
                    offset: 0,
                },
            })
            .unwrap()
        else {
            panic!("not history");
        };
        page.entries
    }

    /// The commands of the history entries `core` has beyond `before`, each once.
    fn commands_since(core: &Core, before: &[HistoryEntry]) -> Vec<(String, AuthorContext)> {
        let old: BTreeSet<_> = before.iter().map(|entry| entry.command_id).collect();
        let mut seen = BTreeMap::new();
        for entry in activity(core) {
            if !old.contains(&entry.command_id) {
                let by = AuthorContext::new(entry.author, entry.client);
                seen.insert(entry.command_id, (entry.command, by));
            }
        }
        seen.into_values().collect()
    }

    /// The rows of the export of `project`, each cell by column name, with the parent given by
    /// its title and without what an import does not set.
    fn exported(core: &Core, project: NodeId) -> Vec<BTreeMap<String, String>> {
        let text = core.export_csv(project).unwrap();
        let mut records = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes())
            .into_records()
            .map(|record| {
                record
                    .unwrap()
                    .iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
        let header = records.next().unwrap();
        // By position, so that a field named like a fixed column keeps both.
        let named: Vec<String> = header
            .iter()
            .enumerate()
            .map(|(at, name)| format!("{at:02} {name}"))
            .collect();
        let rows: Vec<Vec<String>> = records.collect();
        let titles: BTreeMap<String, String> = rows
            .iter()
            .map(|row| (row[0].clone(), row[1].clone()))
            .collect();
        let skipped = [0, header.len() - 2, header.len() - 1];
        rows.iter()
            .map(|row| {
                let mut row = row.clone();
                row[3] = titles.get(&row[3]).cloned().unwrap_or_default();
                named
                    .iter()
                    .cloned()
                    .zip(row)
                    .enumerate()
                    .filter(|(at, _)| !skipped.contains(at))
                    .map(|(_, cell)| cell)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_file_with_one_invalid_row_writes_nothing() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let version = core.version().unwrap();
        let history = activity(&core);
        let events = core.subscribe();
        let csv = "title,status\nFirst,To do\nSecond,Nowhere\nThird,Done\n";

        let planned = plan(&core, keel, csv);

        assert_eq!(
            planned.problems,
            [problem(
                3,
                "status",
                "no status of the project's workflow is named \"Nowhere\""
            )]
        );
        assert_eq!(planned.rows.len(), 3);
        let refusal = core.apply_csv_import(&author(1), &planned);
        assert!(
            matches!(
                refusal,
                Err(KeelError::Validation(ValidationError::ImportProblems(1)))
            ),
            "{refusal:?}"
        );
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(activity(&core), history);
        assert!(events.try_recv().is_none());
    }

    #[test]
    fn a_valid_file_is_one_commit_of_the_apps_person() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (core, keel) = home(&dir);
        drop(core);
        let app = AuthorContext::new(person(1), Client::App);
        let mut core = Core::open(&dir, crate::common::config_for(app, 7)).unwrap();
        let history = activity(&core);
        let events = core.subscribe();
        let csv = "key,title,type,parent,assignees\n\
                   a,Launch,epic,,\n\
                   b,Write docs,task,a,Bea; Ada\n\
                   c,Proof-read,subtask,b,\n";
        let planned = plan(&core, keel, csv);
        assert_eq!(planned.problems, []);
        assert_eq!(
            planned.rows[1].parent,
            Some(CsvImportParent::Row { row: 2 })
        );
        assert_eq!(planned.rows[1].assignees, ["Bea", "Ada"]);

        let done = core.apply_csv_import(&app, &planned).unwrap();

        assert_eq!(commands_since(&core, &history), [("batch".to_owned(), app)]);
        let event = events.try_recv().unwrap();
        assert_eq!(event.command_id, Some(done.executed.command_id));
        assert!(events.try_recv().is_none());
        let keys: Vec<String> = done.items.iter().map(|item| item.key.clone()).collect();
        assert_eq!(keys, ["KEEL-1", "KEEL-2", "KEEL-3"]);
        assert_eq!(done.executed.created.len(), 3);

        // The commit is undone by the core's inverse, in one commit too.
        let undo = done.executed.inverse.clone().unwrap();
        core.execute(&app, undo).unwrap();
        assert_eq!(
            exported(&core, keel),
            Vec::<BTreeMap<String, String>>::new()
        );
        drop(core);
        let meta = commit_metas(&dir, author(1), &[&done.executed]).remove(0);
        assert_eq!(meta.command, "batch");
        assert_eq!(meta.author, app.person);
        assert_eq!(meta.client, Client::App);
        assert_eq!(meta.command_id, done.executed.command_id);
    }

    #[test]
    fn an_agent_identity_imports_as_itself() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("Home");
        let (core, keel) = home(&dir);
        drop(core);
        let identity = AgentIdentity::new("Claude", Client::Cli).unwrap();
        let summary = list_workspaces(&data).unwrap().remove(0);
        let mut core = Core::open_as_agent(&summary, &identity).unwrap();
        let agent = core.author();
        assert_ne!(agent.person, person(1));
        let history = activity(&core);

        let planned = plan(&core, keel, "title\nFirst\nSecond\n");
        core.apply_csv_import(&agent, &planned).unwrap();

        // The identity's first write also writes its person, as every first command does.
        let mut first = commands_since(&core, &history);
        first.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            first,
            [
                ("batch".to_owned(), agent),
                ("create_person".to_owned(), agent)
            ]
        );

        let history = activity(&core);
        let planned = plan(&core, keel, "title\nThird\nFourth\n");
        core.apply_csv_import(&agent, &planned).unwrap();
        assert_eq!(
            commands_since(&core, &history),
            [("batch".to_owned(), agent)]
        );

        // The plan of one author is not applied as another.
        let planned = plan(&core, keel, "title\nFifth\n");
        assert!(matches!(
            core.apply_csv_import(&author(1), &planned),
            Err(KeelError::Validation(ValidationError::ForeignAuthor { .. }))
        ));
    }

    #[test]
    fn what_the_export_writes_imports_back_into_an_empty_project() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let ada = person(1);
        let bea = crate::common::person_id(&core, "Bea");
        let at = new_person(&mut core, "@Eve");
        let fields = [
            ("=Total", FieldType::Text, &[][..]),
            ("Points", FieldType::Number, &[]),
            ("Ready on", FieldType::Date, &[]),
            ("Size", FieldType::SingleSelect, &["+1", "L"]),
            ("Areas", FieldType::MultiSelect, &["ui", "core, shared"]),
            ("Owner", FieldType::Person, &[]),
            ("Billed", FieldType::Checkbox, &[]),
            ("Link", FieldType::Url, &[]),
            // Named like fixed columns.
            ("Status", FieldType::Text, &[]),
            ("description", FieldType::Text, &[]),
        ]
        .map(|(name, field_type, options)| new_field(&mut core, keel, name, field_type, options));
        let [
            total,
            points,
            ready,
            size,
            areas,
            owner,
            billed,
            link,
            own_status,
            own_text,
        ] = fields;
        let epic = new_item(&mut core, NodeKind::Epic, keel, "=Launch");
        let docs = new_item(
            &mut core,
            NodeKind::Task,
            epic,
            "Write \"docs\", all; of them",
        );
        new_item(&mut core, NodeKind::Subtask, docs, "'=quoted");
        new_item(&mut core, NodeKind::Task, keel, "'tis the last");
        new_item(&mut core, NodeKind::Task, epic, "-5 degrees");
        let doing = status(&core, "In progress");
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
                persons: BTreeSet::from([bea, ada, at]),
            },
        );
        run(
            &mut core,
            Command::UpdateItem {
                id: docs,
                title: None,
                start_date: keel_core::Patch::Set("2026-12-01".parse().unwrap()),
                due_date: keel_core::Patch::Set("2026-12-24".parse().unwrap()),
                priority: keel_core::Patch::Set(Priority::Urgent),
            },
        );
        run(
            &mut core,
            Command::SetDescription {
                id: docs,
                text: "- one\nLine \"two\",\r\nthree; four\n".to_owned(),
            },
        );
        for (field, value) in [
            (total, json!("=1+1")),
            (points, json!(-2.5)),
            (ready, json!("2026-11-30")),
            (size, json!(option(&core, size, "+1").to_string())),
            (
                areas,
                json!([
                    option(&core, areas, "ui").to_string(),
                    option(&core, areas, "core, shared").to_string()
                ]),
            ),
            (owner, json!(at.to_string())),
            (billed, json!(false)),
            (link, json!("https://example.com/a?b=1;c=2")),
            (own_status, json!("field, not the status")),
            (own_text, json!("field, not the description")),
        ] {
            run(
                &mut core,
                Command::SetFieldValue {
                    item: docs,
                    field,
                    value: Some(value),
                },
            );
        }
        let copy = new_project(&mut core, "Copy", "COPY");
        for field in fields {
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: copy,
                },
            );
        }
        let csv = core.export_csv(keel).unwrap();

        let planned = plan(&core, copy, &csv);
        assert_eq!(planned.problems, []);
        assert_eq!(planned.ignored_columns, ["created_at", "updated_at"]);
        core.apply_csv_import(&author(1), &planned).unwrap();

        let original = exported(&core, keel);
        assert_eq!(original.len(), 5);
        assert_eq!(exported(&core, copy), original);
        assert_eq!(original[1]["03 parent"], "'=Launch");
        assert_eq!(original[2]["01 title"], "''=quoted");

        // The same file as a spreadsheet that separates with `;` saves it, without the mark.
        let again = new_project(&mut core, "Again", "AGN");
        for field in fields {
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: again,
                },
            );
        }
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(csv.trim_start_matches('\u{feff}').as_bytes());
        let mut writer = csv::WriterBuilder::new()
            .delimiter(b';')
            .from_writer(Vec::new());
        for record in reader.records() {
            writer.write_record(&record.unwrap()).unwrap();
        }
        let semicolons = String::from_utf8(writer.into_inner().unwrap()).unwrap();
        let planned = plan(&core, again, &semicolons);
        assert_eq!(planned.delimiter, CsvDelimiter::Semicolon);
        assert_eq!(planned.problems, []);
        core.apply_csv_import(&author(1), &planned).unwrap();
        assert_eq!(exported(&core, again), original);
    }

    fn set_priority(core: &mut Core, id: NodeId, priority: Priority) {
        run(
            core,
            Command::UpdateItem {
                id,
                title: None,
                start_date: keel_core::Patch::Keep,
                due_date: keel_core::Patch::Keep,
                priority: keel_core::Patch::Set(priority),
            },
        );
    }

    /// The priority of each imported item, in the order of the rows of the file.
    fn priorities(core: &Core, done: &keel_core::CsvImported) -> Vec<Option<Priority>> {
        let mut items = done.items.clone();
        items.sort_by_key(|item| item.row);
        items
            .iter()
            .map(|item| crate::common::item(core, item.id).priority)
            .collect()
    }

    #[test]
    fn a_round_trip_into_an_empty_project_keeps_priorities() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        // A field of the same name as the column, which only its place tells apart.
        let own = new_field(&mut core, keel, "priority", FieldType::Text, &[]);
        let all = [
            Some(Priority::Low),
            None,
            Some(Priority::Medium),
            Some(Priority::High),
            Some(Priority::Urgent),
        ];
        for priority in all {
            let task = new_item(&mut core, NodeKind::Task, keel, "Task");
            if let Some(priority) = priority {
                set_priority(&mut core, task, priority);
            }
            run(
                &mut core,
                Command::SetFieldValue {
                    item: task,
                    field: own,
                    value: Some(json!("the field's")),
                },
            );
        }
        let copy = new_project(&mut core, "Copy", "COPY");
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: own,
                project: copy,
            },
        );
        let csv = core.export_csv(keel).unwrap();

        let done = import(&mut core, copy, &csv);

        assert_eq!(priorities(&core, &done), all);
        for item in &done.items {
            assert_eq!(
                crate::common::item(&core, item.id).field_values[&own]["value"],
                "the field's"
            );
        }
        assert_eq!(exported(&core, copy), exported(&core, keel));
    }

    #[test]
    fn an_export_from_before_the_priority_column_still_imports() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        // Fields named like fixed columns, the first of them where the priority column is not.
        let own_priority = new_field(&mut core, keel, "priority", FieldType::Text, &[]);
        let own_title = new_field(&mut core, keel, "title", FieldType::Text, &[]);
        let time = "2025-10-09T08:53:20.007Z";
        let csv = format!(
            "\u{feff}key,title,type,parent,status,assignees,start,due,priority,title,description,\
             created_at,updated_at\r\n\
             KEEL-1,Launch,epic,,To do,,,,,,Soon,{time},{time}\r\n\
             KEEL-2,Write docs,task,KEEL-1,In progress,Bea; Ada,2026-12-01,2026-12-24,P1,Sub,\
             All of it,{time},{time}\r\n"
        );

        let planned = plan(&core, keel, &csv);
        assert_eq!(planned.problems, []);
        assert_eq!(planned.ignored_columns, ["created_at", "updated_at"]);
        let done = core.apply_csv_import(&author(1), &planned).unwrap();

        assert_eq!(priorities(&core, &done), [None, None]);
        let task = crate::common::item(&core, done.items[1].id);
        assert_eq!(task.title, "Write docs");
        assert_eq!(task.status, Some(status(&core, "In progress")));
        assert_eq!(task.assignees.len(), 2);
        assert_eq!(task.due_date, Some("2026-12-24".parse().unwrap()));
        assert_eq!(task.field_values[&own_priority]["value"], "P1");
        assert_eq!(task.field_values[&own_title]["value"], "Sub");
    }

    #[test]
    fn a_priority_is_read_ignoring_case_and_an_unknown_one_is_a_problem() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let version = core.version().unwrap();

        let planned = plan(&core, keel, "title,priority\na,P1\nb,high\nc,'=1\nd,none\n");

        let reason = |cell: &str| format!("{cell} is not low, medium, high or urgent");
        assert_eq!(
            planned.problems,
            [
                problem(2, "priority", &reason("\"P1\"")),
                problem(4, "priority", &reason("\"=1\"")),
                problem(5, "priority", &reason("\"none\"")),
            ]
        );
        assert!(matches!(
            core.apply_csv_import(&author(1), &planned),
            Err(KeelError::Validation(ValidationError::ImportProblems(3)))
        ));
        assert_eq!(core.version().unwrap(), version);

        let done = import(
            &mut core,
            keel,
            "title,Priority\na, Urgent \nb,LOW\nc,\nd,  \n",
        );
        assert_eq!(
            priorities(&core, &done),
            [Some(Priority::Urgent), Some(Priority::Low), None, None]
        );
    }

    #[test]
    fn the_plan_lists_the_priority_each_row_will_be_created_with() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let csv = "key,title,type,priority,parent\n\
                   b,Child,subtask, HIGH ,a\n\
                   a,Parent,task,urgent,\n\
                   c,None,,,\n";

        let planned = plan(&core, keel, csv);

        assert_eq!(planned.problems, []);
        let listed: Vec<_> = planned.rows.iter().map(|row| row.priority).collect();
        assert_eq!(listed, [Some(Priority::High), Some(Priority::Urgent), None]);
        let wire = serde_json::to_value(&planned).unwrap();
        assert_eq!(wire["rows"][0]["priority"], "high");
        assert_eq!(wire["rows"][2]["priority"], json!(null));
        let done = core.apply_csv_import(&author(1), &planned).unwrap();
        assert_eq!(priorities(&core, &done), listed);

        let unread = plan(&core, keel, "title,priority\nA,P1\n");
        assert_eq!(unread.rows[0].priority, None);
    }

    #[test]
    fn map_reads_leaves_out_and_tells_apart_the_priority_column() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let own = new_field(&mut core, keel, "priority", FieldType::Text, &[]);
        let read = |core: &mut Core, csv: &str, map: &[(&str, &str)]| {
            let planned = plan_with(core, keel, csv, &mapped(map));
            assert_eq!(planned.problems, [], "{csv} {map:?}");
            let done = core.apply_csv_import(&author(1), &planned).unwrap();
            let item = crate::common::item(core, done.items[0].id);
            let field = item
                .field_values
                .get(&own)
                .map(|value| value["value"].clone());
            (item.priority, field)
        };

        // By its name the column is the priority, also when a field is named so.
        assert_eq!(
            read(&mut core, "title,priority\nA,high\n", &[]),
            (Some(Priority::High), None)
        );
        assert_eq!(
            read(
                &mut core,
                "title,priority\nA,high\n",
                &[("priority", "field:priority")]
            ),
            (None, Some(json!("high")))
        );
        assert_eq!(
            read(&mut core, "title,Prio\nA,low\n", &[("Prio", "priority")]),
            (Some(Priority::Low), None)
        );
        assert_eq!(
            read(&mut core, "title,priority\nA,P1\n", &[("priority", "")]),
            (None, None)
        );
    }

    #[test]
    fn the_delimiter_is_read_from_the_header_line() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));

        for (csv, delimiter, title) in [
            (
                "title;assignees\r\nTask;\"Bea;Ada\"\r\n",
                CsvDelimiter::Semicolon,
                "Task",
            ),
            (
                "\u{feff}title,assignees\nTask,Bea;Ada\n",
                CsvDelimiter::Comma,
                "Task",
            ),
            ("title;\"a,b,c\"\nA, b;x\n", CsvDelimiter::Semicolon, "A, b"),
            ("title,\"a;b;c\"\nA; b,x\n", CsvDelimiter::Comma, "A; b"),
            (
                "title;Cost, EUR;assignees\nTask;1,5;Bea\n",
                CsvDelimiter::Semicolon,
                "Task",
            ),
            ("\"title\"\nTask\n", CsvDelimiter::Comma, "Task"),
        ] {
            let planned = plan(&core, keel, csv);
            assert_eq!(planned.delimiter, delimiter, "{csv:?}");
            assert_eq!(planned.problems, [], "{csv:?}");
            assert_eq!(planned.rows.len(), 1, "{csv:?}");
            assert_eq!(planned.rows[0].title, title, "{csv:?}");
        }
        let two = plan(&core, keel, "title;assignees\r\nTask;\"Bea;Ada\"\r\n");
        assert_eq!(two.rows[0].assignees, ["Bea", "Ada"]);

        // Given, it is not read from the header.
        let given = plan_with(
            &core,
            keel,
            "title;x,y\nTask;1,2\n",
            &CsvImportOptions {
                delimiter: Some(CsvDelimiter::Semicolon),
                ..CsvImportOptions::default()
            },
        );
        assert_eq!(given.ignored_columns, ["x,y"]);
        assert_eq!(given.rows[0].title, "Task");
    }

    #[test]
    fn one_apostrophe_is_taken_from_a_cell_the_export_would_have_guarded() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let cases = [
            ("'=1+1", "=1+1"),
            ("''=1", "'=1"),
            ("'-5", "-5"),
            ("'@home", "@home"),
            ("'+1", "+1"),
            ("'tis", "'tis"),
            ("'quoted'", "'quoted'"),
            ("=bare", "=bare"),
        ];
        let lines: Vec<&str> = std::iter::once("title")
            .chain(cases.iter().map(|(cell, _)| *cell))
            .collect();
        let csv = lines.join("\n");

        let planned = plan(&core, keel, &csv);

        let titles: Vec<&str> = planned.rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, cases.map(|(_, value)| value));
    }

    #[test]
    fn map_says_which_column_is_what_and_other_columns_are_listed() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        new_field(&mut core, keel, "Due", FieldType::Text, &[]);
        new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let csv = "Summary,Title,Deadline,Note,STORY,Sprint\n\
                   Real,Ignored,2026-12-31,a note,3,12\n";
        let map = |column: &str, target: &str| CsvColumnMapping {
            column: column.to_owned(),
            target: target.to_owned(),
        };
        let options = CsvImportOptions {
            map: vec![
                map("summary", "title"),
                map("Deadline", "due"),
                map("Note", "field:due"),
                map("STORY", "points"),
            ],
            ..CsvImportOptions::default()
        };

        let planned = plan_with(&core, keel, csv, &options);

        assert_eq!(planned.problems, []);
        assert_eq!(planned.ignored_columns, ["Title", "Sprint"]);
        let row = &planned.rows[0];
        assert_eq!(row.title, "Real");
        assert_eq!(row.due_date, Some("2026-12-31".parse().unwrap()));
        let values: Vec<(&str, &str)> = row
            .fields
            .iter()
            .map(|field| (field.name.as_str(), field.value.as_str()))
            .collect();
        assert_eq!(values, [("Due", "a note"), ("Points", "3")]);
        let done = core.apply_csv_import(&author(1), &planned).unwrap();
        assert_eq!(done.items.len(), 1);

        let wrong = CsvImportOptions {
            map: vec![
                map("Nothing", "title"),
                map("Sprint", "iteration"),
                map("Deadline", "created_at"),
                map("Note", "due"),
                map("STORY", "due"),
            ],
            ..CsvImportOptions::default()
        };
        let planned = plan_with(&core, keel, csv, &wrong);
        assert_eq!(
            planned.problems,
            [
                problem(1, "Nothing", "the file has no column \"Nothing\""),
                problem(
                    1,
                    "Sprint",
                    "\"iteration\" is no column the import sets and no field of the project"
                ),
                problem(1, "Deadline", "the import does not set created_at"),
                problem(1, "STORY", "two columns are mapped to due"),
                problem(2, "Note", "\"a note\" is not a date YYYY-MM-DD"),
            ]
        );

        let planned = plan(&core, keel, "name,title,Title\nx,a,b\n");
        assert_eq!(
            planned.problems,
            [problem(
                1,
                "Title",
                "more than one column is title; rename or remove one"
            )]
        );
        let planned = plan(&core, keel, "name\nx\n");
        assert_eq!(
            planned.problems,
            [CsvProblem {
                row: 1,
                column: None,
                reason: "no column is the title".to_owned(),
                fault: Some(CsvFault::NoTitle),
            }]
        );
    }

    #[test]
    fn a_target_that_names_two_fields_says_so_and_leaves_the_remedy_to_the_client() {
        // Two fields of one name are what a merge of two copies can produce; a command refuses
        // the second.
        let tmp = TempDir::new();
        let (a_dir, b_dir) = (tmp.path("a"), tmp.path("b"));
        let (base, keel) = home(&a_dir);
        drop(base);
        copy_dir(&a_dir, &b_dir);
        let mut core = Core::open(&a_dir, config(1, 11)).unwrap();
        // Another author, so that the two copies write as different peers.
        let mut other = Core::open(&b_dir, config(2, 22)).unwrap();
        new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let twin = Command::CreateField {
            name: "points".to_owned(),
            field_type: FieldType::Number,
            options: Vec::new(),
        };
        let made = other.execute(&author(2), twin).unwrap();
        let twin = created(&made, |entity| match entity {
            ChangedEntity::Field(id) => Some(*id),
            _ => None,
        });
        let updates = other
            .export_updates_since(&core.version().unwrap())
            .unwrap();
        core.import_updates(&updates).unwrap();
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: twin,
                project: keel,
            },
        );

        for target in ["Points", "field:Points"] {
            let planned = plan_with(
                &core,
                keel,
                "title,Effort\nA,1\n",
                &mapped(&[("Effort", target)]),
            );

            assert_eq!(
                planned.problems,
                [faulted(
                    1,
                    "Effort",
                    CsvFault::AmbiguousField,
                    &format!(
                        "more than one field of the project is named \"{}\"",
                        target.trim_start_matches("field:")
                    )
                )],
                "{target}"
            );
        }
    }

    fn mapping(column: &str, target: &str) -> CsvColumnMapping {
        CsvColumnMapping {
            column: column.to_owned(),
            target: target.to_owned(),
        }
    }

    fn mapped(map: &[(&str, &str)]) -> CsvImportOptions {
        CsvImportOptions {
            map: map
                .iter()
                .map(|(column, target)| mapping(column, target))
                .collect(),
            ..CsvImportOptions::default()
        }
    }

    #[test]
    fn an_ignored_column_is_not_read_and_the_items_get_the_default() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        // The last cell of the ignored column is not UTF-8.
        let csv = b"title,status,Sprint\nFirst,Nowhere,1\nSecond,Done,2\nThird,\xff,3\n";

        let planned = core
            .plan_csv_import(keel, &csv[..], &mapped(&[("Status", "")]))
            .unwrap();

        assert_eq!(planned.problems, []);
        assert!(planned.rows.iter().all(|row| row.status.is_none()));
        assert_eq!(planned.ignored_columns, ["Sprint"]);
        let done = core.apply_csv_import(&author(1), &planned).unwrap();
        assert_eq!(done.items.len(), 3);
        for item in &done.items {
            assert_eq!(
                crate::common::item(&core, item.id).status,
                Some(status(&core, "To do"))
            );
        }
    }

    /// The columns of the plan as `(name, kind, target, field)`.
    fn read_as(
        planned: &CsvImportPlan,
    ) -> Vec<(&str, CsvColumnKind, Option<&str>, Option<FieldId>)> {
        planned
            .columns
            .iter()
            .map(|column| {
                (
                    column.column.as_str(),
                    column.kind,
                    column.target.as_deref(),
                    column.field,
                )
            })
            .collect()
    }

    #[test]
    fn ignoring_the_title_is_a_problem_that_says_why() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let csv = "Title,status\nA,Done\n";

        let planned = plan_with(&core, keel, csv, &mapped(&[("title", "  ")]));

        assert_eq!(
            planned.problems,
            [faulted(
                1,
                "Title",
                CsvFault::TitleIgnored,
                "the import needs a title and this column is ignored"
            )]
        );
        assert_eq!(planned.rows[0].title, "");

        // Another column chosen for the title takes the place of the ignored one.
        let planned = plan_with(
            &core,
            keel,
            "title,Summary\nNo,Yes\n",
            &mapped(&[("title", ""), ("Summary", "title")]),
        );
        assert_eq!(planned.problems, []);
        assert_eq!(planned.rows[0].title, "Yes");
    }

    #[test]
    fn an_ignored_column_claims_no_target_and_follows_the_rules_of_a_mapping() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let points = new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        // Two columns for one field, by its name and by its ID.
        let csv = format!("title,Points,{points}\nA,1,2\n");
        assert_eq!(
            plan(&core, keel, &csv).problems,
            [problem(
                1,
                &points.to_string(),
                "more than one column is Points; rename or remove one"
            )]
        );

        let planned = plan_with(&core, keel, &csv, &mapped(&[("points", "")]));

        assert_eq!(planned.problems, []);
        assert_eq!(planned.rows[0].fields[0].value, "2");
        assert_eq!(
            read_as(&planned),
            [
                ("title", CsvColumnKind::Fixed, Some("title"), None),
                ("Points", CsvColumnKind::Ignored, None, None),
                (
                    points.to_string().as_str(),
                    CsvColumnKind::Field,
                    Some("Points"),
                    Some(points)
                ),
            ]
        );
        assert_eq!(planned.ignored_columns, Vec::<String>::new());

        let planned = plan_with(
            &core,
            keel,
            "title,status,Status \nA,Done,Done\n",
            &mapped(&[
                ("status", ""),
                ("Nothing", ""),
                ("title", "title"),
                ("title", ""),
            ]),
        );
        assert_eq!(
            planned.problems,
            [
                faulted(
                    1,
                    "status",
                    CsvFault::AmbiguousColumn,
                    "more than one column is named \"status\""
                ),
                problem(1, "Nothing", "the file has no column \"Nothing\""),
                problem(1, "title", "the column is mapped twice"),
                problem(
                    1,
                    "Status ",
                    "more than one column is status; rename or remove one"
                ),
            ]
        );

        // A required field needs its value, so its column cannot be left out.
        run(
            &mut core,
            Command::SetFieldRequired {
                field: points,
                required: true,
            },
        );
        let planned = plan_with(
            &core,
            keel,
            "title,Points\nA,1\n",
            &mapped(&[("Points", "")]),
        );
        assert_eq!(
            planned.problems,
            [problem(
                2,
                "Points",
                "the field is required and has no value"
            )]
        );

        // The limit on a name holds for an ignored column too.
        let long = "n".repeat(201);
        let refusal = core.plan_csv_import(
            keel,
            format!("title,{long}\n").as_bytes(),
            &mapped(&[(&long, "")]),
        );
        assert!(
            matches!(&refusal, Err(KeelError::Validation(ValidationError::ImportFile(reason)))
                if reason == "a column name is longer than 200 characters"),
            "{refusal:?}"
        );
    }

    #[test]
    fn an_export_with_ignored_columns_is_still_read_by_position() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        // Fields named like fixed columns, which only their place tells apart.
        let own_assignees = new_field(&mut core, keel, "Assignees", FieldType::Text, &[]);
        let own_title = new_field(&mut core, keel, "Title", FieldType::Text, &[]);
        let points = new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        let done_status = status(&core, "Done");
        run(
            &mut core,
            Command::SetStatus {
                id: task,
                status: done_status,
            },
        );
        run(
            &mut core,
            Command::SetDescription {
                id: task,
                text: "Text".to_owned(),
            },
        );
        for (field, value) in [(own_assignees, json!("not a person")), (points, json!(3))] {
            run(
                &mut core,
                Command::SetFieldValue {
                    item: task,
                    field,
                    value: Some(value),
                },
            );
        }
        let csv = core.export_csv(keel).unwrap();

        // One of the first eight columns, one field and two of the last three.
        let planned = plan_with(
            &core,
            keel,
            &csv,
            &mapped(&[
                ("status", ""),
                ("Points", ""),
                ("description", ""),
                ("created_at", ""),
            ]),
        );

        assert_eq!(planned.problems, []);
        let row = &planned.rows[0];
        assert_eq!(row.title, "Task");
        assert_eq!(row.status, None);
        assert_eq!(row.description, "");
        let values: Vec<(FieldId, &str)> = row
            .fields
            .iter()
            .map(|field| (field.field, field.value.as_str()))
            .collect();
        assert_eq!(values, [(own_assignees, "not a person")]);
        assert_eq!(planned.ignored_columns, ["updated_at"]);
        let fixed = |name| (name, CsvColumnKind::Fixed, Some(name), None);
        let ignored = |name| (name, CsvColumnKind::Ignored, None, None);
        let field = |name, id| (name, CsvColumnKind::Field, Some(name), Some(id));
        assert_eq!(
            read_as(&planned),
            [
                fixed("key"),
                fixed("title"),
                fixed("type"),
                fixed("parent"),
                ignored("status"),
                fixed("priority"),
                fixed("assignees"),
                fixed("start"),
                fixed("due"),
                field("Assignees", own_assignees),
                field("Title", own_title),
                ignored("Points"),
                ignored("description"),
                ignored("created_at"),
                ("updated_at", CsvColumnKind::Unmapped, None, None),
            ]
        );
    }

    #[test]
    fn the_plan_tells_a_field_named_status_from_the_status_column() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let own = new_field(&mut core, keel, "status", FieldType::Text, &[]);
        new_item(&mut core, NodeKind::Task, keel, "Task");
        let csv = core.export_csv(keel).unwrap();

        let planned = plan(&core, keel, &csv);

        assert_eq!(planned.problems, []);
        let named: Vec<_> = read_as(&planned)
            .into_iter()
            .filter(|column| column.0 == "status")
            .collect();
        assert_eq!(
            named,
            [
                ("status", CsvColumnKind::Fixed, Some("status"), None),
                ("status", CsvColumnKind::Field, Some("status"), Some(own)),
            ]
        );
    }

    fn at(position: u32, column: &str, target: &str) -> CsvPositionMapping {
        CsvPositionMapping {
            position,
            column: column.to_owned(),
            target: target.to_owned(),
        }
    }

    fn mapped_at(map_at: &[CsvPositionMapping]) -> CsvImportOptions {
        CsvImportOptions {
            map_at: map_at.to_vec(),
            ..CsvImportOptions::default()
        }
    }

    #[test]
    fn two_columns_of_one_name_are_told_apart_by_position() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let own = new_field(&mut core, keel, "status", FieldType::Text, &[]);
        let task = new_item(&mut core, NodeKind::Task, keel, "Task");
        let done_status = status(&core, "Done");
        run(
            &mut core,
            Command::SetStatus {
                id: task,
                status: done_status,
            },
        );
        run(
            &mut core,
            Command::SetFieldValue {
                item: task,
                field: own,
                value: Some(json!("mine")),
            },
        );
        let csv = core.export_csv(keel).unwrap();
        // A name alone does not reach either of the two.
        assert_eq!(
            plan_with(&core, keel, &csv, &mapped(&[("status", "")])).problems,
            [faulted(
                1,
                "status",
                CsvFault::AmbiguousColumn,
                "more than one column is named \"status\""
            )]
        );

        let without_field = plan_with(&core, keel, &csv, &mapped_at(&[at(9, "status", "")]));

        assert_eq!(without_field.problems, []);
        assert_eq!(without_field.rows[0].status.as_deref(), Some("Done"));
        assert_eq!(without_field.rows[0].fields, []);
        assert_eq!(without_field.columns[4].kind, CsvColumnKind::Fixed);
        assert_eq!(without_field.columns[9].kind, CsvColumnKind::Ignored);

        let without_status = plan_with(&core, keel, &csv, &mapped_at(&[at(4, "status", "")]));

        assert_eq!(without_status.problems, []);
        assert_eq!(without_status.rows[0].status, None);
        assert_eq!(without_status.columns[4].kind, CsvColumnKind::Ignored);
        assert_eq!(without_status.columns[9].field, Some(own));
        let done = core.apply_csv_import(&author(1), &without_status).unwrap();
        let item = crate::common::item(&core, done.items[0].id);
        assert_eq!(item.status, Some(status(&core, "To do")));
        assert_eq!(item.field_values[&own]["value"], "mine");
    }

    #[test]
    fn a_position_the_header_does_not_bear_out_is_a_problem() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let csv = "title,status,status\nA,Done,Done\n";

        let planned = plan_with(
            &core,
            keel,
            csv,
            &mapped_at(&[
                at(3, "status", ""),
                at(u32::MAX, "status", ""),
                at(1, "title", ""),
                at(2, " STATUS", ""),
                at(2, "status", "status"),
            ]),
        );

        let beyond = |position: u32| {
            problem(
                1,
                "status",
                &format!(
                    "the file has no column at position {position}; its columns are at \
                     positions 0 to 2"
                ),
            )
        };
        assert_eq!(
            planned.problems,
            [
                beyond(3),
                beyond(u32::MAX),
                problem(
                    1,
                    "title",
                    "the column at position 1 is \"status\", not \"title\""
                ),
                problem(1, "status", "the column is mapped twice"),
            ]
        );
        assert_eq!(planned.columns[2].kind, CsvColumnKind::Ignored);

        // One column by its name and by its place.
        let options = CsvImportOptions {
            map: vec![mapping("title", "title")],
            ..mapped_at(&[at(0, "title", "")])
        };
        assert_eq!(
            plan_with(&core, keel, "title\nA\n", &options).problems,
            [problem(1, "title", "the column is mapped twice")]
        );

        // A target chosen by place is claimed like one chosen by name.
        let planned = plan_with(&core, keel, csv, &mapped_at(&[at(2, "status", "status")]));
        assert_eq!(planned.problems, []);
        assert_eq!(planned.columns[1].kind, CsvColumnKind::Unmapped);
        assert_eq!(planned.columns[2].kind, CsvColumnKind::Fixed);
        let planned = plan_with(
            &core,
            keel,
            "title,Title\nNo,Yes\n",
            &mapped_at(&[at(0, "title", "")]),
        );
        assert_eq!(planned.problems, []);
        assert_eq!(planned.rows[0].title, "Yes");
    }

    #[test]
    fn a_value_that_does_not_resolve_is_a_problem_of_its_row_and_column() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let gone = new_person(&mut core, "Gone");
        run(&mut core, Command::DeletePerson { id: gone });
        new_person(&mut core, "Twin");
        new_person(&mut core, "twin");
        new_person(&mut core, "Smith; John");
        let size = new_field(
            &mut core,
            keel,
            "Size",
            FieldType::MultiSelect,
            &["S", "XL", "xl"],
        );
        let old = run(
            &mut core,
            Command::AddFieldOption {
                field: size,
                name: "Old".to_owned(),
                after: None,
            },
        );
        let old = created(&old, |entity| match entity {
            ChangedEntity::FieldOption(id) => Some(*id),
            _ => None,
        });
        run(
            &mut core,
            Command::DeleteFieldOption {
                field: size,
                option: old,
            },
        );
        new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        new_field(&mut core, keel, "Billed", FieldType::Checkbox, &[]);
        new_field(&mut core, keel, "Link", FieldType::Url, &[]);
        new_field(&mut core, keel, "Ready", FieldType::Date, &[]);
        new_field(&mut core, keel, "Owner", FieldType::Person, &[]);
        let workflow = list_workflows(&core, false)[0].id;
        let review = run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "#000000".to_owned(),
                after: None,
            },
        );
        let review = created(&review, |entity| match entity {
            ChangedEntity::Status(id) => Some(*id),
            _ => None,
        });
        let todo = status(&core, "To do");
        run(
            &mut core,
            Command::DeleteStatus {
                status: review,
                move_items_to: todo,
            },
        );
        let version = core.version().unwrap();
        let header = "title,type,status,assignees,start,due,Size,Points,Billed,Link,Ready,Owner";
        let long = "x".repeat(501);
        let rows = [
            "  ,,,,,,,,,,,".to_owned(),
            "a,bug,,,,,,,,,,".to_owned(),
            "a,,Review,,,,,,,,,".to_owned(),
            "a,,,Nobody,,,,,,,,".to_owned(),
            "a,,,Gone,,,,,,,,".to_owned(),
            "a,,,TWIN,,,,,,,,".to_owned(),
            "a,,,\"Smith; John\",,,,,,,,".to_owned(),
            "a,,,,31.12.2026,,,,,,,".to_owned(),
            "a,,,,,2026-02-30,,,,,,".to_owned(),
            "a,,,,2026-12-02,2026-12-01,,,,,,".to_owned(),
            "a,,,,,,Huge,,,,,".to_owned(),
            "a,,,,,,S; Old,,,,,".to_owned(),
            "a,,,,,,XL,,,,,".to_owned(),
            "a,,,,,,S; s,,,,,".to_owned(),
            "a,,,,,,,\"2,5\",,,,".to_owned(),
            "a,,,,,,,inf,,,,".to_owned(),
            "a,,,,,,,,yes,,,".to_owned(),
            "a,,,,,,,,,example.com,,".to_owned(),
            "a,,,,,,,,,,soon,".to_owned(),
            "a,,,,,,,,,,,Gone".to_owned(),
            format!("{long},,,,,,,,,,,"),
            "a,,,".to_owned(),
        ];
        let csv = format!("{header}\n{}\n", rows.join("\n"));

        let planned = plan(&core, keel, &csv);

        let got: Vec<(u64, &str, &str)> = planned
            .problems
            .iter()
            .map(|found| {
                (
                    found.row,
                    found.column.as_deref().unwrap_or(""),
                    found.reason.as_str(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (2, "title", "the title is empty"),
                (3, "type", "\"bug\" is not epic, task or subtask"),
                (4, "status", "the status \"Review\" is deleted"),
                (5, "assignees", "no person is named \"Nobody\""),
                (6, "assignees", "the person \"Gone\" is deleted"),
                (7, "assignees", "\"TWIN\" names more than one person"),
                (
                    8,
                    "assignees",
                    "a name that holds a ; cannot be told apart from two names"
                ),
                (9, "start", "\"31.12.2026\" is not a date YYYY-MM-DD"),
                (10, "due", "\"2026-02-30\" is not a date YYYY-MM-DD"),
                (
                    11,
                    "due",
                    "the due date 2026-12-01 is before the start date 2026-12-02"
                ),
                (12, "Size", "no option of the field is named \"Huge\""),
                (13, "Size", "the option \"Old\" is deleted"),
                (14, "Size", "\"XL\" names more than one option of the field"),
                (15, "Size", "the same option is chosen more than once"),
                (16, "Points", "\"2,5\" is not a number with a decimal point"),
                (17, "Points", "\"inf\" is not a number with a decimal point"),
                (18, "Billed", "\"yes\" is not true or false"),
                (
                    19,
                    "Link",
                    "a URL must be absolute and start with http:// or https://"
                ),
                (20, "Ready", "\"soon\" is not a date YYYY-MM-DD"),
                (21, "Owner", "the person \"Gone\" is deleted"),
                (22, "title", "the title has 501 characters, more than 500"),
                (23, "", "the row has 4 cells and the header has 12"),
            ]
        );
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn a_required_field_needs_a_value_in_every_row() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let points = new_field(&mut core, keel, "Points", FieldType::Number, &[]);
        run(
            &mut core,
            Command::SetFieldRequired {
                field: points,
                required: true,
            },
        );

        let planned = plan(&core, keel, "title,Points\nA,1\nB,\nC,x\n");
        assert_eq!(
            planned.problems,
            [
                problem(3, "Points", "the field is required and has no value"),
                problem(4, "Points", "\"x\" is not a number with a decimal point"),
            ]
        );
        let planned = plan(&core, keel, "title\nA\n");
        assert_eq!(
            planned.problems,
            [problem(
                2,
                "Points",
                "the field is required and has no value"
            )]
        );
    }

    #[test]
    fn a_parent_is_a_row_of_the_file_or_an_item_of_the_project() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let other = new_project(&mut core, "Other", "OTH");
        // KEEL-1 and KEEL-2, and OTH-1.
        let epic = new_item(&mut core, NodeKind::Epic, keel, "Old epic");
        let task = new_item(&mut core, NodeKind::Task, epic, "Old task");
        new_item(&mut core, NodeKind::Task, other, "Elsewhere");

        // A key of the file names its row, also when an item has it too; rows can come before
        // their parent.
        let csv = "key,title,type,parent\n\
                   KEEL-2,Step,subtask,x-1\n\
                   X-1,New task,task,KEEL-1\n\
                   keel-1,New epic,epic,\n\
                   ,Under the new task,subtask,X-1\n";
        let planned = plan(&core, keel, csv);
        assert_eq!(planned.problems, []);
        assert_eq!(
            planned
                .rows
                .iter()
                .map(|row| row.parent.clone())
                .collect::<Vec<_>>(),
            [
                Some(CsvImportParent::Row { row: 3 }),
                Some(CsvImportParent::Row { row: 4 }),
                None,
                Some(CsvImportParent::Row { row: 3 }),
            ]
        );

        let done = import(
            &mut core,
            keel,
            "key,title,type,parent\n\
             s,Step,subtask,t\n\
             t,New task,task,KEEL-1\n\
             ,Under the old task,subtask,KEEL-2\n\
             ,Another step,subtask,t\n",
        );
        let parent_of = |id: NodeId| {
            let item = crate::common::get_item(&core, id, false).unwrap();
            item.parent
        };
        let title_of = |id: NodeId| crate::common::item(&core, id).title;
        let ids: BTreeMap<String, NodeId> = done
            .items
            .iter()
            .map(|item| (title_of(item.id), item.id))
            .collect();
        assert_eq!(parent_of(ids["New task"]), epic);
        assert_eq!(parent_of(ids["Step"]), ids["New task"]);
        assert_eq!(parent_of(ids["Another step"]), ids["New task"]);
        assert_eq!(parent_of(ids["Under the old task"]), task);
        // Parents are created first and siblings keep the order of their rows.
        assert_eq!(
            crate::common::child_ids(&core, ids["New task"]),
            [ids["Step"], ids["Another step"]]
        );
        let keys: BTreeMap<String, String> = done
            .items
            .iter()
            .map(|item| (title_of(item.id), item.key.clone()))
            .collect();
        assert_eq!(keys["New task"], "KEEL-3");
        assert_eq!(keys["Step"], "KEEL-4");
    }

    #[test]
    fn an_unknown_parent_a_cycle_or_a_refused_hierarchy_is_a_problem() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let other = new_project(&mut core, "Other", "OTH");
        new_item(&mut core, NodeKind::Task, keel, "Old task");
        new_item(&mut core, NodeKind::Task, other, "Elsewhere");
        let gone = new_item(&mut core, NodeKind::Task, keel, "Deleted");
        run(&mut core, Command::DeleteItem { id: gone });
        let version = core.version().unwrap();
        let csv = "key,title,type,parent\n\
                   a,A,task,nope\n\
                   b,B,task,OTH-1\n\
                   c,C,subtask,KEEL-2\n\
                   d,D,task,e\n\
                   e,E,task,f\n\
                   f,F,task,d\n\
                   g,G,task,g\n\
                   h,H,subtask,\n\
                   i,I,epic,KEEL-1\n\
                   dup,J,task,\n\
                   dup,K,task,\n\
                   l,L,subtask,dup\n\
                   m,M,subtask,d\n\
                   n,N,subtask,nope,extra\n";

        let planned = plan(&core, keel, csv);

        let cycle = |rows: &str| format!("the parents of rows {rows} form a cycle");
        assert_eq!(
            planned.problems,
            [
                problem(
                    2,
                    "parent",
                    "no row of the file and no item of the project has the key \"nope\""
                ),
                problem(3, "parent", "\"OTH-1\" is an item of another project"),
                problem(
                    4,
                    "parent",
                    "no row of the file and no item of the project has the key \"KEEL-2\""
                ),
                problem(5, "parent", &cycle("5, 6, 7")),
                problem(6, "parent", &cycle("5, 6, 7")),
                problem(7, "parent", &cycle("5, 6, 7")),
                problem(8, "parent", "the row names itself as its parent"),
                problem(
                    9,
                    "parent",
                    "a subtask cannot be directly under the project"
                ),
                problem(10, "parent", "an epic cannot be under a task"),
                problem(13, "parent", "more than one row has the key \"dup\""),
                // The cells of a row of another width are not read for what else is wrong.
                CsvProblem {
                    row: 15,
                    column: None,
                    reason: "the row has 5 cells and the header has 4".to_owned(),
                    fault: None,
                },
            ]
        );
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn a_header_alone_imports_nothing() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let version = core.version().unwrap();

        let done = import(&mut core, keel, "title,status\n,\n,\n");

        assert_eq!(done.items, []);
        assert_eq!(done.executed.change, None);
        assert_eq!(core.version().unwrap(), version);
    }

    /// A header and then rows without end.
    struct Endless {
        head: &'static [u8],
        row: usize,
    }

    impl Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let source: &[u8] = if self.head.is_empty() {
                b"x\n"
            } else {
                self.head
            };
            let take = source.len().min(buffer.len());
            buffer[..take].copy_from_slice(&source[..take]);
            if self.head.is_empty() {
                self.row += 1;
            } else {
                self.head = &self.head[take..];
            }
            Ok(take)
        }
    }

    #[test]
    fn a_file_over_5000_rows_is_refused_before_the_rest_is_read() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let mut source = Endless {
            head: b"title\n",
            row: 0,
        };

        let refusal = core.plan_csv_import(keel, &mut source, &CsvImportOptions::default());

        let Err(KeelError::Validation(ValidationError::ImportFile(reason))) = refusal else {
            panic!("not a refusal: {refusal:?}");
        };
        assert_eq!(
            reason,
            "it has more than 5000 rows; split it into files of at most 5000"
        );
        assert!(source.row < 20_000, "{} rows were read", source.row);
        assert_eq!(MAX_IMPORT_ROWS, 5_000);
    }

    #[test]
    fn a_file_of_5000_rows_is_imported_as_one_commit() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let history = activity(&core);
        let csv: String = std::iter::once("title\n".to_owned())
            .chain((1..=MAX_IMPORT_ROWS).map(|n| format!("Task {n}\n")))
            .collect();

        let done = import(&mut core, keel, &csv);

        assert_eq!(done.items.len(), MAX_IMPORT_ROWS);
        assert_eq!(done.items[MAX_IMPORT_ROWS - 1].key, "KEEL-5000");
        assert_eq!(done.executed.created.len(), MAX_IMPORT_ROWS);
        let QueryResult::History(page) = core
            .query(&Query::Activity {
                since: None,
                page: Page::default(),
            })
            .unwrap()
        else {
            panic!("not history");
        };
        assert!(
            !history
                .iter()
                .any(|entry| entry.command_id == done.executed.command_id)
        );
        assert!(
            page.entries
                .iter()
                .all(|entry| entry.command_id == done.executed.command_id)
        );
    }

    /// Hands out its bytes one per read, so that a CR and the LF after it arrive apart.
    struct ByteByByte<'a>(&'a [u8]);

    impl Read for ByteByByte<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let one = buffer.len().min(1);
            self.0.read(&mut buffer[..one])
        }
    }

    #[test]
    fn a_stray_quote_is_located_whatever_ends_the_lines() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let on_line_3 = "line 3 has text after the closing quote of a cell; a quote inside a quoted \
                         cell is written twice";

        for end in ["\r", "\n", "\r\n"] {
            let csv = format!("title{end}ok{end}\"bad\"x{end}");
            assert_eq!(refused(&core, keel, csv.as_bytes()), on_line_3, "{csv:?}");

            let apart = core.plan_csv_import(
                keel,
                ByteByByte(csv.as_bytes()),
                &CsvImportOptions::default(),
            );
            match apart {
                Err(KeelError::Validation(ValidationError::ImportFile(reason))) => {
                    assert_eq!(reason, on_line_3, "{csv:?} read byte by byte");
                }
                other => panic!("not a refusal of the file: {other:?}"),
            }
        }
    }

    #[test]
    fn a_file_that_is_no_table_is_refused_with_the_reason() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));

        assert_eq!(refused(&core, keel, b""), "it has no header row");
        assert_eq!(
            refused(&core, keel, b"\xEF\xBB\xBF\n\n"),
            "it has no header row"
        );
        assert_eq!(
            refused(&core, keel, b"ti\xfftle\nx\n"),
            "its header row is not UTF-8 text; save it as CSV UTF-8"
        );
        assert_eq!(
            refused(&core, keel, b"\xFF\xFEt\x00i\x00\n\x00"),
            "its header row is not UTF-8 text; save it as CSV UTF-8"
        );
        let unterminated = "a quoted cell is not closed before the file ends";
        assert_eq!(refused(&core, keel, b"title\n\"abc\nnext\n"), unterminated);
        assert_eq!(refused(&core, keel, b"\"title\nabc\n"), unterminated);
        assert_eq!(
            refused(&core, keel, b"title,x\n\"abc,1\nb,\"2\"\n"),
            "line 3 has text after the closing quote of a cell; a quote inside a quoted cell is \
             written twice"
        );
        let widest = format!("title{}", ",".repeat(MAX_IMPORT_COLUMNS - 1));
        let planned = plan(&core, keel, &format!("{widest}\n"));
        assert_eq!(planned.ignored_columns.len(), MAX_IMPORT_COLUMNS - 1);
        let columns = vec!["a"; MAX_IMPORT_COLUMNS + 1].join(",");
        assert_eq!(
            refused(&core, keel, format!("{columns}\n").as_bytes()),
            "it has more than 200 columns"
        );
        let header = vec!["a"; 40_000].join(",");
        assert_eq!(
            refused(&core, keel, format!("{header}\n").as_bytes()),
            "its header line is longer than 65536 bytes"
        );
        let mut huge = b"title\n".to_vec();
        huge.resize(usize::try_from(MAX_IMPORT_BYTES).unwrap() + 1, b'x');
        assert_eq!(
            refused(&core, keel, &huge),
            "it is larger than 33554432 bytes; split it"
        );

        // Text that is not UTF-8 in a row is that row's problem.
        let bytes = b"title,assignees\nok,\n\xff,Bea\nK\xf6ln,\n";
        let planned = core
            .plan_csv_import(keel, &bytes[..], &CsvImportOptions::default())
            .unwrap();
        let not_utf8 = "not UTF-8 text; save the file as CSV UTF-8";
        assert_eq!(
            planned.problems,
            [problem(3, "title", not_utf8), problem(4, "title", not_utf8)]
        );
    }

    #[test]
    fn a_cell_of_many_values_is_one_problem_however_long_it_is() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        new_field(&mut core, keel, "Size", FieldType::MultiSelect, &["S"]);
        let repeated = "S;".repeat(200_000);
        let people = "Bea;BEA;".repeat(100_000);
        let unknown = (0..100_000)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(";x");
        let unknown = format!("x{unknown}");
        let csv = format!("title,assignees,Size\nA,{people},{repeated}\nB,{unknown},{unknown}\n");

        let planned = plan(&core, keel, &csv);

        assert_eq!(
            planned.problems,
            [
                problem(2, "Size", "the same option is chosen more than once"),
                problem(3, "assignees", "no person is named \"x0\""),
                problem(3, "Size", "no option of the field is named \"x0\""),
            ]
        );
        assert_eq!(planned.rows[0].assignees, ["Bea"]);
    }

    #[test]
    fn a_long_column_name_refuses_the_file_with_and_without_a_delimiter() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));
        let rows = "t,x\n".repeat(500);
        let refusal = |name: &str, delimiter: Option<CsvDelimiter>| {
            let csv = format!("title,{name}\n{rows}");
            let options = CsvImportOptions {
                delimiter,
                ..CsvImportOptions::default()
            };
            match core.plan_csv_import(keel, csv.as_bytes(), &options) {
                Err(KeelError::Validation(ValidationError::ImportFile(reason))) => reason,
                Ok(planned) => panic!(
                    "{} problems, the first naming a column of {} bytes",
                    planned.problems.len(),
                    planned
                        .problems
                        .first()
                        .and_then(|found| found.column.as_ref())
                        .map_or(0, String::len)
                ),
                other => panic!("not a refusal of the file: {other:?}"),
            }
        };
        let too_long = "a column name is longer than 200 characters";
        let line_too_long = "its header line is longer than 65536 bytes";
        for delimiter in [None, Some(CsvDelimiter::Comma)] {
            // Matched as `start` once trimmed.
            let padded = format!("start{}", " ".repeat(60_000));
            assert_eq!(refusal(&padded, delimiter), too_long, "{delimiter:?}");
            let line = format!("start{}", " ".repeat(400_000));
            assert_eq!(refusal(&line, delimiter), line_too_long, "{delimiter:?}");
            assert_eq!(refusal(&"n".repeat(201), delimiter), too_long);
        }

        // The longest name is read, also with the `'` the export puts before a formula.
        for name in ["n".repeat(200), format!("'={}", "n".repeat(199))] {
            let planned = plan(&core, keel, &format!("title,{name}\nt,x\n"));
            assert_eq!(planned.problems, []);
            assert_eq!(planned.ignored_columns[0].chars().count(), 200);
        }
    }

    #[test]
    fn a_deleted_persons_name_that_holds_a_semicolon_is_not_read_as_two_people() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        new_person(&mut core, "Smith");
        new_person(&mut core, "Jones");
        let gone = new_person(&mut core, "Smith; Jones");
        run(&mut core, Command::DeletePerson { id: gone });

        let planned = plan(&core, keel, "title,assignees\nTask,Smith; Jones\n");

        assert_eq!(
            planned.problems,
            [problem(
                2,
                "assignees",
                "a name that holds a ; cannot be told apart from two names"
            )]
        );
    }

    #[test]
    fn a_deleted_options_name_that_holds_a_semicolon_is_not_read_as_two_options() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let area = new_field(
            &mut core,
            keel,
            "Area",
            FieldType::MultiSelect,
            &["ui", "core", "ui; core"],
        );
        let gone = option(&core, area, "ui; core");
        run(
            &mut core,
            Command::DeleteFieldOption {
                field: area,
                option: gone,
            },
        );

        let planned = plan(&core, keel, "title,Area\nTask,ui; core\n");

        assert_eq!(
            planned.problems,
            [problem(
                2,
                "Area",
                "a name that holds a ; cannot be told apart from two names"
            )]
        );
    }

    #[test]
    fn the_plan_shows_the_values_of_two_fields_that_share_a_name() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (mut core, keel) = home(&dir);
        // Another process that has not taken in the first field creates one of the same name.
        let mut other = Core::open(&dir, config(2, 500)).unwrap();
        let first = new_field(&mut core, keel, "Size", FieldType::Text, &[]);
        let done = other
            .execute(
                &author(2),
                Command::CreateField {
                    name: "Size".to_owned(),
                    field_type: FieldType::Text,
                    options: Vec::new(),
                },
            )
            .unwrap();
        let second = created(&done, |entity| match entity {
            ChangedEntity::Field(id) => Some(*id),
            _ => None,
        });
        other
            .execute(
                &author(2),
                Command::EnableFieldForProject {
                    field: second,
                    project: keel,
                },
            )
            .unwrap();
        drop(other);
        core.take_in_local_changes().unwrap();
        // Of the two concurrent changes of the project's field list one is kept.
        for field in [first, second] {
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: keel,
                },
            );
        }
        let options = CsvImportOptions {
            map: [("one", first), ("two", second)]
                .map(|(column, field)| CsvColumnMapping {
                    column: column.to_owned(),
                    target: format!("field:{field}"),
                })
                .to_vec(),
            ..CsvImportOptions::default()
        };

        let planned = plan_with(&core, keel, "title,one,two\nTask,small,large\n", &options);

        assert_eq!(planned.problems, []);
        let value: Value = serde_json::to_value(&planned).unwrap();
        let mut shown = value["rows"][0]["fields"]
            .as_array()
            .unwrap_or_else(|| panic!("not every value apart: {}", value["rows"][0]["fields"]))
            .clone();
        shown.sort_by_key(|field| field["value"].as_str().map(str::to_owned));
        assert_eq!(
            shown,
            [
                json!({"field": second.to_string(), "name": "Size", "value": "large"}),
                json!({"field": first.to_string(), "name": "Size", "value": "small"}),
            ]
        );
        let done = core.apply_csv_import(&author(1), &planned).unwrap();
        let stored = crate::common::item(&core, done.items[0].id).field_values;
        assert_eq!(stored[&first]["value"], "small");
        assert_eq!(stored[&second]["value"], "large");
    }

    #[test]
    fn damage_the_apply_reads_past_is_still_reported() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (mut core, keel) = home(&dir);
        let planned = plan(&core, keel, "title\nTask\n");
        let mut other = Core::open(&dir, config(2, 500)).unwrap();
        let segment = dir
            .join("doc")
            .join("updates")
            .join(other.peer_id().unwrap().to_string())
            .join("0.seg");
        let write = |other: &mut Core, key: &str| {
            other
                .execute(&author(2), create_project("Unread", key))
                .unwrap();
        };
        write(&mut other, "ONE");
        let first_end = fs::read(&segment).unwrap().len();
        write(&mut other, "TWO");
        drop(other);
        // The first record no longer checks out and another follows it, so the log is damaged
        // there and nothing of it is taken in.
        let mut bytes = fs::read(&segment).unwrap();
        bytes[first_end - 1] ^= 0xff;
        fs::write(&segment, bytes).unwrap();

        core.apply_csv_import(&author(1), &planned).unwrap();

        let taken = core.take_in_local_changes().unwrap();
        assert_eq!(taken.damage.len(), 1, "{:?}", taken.damage);
    }

    #[test]
    fn a_change_between_plan_and_apply_is_not_written_over() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (mut core, keel) = home(&dir);
        let csv = "title,assignees\nImported,Bea\n";
        // Nothing of the import is written; what another process wrote is taken in.
        let conflict = |core: &mut Core, planned: &CsvImportPlan| {
            let refusal = core.apply_csv_import(&author(1), planned);
            assert!(
                matches!(&refusal, Err(KeelError::Conflict(reason))
                    if reason.contains("plan it again")),
                "{refusal:?}"
            );
            assert!(activity(core).iter().all(|entry| entry.command != "batch"));
            assert_eq!(exported(core, keel).len(), 0);
        };

        // The same core's own command.
        let planned = plan(&core, keel, csv);
        new_project(&mut core, "Between", "BTW");
        conflict(&mut core, &planned);

        // Another process's, which this core has not taken in by itself.
        let planned = plan(&core, keel, csv);
        let mut other = Core::open(&dir, config(2, 500)).unwrap();
        let bea = crate::common::person_id(&other, "Bea");
        other
            .execute(&author(2), Command::DeletePerson { id: bea })
            .unwrap();
        let version = core.version().unwrap();
        conflict(&mut core, &planned);
        assert_ne!(core.version().unwrap(), version);

        // Planned again, the person is found deleted.
        let planned = plan(&core, keel, csv);
        assert_eq!(
            planned.problems,
            [problem(2, "assignees", "the person \"Bea\" is deleted")]
        );
    }

    /// Every file of the folder but the lock files and SQLite's shared memory.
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
    fn a_workspace_of_a_newer_keel_plans_and_refuses_to_apply() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (core, keel) = home(&dir);
        drop(core);
        Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &ahead_of_this_build(NEXT_SCHEMA),
            &FixedClock::new(Timestamp::from_millis(1_762_000_000_000)),
        )
        .unwrap();
        let mut core = Core::open(&dir, config(1, 300)).unwrap();
        let before = files(&dir);

        let planned = plan(&core, keel, "title\nTask\n");

        assert_eq!(planned.problems, []);
        let refusal = core.apply_csv_import(&author(1), &planned);
        assert!(
            matches!(refusal, Err(KeelError::ReadOnly { .. })),
            "{refusal:?}"
        );
        assert_eq!(files(&dir), before);
    }

    #[test]
    fn a_workspace_an_older_build_holds_back_plans_and_refuses_to_apply() {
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
        let mut core = Core::open(&dir, config(1, 301)).unwrap();
        assert!(core.older_writer().is_some());
        let project = crate::common::projects(&core, false)[0].id;
        let version = core.version().unwrap();

        let planned = plan(&core, project, "title\nTask\n");

        assert_eq!(planned.problems, []);
        let refusal = core.apply_csv_import(&author(1), &planned);
        assert!(
            matches!(refusal, Err(KeelError::OlderWriter { .. })),
            "{refusal:?}"
        );
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn a_project_that_is_not_there_or_is_deleted_is_refused() {
        let tmp = TempDir::new();
        let (mut core, keel) = home(&tmp.path("ws"));
        let unknown: NodeId = SeededIdSource::new(4_000).next_id();

        assert!(matches!(
            core.plan_csv_import(unknown, &b"title\nA\n"[..], &CsvImportOptions::default()),
            Err(KeelError::NotFound {
                entity: "project",
                ..
            })
        ));
        run(&mut core, Command::DeleteProject { id: keel });
        assert!(matches!(
            core.plan_csv_import(keel, &b"title\nA\n"[..], &CsvImportOptions::default()),
            Err(KeelError::Validation(ValidationError::EntityDeleted {
                entity: "project",
                ..
            }))
        ));
    }

    #[test]
    fn a_plan_serializes_what_would_be_created_and_every_problem() {
        let tmp = TempDir::new();
        let (core, keel) = home(&tmp.path("ws"));

        let planned = plan(
            &core,
            keel,
            "key;title;type;parent;status;assignees;due;description;x\n\
             a;A;epic;;done;bea;2026-12-31;Text;1\n\
             b;B;;a;;Nobody;;;\n",
        );

        let value: Value = serde_json::to_value(&planned).unwrap();
        assert_eq!(value["delimiter"], ";");
        assert_eq!(value["project"], keel.to_string());
        assert_eq!(value["ignored_columns"], json!(["x"]));
        assert_eq!(
            value["rows"][0],
            json!({
                "row": 2, "type": "epic", "title": "A", "parent": null, "status": "Done",
                "priority": null, "assignees": ["Bea"], "start_date": null,
                "due_date": "2026-12-31",
                "fields": [], "description": "Text",
            })
        );
        assert_eq!(value["rows"][1]["parent"], json!({"type": "row", "row": 2}));
        assert_eq!(
            value["problems"],
            json!([{"row": 3, "column": "assignees", "reason": "no person is named \"Nobody\""}])
        );
        assert_eq!(value.as_object().unwrap().len(), 6);
    }
}

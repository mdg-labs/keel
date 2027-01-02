//! The field commands and the field query: editing definitions and options, enabling fields for
//! projects, changing a field's type with the domain's conversion table, deleting and restoring a
//! field, and setting or clearing the value an item holds.

#![allow(clippy::too_many_lines)]

mod common;

mod fields {
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_core::{
        ChangedEntity, Command, DroppedValue, HistoryEntity, NamedRef, Page, view_history,
    };
    use keel_core::{
        Completeness, Core, Executed, FieldDef, FieldError, FieldId, FieldRead, FieldType,
        FieldValue, KeelError, MAX_TEXT_CHARS, Node, NodeId, NodeKind, OptionId, PersonId,
        PersonKind, Query, QueryResult, ValidationError, ValueDropReason, completeness, read_value,
    };
    use keel_domain::{FixedClock, SeededIdSource, Timestamp};
    use keel_store::Store;
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, assert_commits, author, children, config, copy_dir, create as create_workspace,
        create_item, create_person, create_project, get_item, item, make, person_id, project,
        project_id, projects,
    };

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn field_error(error: KeelError) -> FieldError {
        match refused(error) {
            ValidationError::Field(error) => error,
            other => panic!("not a field error: {other:?}"),
        }
    }

    /// A workspace with the project `KEEL`. The folder is open as `core`.
    fn world() -> (TempDir, PathBuf, Core, NodeId) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create_workspace(&dir));
        let mut core = Core::open(&dir, config(1, 200)).unwrap();
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&core, "KEEL");
        (tmp, dir, core, keel)
    }

    fn run(core: &mut Core, command: Command) -> Executed {
        core.execute(&author(1), command).unwrap()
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

    /// Runs `command`, which must change nothing, and checks it wrote nothing.
    fn change_nothing(core: &mut Core, command: Command) {
        let export = core.canonical_export().unwrap();
        let version = core.version().unwrap();
        let events = core.subscribe();
        let done = core.execute(&author(1), command).unwrap();
        assert_eq!(done.change, None);
        assert!(done.created.is_empty() && done.changed.is_empty());
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(core.version().unwrap(), version);
        assert!(events.try_recv().is_none(), "a no-op sent an event");
    }

    fn list_fields(core: &Core, project: Option<NodeId>, include_deleted: bool) -> Vec<FieldDef> {
        match core
            .query(&Query::ListFields {
                project,
                include_deleted,
            })
            .unwrap()
        {
            QueryResult::Fields(fields) => fields,
            other => panic!("not fields: {other:?}"),
        }
    }

    fn field(core: &Core, id: FieldId) -> FieldDef {
        list_fields(core, None, true)
            .into_iter()
            .find(|field| field.id == id)
            .unwrap_or_else(|| panic!("no field {id}"))
    }

    fn field_ids(core: &Core, project: NodeId, include_deleted: bool) -> Vec<FieldId> {
        list_fields(core, Some(project), include_deleted)
            .into_iter()
            .map(|field| field.id)
            .collect()
    }

    fn live_option_names(field: &FieldDef) -> Vec<&str> {
        field
            .live_options()
            .into_iter()
            .map(|option| option.name.as_str())
            .collect()
    }

    fn option_id(field: &FieldDef, name: &str) -> OptionId {
        field
            .options
            .iter()
            .find(|option| option.name == name)
            .unwrap_or_else(|| panic!("no option {name}"))
            .id
    }

    fn create_field(
        core: &mut Core,
        name: &str,
        field_type: FieldType,
        options: &[&str],
    ) -> FieldId {
        let done = run(
            core,
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|name| (*name).to_owned()).collect(),
            },
        );
        match done.created.first() {
            Some(ChangedEntity::Field(id)) => *id,
            other => panic!("the first created entity is not a field: {other:?}"),
        }
    }

    fn enable(core: &mut Core, field: FieldId, project: NodeId) {
        run(core, Command::EnableFieldForProject { field, project });
    }

    /// A field of this type, enabled for `project`.
    fn enabled(
        core: &mut Core,
        project: NodeId,
        name: &str,
        field_type: FieldType,
        options: &[&str],
    ) -> FieldId {
        let id = create_field(core, name, field_type, options);
        enable(core, id, project);
        id
    }

    fn set_cmd(item: NodeId, field: FieldId, value: Option<Value>) -> Command {
        Command::SetFieldValue { item, field, value }
    }

    fn set(core: &mut Core, item: NodeId, field: FieldId, value: Value) {
        run(core, set_cmd(item, field, Some(value)));
    }

    fn create_with(parent: NodeId, title: &str, fields: Vec<(FieldId, Value)>) -> Command {
        match create_item(NodeKind::Task, parent, title) {
            Command::CreateItem {
                kind,
                parent,
                title,
                place,
                status,
                assignees,
                start_date,
                due_date,
                priority,
                ..
            } => Command::CreateItem {
                kind,
                parent,
                title,
                place,
                status,
                assignees,
                start_date,
                due_date,
                priority,
                fields: fields.into_iter().collect(),
            },
            other => panic!("not a CreateItem: {other:?}"),
        }
    }

    /// The raw JSON an item stores for a field, deleted and hidden items included.
    fn stored(core: &Core, id: NodeId, field: FieldId) -> Option<Value> {
        get_item(core, id, true)
            .unwrap_or_else(|| panic!("no item {id}"))
            .node
            .field_values
            .get(&field)
            .cloned()
    }

    /// What an item reads for a field, against the field's current definition.
    fn read(core: &Core, id: NodeId, field: FieldId) -> FieldRead {
        let raw = stored(core, id, field).unwrap_or(Value::Null);
        read_value(&self::field(core, field), &raw)
    }

    /// Every item of every project, deleted and hidden ones included.
    fn all_items(core: &Core) -> Vec<Node> {
        let mut found = Vec::new();
        let mut stack: Vec<NodeId> = projects(core, true)
            .into_iter()
            .map(|project| project.id)
            .collect();
        while let Some(parent) = stack.pop() {
            for child in children(core, parent, true) {
                stack.push(child.id);
                found.push(child);
            }
        }
        found.sort_by_key(|node| node.id);
        found
    }

    fn text(value: &str) -> Value {
        FieldValue::Text(value.to_owned()).to_json()
    }

    fn dropped(done: &Executed) -> Vec<DroppedValue> {
        done.changed
            .iter()
            .filter_map(|entity| match entity {
                ChangedEntity::DroppedValue(dropped) => Some(*dropped),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn change_type_converts_values() {
        let (_tmp, _dir, mut core, keel) = world();
        let size = enabled(&mut core, keel, "Size", FieldType::Text, &[]);

        let a = make(&mut core, NodeKind::Task, keel, "A");
        let b = make(&mut core, NodeKind::Task, keel, "B");
        let c = make(&mut core, NodeKind::Task, keel, "C");
        let deleted = make(&mut core, NodeKind::Task, keel, "Deleted");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let hidden = make(&mut core, NodeKind::Task, epic, "Hidden");
        let without = make(&mut core, NodeKind::Task, keel, "Without a value");
        for (item, value) in [
            (a, "42"),
            (b, "abc"),
            (c, "7"),
            (deleted, "5"),
            (hidden, "9"),
        ] {
            set(&mut core, item, size, json!(value));
        }
        // An item of a project that no longer has the field still holds its value.
        run(&mut core, create_project("Other", "OTH"));
        let other = project_id(&core, "OTH");
        enable(&mut core, size, other);
        let elsewhere = make(&mut core, NodeKind::Task, other, "Elsewhere");
        set(&mut core, elsewhere, size, json!("3"));
        run(
            &mut core,
            Command::DisableFieldForProject {
                field: size,
                project: other,
            },
        );
        // An item of a deleted project.
        run(&mut core, create_project("Gone", "GON"));
        let gone = project_id(&core, "GON");
        enable(&mut core, size, gone);
        let in_gone = make(&mut core, NodeKind::Task, gone, "In a deleted project");
        set(&mut core, in_gone, size, json!("1"));
        run(&mut core, Command::DeleteProject { id: gone });
        run(&mut core, Command::DeleteItem { id: deleted });
        run(&mut core, Command::DeleteItem { id: epic });
        let before = all_items(&core);
        let touched_before = item(&core, a).audit;
        let events = core.subscribe();

        let done = run(
            &mut core,
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Number,
            },
        );

        assert_eq!(field(&core, size).field_type, FieldType::Number);
        let number = |n: f64| FieldValue::Number(n).to_json();
        assert_eq!(stored(&core, a, size), Some(number(42.0)));
        assert_eq!(stored(&core, c, size), Some(number(7.0)));
        assert_eq!(stored(&core, deleted, size), Some(number(5.0)));
        assert_eq!(stored(&core, hidden, size), Some(number(9.0)));
        assert_eq!(stored(&core, elsewhere, size), Some(number(3.0)));
        assert_eq!(stored(&core, in_gone, size), Some(number(1.0)));
        // The value that does not parse is gone, and says so in the result.
        assert_eq!(read(&core, b, size), FieldRead::Empty);
        assert_eq!(
            dropped(&done),
            vec![DroppedValue {
                item: b,
                field: size,
                reason: ValueDropReason::Unparseable
            }]
        );
        assert_eq!(
            read(&core, a, size),
            FieldRead::Value(FieldValue::Number(42.0))
        );
        assert_eq!(stored(&core, without, size), None);

        // No item of any kind keeps a value written as the old type.
        for node in all_items(&core) {
            if let Some(raw) = node.field_values.get(&size) {
                assert!(
                    raw.is_null() || raw["type"] == json!("number"),
                    "{} keeps {raw}",
                    node.title
                );
            }
        }

        // Every item that held a value is reported, and only those.
        let rewritten: Vec<NodeId> = done
            .changed
            .iter()
            .filter_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            })
            .collect();
        let mut expected = vec![a, b, c, deleted, hidden, elsewhere, in_gone];
        let mut got = rewritten.clone();
        expected.sort();
        got.sort();
        assert_eq!(got, expected);
        assert!(done.changed.contains(&ChangedEntity::Field(size)));
        assert_eq!(done.created, []);
        // The rewritten items have their audit fields touched; the others are as they were.
        assert!(item(&core, a).audit.updated_at > touched_before.updated_at);
        for node in all_items(&core) {
            let was = before.iter().find(|held| held.id == node.id).unwrap();
            if expected.contains(&node.id) {
                assert!(
                    node.audit.updated_at > was.audit.updated_at,
                    "{} was rewritten without touching its audit fields",
                    node.title
                );
            } else {
                assert_eq!(&node, was, "{} was rewritten", node.title);
            }
        }

        // One commit, one event, and the event carries what the result does.
        let event = events.try_recv().unwrap();
        assert_eq!(event.command_id, Some(done.command_id));
        assert_eq!(event.entities, done.changed);
        assert!(events.try_recv().is_none());

        // Asking for the type the field has changes nothing.
        change_nothing(
            &mut core,
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Number,
            },
        );
    }

    #[test]
    fn change_type_reports_the_reason_for_every_dropped_value() {
        let (_tmp, _dir, mut core, keel) = world();
        let note = enabled(&mut core, keel, "Note", FieldType::Text, &[]);
        let when = enabled(&mut core, keel, "When", FieldType::Date, &[]);
        let flag = enabled(&mut core, keel, "Flag", FieldType::Checkbox, &[]);
        let pick = enabled(
            &mut core,
            keel,
            "Pick",
            FieldType::SingleSelect,
            &["Low", "High"],
        );
        let first = make(&mut core, NodeKind::Task, keel, "First");
        set(&mut core, first, note, json!("Low"));
        set(&mut core, first, when, json!("2026-03-09"));
        set(&mut core, first, flag, json!(true));
        let low = option_id(&field(&core, pick), "Low");
        set(&mut core, first, pick, json!(low.to_string()));

        // The text names no option of the field it becomes a select of: the field has none.
        let done = run(
            &mut core,
            Command::ChangeFieldType {
                field: note,
                new_type: FieldType::SingleSelect,
            },
        );
        assert_eq!(
            dropped(&done),
            vec![DroppedValue {
                item: first,
                field: note,
                reason: ValueDropReason::NoMatchingOption
            }]
        );
        assert_eq!(read(&core, first, note), FieldRead::Empty);

        let done = run(
            &mut core,
            Command::ChangeFieldType {
                field: when,
                new_type: FieldType::Checkbox,
            },
        );
        assert_eq!(
            dropped(&done),
            vec![DroppedValue {
                item: first,
                field: when,
                reason: ValueDropReason::NotConvertible
            }]
        );
        let done = run(
            &mut core,
            Command::ChangeFieldType {
                field: flag,
                new_type: FieldType::Text,
            },
        );
        assert_eq!(dropped(&done), []);
        assert_eq!(
            read(&core, first, flag),
            FieldRead::Value(FieldValue::Text("true".to_owned()))
        );
        // A select becomes text through its option names, and the options stay on the field so
        // that the way back finds them again.
        run(
            &mut core,
            Command::ChangeFieldType {
                field: pick,
                new_type: FieldType::Text,
            },
        );
        assert_eq!(
            read(&core, first, pick),
            FieldRead::Value(FieldValue::Text("Low".to_owned()))
        );
        assert_eq!(live_option_names(&field(&core, pick)), ["Low", "High"]);
        run(
            &mut core,
            Command::ChangeFieldType {
                field: pick,
                new_type: FieldType::SingleSelect,
            },
        );
        assert_eq!(
            read(&core, first, pick),
            FieldRead::Value(FieldValue::SingleSelect(low))
        );
    }

    #[test]
    fn change_type_clears_a_select_whose_option_name_is_too_long_for_a_text() {
        let (_tmp, _dir, mut core, keel) = world();
        // Characters are counted, not bytes: two bytes each here.
        let at_the_limit = "\u{e9}".repeat(MAX_TEXT_CHARS);
        let over_the_limit = "\u{e9}".repeat(MAX_TEXT_CHARS + 1);
        let pick = enabled(
            &mut core,
            keel,
            "Pick",
            FieldType::SingleSelect,
            &[&at_the_limit, &over_the_limit],
        );
        let fits = make(&mut core, NodeKind::Task, keel, "Fits");
        let too_long = make(&mut core, NodeKind::Task, keel, "Too long");
        let fits_option = option_id(&field(&core, pick), &at_the_limit);
        let too_long_option = option_id(&field(&core, pick), &over_the_limit);
        set(&mut core, fits, pick, json!(fits_option.to_string()));
        set(
            &mut core,
            too_long,
            pick,
            json!(too_long_option.to_string()),
        );

        let done = run(
            &mut core,
            Command::ChangeFieldType {
                field: pick,
                new_type: FieldType::Text,
            },
        );

        assert_eq!(
            dropped(&done),
            vec![DroppedValue {
                item: too_long,
                field: pick,
                reason: ValueDropReason::Unparseable
            }]
        );
        assert_eq!(read(&core, too_long, pick), FieldRead::Empty);
        assert_eq!(stored(&core, too_long, pick), Some(Value::Null));
        assert_eq!(
            read(&core, fits, pick),
            FieldRead::Value(FieldValue::Text(at_the_limit.clone()))
        );
        // What the conversion keeps is text that `SetFieldValue` accepts.
        set(&mut core, too_long, pick, json!(at_the_limit));
        let refused = field_error(refuse(
            &mut core,
            set_cmd(too_long, pick, Some(json!(over_the_limit))),
        ));
        assert!(matches!(refused, FieldError::TextTooLong { .. }));
    }

    #[test]
    fn change_type_leaves_a_value_written_as_another_type() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        drop(create_workspace(&a_dir));
        let mut a = Core::open(&a_dir, config(1, 201)).unwrap();
        a.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&a, "KEEL");
        let size = enabled(&mut a, keel, "Size", FieldType::Number, &[]);
        drop(a);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let mut a = Core::open(&a_dir, config(1, 202)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 203)).unwrap();

        // A changes the type while B, which does not know yet, creates an item with a number.
        run(
            &mut a,
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Text,
            },
        );
        let done = b
            .execute(
                &author(2),
                create_with(keel, "From B", vec![(size, json!(9))]),
            )
            .unwrap();
        let stale = match done.created.as_slice() {
            [ChangedEntity::Item(id)] => *id,
            other => panic!("not one item: {other:?}"),
        };
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let into_b = b.import_updates(&for_b).unwrap();
        let into_a = a.import_updates(&for_a).unwrap();
        assert!(
            into_a.changed && into_b.changed && !into_a.pending,
            "{into_a:?} {into_b:?}"
        );
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        assert_eq!(field(&a, size).field_type, FieldType::Text);
        assert_eq!(read(&a, stale, size), FieldRead::Invalid);
        let held = stored(&a, stale, size);

        // The value is not of the type being converted from: it stays, and is not reinterpreted.
        let done = run(
            &mut a,
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Checkbox,
            },
        );
        assert_eq!(stored(&a, stale, size), held);
        assert_eq!(dropped(&done), []);
        assert!(!done.changed.contains(&ChangedEntity::Item(stale)));
        assert_eq!(read(&a, stale, size), FieldRead::Invalid);
    }

    #[test]
    fn change_type_failing_half_way_leaves_nothing() {
        let (_tmp, dir, mut core, keel) = world();
        let size = enabled(&mut core, keel, "Size", FieldType::Text, &[]);
        let mut items = Vec::new();
        for n in 0..4 {
            let id = make(&mut core, NodeKind::Task, keel, &format!("Item {n}"));
            set(&mut core, id, size, json!(n.to_string()));
            items.push(id);
        }
        let export = core.canonical_export().unwrap();
        // The field is written first and the items after it.
        for steps in [1, 2, 5] {
            core.fail_next_command_after(steps);
            let error = core
                .execute(
                    &author(1),
                    Command::ChangeFieldType {
                        field: size,
                        new_type: FieldType::Number,
                    },
                )
                .unwrap_err();
            assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
            assert_eq!(core.canonical_export().unwrap(), export, "after {steps}");
            assert_eq!(field(&core, size).field_type, FieldType::Text);
            assert_eq!(stored(&core, items[0], size), Some(text("0")));
        }
        drop(core);
        let reopened = Core::open(&dir, config(1, 300)).unwrap();
        assert_eq!(field(&reopened, size).field_type, FieldType::Text);
        assert_eq!(stored(&reopened, items[3], size), Some(text("3")));
    }

    #[test]
    fn set_value() {
        let (_tmp, _dir, mut core, keel) = world();
        run(&mut core, create_person(PersonKind::Human, "Grace"));
        let grace = person_id(&core, "Grace");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let note = enabled(&mut core, keel, "Note", FieldType::Text, &[]);
        let size = enabled(&mut core, keel, "Size", FieldType::Number, &[]);
        let due = enabled(&mut core, keel, "Due", FieldType::Date, &[]);
        let stage = enabled(
            &mut core,
            keel,
            "Stage",
            FieldType::SingleSelect,
            &["Open", "Done"],
        );
        let tags = enabled(
            &mut core,
            keel,
            "Tags",
            FieldType::MultiSelect,
            &["a", "b", "c"],
        );
        let owner = enabled(&mut core, keel, "Owner", FieldType::Person, &[]);
        let flag = enabled(&mut core, keel, "Flag", FieldType::Checkbox, &[]);
        let link = enabled(&mut core, keel, "Link", FieldType::Url, &[]);
        let open = option_id(&field(&core, stage), "Open");
        let tag_a = option_id(&field(&core, tags), "a");
        let tag_b = option_id(&field(&core, tags), "b");

        // Every type accepts a valid value and stores it in the type-tagged form.
        let accepted = [
            (note, json!("hello"), FieldValue::Text("hello".to_owned())),
            (size, json!(3.5), FieldValue::Number(3.5)),
            (
                due,
                json!("2026-03-09"),
                FieldValue::Date("2026-03-09".parse().unwrap()),
            ),
            (
                stage,
                json!(open.to_string()),
                FieldValue::SingleSelect(open),
            ),
            (
                tags,
                json!([tag_a.to_string(), tag_b.to_string()]),
                FieldValue::MultiSelect(vec![tag_a, tag_b]),
            ),
            (owner, json!(grace.to_string()), FieldValue::Person(grace)),
            (flag, json!(false), FieldValue::Checkbox(false)),
            (
                link,
                json!("https://example.com/a?b=c"),
                FieldValue::Url("https://example.com/a?b=c".to_owned()),
            ),
        ];
        let mut commits = Vec::new();
        for (field_id, raw, value) in &accepted {
            let done = run(&mut core, set_cmd(task, *field_id, Some(raw.clone())));
            assert_eq!(done.changed, [ChangedEntity::Item(task)]);
            assert_eq!(stored(&core, task, *field_id), Some(value.to_json()));
            assert_eq!(
                read(&core, task, *field_id),
                FieldRead::Value(value.clone())
            );
            commits.push(done);
        }
        assert!(item(&core, task).audit.updated_at > item(&core, task).audit.created_at);

        // Setting what the item holds changes nothing.
        for (field_id, raw, _) in &accepted {
            change_nothing(&mut core, set_cmd(task, *field_id, Some(raw.clone())));
        }

        // What breaks the rules of the field's type is refused and writes nothing.
        let unknown = unknown_option();
        let stranger: PersonId = "01900000-0000-7000-8000-00000000ff03".parse().unwrap();
        let old = {
            run(
                &mut core,
                Command::AddFieldOption {
                    field: stage,
                    name: "Old".to_owned(),
                    after: None,
                },
            );
            let old = option_id(&field(&core, stage), "Old");
            run(
                &mut core,
                Command::DeleteFieldOption {
                    field: stage,
                    option: old,
                },
            );
            old
        };
        run(&mut core, create_person(PersonKind::Human, "Hopper"));
        let hopper = person_id(&core, "Hopper");
        run(&mut core, Command::DeletePerson { id: hopper });
        let refusals = [
            (
                note,
                json!(5),
                FieldError::WrongShape {
                    expected: FieldType::Text,
                },
            ),
            (
                note,
                json!("x".repeat(10_001)),
                FieldError::TextTooLong { chars: 10_001 },
            ),
            (
                size,
                json!("3"),
                FieldError::WrongShape {
                    expected: FieldType::Number,
                },
            ),
            (
                due,
                json!("2026-03-09T10:00:00Z"),
                FieldError::WrongShape {
                    expected: FieldType::Date,
                },
            ),
            (link, json!("ftp://example.com"), FieldError::InvalidUrl),
            (
                stage,
                json!(unknown.to_string()),
                FieldError::UnknownOption(unknown),
            ),
            (
                stage,
                json!(old.to_string()),
                FieldError::DeletedOption(old),
            ),
            (
                tags,
                json!([tag_a.to_string(), tag_a.to_string()]),
                FieldError::DuplicateOption(tag_a),
            ),
            (
                owner,
                json!(stranger.to_string()),
                FieldError::UnknownPerson(stranger),
            ),
            (
                owner,
                json!(hopper.to_string()),
                FieldError::UnknownPerson(hopper),
            ),
            (
                flag,
                json!("yes"),
                FieldError::WrongShape {
                    expected: FieldType::Checkbox,
                },
            ),
        ];
        for (field_id, raw, expected) in refusals {
            let error = refuse(&mut core, set_cmd(task, field_id, Some(raw.clone())));
            assert_eq!(field_error(error), expected, "{raw}");
        }

        // A field the project does not have is refused, whether or not it exists.
        let loose = create_field(&mut core, "Loose", FieldType::Text, &[]);
        for field_id in [loose, unknown_field()] {
            let error = refuse(&mut core, set_cmd(task, field_id, Some(json!("x"))));
            assert_eq!(refused(error), ValidationError::FieldNotEnabled(field_id));
            let error = refuse(&mut core, set_cmd(task, field_id, None));
            assert_eq!(refused(error), ValidationError::FieldNotEnabled(field_id));
        }

        // Clearing writes null, which reads as no value; clearing again changes nothing.
        let done = run(&mut core, set_cmd(task, note, None));
        assert_eq!(done.changed, [ChangedEntity::Item(task)]);
        assert_eq!(stored(&core, task, note), Some(Value::Null));
        assert_eq!(read(&core, task, note), FieldRead::Empty);
        change_nothing(&mut core, set_cmd(task, note, None));
        change_nothing(&mut core, set_cmd(task, note, Some(Value::Null)));
        set(&mut core, task, note, json!("again"));
        assert_eq!(
            read(&core, task, note),
            FieldRead::Value(FieldValue::Text("again".to_owned()))
        );
        // An item that never had a value has nothing to clear.
        let fresh = make(&mut core, NodeKind::Task, keel, "Fresh");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let below = make(&mut core, NodeKind::Task, epic, "Below");
        change_nothing(&mut core, set_cmd(fresh, note, None));

        // A person the item holds stays acceptable after they are deleted; another deleted
        // person is not.
        run(&mut core, Command::DeletePerson { id: grace });
        change_nothing(
            &mut core,
            set_cmd(task, owner, Some(json!(grace.to_string()))),
        );
        let error = refuse(
            &mut core,
            set_cmd(fresh, owner, Some(json!(grace.to_string()))),
        );
        assert_eq!(field_error(error), FieldError::UnknownPerson(grace));

        // A required field keeps its value: clearing it, or setting blank text, is refused.
        run(
            &mut core,
            Command::SetFieldRequired {
                field: note,
                required: true,
            },
        );
        let error = refuse(&mut core, set_cmd(task, note, None));
        assert_eq!(field_error(error), FieldError::RequiredMissing(note));
        let error = refuse(&mut core, set_cmd(task, note, Some(json!("  "))));
        assert_eq!(field_error(error), FieldError::RequiredMissing(note));
        set(&mut core, task, note, json!("replaced"));
        // An item that has no value for it is not made worse by a clear.
        change_nothing(&mut core, set_cmd(fresh, note, None));

        // A deleted field takes no value.
        run(&mut core, Command::DeleteField { field: size });
        let error = refuse(&mut core, set_cmd(task, size, Some(json!(1))));
        assert_eq!(field_error(error), FieldError::FieldDeleted(size));
        let error = refuse(&mut core, set_cmd(task, size, None));
        assert_eq!(field_error(error), FieldError::FieldDeleted(size));

        // A deleted item, and one deleted with its ancestor, take none either.
        run(&mut core, Command::DeleteItem { id: epic });
        let error = refuse(&mut core, set_cmd(below, note, Some(json!("x"))));
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { .. }
        ));
        run(&mut core, Command::DeleteItem { id: fresh });
        let error = refuse(&mut core, set_cmd(fresh, note, Some(json!("x"))));
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { .. }
        ));
        let missing = refuse(&mut core, set_cmd(unknown_node(), note, Some(json!("x"))));
        assert!(matches!(missing, KeelError::NotFound { .. }));
    }

    fn unknown_field() -> FieldId {
        "01900000-0000-7000-8000-00000000ff04".parse().unwrap()
    }

    fn unknown_option() -> OptionId {
        "01900000-0000-7000-8000-00000000ff02".parse().unwrap()
    }

    fn unknown_node() -> NodeId {
        "01900000-0000-7000-8000-00000000ff05".parse().unwrap()
    }

    #[test]
    fn delete_restore() {
        let (_tmp, _dir, mut core, keel) = world();
        let size = enabled(&mut core, keel, "Size", FieldType::Number, &[]);
        let note = enabled(&mut core, keel, "Note", FieldType::Text, &[]);
        let later = enabled(&mut core, keel, "Later", FieldType::Text, &[]);
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        set(&mut core, task, size, json!(8));
        assert_eq!(field_ids(&core, keel, false), [size, note, later]);
        let project_before = project(&core, keel).unwrap();

        // The field leaves the project's enabled fields, and the value stays in the document.
        let done = run(&mut core, Command::DeleteField { field: size });
        assert_eq!(done.changed, [ChangedEntity::Field(size)]);
        assert_eq!(field_ids(&core, keel, false), [note, later]);
        assert_eq!(field_ids(&core, keel, true), [size, note, later]);
        assert!(!list_fields(&core, None, false).iter().any(|f| f.id == size));
        assert!(field(&core, size).tombstone.is_some());
        assert_eq!(
            stored(&core, task, size),
            Some(FieldValue::Number(8.0).to_json())
        );
        // Nothing but the field was written: the project and the item are as they were.
        assert_eq!(project(&core, keel).unwrap(), project_before);

        // A deleted field cannot be edited, enabled or disabled; deleting it again is refused.
        let refusals = [
            Command::RenameField {
                field: size,
                name: "Other".to_owned(),
            },
            Command::SetFieldRequired {
                field: size,
                required: true,
            },
            Command::ChangeFieldType {
                field: size,
                new_type: FieldType::Text,
            },
            Command::EnableFieldForProject {
                field: size,
                project: keel,
            },
            Command::DisableFieldForProject {
                field: size,
                project: keel,
            },
        ];
        for command in refusals {
            let error = refuse(&mut core, command);
            assert!(matches!(
                refused(error),
                ValidationError::EntityDeleted {
                    entity: "field",
                    ..
                }
            ),);
        }
        let error = refuse(&mut core, Command::DeleteField { field: size });
        assert!(matches!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "field",
                ..
            }
        ));

        // Restoring shows the field in the same place of the same project, with its value.
        let done = run(&mut core, Command::RestoreField { field: size });
        assert_eq!(done.changed, [ChangedEntity::Field(size)]);
        assert_eq!(field_ids(&core, keel, false), [size, note, later]);
        assert!(field(&core, size).tombstone.is_none());
        assert_eq!(
            read(&core, task, size),
            FieldRead::Value(FieldValue::Number(8.0))
        );
        assert_eq!(project(&core, keel).unwrap(), project_before);
        let error = refuse(&mut core, Command::RestoreField { field: size });
        assert!(matches!(
            refused(error),
            ValidationError::NotDeleted {
                entity: "field",
                ..
            }
        ));
        set(&mut core, task, size, json!(9));

        // A deleted field's name can be taken again, and then it cannot be restored until the
        // new one is renamed.
        run(&mut core, Command::DeleteField { field: note });
        let reused = create_field(&mut core, "note", FieldType::Text, &[]);
        let error = refuse(&mut core, Command::RestoreField { field: note });
        assert!(matches!(
            field_error(error),
            FieldError::DuplicateName(name) if name == "Note"
        ));
        run(
            &mut core,
            Command::RenameField {
                field: reused,
                name: "Note 2".to_owned(),
            },
        );
        run(&mut core, Command::RestoreField { field: note });

        // A deleted field is not required of an item, and an unknown field is not found.
        run(
            &mut core,
            Command::SetFieldRequired {
                field: later,
                required: true,
            },
        );
        run(&mut core, Command::DeleteField { field: later });
        run(
            &mut core,
            create_item(NodeKind::Task, keel, "Without Later"),
        );
        let unknown = unknown_field();
        assert!(matches!(
            refuse(&mut core, Command::DeleteField { field: unknown }),
            KeelError::NotFound {
                entity: "field",
                ..
            }
        ));
    }

    #[test]
    fn required_later() {
        let (_tmp, _dir, mut core, keel) = world();
        let size = enabled(&mut core, keel, "Size", FieldType::Number, &[]);
        let first = make(&mut core, NodeKind::Task, keel, "First");
        let second = make(&mut core, NodeKind::Task, keel, "Second");
        let valued = make(&mut core, NodeKind::Task, keel, "Valued");
        set(&mut core, valued, size, json!(3));
        let before = all_items(&core);

        let done = run(
            &mut core,
            Command::SetFieldRequired {
                field: size,
                required: true,
            },
        );

        // Only the field is written.
        assert_eq!(done.changed, [ChangedEntity::Field(size)]);
        assert!(field(&core, size).required);
        assert_eq!(all_items(&core), before);
        // The items without a value read as incomplete, the one with a value as complete.
        let complete = |core: &Core, id| {
            let definition = field(core, size);
            completeness(&definition, &read(core, id, size))
        };
        assert_eq!(complete(&core, first), Completeness::Incomplete);
        assert_eq!(complete(&core, second), Completeness::Incomplete);
        assert_eq!(complete(&core, valued), Completeness::Complete);

        // From now on a new item needs a value, and a value is not cleared; an incomplete item
        // can be given one, and edited otherwise.
        let error = refuse(&mut core, create_with(keel, "New", vec![]));
        assert_eq!(field_error(error), FieldError::RequiredMissing(size));
        let error = refuse(&mut core, set_cmd(valued, size, None));
        assert_eq!(field_error(error), FieldError::RequiredMissing(size));
        change_nothing(&mut core, set_cmd(first, size, None));
        run(&mut core, create_with(keel, "New", vec![(size, json!(1))]));
        set(&mut core, first, size, json!(2));
        assert_eq!(complete(&core, first), Completeness::Complete);
        run(&mut core, crate::common::retitle(second, "Second, renamed"));

        // Making it optional again changes the flag and nothing else; doing it twice is a no-op.
        run(
            &mut core,
            Command::SetFieldRequired {
                field: size,
                required: false,
            },
        );
        change_nothing(
            &mut core,
            Command::SetFieldRequired {
                field: size,
                required: false,
            },
        );
        assert_eq!(complete(&core, second), Completeness::Complete);
    }

    #[test]
    fn edit() {
        let (_tmp, _dir, mut core, keel) = world();
        let events = core.subscribe();

        // A select field is created with its options in order, and the options are reported
        // next to the field.
        let done = run(
            &mut core,
            Command::CreateField {
                name: "  Stage ".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["Idea".to_owned(), "Build".to_owned(), "Ship".to_owned()],
            },
        );
        let stage = match done.created.first() {
            Some(ChangedEntity::Field(id)) => *id,
            other => panic!("{other:?}"),
        };
        assert_eq!(done.created.len(), 4);
        assert_eq!(done.changed, done.created);
        let created = field(&core, stage);
        assert_eq!(created.name, "Stage");
        assert!(!created.required);
        assert_eq!(live_option_names(&created), ["Idea", "Build", "Ship"]);
        assert_eq!(events.try_recv().unwrap().entities, done.changed);
        assert_eq!(field_ids(&core, keel, false), []);
        let note = create_field(&mut core, "Note", FieldType::Text, &[]);

        // Names are unique among live fields, ignoring case and padding, and never blank.
        for taken in ["stage", " STAGE ", "Note"] {
            let error = refuse(
                &mut core,
                Command::CreateField {
                    name: taken.to_owned(),
                    field_type: FieldType::Text,
                    options: vec![],
                },
            );
            assert!(
                matches!(field_error(error), FieldError::DuplicateName(_)),
                "{taken:?}"
            );
        }
        let error = refuse(
            &mut core,
            Command::CreateField {
                name: "   ".to_owned(),
                field_type: FieldType::Text,
                options: vec![],
            },
        );
        assert_eq!(field_error(error), FieldError::EmptyName);
        let error = refuse(
            &mut core,
            Command::RenameField {
                field: note,
                name: "STAGE".to_owned(),
            },
        );
        assert!(matches!(field_error(error), FieldError::DuplicateName(_)));
        let error = refuse(
            &mut core,
            Command::RenameField {
                field: note,
                name: String::new(),
            },
        );
        assert_eq!(field_error(error), FieldError::EmptyName);

        // Options only belong to select fields, and have names.
        let error = refuse(
            &mut core,
            Command::CreateField {
                name: "Plain".to_owned(),
                field_type: FieldType::Text,
                options: vec!["x".to_owned()],
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::FieldHasNoOptions(FieldType::Text)
        );
        let error = refuse(
            &mut core,
            Command::AddFieldOption {
                field: note,
                name: "x".to_owned(),
                after: None,
            },
        );
        assert_eq!(
            refused(error),
            ValidationError::FieldHasNoOptions(FieldType::Text)
        );
        for blank in ["", "  "] {
            let error = refuse(
                &mut core,
                Command::AddFieldOption {
                    field: stage,
                    name: blank.to_owned(),
                    after: None,
                },
            );
            assert_eq!(refused(error), ValidationError::EmptyOptionName);
        }
        let error = refuse(
            &mut core,
            Command::CreateField {
                name: "Blank option".to_owned(),
                field_type: FieldType::MultiSelect,
                options: vec![" ".to_owned()],
            },
        );
        assert_eq!(refused(error), ValidationError::EmptyOptionName);

        // Rename a field; recasing its own name is fine, and the same name changes nothing.
        let touched = field(&core, note).audit;
        let done = run(
            &mut core,
            Command::RenameField {
                field: note,
                name: "Notes".to_owned(),
            },
        );
        assert_eq!(done.changed, [ChangedEntity::Field(note)]);
        assert_eq!(field(&core, note).name, "Notes");
        assert!(field(&core, note).audit.updated_at > touched.updated_at);
        run(
            &mut core,
            Command::RenameField {
                field: note,
                name: "NOTES".to_owned(),
            },
        );
        change_nothing(
            &mut core,
            Command::RenameField {
                field: note,
                name: " NOTES ".to_owned(),
            },
        );

        // Add an option after another, or last; the new option is reported.
        let idea = option_id(&field(&core, stage), "Idea");
        let done = run(
            &mut core,
            Command::AddFieldOption {
                field: stage,
                name: "Plan".to_owned(),
                after: Some(idea),
            },
        );
        assert!(matches!(
            done.created.as_slice(),
            [ChangedEntity::FieldOption(_)]
        ));
        assert!(done.changed.contains(&ChangedEntity::Field(stage)));
        run(
            &mut core,
            Command::AddFieldOption {
                field: stage,
                name: "Done".to_owned(),
                after: None,
            },
        );
        assert_eq!(
            live_option_names(&field(&core, stage)),
            ["Idea", "Plan", "Build", "Ship", "Done"]
        );

        // Rename and reorder options.
        let build = option_id(&field(&core, stage), "Build");
        let ship = option_id(&field(&core, stage), "Ship");
        let last = option_id(&field(&core, stage), "Done");
        let plan = option_id(&field(&core, stage), "Plan");
        run(
            &mut core,
            Command::RenameFieldOption {
                field: stage,
                option: build,
                name: "Make".to_owned(),
            },
        );
        change_nothing(
            &mut core,
            Command::RenameFieldOption {
                field: stage,
                option: build,
                name: "Make".to_owned(),
            },
        );
        run(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: ship,
                between: (None, Some(idea)),
            },
        );
        assert_eq!(
            live_option_names(&field(&core, stage)),
            ["Ship", "Idea", "Plan", "Make", "Done"]
        );
        run(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: ship,
                between: (Some(last), None),
            },
        );
        assert_eq!(
            live_option_names(&field(&core, stage)),
            ["Idea", "Plan", "Make", "Done", "Ship"]
        );
        // An option already between its neighbours is left alone.
        change_nothing(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: plan,
                between: (Some(idea), Some(build)),
            },
        );

        // A deleted option leaves the live options and cannot be edited, reordered against or
        // deleted again; the refusals write nothing.
        run(
            &mut core,
            Command::DeleteFieldOption {
                field: stage,
                option: plan,
            },
        );
        assert_eq!(
            live_option_names(&field(&core, stage)),
            ["Idea", "Make", "Done", "Ship"]
        );
        assert!(field(&core, stage).option(plan).is_some());
        let deleted_option = |error: KeelError| {
            matches!(
                refused(error),
                ValidationError::EntityDeleted {
                    entity: "option",
                    ..
                }
            )
        };
        assert!(deleted_option(refuse(
            &mut core,
            Command::RenameFieldOption {
                field: stage,
                option: plan,
                name: "Again".to_owned(),
            },
        )));
        assert!(deleted_option(refuse(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: plan,
                between: (None, None),
            },
        )));
        assert!(deleted_option(refuse(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: ship,
                between: (Some(plan), None),
            },
        )));
        assert!(deleted_option(refuse(
            &mut core,
            Command::AddFieldOption {
                field: stage,
                name: "After the deleted".to_owned(),
                after: Some(plan),
            },
        )));
        let error = refuse(
            &mut core,
            Command::DeleteFieldOption {
                field: stage,
                option: plan,
            },
        );
        assert!(matches!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "option",
                ..
            }
        ));
        let error = refuse(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: ship,
                between: (Some(ship), None),
            },
        );
        assert_eq!(refused(error), ValidationError::OptionNotANeighbour(ship));
        let error = refuse(
            &mut core,
            Command::RenameFieldOption {
                field: stage,
                option: unknown_option(),
                name: "x".to_owned(),
            },
        );
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "option",
                ..
            }
        ));
        // An option of another field is not found on this one.
        let other = create_field(&mut core, "Other", FieldType::SingleSelect, &["Solo"]);
        let error = refuse(
            &mut core,
            Command::RenameFieldOption {
                field: other,
                option: ship,
                name: "x".to_owned(),
            },
        );
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "option",
                ..
            }
        ));

        // A deleted field's name can be reused.
        run(&mut core, Command::DeleteField { field: other });
        create_field(&mut core, "other", FieldType::Text, &[]);

        // Enabling a field puts it last in the project's list; enabling or disabling twice
        // changes nothing.
        enable(&mut core, stage, keel);
        enable(&mut core, note, keel);
        assert_eq!(field_ids(&core, keel, false), [stage, note]);
        change_nothing(
            &mut core,
            Command::EnableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        run(
            &mut core,
            Command::DisableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        assert_eq!(field_ids(&core, keel, false), [note]);
        change_nothing(
            &mut core,
            Command::DisableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        run(
            &mut core,
            Command::DisableFieldForProject {
                field: note,
                project: keel,
            },
        );
        assert_eq!(field_ids(&core, keel, false), []);
        assert_eq!(project(&core, keel).unwrap().enabled_fields, []);
        run(&mut core, Command::DeleteProject { id: keel });
        let error = refuse(
            &mut core,
            Command::EnableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "project",
                ..
            }
        ));
        let error = refuse(
            &mut core,
            Command::EnableFieldForProject {
                field: stage,
                project: unknown_node(),
            },
        );
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "project",
                ..
            }
        ));
        let error = core
            .query(&Query::ListFields {
                project: Some(unknown_node()),
                include_deleted: false,
            })
            .unwrap_err();
        assert!(matches!(
            error,
            KeelError::NotFound {
                entity: "project",
                ..
            }
        ));
    }

    /// Two replicas of one workspace with the project `KEEL` and these fields, none enabled but
    /// those `enable_first` picks. Nothing is exchanged yet. The second one's commands are run
    /// as person 2.
    fn replicas(
        names: &[&str],
        enable_first: &[usize],
    ) -> (TempDir, Core, Core, NodeId, Vec<FieldId>) {
        let (tmp, dir, mut base, keel) = world();
        let fields: Vec<FieldId> = names
            .iter()
            .map(|name| create_field(&mut base, name, FieldType::Text, &[]))
            .collect();
        for &at in enable_first {
            enable(&mut base, fields[at], keel);
        }
        drop(base);
        let second = tmp.path("replica-b");
        copy_dir(&dir, &second);
        // Two persons, so that the copy does not write under the peer ID of the original.
        let a = Core::open(&dir, config(1, 300)).unwrap();
        let b = Core::open(&second, config(2, 400)).unwrap();
        (tmp, a, b, keel, fields)
    }

    /// Gives each replica what the other holds and it lacks, and holds them to one document.
    fn exchange(a: &mut Core, b: &mut Core) {
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();
        b.import_updates(&for_b).unwrap();
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
    }

    fn enabled_of(core: &Core, project_id: NodeId) -> Vec<FieldId> {
        project(core, project_id).unwrap().enabled_fields
    }

    /// Runs `command` on the second replica.
    fn run_second(core: &mut Core, command: Command) -> Executed {
        core.execute(&author(2), command).unwrap()
    }

    fn enabling(field: FieldId, project: NodeId) -> Command {
        Command::EnableFieldForProject { field, project }
    }

    fn disabling(field: FieldId, project: NodeId) -> Command {
        Command::DisableFieldForProject { field, project }
    }

    #[test]
    fn two_replicas_that_each_enable_a_field_keep_both() {
        // With no field enabled before, and with one.
        for enabled_before in [&[][..], &[2][..]] {
            let (_tmp, mut a, mut b, keel, fields) =
                replicas(&["Size", "Colour", "Note"], enabled_before);
            enable(&mut a, fields[0], keel);
            run_second(&mut b, enabling(fields[1], keel));
            exchange(&mut a, &mut b);

            for core in [&a, &b] {
                let held = enabled_of(core, keel);
                assert!(held.contains(&fields[0]), "Size is gone: {held:?}");
                assert!(held.contains(&fields[1]), "Colour is gone: {held:?}");
                assert_eq!(held.len(), 2 + enabled_before.len(), "{held:?}");
                assert_eq!(field_ids(core, keel, false).len(), held.len());
            }
        }
    }

    #[test]
    fn disabling_and_enabling_on_two_replicas_at_once_keeps_every_change() {
        // Two different fields disabled.
        let (_tmp, mut a, mut b, keel, fields) = replicas(&["Size", "Colour", "Note"], &[0, 1, 2]);
        run(&mut a, disabling(fields[0], keel));
        run_second(&mut b, disabling(fields[1], keel));
        exchange(&mut a, &mut b);
        assert_eq!(enabled_of(&a, keel), [fields[2]]);
        assert_eq!(enabled_of(&b, keel), [fields[2]]);

        // One field, disabled on one replica while the other enables it: the other finds it
        // enabled and writes nothing, so it is disabled. And the other way round.
        let (_tmp, mut a, mut b, keel, fields) = replicas(&["Size", "Colour"], &[0]);
        run(&mut a, disabling(fields[0], keel));
        assert_eq!(run_second(&mut b, enabling(fields[0], keel)).change, None);
        assert_eq!(run(&mut a, disabling(fields[1], keel)).change, None);
        run_second(&mut b, enabling(fields[1], keel));
        exchange(&mut a, &mut b);
        assert_eq!(enabled_of(&a, keel), [fields[1]]);
        assert_eq!(enabled_of(&b, keel), [fields[1]]);
    }

    /// Runs `command` and returns it with the fields its history entry says were enabled
    /// (`true`) and disabled (`false`) for the project.
    fn told(
        core: &mut Core,
        project: NodeId,
        command: Command,
    ) -> (Executed, Vec<(FieldId, bool)>) {
        let done = run(core, command);
        let QueryResult::History(page) = core
            .query(&Query::History {
                entity: HistoryEntity::Node(project),
                page: Page::default(),
            })
            .unwrap()
        else {
            panic!("not a history page");
        };
        let mut fields: Vec<(FieldId, bool)> = page
            .entries
            .iter()
            .filter(|entry| entry.command_id == done.command_id)
            .flat_map(|entry| &entry.changes)
            .filter(|change| change.field.starts_with("field_ids"))
            .map(|change| {
                let field = change.field.strip_prefix("field_ids.").expect("one field");
                let enabled = change.new == json!(true);
                let was = if enabled { Value::Null } else { json!(true) };
                assert_eq!(change.old, was, "{change:?}");
                (field.parse().unwrap(), enabled)
            })
            .collect();
        fields.sort_unstable();
        (done, fields)
    }

    /// Runs `command`, its undo and the redo, and holds what history says of each to `expected`,
    /// the undo saying the reverse of it.
    fn told_undone_and_redone(
        core: &mut Core,
        project: NodeId,
        command: Command,
        expected: &[(FieldId, bool)],
    ) {
        let reverse: Vec<(FieldId, bool)> = expected
            .iter()
            .map(|(field, enabled)| (*field, !enabled))
            .collect();
        let (done, fields) = told(core, project, command);
        assert_eq!(fields, expected, "the command");
        let (undone, fields) = told(core, project, done.inverse.expect("an undo"));
        assert_eq!(fields, reverse, "its undo");
        let (_, fields) = told(core, project, undone.inverse.expect("a redo"));
        assert_eq!(fields, expected, "the redo");
    }

    fn batch(commands: Vec<Command>) -> Command {
        Command::Batch { commands }
    }

    #[test]
    fn history_tells_only_the_fields_a_batch_left_enabled_or_disabled() {
        let (_tmp, _dir, mut core, keel) = world();
        let [size, colour, weight, note] = ["Size", "Colour", "Weight", "Note"]
            .map(|name| create_field(&mut core, name, FieldType::Text, &[]));

        let there_and_back = batch(vec![enabling(size, keel), disabling(size, keel)]);
        told_undone_and_redone(&mut core, keel, there_and_back, &[]);
        let three_steps = batch(vec![
            enabling(colour, keel),
            disabling(colour, keel),
            enabling(colour, keel),
        ]);
        told_undone_and_redone(&mut core, keel, three_steps, &[(colour, true)]);
        let two_and_one_back = batch(vec![
            enabling(weight, keel),
            enabling(note, keel),
            disabling(weight, keel),
        ]);
        assert_eq!(told(&mut core, keel, two_and_one_back).1, [(note, true)]);
    }

    /// A workspace at schema version 5, opened and so migrated, with its project `KEEL` and the
    /// fields `Size`, `Colour` and `Note`: the committed fixture lists `Note` and then `Size`
    /// for the project and defines `Colour` without listing it.
    fn version_5_world(tmp: &TempDir) -> (Core, NodeId, [FieldId; 3]) {
        let dir = tmp.path("ws");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../keel-store/tests/fixtures/schema-v5.bin");
        let numbered = |n: u32| format!("01900000-0000-7000-8000-{n:012x}");
        Store::create(
            &dir,
            numbered(1).parse().unwrap(),
            &SeededIdSource::new(7),
            &FixedClock::new(Timestamp::from_millis(1_770_000_000_000)),
        )
        .unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
        let fields = [0x30, 0x31, 0x32].map(|n| numbered(n).parse().unwrap());

        let core = Core::open(&dir, config(1, 500)).unwrap();
        let keel = project_id(&core, "KEEL");
        (core, keel, fields)
    }

    /// The fields the list of a version 5 workspace names have no entry yet.
    #[test]
    fn history_judges_a_field_without_an_entry_by_the_list() {
        let tmp = TempDir::new();
        let (mut core, keel, [size, _, note]) = version_5_world(&tmp);
        // Disabled and enabled again: `Size` stays where it was, `Note` moves behind it, and
        // both get their first entry without a change of what is enabled. `Note` was not the
        // last one, so there is no undo of its batch.
        let again = |field| batch(vec![disabling(field, keel), enabling(field, keel)]);
        told_undone_and_redone(&mut core, keel, again(size), &[]);
        assert_eq!(told(&mut core, keel, again(note)).1, []);
        assert_eq!(enabled_of(&core, keel), [size, note]);

        let tmp = TempDir::new();
        let (mut core, keel, [size, colour, _]) = version_5_world(&tmp);
        told_undone_and_redone(&mut core, keel, disabling(size, keel), &[(size, false)]);
        told_undone_and_redone(&mut core, keel, enabling(colour, keel), &[(colour, true)]);
    }

    #[test]
    fn a_version_5_workspace_keeps_its_enabled_fields_and_history_names_each_change() {
        let tmp = TempDir::new();
        let (mut core, keel, [size, colour, note]) = version_5_world(&tmp);
        assert_eq!(enabled_of(&core, keel), [note, size]);
        assert_eq!(field_ids(&core, keel, false), [note, size]);
        run(&mut core, enabling(colour, keel));
        assert_eq!(enabled_of(&core, keel), [note, size, colour]);
        run(&mut core, disabling(size, keel));
        assert_eq!(enabled_of(&core, keel), [note, colour]);

        let QueryResult::History(mut page) = core
            .query(&Query::History {
                entity: HistoryEntity::Node(keel),
                page: Page::default(),
            })
            .unwrap()
        else {
            panic!("not a history page");
        };
        // The fixture's own commits can carry later times than this run's clock.
        page.entries
            .retain(|entry| entry.command.ends_with("_field_for_project"));
        let changes: Vec<(&str, String, &Value, &Value)> = page
            .entries
            .iter()
            .flat_map(|entry| {
                entry.changes.iter().map(|change| {
                    (
                        entry.command.as_str(),
                        change.field.clone(),
                        &change.old,
                        &change.new,
                    )
                })
            })
            .collect();
        let (yes, no) = (json!(true), Value::Null);
        assert_eq!(
            changes,
            [
                (
                    "disable_field_for_project",
                    format!("field_ids.{size}"),
                    &yes,
                    &no
                ),
                (
                    "enable_field_for_project",
                    format!("field_ids.{colour}"),
                    &no,
                    &yes
                ),
            ]
        );
        let named: Vec<String> = view_history(&core, &page)
            .unwrap()
            .entries
            .iter()
            .map(|entry| match &entry.changes[0].subject {
                Some(NamedRef::Field(field)) => field.name.clone().unwrap(),
                other => panic!("not a field: {other:?}"),
            })
            .collect();
        assert_eq!(named, ["Size", "Colour"]);
    }

    #[test]
    fn a_batch_sees_the_fields_its_earlier_commands_leave() {
        let (_tmp, _dir, mut core, keel) = world();
        let size = create_field(&mut core, "Size", FieldType::Number, &[]);
        let batch = |commands| Command::Batch { commands };

        // Enabling a field and using it in an item of the same batch.
        let done = run(
            &mut core,
            batch(vec![
                Command::EnableFieldForProject {
                    field: size,
                    project: keel,
                },
                create_with(keel, "Sized", vec![(size, json!(4))]),
            ]),
        );
        let sized = done
            .created
            .iter()
            .find_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            read(&core, sized, size),
            FieldRead::Value(FieldValue::Number(4.0))
        );

        // A field made required, or deleted, earlier in the batch applies to the item after it,
        // and the whole batch is refused.
        let error = refuse(
            &mut core,
            batch(vec![
                Command::SetFieldRequired {
                    field: size,
                    required: true,
                },
                create_with(keel, "No size", vec![]),
            ]),
        );
        assert_eq!(field_error(error), FieldError::RequiredMissing(size));
        let error = refuse(
            &mut core,
            batch(vec![
                Command::DeleteField { field: size },
                create_with(keel, "Sized", vec![(size, json!(4))]),
            ]),
        );
        assert_eq!(field_error(error), FieldError::FieldDeleted(size));
        let error = refuse(
            &mut core,
            batch(vec![
                Command::DisableFieldForProject {
                    field: size,
                    project: keel,
                },
                set_cmd(sized, size, Some(json!(5))),
            ]),
        );
        assert_eq!(refused(error), ValidationError::FieldNotEnabled(size));

        // A name freed by a rename or a delete earlier in the batch can be taken, and a
        // field deleted and restored in one batch is as it was.
        run(
            &mut core,
            batch(vec![
                Command::RenameField {
                    field: size,
                    name: "Weight".to_owned(),
                },
                Command::CreateField {
                    name: "Size".to_owned(),
                    field_type: FieldType::Text,
                    options: vec![],
                },
            ]),
        );
        assert_eq!(list_fields(&core, None, false).len(), 2);
        let before = field(&core, size);
        run(
            &mut core,
            batch(vec![
                Command::DeleteField { field: size },
                Command::RestoreField { field: size },
            ]),
        );
        assert_eq!(field(&core, size), before);
        // A type change sees an item the batch created.
        let done = run(
            &mut core,
            batch(vec![
                create_with(keel, "Late", vec![(size, json!(6))]),
                Command::ChangeFieldType {
                    field: size,
                    new_type: FieldType::Text,
                },
            ]),
        );
        let late = done
            .created
            .iter()
            .find_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            read(&core, late, size),
            FieldRead::Value(FieldValue::Text("6".to_owned()))
        );
    }

    #[test]
    fn every_command_records_author_and_client() {
        let (_tmp, dir, mut core, keel) = world();
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let mut done: Vec<(Executed, &str)> = Vec::new();
        let mut step = |core: &mut Core, command: Command| {
            let name = command.name();
            done.push((run(core, command), name));
        };
        step(
            &mut core,
            Command::CreateField {
                name: "Stage".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["A".to_owned(), "B".to_owned()],
            },
        );
        let stage = list_fields(&core, None, false)[0].id;
        let a = option_id(&field(&core, stage), "A");
        let b = option_id(&field(&core, stage), "B");
        step(
            &mut core,
            Command::RenameField {
                field: stage,
                name: "Phase".to_owned(),
            },
        );
        step(
            &mut core,
            Command::SetFieldRequired {
                field: stage,
                required: true,
            },
        );
        step(
            &mut core,
            Command::AddFieldOption {
                field: stage,
                name: "C".to_owned(),
                after: None,
            },
        );
        step(
            &mut core,
            Command::RenameFieldOption {
                field: stage,
                option: a,
                name: "Alpha".to_owned(),
            },
        );
        step(
            &mut core,
            Command::ReorderFieldOption {
                field: stage,
                option: a,
                between: (Some(b), None),
            },
        );
        step(
            &mut core,
            Command::DeleteFieldOption {
                field: stage,
                option: b,
            },
        );
        step(
            &mut core,
            Command::EnableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        step(&mut core, set_cmd(task, stage, Some(json!(a.to_string()))));
        step(
            &mut core,
            Command::ChangeFieldType {
                field: stage,
                new_type: FieldType::Text,
            },
        );
        step(
            &mut core,
            Command::DisableFieldForProject {
                field: stage,
                project: keel,
            },
        );
        step(&mut core, Command::DeleteField { field: stage });
        step(&mut core, Command::RestoreField { field: stage });
        drop(core);

        let expected: Vec<(&Executed, &str, _)> = done
            .iter()
            .map(|(done, name)| (done, *name, author(1)))
            .collect();
        assert_eq!(expected.len(), 13);
        assert_commits(&dir, author(1), &expected);
    }
}

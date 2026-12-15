//! `Query::GetItem` says which of the item's stored field values the core does not read for the
//! field's current type (`ItemDetail::unreadable_fields`), by the rule of `read_value`.

mod common;

use keel_core::{
    ChangedEntity, Command, Core, FieldDef, FieldId, FieldRead, FieldType, NodeId, NodeKind,
    PersonKind, Query, QueryResult, SeededIdSource, Timestamp, read_value,
};
use keel_domain::{CommitMeta, IdSourceExt};
use keel_store::{PeerPolicy, Store};
use serde_json::{Value, json};

use crate::common::{
    TempDir, author, config, copy_dir, create, create_item, create_person, create_project,
    get_item, make, person_id, project_id,
};

fn fields_of(core: &Core) -> Vec<FieldDef> {
    match core
        .query(&Query::ListFields {
            project: None,
            include_deleted: true,
        })
        .unwrap()
    {
        QueryResult::Fields(fields) => fields,
        other => panic!("not fields: {other:?}"),
    }
}

fn field_of(core: &Core, id: FieldId) -> FieldDef {
    fields_of(core)
        .into_iter()
        .find(|field| field.id == id)
        .unwrap()
}

fn enabled(
    core: &mut Core,
    project: NodeId,
    name: &str,
    field_type: FieldType,
    options: &[&str],
) -> FieldId {
    let done = core
        .execute(
            &author(1),
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|name| (*name).to_owned()).collect(),
            },
        )
        .unwrap();
    let Some(ChangedEntity::Field(field)) = done.created.first().copied() else {
        panic!("no field was created: {:?}", done.created);
    };
    core.execute(
        &author(1),
        Command::EnableFieldForProject { field, project },
    )
    .unwrap();
    field
}

fn set(core: &mut Core, item: NodeId, field: FieldId, value: Value) {
    core.execute(
        &author(1),
        Command::SetFieldValue {
            item,
            field,
            value: Some(value),
        },
    )
    .unwrap();
}

fn option_id(def: &FieldDef, name: &str) -> String {
    def.options
        .iter()
        .find(|option| option.name == name)
        .unwrap()
        .id
        .to_string()
}

/// The fields of `item` the document holds a value for that `read_value` does not read, read from
/// the node and the definitions: what `unreadable_fields` has to say.
fn unread(core: &Core, item: NodeId) -> Vec<FieldId> {
    let detail = get_item(core, item, true).unwrap();
    let defs = fields_of(core);
    detail
        .node
        .field_values
        .iter()
        .filter(|(id, raw)| {
            defs.iter()
                .find(|def| def.id == **id)
                .is_some_and(|def| read_value(def, raw) == FieldRead::Invalid)
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Writes the raw values below the command layer, as a peer that wrote them under another
/// definition of the field would have.
fn write_raw(core: Core, dir: &std::path::Path, item: NodeId, raws: &[(FieldId, Value)]) -> Core {
    drop(core);
    let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
    let meta = CommitMeta::new(
        SeededIdSource::new(900).next_id(),
        author(1),
        "foreign",
        Timestamp::from_millis(5),
    );
    store
        .command(&meta, |doc| {
            let mut node = doc.get_node(item)?.unwrap();
            for (field, raw) in raws {
                node.field_values.insert(*field, raw.clone());
            }
            doc.put_node_fields(&node)
        })
        .unwrap();
    drop(store);
    Core::open(dir, config(1, 5)).unwrap()
}

#[test]
fn an_unreadable_value_is_reported_for_every_field_type_and_a_readable_one_is_not() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    core.execute(&author(1), create_person(PersonKind::Human, "Grace"))
        .unwrap();
    let grace = person_id(&core, "Grace");
    let keel = project_id(&core, "KEEL");

    let text = enabled(&mut core, keel, "Text", FieldType::Text, &[]);
    let number = enabled(&mut core, keel, "Number", FieldType::Number, &[]);
    let checkbox = enabled(&mut core, keel, "Checkbox", FieldType::Checkbox, &[]);
    let date = enabled(&mut core, keel, "Date", FieldType::Date, &[]);
    let url = enabled(&mut core, keel, "Url", FieldType::Url, &[]);
    let person = enabled(&mut core, keel, "Person", FieldType::Person, &[]);
    let single = enabled(
        &mut core,
        keel,
        "Single",
        FieldType::SingleSelect,
        &["A", "B"],
    );
    let multi = enabled(
        &mut core,
        keel,
        "Multi",
        FieldType::MultiSelect,
        &["A", "B"],
    );
    let single_a = option_id(&field_of(&core, single), "A");
    let multi_a = option_id(&field_of(&core, multi), "A");
    let multi_b = option_id(&field_of(&core, multi), "B");

    let readable = make(&mut core, NodeKind::Task, keel, "Readable");
    let unreadable = make(&mut core, NodeKind::Task, keel, "Unreadable");
    let without = make(&mut core, NodeKind::Task, keel, "Without values");

    for (field, value) in [
        (text, json!("hello")),
        (number, json!(3.5)),
        (checkbox, json!(false)),
        (date, json!("2026-03-09")),
        (url, json!("https://example.com/a")),
        (person, json!(grace.to_string())),
        (single, json!(single_a)),
        (multi, json!([multi_a, multi_b])),
    ] {
        set(&mut core, readable, field, value);
    }

    // One value per type that the current definition does not read; each breaks a different part
    // of the rule: the stored form, the type it was written as, the payload, the option.
    let never_had = "018f0000-0000-7000-8000-00000000ff99";
    let raws = [
        (text, json!({"type": "text", "value": 5})),
        (number, json!({"type": "text", "value": "about ten"})),
        (checkbox, json!("true")),
        (date, json!({"type": "date", "value": "2026-02-30"})),
        (url, json!({"type": "url", "value": "ftp://example.com"})),
        (person, json!({"type": "person", "value": "not-an-id"})),
        (single, json!({"type": "single_select", "value": never_had})),
        (
            multi,
            json!({"type": "multi_select", "value": [multi_a, multi_a]}),
        ),
    ];
    let core = write_raw(core, &dir, unreadable, &raws);

    let mut every_field: Vec<FieldId> = raws.iter().map(|(field, _)| *field).collect();
    every_field.sort();

    assert_eq!(unread(&core, readable), []);
    assert_eq!(
        get_item(&core, readable, false).unwrap().unreadable_fields,
        []
    );
    assert_eq!(unread(&core, unreadable), every_field);
    assert_eq!(
        get_item(&core, unreadable, false)
            .unwrap()
            .unreadable_fields,
        every_field
    );
    assert_eq!(
        get_item(&core, without, false).unwrap().unreadable_fields,
        []
    );
}

#[test]
fn a_value_that_names_a_deleted_option_is_still_read_and_a_cleared_one_is_not_reported() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let stage = enabled(
        &mut core,
        keel,
        "Stage",
        FieldType::SingleSelect,
        &["A", "B"],
    );
    let note = enabled(&mut core, keel, "Note", FieldType::Text, &[]);
    let a = option_id(&field_of(&core, stage), "A");
    let task = make(&mut core, NodeKind::Task, keel, "Task");
    set(&mut core, task, stage, json!(a));
    set(&mut core, task, note, json!("x"));
    core.execute(
        &author(1),
        Command::DeleteFieldOption {
            field: stage,
            option: a.parse().unwrap(),
        },
    )
    .unwrap();
    let core = write_raw(core, &dir, task, &[(note, Value::Null)]);

    let detail = get_item(&core, task, false).unwrap();
    assert!(detail.node.field_values.contains_key(&stage));
    assert_eq!(detail.node.field_values.get(&note), Some(&Value::Null));
    assert_eq!(detail.unreadable_fields, []);
}

#[test]
fn a_value_left_over_from_a_type_change_is_reported_until_a_new_one_replaces_it() {
    let tmp = TempDir::new();
    let a_dir = tmp.path("a");
    drop(create(&a_dir));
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
    a.execute(
        &author(1),
        Command::ChangeFieldType {
            field: size,
            new_type: FieldType::Text,
        },
    )
    .unwrap();
    let mut create_with = create_item(NodeKind::Task, keel, "From B");
    if let Command::CreateItem { fields, .. } = &mut create_with {
        fields.insert(size, json!(9));
    }
    let done = b.execute(&author(2), create_with).unwrap();
    let [ChangedEntity::Item(stale)] = done.created.as_slice() else {
        panic!("not one item: {:?}", done.created);
    };
    let stale = *stale;
    let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
    let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
    b.import_updates(&for_b).unwrap();
    a.import_updates(&for_a).unwrap();

    assert_eq!(unread(&a, stale), [size]);
    assert_eq!(
        get_item(&a, stale, false).unwrap().unreadable_fields,
        [size]
    );

    set(&mut a, stale, size, json!("replaced"));
    assert_eq!(get_item(&a, stale, false).unwrap().unreadable_fields, []);
}

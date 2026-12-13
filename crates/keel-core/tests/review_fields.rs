//! Changing a multi select field to text: the joined option names are stored only when they are
//! text the write path accepts.

mod common;

use keel_core::{
    ChangedEntity, Command, Core, DroppedValue, FieldId, FieldRead, FieldType, FieldValue,
    MAX_TEXT_CHARS, NodeId, NodeKind, Query, QueryResult, ValueDropReason, read_value,
};
use serde_json::json;

use crate::common::{TempDir, author, config, create, create_project, get_item, make, project_id};

/// A project with one task that holds both options of a multi select field whose names are
/// `first` and `second` characters long, and the field. The field is changed to text by the
/// caller.
fn world(tmp: &TempDir, first: usize, second: usize) -> (Core, NodeId, FieldId) {
    let dir = tmp.path("ws");
    drop(create(&dir));
    let mut core = Core::open(&dir, config(1, 200)).unwrap();
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let names = vec!["a".repeat(first), "b".repeat(second)];
    let done = core
        .execute(
            &author(1),
            Command::CreateField {
                name: "Tags".to_owned(),
                field_type: FieldType::MultiSelect,
                options: names,
            },
        )
        .unwrap();
    let Some(ChangedEntity::Field(field)) = done.created.first().copied() else {
        panic!("no field was created: {:?}", done.created);
    };
    core.execute(
        &author(1),
        Command::EnableFieldForProject {
            field,
            project: keel,
        },
    )
    .unwrap();
    let task = make(&mut core, NodeKind::Task, keel, "Task");
    let options: Vec<String> = fields(&core)
        .options
        .iter()
        .map(|option| option.id.to_string())
        .collect();
    core.execute(
        &author(1),
        Command::SetFieldValue {
            item: task,
            field,
            value: Some(json!(options)),
        },
    )
    .unwrap();
    (core, task, field)
}

fn fields(core: &Core) -> keel_core::FieldDef {
    match core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    {
        QueryResult::Fields(mut fields) => fields.remove(0),
        other => panic!("not fields: {other:?}"),
    }
}

fn read(core: &Core, item: NodeId) -> FieldRead {
    let def = fields(core);
    let raw = get_item(core, item, true)
        .unwrap()
        .node
        .field_values
        .get(&def.id)
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    read_value(&def, &raw)
}

fn change_to_text(core: &mut Core, field: FieldId) -> Vec<DroppedValue> {
    core.execute(
        &author(1),
        Command::ChangeFieldType {
            field,
            new_type: FieldType::Text,
        },
    )
    .unwrap()
    .changed
    .into_iter()
    .filter_map(|entity| match entity {
        ChangedEntity::DroppedValue(dropped) => Some(dropped),
        _ => None,
    })
    .collect()
}

#[test]
fn the_joined_names_are_kept_when_they_fit_the_limit() {
    let tmp = TempDir::new();
    let (mut core, task, field) = world(&tmp, 5_000, MAX_TEXT_CHARS - 5_000 - 2);
    assert_eq!(change_to_text(&mut core, field), []);
    let FieldRead::Value(FieldValue::Text(text)) = read(&core, task) else {
        panic!("not a text value");
    };
    assert_eq!(text.chars().count(), MAX_TEXT_CHARS);
}

#[test]
fn the_value_is_cleared_with_its_reason_when_the_joined_names_are_longer() {
    let tmp = TempDir::new();
    let (mut core, task, field) = world(&tmp, 5_000, MAX_TEXT_CHARS - 5_000 - 1);
    assert_eq!(
        change_to_text(&mut core, field),
        [DroppedValue {
            item: task,
            field,
            reason: ValueDropReason::Unparseable
        }]
    );
    assert_eq!(read(&core, task), FieldRead::Empty);
}

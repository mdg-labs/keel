//! A URL value with a bracketed host that is not an IPv6 address: refused when written, and still
//! read as a URL when the document already holds it.

mod common;

use keel_core::{
    Command, Core, FieldRead, FieldType, FieldValue, KeelError, NodeKind, Query, QueryResult,
    SeededIdSource, Violation,
};
use keel_domain::IdSourceExt;
use keel_store::{PeerPolicy, Store};
use serde_json::json;

use crate::common::{TempDir, author, config, create, create_project, get_item, make, project_id};

const STORED: &str = "http://[not-ip]/";

#[test]
fn a_stored_bracketed_host_still_reads_as_a_url_and_a_new_one_is_refused() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let done = core
        .execute(
            &author(1),
            Command::CreateField {
                name: "Link".to_owned(),
                field_type: FieldType::Url,
                options: Vec::new(),
            },
        )
        .unwrap();
    let Some(keel_core::ChangedEntity::Field(field)) = done.created.first().copied() else {
        panic!("no field was created");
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

    let set = |value: &str| Command::SetFieldValue {
        item: task,
        field,
        value: Some(json!(value)),
    };
    let refused = core.execute(&author(1), set(STORED)).unwrap_err();
    assert!(
        matches!(&refused, KeelError::Validation(error) if error.to_string().contains("URL")),
        "{refused:?}"
    );
    core.execute(&author(1), set("http://[::1]:8080/x"))
        .unwrap();
    core.execute(&author(1), set("http://[::1]/")).unwrap();
    drop(core);

    // A value written before the host check, below the command layer.
    let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
    let meta = keel_domain::CommitMeta::new(
        SeededIdSource::new(900).next_id(),
        author(1),
        "foreign",
        keel_core::Timestamp::from_millis(5),
    );
    store
        .command(&meta, |doc| {
            let mut node = doc.get_node(task)?.unwrap();
            node.field_values
                .insert(field, FieldValue::Url(STORED.to_owned()).to_json());
            doc.put_node_fields(&node)
        })
        .unwrap();
    drop(store);

    let core = Core::open(&dir, config(1, 5)).unwrap();
    let def = match core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    {
        QueryResult::Fields(mut fields) => fields.remove(0),
        other => panic!("not fields: {other:?}"),
    };
    let raw = get_item(&core, task, false)
        .unwrap()
        .node
        .field_values
        .get(&field)
        .cloned()
        .unwrap();
    assert_eq!(
        keel_core::read_value(&def, &raw),
        FieldRead::Value(FieldValue::Url(STORED.to_owned()))
    );
    assert!(
        !core
            .check_invariants()
            .unwrap()
            .iter()
            .any(|violation| matches!(violation, Violation::StaleFieldValue { .. }))
    );
}

//! `Query::GetItem` answers the document version it read at (`ItemDetail::version`), in the form
//! `Executed::version` is sent in, so a client can tell by equality whether an answer is the
//! state a command left behind.

mod common;

use keel_core::{Command, Core, NodeId, NodeKind};
use serde_json::{Value, json};

use crate::common::{TempDir, author, create, create_project, get_item, make, project_id};

fn sent(version: &impl serde::Serialize) -> Value {
    serde_json::to_value(version).unwrap()
}

fn describe(core: &mut Core, id: NodeId, text: &str) -> Value {
    let done = core
        .execute(
            &author(1),
            Command::SetDescription {
                id,
                text: text.to_owned(),
            },
        )
        .unwrap();
    sent(&done.version)
}

fn read_at(core: &Core, id: NodeId) -> (String, Value) {
    let detail = get_item(core, id, false).unwrap();
    (detail.description, json!(detail.version))
}

#[test]
fn a_read_after_a_command_carries_the_version_the_command_answered_with() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let item = make(&mut core, NodeKind::Task, keel, "First");

    let saved = describe(&mut core, item, "B");
    assert_eq!(read_at(&core, item), ("B".to_owned(), saved.clone()));

    let restored = describe(&mut core, item, "A");
    assert_ne!(restored, saved);
    assert_eq!(read_at(&core, item), ("A".to_owned(), restored));
}

#[test]
fn a_change_to_another_item_moves_the_version_of_a_read_whose_text_is_the_same() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let first = make(&mut core, NodeKind::Task, keel, "First");
    let second = make(&mut core, NodeKind::Task, keel, "Second");
    describe(&mut core, first, "Text");
    let before = read_at(&core, first);

    let other = describe(&mut core, second, "Other");

    let after = read_at(&core, first);
    assert_eq!(after.0, before.0);
    assert_ne!(after.1, before.1);
    assert_eq!(after.1, other);
}

#[test]
fn a_read_that_follows_a_command_that_changed_nothing_is_at_the_version_it_answered_with() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let item = make(&mut core, NodeKind::Task, keel, "First");
    let saved = describe(&mut core, item, "B");

    assert_eq!(describe(&mut core, item, "B"), saved);
    assert_eq!(read_at(&core, item).1, saved);
}

#[test]
fn two_reads_of_the_same_item_at_different_versions_show_the_same_item() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    core.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&core, "KEEL");
    let first = make(&mut core, NodeKind::Task, keel, "First");
    let second = make(&mut core, NodeKind::Task, keel, "Second");
    describe(&mut core, first, "Text");
    let before = get_item(&core, first, false).unwrap();
    describe(&mut core, second, "Other");
    let after = get_item(&core, first, false).unwrap();

    assert_ne!(before.version, after.version);
    assert_eq!(before, after);
    describe(&mut core, first, "Changed");
    assert_ne!(before, get_item(&core, first, false).unwrap());
}

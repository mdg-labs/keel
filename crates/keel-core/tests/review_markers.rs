//! The markers of a misplaced node, from the whole workspace and from the nodes a client names:
//! both read where the node is shown (`keel_domain::placement`), so they agree, and a node that is
//! shown nowhere has no marker.

mod common;

use keel_core::{
    Command, Core, Marker, NodeId, NodeKind, Query, QueryResult, SeededIdSource, Violation,
};
use keel_domain::IdSourceExt;
use keel_store::{PeerPolicy, Position, Store};

use crate::common::{TempDir, author, config, create, create_project, item, make, project_id};

fn marked(core: &Core) -> Vec<Marker> {
    match core.query(&Query::Markers { nodes: None }).unwrap() {
        QueryResult::Markers(found) => found,
        other => panic!("not markers: {other:?}"),
    }
}

fn marked_for(core: &Core, nodes: &[NodeId]) -> Vec<Marker> {
    match core
        .query(&Query::Markers {
            nodes: Some(nodes.to_vec()),
        })
        .unwrap()
    {
        QueryResult::Markers(found) => found,
        other => panic!("not markers: {other:?}"),
    }
}

/// Writes below the command layer, as a client that does not know the rules would; the folder
/// must not be open.
fn write_raw(
    dir: &std::path::Path,
    write: impl FnOnce(&mut keel_store::WorkspaceDoc) -> Result<(), keel_store::StoreError>,
) {
    let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
    let meta = keel_domain::CommitMeta::new(
        SeededIdSource::new(900).next_id(),
        author(1),
        "foreign",
        keel_core::Timestamp::from_millis(5),
    );
    store.command(&meta, write).unwrap();
}

/// A project with a task and an epic, the epic moved below the task by a client that does not
/// know the hierarchy rules. With `delete_project`, the project is then deleted.
fn epic_below_a_task(tmp: &TempDir, delete_project: bool) -> (Core, NodeId) {
    let dir = tmp.path("ws");
    let mut base = create(&dir);
    base.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&base, "KEEL");
    let task = make(&mut base, NodeKind::Task, keel, "Task");
    let epic = make(&mut base, NodeKind::Epic, keel, "Epic");
    drop(base);
    write_raw(&dir, |doc| doc.move_node(epic, Some(task), Position::Last));
    let mut core = Core::open(&dir, config(1, 5)).unwrap();
    if delete_project {
        core.execute(&author(1), Command::DeleteProject { id: keel })
            .unwrap();
    }
    (core, epic)
}

#[test]
fn a_misplaced_epic_is_marked_under_a_live_project_in_both_queries() {
    let tmp = TempDir::new();
    let (core, epic) = epic_below_a_task(&tmp, false);
    assert_eq!(marked(&core), [Marker::Misplaced { node: epic }]);
    assert_eq!(
        marked_for(&core, &[epic]),
        [Marker::Misplaced { node: epic }]
    );
}

#[test]
fn the_same_epic_has_no_marker_in_either_query_once_its_project_is_deleted() {
    let tmp = TempDir::new();
    let (core, epic) = epic_below_a_task(&tmp, true);
    assert_eq!(marked(&core), []);
    assert_eq!(marked_for(&core, &[epic]), []);
}

/// A task at the root of the tree and an epic below it, written below the commands: neither is
/// in a project, and the epic is under a kind the hierarchy does not allow it under.
fn epic_below_a_root_task(tmp: &TempDir) -> (Core, NodeId, NodeId) {
    let dir = tmp.path("ws");
    let mut base = create(&dir);
    base.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&base, "KEEL");
    let task = make(&mut base, NodeKind::Task, keel, "Task");
    let epic = make(&mut base, NodeKind::Epic, keel, "Epic");
    let (mut task, mut epic) = (item(&base, task), item(&base, epic));
    drop(base);
    task.id = SeededIdSource::new(77).next_id();
    epic.id = SeededIdSource::new(78).next_id();
    let (task_id, epic_id) = (task.id, epic.id);
    write_raw(&dir, move |doc| {
        doc.create_node(&task, None, Position::Last)?;
        doc.create_node(&epic, Some(task_id), Position::Last)
    });
    (Core::open(&dir, config(1, 5)).unwrap(), task_id, epic_id)
}

#[test]
fn a_node_outside_every_project_is_marked_misplaced_in_both_queries_and_still_reported() {
    let tmp = TempDir::new();
    let (core, task, epic) = epic_below_a_root_task(&tmp);
    assert_eq!(marked(&core), [Marker::Misplaced { node: epic }]);
    assert_eq!(
        marked_for(&core, &[epic]),
        [Marker::Misplaced { node: epic }]
    );
    let found = core.check_invariants().unwrap();
    for node in [task, epic] {
        assert!(found.contains(&Violation::NotInProject { node }), "{node}");
    }
    assert!(found.contains(&Violation::Misplaced {
        node: epic,
        parent: task
    }));
}

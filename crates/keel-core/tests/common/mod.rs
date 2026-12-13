//! Builders and helpers shared by the workspace, person and project tests. Every test works in a
//! temporary directory it creates and removes; none opens the real data folder.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keel_core::{
    AuthorContext, ChangedEntity, Client, Command, Core, CoreConfig, Executed, ItemDetail,
    NewPerson, Node, NodeId, NodeKind, Patch, Person, PersonId, PersonKind, Place, Query,
    QueryResult, SeededIdSource, SeededPeerIds, SteppingClock, Timestamp, Workflow,
};
use keel_domain::{CommitMeta, WorkspaceRead};
use keel_store::test_support::{Migration, Registry};
use keel_store::{ChangeId, PeerPolicy, Store};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "keel-core-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // The directory was made by `new` and is this test's own.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn person(n: u32) -> PersonId {
    format!("01900000-0000-7000-8000-{:012x}", 0x10 + n)
        .parse()
        .unwrap()
}

pub fn author(n: u32) -> AuthorContext {
    AuthorContext::new(person(n), Client::Cli)
}

/// A configuration with a stepping clock and seeded IDs: the same author, seed and `n` give the
/// same timestamps and IDs.
pub fn config_for(author: AuthorContext, seed: u64) -> CoreConfig {
    CoreConfig::new(author)
        .with_clock(SteppingClock::new(
            Timestamp::from_millis(1_760_000_000_000),
            1_000,
        ))
        .with_ids(SeededIdSource::new(seed))
        .with_peer_ids(SeededPeerIds::new(seed))
}

pub fn config(n: u32, seed: u64) -> CoreConfig {
    config_for(author(n), seed)
}

pub fn first_person() -> NewPerson {
    NewPerson {
        display_name: "Ada".to_owned(),
        email: Some("ada@example.com".to_owned()),
    }
}

/// A new workspace in `dir`, created by person 1 of the CLI.
pub fn create(dir: &Path) -> Core {
    Core::create(dir, "Home", &first_person(), config(1, 100)).unwrap()
}

pub fn people(core: &Core, include_deleted: bool) -> Vec<Person> {
    match core.query(&Query::ListPeople { include_deleted }).unwrap() {
        QueryResult::People(people) => people,
        other => panic!("not people: {other:?}"),
    }
}

pub fn projects(core: &Core, include_deleted: bool) -> Vec<Node> {
    match core
        .query(&Query::ListProjects { include_deleted })
        .unwrap()
    {
        QueryResult::Projects(projects) => projects,
        other => panic!("not projects: {other:?}"),
    }
}

pub fn project(core: &Core, id: NodeId) -> Option<Node> {
    match core.query(&Query::GetProject { id }).unwrap() {
        QueryResult::Project(project) => project.map(|node| *node),
        other => panic!("not a project: {other:?}"),
    }
}

pub fn create_project(name: &str, key_prefix: &str) -> Command {
    Command::CreateProject {
        name: name.to_owned(),
        key_prefix: key_prefix.to_owned(),
        workflow: None,
    }
}

pub fn create_person(kind: PersonKind, name: &str) -> Command {
    Command::CreatePerson {
        kind,
        display_name: name.to_owned(),
        email: None,
    }
}

/// The ID of the project with this key prefix, live or deleted.
pub fn project_id(core: &Core, key_prefix: &str) -> NodeId {
    projects(core, true)
        .into_iter()
        .find(|node| node.key.to_string() == key_prefix)
        .unwrap_or_else(|| panic!("no project {key_prefix}"))
        .id
}

/// The ID of the live person with this display name.
pub fn person_id(core: &Core, name: &str) -> PersonId {
    people(core, false)
        .into_iter()
        .find(|person| person.display_name == name)
        .unwrap_or_else(|| panic!("no person {name}"))
        .id
}

/// The commit metadata of what each execution committed, read back from the folder, which must
/// not be open.
pub fn commit_metas(dir: &Path, reader: AuthorContext, done: &[&Executed]) -> Vec<CommitMeta> {
    let (store, _) = Store::open(dir, &PeerPolicy::new(reader)).unwrap();
    done.iter()
        .map(|executed| {
            let change = executed.change.expect("the command made a commit");
            store
                .doc()
                .read_commit_meta(ChangeId {
                    peer: change.peer,
                    counter: change.counter,
                })
                .unwrap()
                .expect("the commit carries metadata")
        })
        .collect()
}

/// Asserts that each execution's commit names its command, the author and the client.
pub fn assert_commits(
    dir: &Path,
    reader: AuthorContext,
    expected: &[(&Executed, &str, AuthorContext)],
) {
    let done: Vec<&Executed> = expected.iter().map(|(done, _, _)| *done).collect();
    for (meta, (executed, command, by)) in commit_metas(dir, reader, &done).iter().zip(expected) {
        assert_eq!(meta.command, *command);
        assert_eq!(meta.command_id, executed.command_id);
        assert_eq!(meta.author, by.person);
        assert_eq!(meta.client, by.client);
    }
}

/// The workflows of the folder, read below the command layer; the folder must not be open.
pub fn workflows(dir: &Path) -> Vec<Workflow> {
    let (store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
    store.doc().workflows().unwrap()
}

/// A `CreateItem` with only what every item needs.
pub fn create_item(kind: NodeKind, parent: NodeId, title: &str) -> Command {
    Command::CreateItem {
        kind,
        parent,
        title: title.to_owned(),
        place: Place::Last,
        status: None,
        assignees: std::collections::BTreeSet::new(),
        start_date: None,
        due_date: None,
        priority: None,
        fields: std::collections::BTreeMap::new(),
    }
}

/// An `UpdateItem` that only changes the title.
pub fn retitle(id: NodeId, title: &str) -> Command {
    Command::UpdateItem {
        id,
        title: Some(title.to_owned()),
        start_date: Patch::Keep,
        due_date: Patch::Keep,
        priority: Patch::Keep,
    }
}

/// The ID of the one item an execution created.
pub fn created_item(done: &Executed) -> NodeId {
    match done.created.as_slice() {
        [ChangedEntity::Item(id)] => *id,
        other => panic!("not exactly one created item: {other:?}"),
    }
}

/// Creates an item and returns its ID.
pub fn make(core: &mut Core, kind: NodeKind, parent: NodeId, title: &str) -> NodeId {
    let done = core
        .execute(&author(1), create_item(kind, parent, title))
        .unwrap();
    created_item(&done)
}

pub fn get_item(core: &Core, id: NodeId, include_deleted: bool) -> Option<ItemDetail> {
    match core
        .query(&Query::GetItem {
            id,
            include_deleted,
        })
        .unwrap()
    {
        QueryResult::Item(item) => item.map(|item| *item),
        other => panic!("not an item: {other:?}"),
    }
}

/// The live item with this ID.
pub fn item(core: &Core, id: NodeId) -> Node {
    get_item(core, id, false)
        .unwrap_or_else(|| panic!("no live item {id}"))
        .node
}

pub fn children(core: &Core, parent: NodeId, include_deleted: bool) -> Vec<Node> {
    match core
        .query(&Query::ListChildren {
            parent,
            include_deleted,
        })
        .unwrap()
    {
        QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node).collect(),
        other => panic!("not items: {other:?}"),
    }
}

pub fn child_ids(core: &Core, parent: NodeId) -> Vec<NodeId> {
    children(core, parent, false)
        .into_iter()
        .map(|node| node.id)
        .collect()
}

pub fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The workflows of the workspace, oldest first.
pub fn list_workflows(core: &Core, include_deleted: bool) -> Vec<Workflow> {
    match core
        .query(&Query::ListWorkflows { include_deleted })
        .unwrap()
    {
        QueryResult::Workflows(workflows) => workflows,
        other => panic!("not workflows: {other:?}"),
    }
}

/// The registry of a client one schema version ahead of this build: the steps this build ships,
/// then `step`, which must go from this build's version to the next. A workspace it opens is
/// newer than this build understands.
pub fn ahead_of_this_build(step: &'static [Migration]) -> Registry {
    let mut steps = Registry::shipped().migrations().to_vec();
    steps.extend_from_slice(step);
    // A test registry lives as long as the process.
    Registry::new(
        Box::leak(steps.into_boxed_slice()),
        keel_store::CURRENT_SCHEMA_VERSION + 1,
    )
}

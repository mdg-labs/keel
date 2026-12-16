//! Builders and helpers shared by the document and tree tests.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use keel_domain::{
    Audit, AuthorContext, Client, CommitMeta, FixedClock, Node, NodeId, NodeKind, PeerId, PersonId,
    Rank, SeededIdSource, Timestamp, WorkflowId,
};
use keel_store::{ChangeId, WorkspaceDoc};

/// A well-formed `UUIDv7` whose low bits are `n`.
pub fn id<T: FromStr>(n: u32) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap()
}

pub fn audit() -> Audit {
    Audit::created(Timestamp::from_millis(1_000), id::<PersonId>(0x10))
}

/// The commit metadata of command number `n`; every number gives a distinct message.
pub fn meta(n: u32) -> CommitMeta {
    CommitMeta::new(
        id(0x10_0000 + n),
        AuthorContext::new(id::<PersonId>(0x10), Client::App),
        format!("command_{n}"),
        Timestamp::from_millis(1_760_000_000_000 + i64::from(n) * 1_500),
    )
}

/// A new workspace document written by peer `peer`, with its creation committed.
pub fn new_doc(peer: u64) -> WorkspaceDoc {
    let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
    let mut doc = WorkspaceDoc::new(id(1), &SeededIdSource::new(7), &clock).unwrap();
    doc.set_peer_id(PeerId::new(peer)).unwrap();
    doc
}

/// A replica of `base` that writes as `peer`.
pub fn fork(base: &mut WorkspaceDoc, peer: u64) -> WorkspaceDoc {
    let mut replica = WorkspaceDoc::from_snapshot(&base.export_snapshot().unwrap()).unwrap();
    replica.set_peer_id(PeerId::new(peer)).unwrap();
    replica
}

/// Commits what was written as command `n`, which must have written something.
pub fn commit(doc: &mut WorkspaceDoc, n: u32) -> ChangeId {
    doc.commit(&meta(n))
        .unwrap()
        .expect("the command wrote something")
}

/// Each replica sends the other what it lacks.
pub fn sync(a: &mut WorkspaceDoc, b: &mut WorkspaceDoc) {
    let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
    let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
    b.import(&for_b).unwrap();
    a.import(&for_a).unwrap();
}

pub fn node(kind: NodeKind, n: u32, key: &str, title: &str) -> Node {
    let is_project = kind == NodeKind::Project;
    Node {
        id: id(n),
        kind,
        title: title.to_owned(),
        key: key.parse().unwrap(),
        key_aliases: Vec::new(),
        status: (!is_project).then(|| id(0x40)),
        workflow: is_project.then(|| id::<WorkflowId>(0x20)),
        enabled_fields: Vec::new(),
        next_item_number: is_project.then_some(1),
        assignees: BTreeSet::new(),
        start_date: None,
        due_date: None,
        priority: None,
        rank: Rank::first(),
        field_values: BTreeMap::new(),
        attachments: Vec::new(),
        audit: audit(),
        tombstone: None,
    }
}

pub fn project(n: u32, key: &str) -> Node {
    node(NodeKind::Project, n, key, "A project")
}

pub fn task(n: u32, number: u32) -> Node {
    node(NodeKind::Task, n, &format!("KEEL-{number}"), "A task")
}

pub fn node_id(n: u32) -> NodeId {
    id(n)
}

/// A small deterministic random source (xorshift64*), so the tests need no dependency.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next_u64() % bound as u64).unwrap()
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for end in (1..items.len()).rev() {
            let other = self.below(end + 1);
            items.swap(end, other);
        }
    }
}

/// A temporary directory that only this value owns, removed when the value drops, also when
/// the test fails, and whatever the order its owners drop in; the helper is shared with the other
/// crates and documented in its own file.
#[path = "../../../keel-core/tests/common/temp_dir.rs"]
pub mod temp_dir;

#[allow(unused_imports)]
pub use temp_dir::TempDir;

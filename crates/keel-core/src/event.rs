//! The change events a [`Core`](crate::Core) sends to its subscribers, and the document version
//! they carry.

use std::sync::mpsc::Receiver;

use keel_domain::{CommandId, NodeId, PeerId, PersonId, StatusId, WorkflowId, WorkspaceId};
use serde::{Deserialize, Serialize};

/// A version of the workspace document: which changes of which peers it holds. Opaque; compare
/// versions for equality, or hand one to
/// [`Core::export_updates_since`](crate::Core::export_updates_since).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version(pub(crate) keel_store::Version);

impl Version {
    /// The version of a document without any change: everything is newer than it.
    #[must_use]
    pub fn empty() -> Self {
        Self(keel_store::Version::empty())
    }
}

/// The commit one command made: its last operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChangeRef {
    pub peer: PeerId,
    pub counter: i32,
}

impl From<keel_store::ChangeId> for ChangeRef {
    fn from(change: keel_store::ChangeId) -> Self {
        Self {
            peer: change.peer,
            counter: change.counter,
        }
    }
}

/// An entity a command changed. Every command family adds the variants it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangedEntity {
    Workspace(WorkspaceId),
    Person(PersonId),
    Workflow(WorkflowId),
    /// A status of a workflow, reported next to the workflow that holds it so a client can read
    /// the ID of a status it just added.
    Status(StatusId),
    /// A project, which is a node of the tree.
    Project(NodeId),
    /// An epic, task or subtask, which is a node of the tree.
    Item(NodeId),
}

/// The document changed. Sent once per command that changed it, after the change is on disk,
/// and never for a command that failed or changed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeEvent {
    /// The command that made the change; `None` for changes that arrived from elsewhere
    /// (updates imported from another replica, or records another process wrote that a
    /// compaction took in).
    pub command_id: Option<CommandId>,
    /// What the command changed; empty when `command_id` is `None`, where every view has to
    /// refresh.
    pub entities: Vec<ChangedEntity>,
    /// The document version after the change.
    pub version: Version,
}

/// The receiving end of [`Core::subscribe`](crate::Core::subscribe).
#[derive(Debug)]
pub struct Subscription(pub(crate) Receiver<ChangeEvent>);

impl Subscription {
    /// The next event, waiting for it; `None` once the core is gone and the events are read.
    #[must_use]
    pub fn recv(&self) -> Option<ChangeEvent> {
        self.0.recv().ok()
    }

    /// The next event if one is waiting.
    #[must_use]
    pub fn try_recv(&self) -> Option<ChangeEvent> {
        self.0.try_recv().ok()
    }
}

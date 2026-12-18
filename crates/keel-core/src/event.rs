//! The change events a [`Core`](crate::Core) sends to its subscribers, and the document version
//! they carry.

use std::fmt::Write as _;
use std::sync::mpsc::Receiver;

use keel_domain::{
    CommandId, DependencyId, DropReason, FieldId, NodeId, OptionId, PeerId, PersonId, StatusId,
    ViewId, WorkflowId, WorkspaceId,
};
use serde::{Deserialize, Serialize, Serializer};

/// A version of the workspace document: which changes of which peers it holds. Opaque; compare
/// versions for equality, or hand one to
/// [`Core::export_updates_since`](crate::Core::export_updates_since).
///
/// Sent to a client as the lower-case hex of its bytes, the same for equal versions: a client
/// compares it for equality and does not read it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub struct Version(pub(crate) keel_store::Version);

impl Version {
    /// The version of a document without any change: everything is newer than it.
    #[must_use]
    pub fn empty() -> Self {
        Self(keel_store::Version::empty())
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut hex = String::new();
        for byte in self.0.to_bytes() {
            write!(hex, "{byte:02x}").map_err(serde::ser::Error::custom)?;
        }
        serializer.serialize_str(&hex)
    }
}

/// The commit one command made: its last operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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

/// Why a type change cleared the value an item held: the reasons of the domain's conversion
/// table (`keel_domain::DropReason`), in a form that can be sent and compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ValueDropReason {
    /// The table has no conversion between the two types.
    NotConvertible,
    /// The value is not a well-formed value of the type it was converted from.
    NotOfSourceType,
    /// The text does not parse as the new type.
    Unparseable,
    /// The text names no live option of the field.
    NoMatchingOption,
    /// The value names no option the field has.
    UnknownOption,
    /// The value is empty (a multi select without options).
    NothingToKeep,
}

impl From<DropReason> for ValueDropReason {
    fn from(reason: DropReason) -> Self {
        match reason {
            DropReason::NotConvertible => Self::NotConvertible,
            DropReason::NotOfSourceType => Self::NotOfSourceType,
            DropReason::Unparseable => Self::Unparseable,
            DropReason::NoMatchingOption => Self::NoMatchingOption,
            DropReason::UnknownOption => Self::UnknownOption,
            DropReason::NothingToKeep => Self::NothingToKeep,
        }
    }
}

/// A value a field's type change cleared from an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DroppedValue {
    pub item: NodeId,
    pub field: FieldId,
    pub reason: ValueDropReason,
}

/// An entity a command changed. Every command family adds the variants it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
    /// A custom field definition.
    Field(FieldId),
    /// An option of a select field, reported next to the field that holds it so a client can
    /// read the ID of an option it just added.
    FieldOption(OptionId),
    /// A saved view.
    View(ViewId),
    /// A finish-to-start dependency between two items.
    Dependency(DependencyId),
    /// A value a type change cleared from an item. It is not an entity of its own: it is
    /// reported next to the `Item` it was cleared from, which the same command rewrote.
    DroppedValue(DroppedValue),
}

/// The document changed. Sent once per command that changed it, after the change is on disk,
/// and never for a command that failed or changed nothing. Also sent, without a command, when
/// changes arrive from elsewhere or a reopen after a failed command or import reads a version
/// not yet sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ChangeEvent {
    /// The command that made the change; `None` for changes that arrived from elsewhere
    /// (updates imported from another replica, records another process wrote that a
    /// compaction took in, or what a reopen after a failed command or import read back).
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

//! The read side of a workspace document, as the domain sees it.
//!
//! `keel-store` implements [`WorkspaceRead`] over the CRDT document and `keel-index` and the
//! domain validators read the document only through it, so neither depends on the CRDT library.
//!
//! Reading never validates. A concurrent merge can produce states a command would refuse (two
//! live statuses with one name, an item whose parent kind is wrong, ...; ARCHITECTURE.md section
//! 4.1), and those are returned as they are. A stored entity that is not of the shape the document
//! is documented to hold is left out of the answer, as section 4.1 says, and does not fail the
//! read.

use crate::fields::FieldDef;
use crate::history::HistoryRecords;
use crate::ids::NodeId;
use crate::node::Node;
use crate::person::{PeerInfo, Person};
use crate::workflow::Workflow;
use crate::workspace::Workspace;

/// Why the document could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the document cannot be read: {0}")]
pub struct ReadError(String);

impl ReadError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// A node with its place in the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeEntry {
    pub node: Node,
    /// The node's parent, or `None` for a root. A soft-deleted parent is still the parent.
    pub parent: Option<NodeId>,
    /// The node's index among its siblings that are read, in the order the document resolves them
    /// to.
    pub position: usize,
}

/// A read-only view of a workspace document.
pub trait WorkspaceRead {
    /// The workspace row, or `None` before a name and creation fields were written. It is never
    /// left out: a property of it that is not of its shape reads as empty (the name as `""`, a
    /// time as 0, a person as the system person).
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the workspace ID or the schema version cannot be read.
    fn workspace(&self) -> Result<Option<Workspace>, ReadError>;

    /// Every person, live and deleted, ordered by ID. A stored person that cannot be read is
    /// left out.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn people(&self) -> Result<Vec<Person>, ReadError>;

    /// Every known peer, ordered by peer ID. A stored peer that cannot be read is left out.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn peers(&self) -> Result<Vec<PeerInfo>, ReadError>;

    /// Every workflow, live and deleted, ordered by ID, with its statuses ordered by rank and
    /// ties by status ID. A stored workflow that cannot be read, or that holds a status that
    /// cannot, is left out whole.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn workflows(&self) -> Result<Vec<Workflow>, ReadError>;

    /// Every field definition, live and deleted, ordered by ID, with its options in the same
    /// rank order as [`WorkspaceRead::workflows`] uses for statuses. A stored definition that
    /// cannot be read, or that holds an option that cannot, is left out whole.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn fields(&self) -> Result<Vec<FieldDef>, ReadError>;

    /// Every node, live and deleted, in outline order: the roots in their resolved order, each
    /// followed by its subtree, siblings in their resolved order. A node that cannot be read, or
    /// that sits where none is read, is left out with its subtree, and of several nodes with one
    /// ID only one is listed (ARCHITECTURE.md section 4.1); `position` counts the siblings that
    /// are listed.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError>;

    /// The Markdown description of a node, or `None` when the node does not exist or is left out
    /// of [`WorkspaceRead::nodes`].
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn description(&self, node: NodeId) -> Result<Option<String>, ReadError>;

    /// The history of the whole document: one record per entity every commit changed, derived
    /// from the change log (see [`crate::history`]), each commit after the commits it builds on.
    /// The records are produced one commit at a time as the iterator is read. A commit that
    /// cannot be described is a record under [`HistoryEntity::Unplaced`](crate::HistoryEntity),
    /// not an error.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read at all (it has writes pending, or does not
    /// name its workspace). The store's iterator yields no errors. An implementation whose iterator
    /// does yield one has a history that cannot be read, and `keel-index` then fails the write it
    /// is making and keeps what it held.
    fn history(&self) -> Result<HistoryRecords<'_>, ReadError>;
}

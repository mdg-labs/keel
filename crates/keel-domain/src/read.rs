//! The read side of a workspace document, as the domain sees it.
//!
//! `keel-store` implements [`WorkspaceRead`] over the CRDT document and `keel-index` and the
//! domain validators read the document only through it, so neither depends on the CRDT library.
//!
//! Reading never validates. A concurrent merge can produce states a command would refuse (two
//! live statuses with one name, an item whose parent kind is wrong, ...; ARCHITECTURE.md section
//! 4.1), and those are returned as they are. A read fails only when the stored data is not of the
//! shape the document is documented to hold.

use crate::fields::FieldDef;
use crate::history::HistoryRecords;
use crate::ids::NodeId;
use crate::node::Node;
use crate::person::{PeerInfo, Person};
use crate::workflow::Workflow;
use crate::workspace::Workspace;

/// Why the document could not be read: some stored data is not of the documented shape.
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
    /// The node's index among its siblings, in the order the document resolves them to.
    pub position: usize,
}

/// A read-only view of a workspace document.
pub trait WorkspaceRead {
    /// The workspace row, or `None` before a name and creation fields were written.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the stored row is malformed.
    fn workspace(&self) -> Result<Option<Workspace>, ReadError>;

    /// Every person, live and deleted, ordered by ID.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when a stored person is malformed.
    fn people(&self) -> Result<Vec<Person>, ReadError>;

    /// Every known peer, ordered by peer ID.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when a stored peer is malformed.
    fn peers(&self) -> Result<Vec<PeerInfo>, ReadError>;

    /// Every workflow, live and deleted, ordered by ID, with its statuses ordered by rank and
    /// ties by status ID.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when a stored workflow is malformed.
    fn workflows(&self) -> Result<Vec<Workflow>, ReadError>;

    /// Every field definition, live and deleted, ordered by ID, with its options in the same
    /// rank order as [`WorkspaceRead::workflows`] uses for statuses.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when a stored definition is malformed.
    fn fields(&self) -> Result<Vec<FieldDef>, ReadError>;

    /// Every node, live and deleted, in outline order: the roots in their resolved order, each
    /// followed by its subtree, siblings in their resolved order.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when a stored node is malformed.
    fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError>;

    /// The Markdown description of a node, or `None` when the node does not exist.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the stored description is not text.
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

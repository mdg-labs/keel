//! Why a document operation failed.

use keel_domain::{NodeId, ReadError};

/// Why a document operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// The CRDT library refused an operation on a document it holds.
    #[error("the CRDT library refused the operation: {0}")]
    Crdt(String),
    /// Bytes handed to [`import`](crate::WorkspaceDoc::import) or
    /// [`from_snapshot`](crate::WorkspaceDoc::from_snapshot) are damaged or not a Keel blob.
    #[error("not a valid update or snapshot: {0}")]
    InvalidBlob(String),
    /// Stored data is not of the shape the document is documented to hold.
    #[error("{entity} {id} is malformed: {reason}")]
    Malformed {
        entity: &'static str,
        id: String,
        reason: String,
    },
    #[error("node {0} does not exist")]
    UnknownNode(NodeId),
    #[error("node {0} already exists")]
    NodeExists(NodeId),
    /// A move that would put a node inside its own subtree.
    #[error("moving node {node} under {parent} would put it inside its own subtree")]
    WouldCreateCycle { node: NodeId, parent: NodeId },
    /// The sibling a position is relative to is the moved node itself or is not a child of the
    /// target parent.
    #[error("node {anchor} is not a sibling the position can be relative to")]
    BadAnchor { anchor: NodeId },
    /// A text edit reaches past the end of the description.
    #[error("the edit reaches past the end of the {len}-character description")]
    OutOfRange { len: usize },
    /// The document holds writes no commit has recorded yet.
    #[error("the document has uncommitted writes; commit them before {0}")]
    UncommittedWrites(&'static str),
    /// A row was written to a workspace it does not belong to.
    #[error("the row belongs to workspace {found}, the document to {expected}")]
    WrongWorkspace { expected: String, found: String },
}

impl StoreError {
    pub(crate) fn crdt(err: impl std::fmt::Display) -> Self {
        Self::Crdt(err.to_string())
    }

    pub(crate) fn malformed(
        entity: &'static str,
        id: impl std::fmt::Display,
        reason: impl std::fmt::Display,
    ) -> Self {
        Self::Malformed {
            entity,
            id: id.to_string(),
            reason: reason.to_string(),
        }
    }
}

impl From<StoreError> for ReadError {
    fn from(err: StoreError) -> Self {
        Self::new(err.to_string())
    }
}

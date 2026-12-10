//! Why a command, query or import failed.

use keel_domain::{
    AuthorContext, KeyError, NodeError, PersonError, ProjectKey, ReadError, WorkflowId,
    WorkspaceError,
};
use keel_store::StoreError;

/// Why a command or an import is not valid. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ValidationError {
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
    #[error(transparent)]
    Person(#[from] PersonError),
    #[error(transparent)]
    Node(#[from] NodeError),
    #[error(transparent)]
    Key(#[from] KeyError),
    /// The command runs as an author this handle does not write as. A peer belongs to one person
    /// and one client for its whole life, so another author needs a core opened as that author.
    #[error("the command runs as {given:?}, but this core writes as {expected:?}")]
    ForeignAuthor {
        expected: AuthorContext,
        given: AuthorContext,
    },
    /// `SYSTEM_PERSON` owns changes the system makes and is not managed by commands.
    #[error("the system person cannot be changed")]
    SystemPerson,
    #[error("the key prefix {0} is already used by a project")]
    KeyPrefixTaken(ProjectKey),
    #[error("workflow {0} does not exist or is deleted")]
    UnknownWorkflow(WorkflowId),
    #[error("the workspace has no live workflow to give the project")]
    NoDefaultWorkflow,
    /// An edit of something that is deleted; it has to be restored first.
    #[error("{entity} {id} is deleted")]
    EntityDeleted { entity: &'static str, id: String },
    #[error("{entity} {id} is already deleted")]
    AlreadyDeleted { entity: &'static str, id: String },
    #[error("{entity} {id} is not deleted")]
    NotDeleted { entity: &'static str, id: String },
    #[error("a batch holds no command")]
    EmptyBatch,
    #[error("a batch holds another batch")]
    NestedBatch,
    /// The bytes handed to `import_updates` are damaged, are not an update or belong to another
    /// workspace.
    #[error("not an update of this workspace: {0}")]
    InvalidUpdates(String),
}

/// Why a command, query or import failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeelError {
    /// The command or input breaks a rule. The document and the logs are as they were.
    #[error("invalid: {0}")]
    Validation(#[from] ValidationError),
    #[error("{entity} {id} does not exist")]
    NotFound { entity: &'static str, id: String },
    /// The workspace was written by a newer Keel: it can be read, and nothing is written.
    #[error(
        "the document has schema version {doc_version}; this Keel supports up to {supported} and opens it read-only"
    )]
    ReadOnly { doc_version: u32, supported: u32 },
    /// The command's input no longer fits the document, for example after a merge.
    #[error("conflict: {0}")]
    Conflict(String),
    /// Reading or writing the workspace failed.
    #[error("storage: {0}")]
    Storage(String),
}

impl From<StoreError> for KeelError {
    fn from(err: StoreError) -> Self {
        match err {
            StoreError::ReadOnly {
                doc_version,
                supported,
            } => Self::ReadOnly {
                doc_version,
                supported,
            },
            StoreError::InvalidBlob(reason) | StoreError::ImportRejected(reason) => {
                ValidationError::InvalidUpdates(reason).into()
            }
            other => Self::Storage(other.to_string()),
        }
    }
}

impl From<ReadError> for KeelError {
    fn from(err: ReadError) -> Self {
        Self::Storage(err.to_string())
    }
}

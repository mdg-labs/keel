//! Why a document operation failed.

use keel_domain::{Client, NodeId, ReadError};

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
    /// The folder holds another workspace than the one the caller meant to open.
    #[error("the folder {dir} holds workspace {found}, not {expected}")]
    OtherWorkspace {
        dir: String,
        expected: String,
        found: String,
    },
    /// A file operation on the workspace folder failed.
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    /// The folder has no `workspace.json`: it is not a workspace folder.
    #[error("{0} is not a workspace folder")]
    NotAWorkspace(String),
    /// [`create`](crate::Store::create) found a workspace in the folder already.
    #[error("{0} already holds a workspace")]
    AlreadyExists(String),
    /// [`create`](crate::Store::create) found files in the folder that are neither a workspace
    /// nor the leftovers of an unfinished creation, so nothing was changed.
    #[error("{0} holds files that are not a workspace; nothing was changed")]
    UnrecognisedFolder(String),
    /// Another process holds the workspace folder: it is creating the workspace, has it open or
    /// compacts it. Retry once that process is done.
    #[error("{0} is held by another process that is creating, opening or compacting it")]
    CreationBusy(String),
    /// `workspace.json` is not a workspace file of any format version.
    #[error("{path} is not a valid workspace file: {reason}")]
    BadWorkspaceFile { path: String, reason: String },
    /// The folder was written by a newer Keel. It is refused before anything in it is touched.
    #[error("the workspace folder has format version {found}; this Keel reads up to {supported}")]
    NewerFormat { found: u32, supported: u32 },
    /// Another process holds the workspace exclusively to create, compact, migrate or restore
    /// it, and still did after the wait; opening works again once it is done.
    #[error("another process has the workspace to itself; wait for it to finish, then try again")]
    WorkspaceLocked,
    /// Other processes have the workspace open, so it cannot be compacted now.
    #[error("other processes have the workspace open; compaction needs it to itself")]
    CompactionBusy,
    /// The folder holds no snapshot that loads and belongs to the workspace.
    #[error("{0}: no snapshot loads")]
    NoSnapshot(String),
    /// A freshly written snapshot did not load back to the document it was written from.
    #[error("the new snapshot {0} does not load back to the document; the old files are kept")]
    SnapshotVerify(String),
    /// An update does not fit the record format.
    #[error("an update of {0} bytes does not fit one log record")]
    RecordTooLarge(usize),
    /// An import made changes effective that the checks before it could not see. The document
    /// in memory is dropped with the store; nothing of it reached the log.
    #[error(
        "the import was rejected after it was applied ({0}); the store is unusable, open the workspace again"
    )]
    ImportRejected(String),
    /// The document is newer than this client understands, so the store is read-only.
    #[error(
        "the document has schema version {doc_version}; this Keel supports up to {supported} and opens it read-only"
    )]
    ReadOnly { doc_version: u32, supported: u32 },
    /// An older build had the workspace open for writing when the store was opened with
    /// migrations pending, so nothing was migrated and the store is read-only.
    #[error("{}", older_writer_message(*.writer, *.supported))]
    OlderWriter {
        writer: Client,
        doc_version: u32,
        supported: u32,
    },
    /// The newest snapshot is damaged or of another workspace and the store was opened from an
    /// older one, so changes may be missing and the store is read-only. The message names the
    /// files. Also for a store that [`Store::open_again`](crate::Store::open_again) kept
    /// because its folder no longer gives back the document; the message then says why and how
    /// to save it.
    #[error("{message}")]
    DamagedSnapshot {
        message: String,
        doc_version: u32,
        supported: u32,
    },
    /// A migration failed. Steps before it are kept. The document on disk is as it was before
    /// the failed step unless the step's record reached the log whole before a flush failed: the
    /// next open then finds the document at that step's version.
    #[error("migration {name} (schema version {from} to {to}) failed: {reason}")]
    Migration {
        name: &'static str,
        from: u32,
        to: u32,
        reason: String,
    },
    /// The backup that comes before a migration could not be written, so no step ran and the
    /// document on disk is as it was.
    #[error("{}", migration_backup_message(*.from, .reason))]
    MigrationBackup { from: u32, reason: String },
    /// The document is at a schema version no migration starts from.
    #[error("no migration starts at schema version {from}")]
    NoMigration { from: u32 },
    /// The list of migrations has a gap, a duplicate or does not end at the current version.
    #[error("the migration registry is not contiguous: {0}")]
    BadRegistry(String),
    /// A backup was to be written where something is already, without replacing it.
    #[error("{0} exists already and is not replaced")]
    BackupExists(String),
    /// A backup was to be written into the folder it backs up.
    #[error("{0} is inside the workspace folder; a backup is written outside it")]
    BackupInsideWorkspace(String),
    /// A file is not a whole backup.
    #[error("{path} is not a backup Keel can use: {reason}")]
    BadBackup { path: String, reason: String },
    /// A backup was written by a newer Keel in a newer format.
    #[error("the backup has format version {found}; this Keel reads up to {supported}")]
    NewerBackup { found: u32, supported: u32 },
    /// A restore found the backup's workspace in the data folder already and was not asked to
    /// set it aside, or found one that appeared while it ran; nothing of the backup was
    /// written.
    #[error("{}", workspace_exists_message(.workspace, .name.as_deref(), .folders))]
    WorkspaceExists {
        workspace: String,
        name: Option<String>,
        folders: Vec<String>,
    },
    /// A restore was to set a workspace folder aside that a process has open, or that it cannot
    /// tell of whether one has; nothing was moved.
    #[error("{folder} is not set aside: {reason}")]
    WorkspaceInUse { folder: String, reason: String },
    /// An earlier write did not reach the log, or the workspace lock was lost. The document in
    /// memory may hold changes the log does not, so nothing more is accepted until the
    /// workspace is opened again.
    #[error("the store is unusable after a failed write; open the workspace again")]
    Unusable,
}

/// What a user is told when `writer`, an older build, kept a workspace from being migrated to
/// schema version `supported`.
#[must_use]
pub fn older_writer_message(writer: Client, supported: u32) -> String {
    let name = match writer {
        Client::App => "the desktop app",
        Client::Cli => "keel",
        Client::Mcp => "keel-mcp",
        Client::System => "a process",
    };
    format!(
        "an older Keel ({name}) had this workspace open when it was opened here, so it was not \
         upgraded to schema version {supported} and is read-only here; close the older Keel and \
         open the workspace again"
    )
}

/// What a user is told when a restore finds the workspace `workspace` in `folders` already.
#[must_use]
pub fn workspace_exists_message(workspace: &str, name: Option<&str>, folders: &[String]) -> String {
    let name = name.map_or_else(String::new, |name| format!(" {name:?}"));
    format!(
        "the workspace{name} ({workspace}) is in this data folder already, in {}; a restore does \
         not replace it unless asked to set it aside",
        folders.join(" and ")
    )
}

/// What a user is told when a workspace of schema version `from` was not migrated because the
/// backup that comes first failed with `reason`.
#[must_use]
pub fn migration_backup_message(from: u32, reason: &str) -> String {
    format!(
        "the workspace was not upgraded from schema version {from}, because a backup of it could \
         not be written first: {reason}"
    )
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

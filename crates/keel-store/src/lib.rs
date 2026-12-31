//! The CRDT document and its persistence: schema version, migrations and content-addressed
//! attachments. Depends on `keel-domain` only.
//!
//! [`WorkspaceDoc`] is one workspace's document in memory: typed writers and readers for every
//! entity, the movable tree of nodes, Markdown descriptions, commits that carry the command's
//! [`CommitMeta`](keel_domain::CommitMeta), and incremental update export and import. It
//! implements [`WorkspaceRead`](keel_domain::WorkspaceRead), the only way `keel-index` and the
//! domain validators read it.
//!
//! [`Store`] is the workspace folder on disk: it creates and opens it, loads the document from
//! the newest snapshot and the per-peer update logs, runs the document migrations that are
//! pending, after writing a backup of the document as it was outside the workspace folder (the
//! `migrate` module docs have the rules), appends each command's update to the log
//! before the command is acknowledged, and compacts the logs into a new snapshot. A document
//! newer than this client understands opens read-only, and so does an older one while an older
//! build has the workspace open for writing. It also takes in updates another replica
//! exported and logs them durably, and, when asked, the records that other processes of the
//! workspace appended to their own logs since it last looked. The commands that write the document are another layer's work.
//! [`Store::write_backup`] writes a workspace to one backup file, which [`BackupArchive`] reads
//! and checks, and [`restore_workspace`] makes a workspace folder of a data folder from it.
//! [`WorkspaceDoc::history_walk`] derives the history of the document from its change log.

mod codec;
mod doc;
mod entities;
mod error;
mod export;
mod history;
mod limits;
mod migrate;
mod persist;
mod read;
mod text;
mod tree;

pub use doc::{CURRENT_SCHEMA_VERSION, ChangeId, ImportReport, Version, WorkspaceDoc};
pub use entities::{StoredDependencies, StoredViews, UnreadableRow};
pub use error::{
    StoreError, migration_backup_message, older_writer_message, workspace_exists_message,
};
pub use history::{HistorySince, HistoryWalk};
pub use migrate::AppliedMigration;
pub use persist::{
    BACKUP_FORMAT_VERSION, BackupArchive, BackupEntry, BackupManifest, BackupOptions,
    BackupOutcome, CompactReport, CreateStage, LogPosition, LogStats, OpenReport, PeerIdSource,
    PeerPolicy, RestoreOptions, RestoreOutcome, RestoreStage, SkipKind, Skipped, Source, Store,
    TakenIn, WorkspacePeek, peek_workspace, restore_workspace,
};
pub use tree::{MAX_NODE_LEVEL, Position};

/// What a test needs to run a migration the shipped registry does not hold. Not part of the
/// API: nothing outside tests should open a workspace with another registry.
#[doc(hidden)]
pub mod test_support {
    pub use crate::history::{ForeignEdit, ForeignPlace, ForeignValue, foreign_update};
    pub use crate::migrate::{Migration, MigrationContext, Registry};
    pub use crate::persist::{BusyHook, LockWaits, on_lock_busy};
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-store");
    }
}

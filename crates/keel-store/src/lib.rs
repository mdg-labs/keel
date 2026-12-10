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
//! the newest snapshot and the per-peer update logs, appends each command's update to the log
//! before the command is acknowledged, and compacts the logs into a new snapshot. Document
//! migrations and the commands that write the document are other layers' work.

mod codec;
mod doc;
mod entities;
mod error;
mod export;
mod persist;
mod read;
mod text;
mod tree;

pub use doc::{CURRENT_SCHEMA_VERSION, ChangeId, ImportReport, Version, WorkspaceDoc};
pub use error::StoreError;
pub use persist::{
    CompactReport, LogPosition, OpenReport, PeerPolicy, SkipKind, Skipped, Source, Store,
};
pub use tree::Position;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-store");
    }
}

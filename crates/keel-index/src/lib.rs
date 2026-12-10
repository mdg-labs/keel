//! The rebuildable SQLite index: schema, rebuild, incremental update, queries and full-text
//! search. Depends on `keel-domain` only.
//!
//! The index holds nothing the document does not hold (ADR-0002). It reads the document through
//! [`keel_domain::WorkspaceRead`] and records the opaque document version it reflects; the caller
//! encodes and compares that version, because this crate never sees the document type.
//!
//! * [`Index::open`] opens or creates the index file and reports what state it is in
//!   ([`IndexState`]): a missing, corrupt, outdated or half-built file is replaced and reported as
//!   needing a rebuild, never as an error.
//! * [`Index::rebuild_from`] replaces the whole content from a document in one transaction and
//!   records the document version last.
//!
//! An index schema change bumps [`INDEX_SCHEMA_VERSION`]; the next open discards the old file and
//! reports [`RebuildReason::SchemaVersion`]. There are no index migrations.

mod error;
mod fts;
mod open;
mod rebuild;
mod schema;

pub use error::IndexError;
pub use open::{Index, IndexState, RebuildReason};
pub use schema::INDEX_SCHEMA_VERSION;

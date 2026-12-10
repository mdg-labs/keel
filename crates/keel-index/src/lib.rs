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
//! * [`Index::apply_changes`] writes again the rows of the entities a command changed, and what
//!   depends on them, in one transaction that records the new document version (see the
//!   `incremental` module docs for which rows depend on which). It reads the document through
//!   [`IndexSource`], the per-entity reads next to [`keel_domain::WorkspaceRead`].
//! * [`Index::visible_children`] is the one read the index answers so far: the children a
//!   default (non-deleted) listing shows, which needs the visibility of the whole ancestor chain.
//!
//! An index schema change bumps [`INDEX_SCHEMA_VERSION`]; the next open discards the old file and
//! reports [`RebuildReason::SchemaVersion`]. There are no index migrations.

mod dump;
mod error;
mod fts;
mod incremental;
mod open;
mod read;
mod rebuild;
mod schema;

#[doc(hidden)]
pub use dump::{Dump, dump_of_rebuild};
pub use error::IndexError;
pub use incremental::{Applied, IndexChange, IndexSource};
pub use open::{Index, IndexState, RebuildReason};
pub use read::Listing;
pub use schema::INDEX_SCHEMA_VERSION;

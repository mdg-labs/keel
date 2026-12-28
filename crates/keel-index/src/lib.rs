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
//!   records the document version last; [`Index::rebuild_from_if_recorded`] does so only when the
//!   file still records the version the caller decided on.
//! * [`Index::apply_changes`] writes again the rows of the entities a command changed, and what
//!   depends on them, in one transaction that records the new document version (see the
//!   `incremental` module docs for which rows depend on which). It reads the document through
//!   [`IndexSource`], the per-entity reads next to [`keel_domain::WorkspaceRead`].
//!   [`IndexChange::from_history_since`] names the entities to write again from the history
//!   records of the commits since the version the index records and the entities whose state
//!   differs between that version and the document's, which is how a caller catches an index up
//!   after an import, a compaction or an open.
//! * [`Index::visible_children`] answers the children a default (non-deleted) listing shows, which
//!   needs the visibility of the whole ancestor chain, and [`Index::root_projects`] the projects.
//! * [`Index::item_by_key`] resolves an item key, current or earlier, to the item that holds it.
//! * [`Index::query_items`] answers an item query (filter, sort, page) compiled to SQL with bound
//!   parameters only; [`query_items_in_document`] answers one from a document alone, through a
//!   temporary index in memory.
//! * [`Index::search_items`] answers a full-text search over titles and descriptions, narrowed by
//!   a filter, best match first (see the `query::fts` module docs for how text becomes a match);
//!   [`search_items_in_document`] answers one from a document alone, through a temporary index in
//!   memory. Each row says where it matched ([`Found`]), read from the full-text index when the
//!   search runs; nothing is stored for it.
//! * [`Index::query_history`] answers the history of one entity or the activity of the workspace,
//!   newest first; [`history_in_document`] answers one from a document alone, through a temporary
//!   index of its people and history in memory. Both are documented in the `history` module.
//!
//! An index schema change bumps [`INDEX_SCHEMA_VERSION`]. The file is named after the version
//! ([`index_file_name`]), so the next open finds none, builds one, and leaves the file of the
//! earlier version to [`remove_superseded_indexes`]; a file that records another version than its
//! name is replaced and reported as [`RebuildReason::SchemaVersion`]. There are no index
//! migrations.

mod dump;
mod error;
mod fts;
mod history;
mod incremental;
mod open;
mod query;
mod read;
mod rebuild;
mod schema;

#[doc(hidden)]
pub use dump::{Dump, dump_of_rebuild};
pub use error::IndexError;
pub use history::{HistoryList, HistoryScope, history_in_document};
pub use incremental::{Applied, IndexChange, IndexSource};
pub use open::{
    Index, IndexState, RebuildReason, has_superseded_indexes, index_file_name,
    remove_superseded_indexes,
};
pub use query::{
    Excerpt, Found, ItemFacts, ItemList, ItemRows, MatchRange, query_items_in_document,
    search_items_in_document,
};
pub use read::{KeyLookup, Listing};
pub use schema::INDEX_SCHEMA_VERSION;

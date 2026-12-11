//! Item queries: a [`keel_domain::ItemQuery`] compiled to one SQL statement with bound
//! parameters only, and run against the index.
//!
//! Nothing the caller supplies reaches the SQL text. Values (strings, numbers, IDs, dates, the
//! page) are bound parameters; the filter's structure picks among fixed SQL fragments; the
//! identifiers of custom fields are bound values of `field_id`, never column or path names; and a
//! list of any length is a list of bound values, bounded by `keel_domain::filter`.
//!
//! # What a read sees
//!
//! The recorded document version and every row read, the custom field definitions the compiler
//! looks up included, are one read transaction, so they come from one state of the file even
//! while another connection (another process on the same workspace) rewrites it. The answer is
//! [`ItemList::OtherVersion`] unless that state records the version the caller asked for, and
//! the caller then answers from the document ([`query_items_in_document`]). A query that is
//! beyond the limits of the filter fails with [`IndexError::Query`] before anything is read.
//!
//! # Read-time rules
//!
//! The index stores the document as it is, so the rules of ARCHITECTURE.md section 4.1 that
//! filters depend on are applied here, when the query runs: the status an item is shown with
//! (see [`Filter`](keel_domain::Filter)) is derived from the project's workflow rows, so deleting
//! a status or switching a workflow changes what a query returns without any item row being
//! written again, and a custom value that does not read as a value of its field's current type
//! has no row in `field_values` and so reads as empty. The same holds for where a node is
//! shown: a live node whose tree parent is deleted (it was moved or created there by a replica
//! that had not seen the deletion, or restored on its own; what a deletion marks is deleted
//! itself) is listed under its nearest live ancestor, whatever its kind, and is hidden only when
//! it has none (below a deleted project) (see [`ItemQuery`]), computed from the `deleted` and
//! `parent_id` columns of the rows that are there.
//!
//! # Order
//!
//! The sort keys the caller names come first, then `rank`, then the node ID, both ascending. A
//! node without a value for a key sorts after the nodes with one, in both directions. Text keys
//! sort by the ASCII-lower-cased text, then by the text itself, byte by byte. A page is
//! `LIMIT`/`OFFSET` of that total order.

mod compile;
mod fts;

use keel_domain::{ItemQuery, NodeId, ReadError, WorkspaceRead};
use rusqlite::params_from_iter;

use crate::error::IndexError;
use crate::open::Index;

pub use fts::search_items_in_document;

/// What [`Index::query_items`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemList {
    /// The IDs of the page, in order.
    Items(Vec<NodeId>),
    /// The file records another document version than the one asked for, so it says nothing
    /// about the document the caller holds.
    OtherVersion,
}

pub(crate) fn parse_ids(ids: &[String]) -> Result<Vec<NodeId>, IndexError> {
    ids.iter()
        .map(|id| {
            id.parse().map_err(|_| {
                IndexError::Read(ReadError::new(format!(
                    "the index holds node ID {id:?}, which is not an ID"
                )))
            })
        })
        .collect()
}

impl Index {
    /// The page of nodes `query` selects, in the order it asks for.
    ///
    /// # Errors
    ///
    /// [`IndexError::Query`] when the query is beyond the limits of the filter,
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one.
    pub fn query_items(&self, query: &ItemQuery, version: &[u8]) -> Result<ItemList, IndexError> {
        self.query_items_with(query, version, &|| {})
    }

    /// [`query_items`](Self::query_items) that calls `between` after the version was read and
    /// before the rows are, so that a test can write to the file at that point. Not part of the
    /// API.
    ///
    /// # Errors
    ///
    /// Those of [`query_items`](Self::query_items).
    #[doc(hidden)]
    pub fn query_items_with(
        &self,
        query: &ItemQuery,
        version: &[u8],
        between: &dyn Fn(),
    ) -> Result<ItemList, IndexError> {
        query.validate()?;
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(ItemList::OtherVersion);
        }
        between();
        let compiled = compile::compile(&snapshot, query)?;
        let mut statement = snapshot.prepare(&compiled.sql)?;
        let ids = statement
            .query_map(params_from_iter(compiled.params.iter()), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        parse_ids(&ids).map(ItemList::Items)
    }
}

/// The page of nodes `query` selects in the document `doc`, answered by an index built from it
/// in memory for this one query (without history rows, which no item query reads): the way to
/// answer when there is no usable index file (a read-only workspace has none, another process may
/// have rewritten the file, or a read of it failed). It costs a read of the whole document, and is exactly as right as the document.
///
/// # Errors
///
/// [`IndexError::Query`] when the query is beyond the limits of the filter,
/// [`IndexError::Read`] when the document cannot be read, [`IndexError::Sqlite`] when the
/// database fails.
pub fn query_items_in_document(
    doc: &dyn WorkspaceRead,
    query: &ItemQuery,
) -> Result<Vec<NodeId>, IndexError> {
    const VERSION: &[u8] = b"document";
    query.validate()?;
    let mut index = Index::in_memory()?;
    index.rebuild(doc, VERSION, false)?;
    match index.query_items(query, VERSION)? {
        ItemList::Items(ids) => Ok(ids),
        ItemList::OtherVersion => unreachable!("the index was just rebuilt at this version"),
    }
}

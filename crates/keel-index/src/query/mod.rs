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
//! # What an answer holds
//!
//! A page is [`ItemRows`]: the rows of the page in order, each with the facts a client shows it by
//! ([`ItemFacts`]: the status it is shown with, the node it is shown under, its project), and the
//! number of nodes the whole query matches, the other pages included. The page, the count and the
//! facts are statements of the one read transaction above, so they describe one state of the
//! file: a write by another connection between them is not seen. The status is the `eff_status`
//! the filter and the sort read (see `compile`), so a filter on a status and the row's status
//! cannot disagree; the node a row is shown under comes from [`keel_domain::placement`], the
//! rule `visible_children` and the commands use (the parent in the tree for a query that
//! includes deleted nodes).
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
mod excerpt;
mod fts;

use std::collections::HashMap;

use keel_domain::{ItemQuery, NodeId, Placement, ReadError, StatusId, WorkspaceRead, placement};
use rusqlite::{Transaction, params_from_iter};

use crate::error::IndexError;
use crate::open::Index;
use crate::read::{IndexPlace, check_kinds};
use crate::rebuild::Expect;

pub use excerpt::{Excerpt, Found, MatchRange};
pub use fts::search_items_in_document;

/// What the index holds of a row of a page besides its ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFacts {
    pub id: NodeId,
    /// The status the node is shown with: the one `keel_domain::fallback_status_among` gives
    /// (see `compile::SHOWN_STATUS`). `None` for a node with no stored status (a project), and
    /// when the project's workflow has no live `todo` status to fall back to, which workflow
    /// validation refuses.
    pub shown_status: Option<StatusId>,
    /// The node the row is shown under: the parent in the tree, or the nearest live ancestor
    /// when that parent is deleted, and the parent in the tree whatever it is when the query
    /// includes deleted nodes. `None` for a project.
    pub shown_parent: Option<NodeId>,
    /// The project at the root of the node's tree; a project's own ID for a project.
    pub project: NodeId,
    /// Where a search matched the node; `None` for the rows of an item query.
    pub found: Option<Found>,
}

/// A page of an item query or a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRows {
    /// The rows of the page, in the order the query gives.
    pub rows: Vec<ItemFacts>,
    /// How many nodes the query selects in all, whatever its page.
    pub total: u64,
}

impl ItemRows {
    /// The IDs of the rows, in order.
    #[must_use]
    pub fn ids(&self) -> Vec<NodeId> {
        self.rows.iter().map(|row| row.id).collect()
    }
}

/// What [`Index::query_items`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemList {
    /// The page, in order, and the number of matches.
    Items(ItemRows),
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
    /// The page of nodes `query` selects, in the order it asks for, with the facts each row is
    /// shown by and the number of nodes the whole query selects.
    ///
    /// # Errors
    ///
    /// [`IndexError::Query`] when the query is beyond the limits of the filter,
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one, when the `kind` of any row of `nodes`, not only of those the
    /// query selects, is not a tag (a filter on kind would leave such a row out unseen), or
    /// when a node on the page is in no project or shown nowhere.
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
        check_kinds(&snapshot)?;
        let compiled = compile::compile(&snapshot, query)?;
        read_page(&snapshot, &compiled, query.include_deleted).map(ItemList::Items)
    }
}

/// Runs the statements of `compiled` in `snapshot`: the page, the count and the facts of the
/// rows of the page. `include_deleted` is the query's: the node a row is shown under is then its
/// parent in the tree.
pub(crate) fn read_page(
    snapshot: &Transaction<'_>,
    compiled: &compile::Compiled,
    include_deleted: bool,
) -> Result<ItemRows, IndexError> {
    let mut statement = snapshot.prepare(&compiled.sql)?;
    let ids = statement
        .query_map(params_from_iter(compiled.params.iter()), |row| {
            row.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let ids = parse_ids(&ids)?;
    let counted: i64 = snapshot.query_row(
        &compiled.count_sql,
        params_from_iter(compiled.count_params.iter()),
        |row| row.get(0),
    )?;
    let total = u64::try_from(counted).map_err(|_| {
        IndexError::Read(ReadError::new(format!(
            "the index counted {counted} nodes, which is not a count"
        )))
    })?;
    let rows = facts(snapshot, &ids, include_deleted)?;
    Ok(ItemRows { rows, total })
}

/// The facts of the nodes `ids`, in that order.
fn facts(
    snapshot: &Transaction<'_>,
    ids: &[NodeId],
    include_deleted: bool,
) -> Result<Vec<ItemFacts>, IndexError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let marks: Vec<String> = (1..=ids.len()).map(|at| format!("?{at}")).collect();
    let sql = format!(
        "SELECT n.id, n.project_id, n.parent_id, n.eff_status FROM {} WHERE n.id IN ({})",
        compile::SHOWN_STATUS,
        marks.join(", "),
    );
    let mut statement = snapshot.prepare(&sql)?;
    let found = statement
        .query_map(
            params_from_iter(ids.iter().map(ToString::to_string)),
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut by_id = HashMap::new();
    for (id, project, parent, status) in found {
        let node: NodeId = parse(&id)?;
        by_id.insert(node, (project, parent, status));
    }
    let place = IndexPlace::new(snapshot);
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        let (project, parent, status) = by_id.remove(id).ok_or_else(|| {
            IndexError::Read(ReadError::new(format!(
                "the index lists node {id} and holds no row for it"
            )))
        })?;
        let project = project.ok_or_else(|| {
            IndexError::Read(ReadError::new(format!(
                "the index lists node {id}, which is in no project"
            )))
        })?;
        let shown_parent = if include_deleted {
            parent.as_deref().map(parse).transpose()?
        } else {
            match placement(&place, *id) {
                Placement::Under(shown) => Some(shown),
                Placement::Root => None,
                Placement::Hidden => {
                    if let Some(err) = place.into_failure() {
                        return Err(err);
                    }
                    return Err(IndexError::Read(ReadError::new(format!(
                        "the index lists node {id}, which is shown nowhere"
                    ))));
                }
            }
        };
        rows.push(ItemFacts {
            id: *id,
            shown_status: status.as_deref().map(parse).transpose()?,
            shown_parent,
            project: parse(&project)?,
            found: None,
        });
    }
    if let Some(err) = place.into_failure() {
        return Err(err);
    }
    Ok(rows)
}

fn parse<T: std::str::FromStr>(id: &str) -> Result<T, IndexError> {
    id.parse().map_err(|_| {
        IndexError::Read(ReadError::new(format!(
            "the index holds ID {id:?}, which is not an ID"
        )))
    })
}

/// The page of rows `query` selects in the document `doc`, answered by an index built from it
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
) -> Result<ItemRows, IndexError> {
    const VERSION: &[u8] = b"document";
    query.validate()?;
    let mut index = Index::in_memory()?;
    index.rebuild(doc, VERSION, false, Expect::Anything)?;
    match index.query_items(query, VERSION)? {
        ItemList::Items(rows) => Ok(rows),
        ItemList::OtherVersion => unreachable!("the index was just rebuilt at this version"),
    }
}

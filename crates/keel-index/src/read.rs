//! The reads the index answers.

use keel_domain::{NodeId, ReadError};
use rusqlite::OptionalExtension;

use crate::error::IndexError;
use crate::open::Index;
use crate::query::parse_ids;

/// What [`Index::visible_children`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    /// The children a default listing shows, in sibling order; empty when `parent` or one of
    /// its ancestors is deleted. For [`Index::root_projects`], the projects in list order.
    Children(Vec<NodeId>),
    /// The index holds no node `parent`.
    NoSuchNode,
    /// The file records another document version than the one asked for, so it says nothing
    /// about the document the caller holds.
    OtherVersion,
}

impl Index {
    /// The children of `parent` that a default listing shows, in sibling order: the ones that
    /// are not deleted, provided that `parent` and every ancestor of it is not deleted either.
    /// A deleted node hides its whole subtree, which is found here by walking the ancestors, so
    /// no row of a subtree changes when its root is deleted or restored.
    ///
    /// The recorded document version and every row read are one read transaction, so they come
    /// from one state of the file even while another connection (another process on the same
    /// workspace) rewrites it. The answer is [`Listing::OtherVersion`] unless that state records
    /// `version`.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one.
    pub fn visible_children(&self, parent: NodeId, version: &[u8]) -> Result<Listing, IndexError> {
        self.visible_children_with(parent, version, &|| {})
    }

    /// [`visible_children`](Self::visible_children) that calls `between` after the version was
    /// read and before the rows are, so that a test can write to the file at that point. Not
    /// part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`visible_children`](Self::visible_children).
    #[doc(hidden)]
    pub fn visible_children_with(
        &self,
        parent: NodeId,
        version: &[u8],
        between: &dyn Fn(),
    ) -> Result<Listing, IndexError> {
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(Listing::OtherVersion);
        }
        between();
        let parent = parent.to_string();
        let held: Option<i64> = snapshot
            .query_row("SELECT 1 FROM nodes WHERE id = ?1", [&parent], |row| {
                row.get(0)
            })
            .optional()?;
        if held.is_none() {
            return Ok(Listing::NoSuchNode);
        }
        // UNION, not UNION ALL: a parent loop, which the tree never produces, ends the walk.
        let hidden: i64 = snapshot.query_row(
            "WITH RECURSIVE chain(id, parent_id, deleted) AS (
                 SELECT id, parent_id, deleted FROM nodes WHERE id = ?1
                 UNION
                 SELECT n.id, n.parent_id, n.deleted FROM nodes n JOIN chain c ON n.id = c.parent_id
             )
             SELECT count(*) FROM chain WHERE deleted <> 0",
            [&parent],
            |row| row.get(0),
        )?;
        if hidden > 0 {
            return Ok(Listing::Children(Vec::new()));
        }
        let mut query = snapshot.prepare_cached(
            "SELECT id FROM nodes WHERE parent_id = ?1 AND deleted = 0 ORDER BY position",
        )?;
        let ids = query
            .query_map([&parent], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids.iter()
            .map(|id| {
                id.parse().map_err(|_| {
                    IndexError::Read(ReadError::new(format!(
                        "the index holds node ID {id:?}, which is not an ID"
                    )))
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Listing::Children)
    }

    /// The projects, the roots of the tree that are projects, in list order (by rank, then ID):
    /// the live ones, or every one with `include_deleted`. Answered as
    /// [`Listing::Children`], or [`Listing::OtherVersion`] unless the file, as one read
    /// transaction sees it, records `version`; never [`Listing::NoSuchNode`].
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one.
    pub fn root_projects(
        &self,
        include_deleted: bool,
        version: &[u8],
    ) -> Result<Listing, IndexError> {
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(Listing::OtherVersion);
        }
        let mut query = snapshot.prepare_cached(
            "SELECT id FROM nodes WHERE parent_id IS NULL AND kind = 'project'              AND (?1 OR deleted = 0) ORDER BY rank, id",
        )?;
        let ids = query
            .query_map([include_deleted], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        parse_ids(&ids).map(Listing::Children)
    }
}

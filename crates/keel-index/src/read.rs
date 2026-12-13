//! The reads the index answers.

use keel_domain::{
    ItemKey, NodeId, NodeKind, PlaceView, Placement, ReadError, TreeView, placement,
};
use rusqlite::{OptionalExtension, Transaction};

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

/// What [`Index::item_by_key`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyLookup {
    /// The item the key resolves to.
    Found(NodeId),
    /// No item the lookup may return has the key, as its key or as an alias.
    NotFound,
    /// The file records another document version than the one asked for, so it says nothing
    /// about the document the caller holds.
    OtherVersion,
}

/// The tags a `nodes` row's `kind` can hold, the kind each stands for, in the byte order the
/// column compares them in ([`check_kinds`] reads the gaps between them).
const KIND_TAGS: [(&str, NodeKind); 4] = [
    ("epic", NodeKind::Epic),
    ("project", NodeKind::Project),
    ("subtask", NodeKind::Subtask),
    ("task", NodeKind::Task),
];

/// The kind a row's tag stands for.
fn node_kind(tag: &str) -> Option<NodeKind> {
    KIND_TAGS
        .iter()
        .find_map(|(known, kind)| (*known == tag).then_some(*kind))
}

fn unknown_kind(node: &str, tag: &str) -> IndexError {
    IndexError::Read(ReadError::new(format!(
        "the index holds kind {tag:?} of node {node}, which is not a kind"
    )))
}

/// Fails when any row of `nodes` holds a `kind` that is not one of [`KIND_TAGS`], naming the
/// first it finds. A row like that is no node of any kind, so a read that selects by kind
/// (`Predicate::Kind`, the projects) would drop it unseen; this is the read that tells the
/// caller the index cannot answer. It seeks each gap between the known tags in `nodes_by_kind`,
/// so it costs a handful of index lookups, not a scan.
pub(crate) fn check_kinds(conn: &Transaction<'_>) -> Result<(), IndexError> {
    let bounds: Vec<Option<&str>> = std::iter::once(None)
        .chain(KIND_TAGS.iter().map(|(tag, _)| Some(*tag)))
        .chain(std::iter::once(None))
        .collect();
    for gap in bounds.windows(2) {
        let conditions: Vec<&str> = [(gap[0], "kind > ?"), (gap[1], "kind < ?")]
            .into_iter()
            .filter_map(|(bound, condition)| bound.map(|_| condition))
            .collect();
        let sql = format!(
            "SELECT id, kind FROM nodes WHERE {} LIMIT 1",
            conditions.join(" AND ")
        );
        let found = conn
            .prepare_cached(&sql)?
            .query_row(rusqlite::params_from_iter(gap.iter().flatten()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        if let Some((node, tag)) = found {
            return Err(unknown_kind(&node, &tag));
        }
    }
    Ok(())
}

/// The `nodes` rows as [`keel_domain::placement`] reads the tree. A read that fails, or a row
/// that holds what it cannot (a parent that is not an ID, a kind that is not a tag), is kept in
/// `failed` and reads as a node that is not there, and the caller returns the error.
pub(crate) struct IndexPlace<'a> {
    conn: &'a Transaction<'a>,
    failed: std::cell::RefCell<Option<IndexError>>,
}

impl<'a> IndexPlace<'a> {
    pub(crate) fn new(conn: &'a Transaction<'a>) -> Self {
        Self {
            conn,
            failed: std::cell::RefCell::new(None),
        }
    }

    /// The read that failed, if one did: the answers of [`placement`] up to then are not to be
    /// trusted.
    pub(crate) fn into_failure(self) -> Option<IndexError> {
        self.failed.into_inner()
    }

    fn row<T>(
        &self,
        node: NodeId,
        columns: &str,
        read: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let found = self
            .conn
            .prepare_cached(&format!("SELECT {columns} FROM nodes WHERE id = ?1"))
            .and_then(|mut statement| statement.query_row([node.to_string()], read).optional());
        match found {
            Ok(found) => found,
            Err(err) => {
                self.fail(err.into());
                None
            }
        }
    }

    fn fail(&self, err: IndexError) {
        self.failed.borrow_mut().get_or_insert(err);
    }
}

impl TreeView for IndexPlace<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        let held = self
            .row(node, "parent_id", |row| row.get::<_, Option<String>>(0))
            .flatten()?;
        let parent = held.parse().ok();
        if parent.is_none() {
            self.fail(IndexError::Read(ReadError::new(format!(
                "the index holds parent ID {held:?} of node {node}, which is not an ID"
            ))));
        }
        parent
    }
}

impl PlaceView for IndexPlace<'_> {
    fn kind(&self, node: NodeId) -> Option<NodeKind> {
        let tag = self.row(node, "kind", |row| row.get::<_, String>(0))?;
        let kind = node_kind(&tag);
        if kind.is_none() {
            self.fail(unknown_kind(&node.to_string(), &tag));
        }
        kind
    }

    fn is_live(&self, node: NodeId) -> bool {
        self.row(node, "deleted", |row| row.get::<_, bool>(0)) == Some(false)
    }
}

impl Index {
    /// The children of `parent` that a default listing shows: none when `parent` is deleted or
    /// shown nowhere (see [`keel_domain::placement`]); otherwise its live children in sibling
    /// order, then the live nodes below its deleted children, whatever their kind, by rank and
    /// then ID. The walk below the deleted children reads only the deleted nodes
    /// there and their children, never the rest of the tree.
    ///
    /// The recorded document version and every row read are one read transaction, so they come
    /// from one state of the file even while another connection (another process on the same
    /// workspace) rewrites it. The answer is [`Listing::OtherVersion`] unless that state records
    /// `version`.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one, or when the `kind` of the row of `parent` is not a tag (the
    /// kinds of its children and ancestors are not read).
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
        let parent_text = parent.to_string();
        let held: Option<bool> = snapshot
            .query_row(
                "SELECT deleted FROM nodes WHERE id = ?1",
                [&parent_text],
                |row| row.get(0),
            )
            .optional()?;
        let Some(deleted) = held else {
            return Ok(Listing::NoSuchNode);
        };
        if deleted {
            return Ok(Listing::Children(Vec::new()));
        }
        let place = IndexPlace::new(&snapshot);
        let hidden = placement(&place, parent) == Placement::Hidden;
        if let Some(err) = place.into_failure() {
            return Err(err);
        }
        if hidden {
            return Ok(Listing::Children(Vec::new()));
        }
        let mut own = snapshot.prepare_cached(
            "SELECT id FROM nodes WHERE parent_id = ?1 AND deleted = 0 ORDER BY position",
        )?;
        let mut ids = own
            .query_map([&parent_text], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        // The live nodes below deleted children, whatever their kind.
        // UNION, not UNION ALL: a parent loop, which the tree never produces, ends the walk.
        let mut adopted = snapshot.prepare_cached(
            "WITH RECURSIVE below(id) AS (
                 SELECT id FROM nodes WHERE parent_id = ?1 AND deleted <> 0
                 UNION
                 SELECT c.id FROM nodes c JOIN below b ON c.parent_id = b.id WHERE c.deleted <> 0
             )
             SELECT c.id FROM nodes c WHERE c.deleted = 0
                 AND c.parent_id IN (SELECT id FROM below) ORDER BY c.rank, c.id",
        )?;
        let found = adopted
            .query_map([&parent_text], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids.extend(found);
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
    /// holds an ID that is not one, or when the `kind` of any row of `nodes` is not a tag (the
    /// listing selects by kind, so a row of unknown kind would otherwise be left out unseen).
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
        check_kinds(&snapshot)?;
        let mut query = snapshot.prepare_cached(
            "SELECT id FROM nodes WHERE parent_id IS NULL AND kind = 'project'              AND (?1 OR deleted = 0) ORDER BY rank, id",
        )?;
        let ids = query
            .query_map([include_deleted], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        parse_ids(&ids).map(Listing::Children)
    }

    /// The item `key` resolves to: the items that hold it as their key come before the items
    /// that hold it as an alias, and among either group the earlier by `(created_at, id)` comes
    /// first. Without `include_deleted` the candidates are the live items that are shown
    /// somewhere (see [`keel_domain::placement`]), chosen before the order is applied, so a
    /// deleted holder of the key does not hide a live item that has it as an alias. A project
    /// is never found: its key is a prefix, not an item key.
    ///
    /// The recorded document version and every row read are one read transaction, as for
    /// [`visible_children`](Self::visible_children); the answer is [`KeyLookup::OtherVersion`]
    /// unless that state records `version`. The key is a bound parameter; the stored keys are
    /// in their canonical spelling, so the comparison is exact.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when it
    /// holds an ID that is not one, or, without `include_deleted`, when the `kind` of the row of
    /// a candidate whose place is read is not a tag (the kinds of other rows are not read).
    pub fn item_by_key(
        &self,
        key: &ItemKey,
        include_deleted: bool,
        version: &[u8],
    ) -> Result<KeyLookup, IndexError> {
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(KeyLookup::OtherVersion);
        }
        let mut candidates = snapshot.prepare_cached(
            "WITH held(id, held_as) AS (
                 SELECT id, 0 FROM nodes WHERE key = ?1
                 UNION ALL
                 SELECT node_id, 1 FROM key_aliases WHERE alias = ?1
             )
             SELECT n.id FROM held h JOIN nodes n ON n.id = h.id
             WHERE n.kind <> 'project' AND (?2 OR n.deleted = 0)
             ORDER BY h.held_as, n.created_at, n.id",
        )?;
        let ids = candidates
            .query_map(rusqlite::params![key.to_string(), include_deleted], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let ids = parse_ids(&ids)?;
        let place = IndexPlace::new(&snapshot);
        let found = ids
            .into_iter()
            .find(|id| include_deleted || matches!(placement(&place, *id), Placement::Under(_)));
        if let Some(err) = place.into_failure() {
            return Err(err);
        }
        Ok(found.map_or(KeyLookup::NotFound, KeyLookup::Found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rebuild::kind_tag;

    #[test]
    fn the_known_tags_are_sorted_and_those_the_index_writes() {
        assert!(KIND_TAGS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (tag, kind) in KIND_TAGS {
            assert_eq!(kind_tag(kind), tag);
            assert_eq!(node_kind(tag), Some(kind));
        }
        assert_eq!(node_kind("unknown"), None);
    }
}

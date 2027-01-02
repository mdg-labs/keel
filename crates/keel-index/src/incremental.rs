//! The incremental update: after a command, only the rows of the entities it changed are
//! written again, in one transaction together with the document version they reflect.
//!
//! # What is written again
//!
//! The caller names the entities a command or a catch-up changed ([`IndexChange`]: from the
//! history records of the commits, and, for a catch-up, the entities whose state differs between
//! the two document versions, which a record does not name when a write wins against a concurrent
//! one without changing the entity on its own); this module does not trust that list to be the
//! whole story, because a row can depend on another entity. It re-derives
//! each named entity completely, from the same row writers a rebuild uses, and then follows the
//! dependencies a row has on other entities:
//!
//! * A **person**, **workflow** or **field** row is deleted and written again with its
//!   statuses or options. The items on any status the workflow held (before or after) are
//!   written again, because the category of their status is a column of their row.
//! * A **node** is deleted and written again with its aliases, assignees, field values and
//!   search entry. Its project is found by walking its ancestors in the document. When the
//!   project or the workflow a node follows differs from what its old row said, the nodes that
//!   derive from it (the children of a node whose project changed, the items of a project whose
//!   workflow changed) are written again as well. So is everything below a node whose parent
//!   changed, at any depth: it now lies on another level, which decides what of it is read.
//! * A node whose own **deletion** differs from the one its old row held (it was deleted,
//!   restored, or deleted again with another time or person) changes what the nodes it marked
//!   read as their tombstone: those nodes (`cascaded_from` names it) are written again, also
//!   when the change that deleted it names none of them.
//! * The **sibling positions** of the parent a node was under and of the one it is under now:
//!   from the first position the change can have shifted, they are compared with the document's
//!   order and corrected where they differ.
//! * A field whose **type** differs from its old row changes how every item's value of that
//!   field reads, and which items hold one is not known to the index (a value that did not read
//!   as the old type has no row). The whole index is rebuilt then. So it is when the field
//!   gains an **option** the index does not hold: an item can hold a value naming an option the
//!   field did not define yet, which has no row until the option exists. Renaming, re-ranking
//!   and deleting options the index holds change no item's value rows.
//!
//! A node the document cannot read is left out of its reads together with what hangs below it
//! (`keel_store`), and history names only the node whose row changed. So the children the index
//! held under a node that is written again are compared with the children the document has: those
//! on one side only are written again too, and so on down, which removes a subtree that is no
//! longer read and adds one that is read again. A field definition that is no longer read, or
//! that the index did not hold while a node left alone holds a value for it, rebuilds the whole
//! index, as which rows depend on it is not known either.
//!
//! Nothing is stored about visibility: a node's `deleted` column is set when the document gives
//! the node a tombstone, which is its own or the one the store derives from a `deleted_with` mark
//! (left on a node by the deletion of an ancestor). What a deleted node hides beyond the nodes
//! so marked is found at query time by walking the ancestors ([`Index::visible_children`]).
//!
//! # When the index is rebuilt instead
//!
//! The update starts by checking that the index records the version the caller expects it to
//! hold, inside the write transaction. A different version means someone else wrote to the
//! index file (another process on the same workspace), or that it was rebuilt from another
//! state; the rows can no longer be patched and nothing is written ([`Applied::Stale`]): the
//! caller reads what the file records now and decides again, because only it can tell a file
//! that is ahead of its document, which must not be set back, from one that has to be rebuilt.
//!
//! A field type change or a new field option makes the whole index be rebuilt from the
//! document, in a transaction of its own that again checks that the file still records the
//! version the update expected ([`Applied::Rebuilt`], or [`Applied::Stale`] when it does not).

use std::collections::{HashMap, HashSet, VecDeque};

use keel_domain::{
    FieldDef, FieldId, HistoryEntity, HistoryRecord, Node, NodeId, NodeKind, Person, PersonId,
    ReadError, StatusId, Workflow, WorkflowId, WorkspaceRead,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::error::IndexError;
use crate::history::insert_records;
use crate::open::Index;
use crate::rebuild::{
    NodeWriter, field_type_tag, insert_field, insert_person, insert_workflow, sql_int,
};

/// An entity whose rows the index has to write again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndexChange {
    Person(PersonId),
    /// A workflow with its statuses.
    Workflow(WorkflowId),
    /// A field definition with its options.
    Field(FieldId),
    /// A project, epic, task or subtask.
    Node(NodeId),
}

impl IndexChange {
    /// The entities the history records of some commits say they changed, and `merged`: the
    /// entities whose state differs between the two versions the records lie between although
    /// the records do not name them (see `keel_store::HistorySince::changed`), each once, or
    /// `None` when they say too little to tell which rows are affected: a record or an entity
    /// under [`HistoryEntity::Unplaced`] (something the history could not place under an entity)
    /// or an entity this version does not know. The caller rebuilds the index then.
    ///
    /// The workspace row, the saved views and the dependencies have no rows in the index, so they
    /// name nothing; a status or an option is listed under its workflow or field.
    #[must_use]
    pub fn from_history_since(
        records: &[HistoryRecord],
        merged: &[HistoryEntity],
    ) -> Option<Vec<Self>> {
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for entity in records
            .iter()
            .map(|record| record.entity)
            .chain(merged.iter().copied())
        {
            let change = match entity {
                HistoryEntity::Workspace(_)
                | HistoryEntity::View(_)
                | HistoryEntity::Dependency(_) => continue,
                HistoryEntity::Person(id) => Self::Person(id),
                HistoryEntity::Workflow(id) => Self::Workflow(id),
                HistoryEntity::Field(id) => Self::Field(id),
                HistoryEntity::Node(id) => Self::Node(id),
                _ => return None,
            };
            if seen.insert(change) {
                changes.push(change);
            }
        }
        Some(changes)
    }
}

/// What the incremental update reads from the document: one entity at a time, next to the
/// whole-document read of [`WorkspaceRead`], which a rebuild uses.
pub trait IndexSource: WorkspaceRead {
    /// The person, live or deleted; `None` when the document holds none that can be read.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn person(&self, id: PersonId) -> Result<Option<Person>, ReadError>;

    /// The workflow with its statuses, live or deleted; `None` when the document holds none
    /// that can be read.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn workflow(&self, id: WorkflowId) -> Result<Option<Workflow>, ReadError>;

    /// The field definition with its options, live or deleted; `None` when the document holds
    /// none that can be read.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn field(&self, id: FieldId) -> Result<Option<FieldDef>, ReadError>;

    /// The node, live or deleted, with its parent (`None` for a root); `None` when the
    /// document holds none that can be read.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the document cannot be read.
    fn node(&self, id: NodeId) -> Result<Option<(Node, Option<NodeId>)>, ReadError>;

    /// The children of `parent` (the roots when `None`) in their resolved order, deleted ones
    /// included; empty for a node the document does not hold.
    ///
    /// # Errors
    ///
    /// [`ReadError`] when the tree cannot be read.
    fn children(&self, parent: Option<NodeId>) -> Result<Vec<NodeId>, ReadError>;
}

/// How [`Index::apply_changes`] brought the index up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// Only the rows of the changed entities, and what depends on them, were written.
    Incremental,
    /// The whole index was rebuilt (see the module docs for when).
    Rebuilt,
    /// The file does not record the version the update was to start from, or stopped doing so
    /// before a rebuild it needed could write. Nothing was written.
    Stale,
}

enum Step {
    Done,
    Stale,
    Rebuild,
}

impl Index {
    /// Brings the index from the document version `recorded` to `version`, given the entities
    /// that changed in between and the history records of the commit that changed them, and
    /// returns how. A rebuild reads the history from the document and does not use `history`.
    /// When the file does not record `recorded`, nothing is written ([`Applied::Stale`]).
    ///
    /// Everything is written in one transaction that records `version` last, so a failure
    /// leaves the previous rows and the previous version. Unless the whole index is rebuilt,
    /// the document is read for the entities that are written again, the children of the nodes
    /// among them, and every node when a field is new to the index; a read that fails fails the
    /// update and writes nothing.
    ///
    /// # Errors
    ///
    /// [`IndexError::Read`] when the document cannot be read, [`IndexError::Sqlite`] when a
    /// write fails (a busy or locked database among them; the index is then unchanged).
    pub fn apply_changes(
        &mut self,
        source: &dyn IndexSource,
        changes: &[IndexChange],
        history: &[HistoryRecord],
        recorded: &[u8],
        version: &[u8],
    ) -> Result<Applied, IndexError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        match apply(&tx, source, changes, history, recorded, version)? {
            Step::Done => {
                tx.commit()?;
                Ok(Applied::Incremental)
            }
            Step::Stale => Ok(Applied::Stale),
            Step::Rebuild => {
                drop(tx);
                if self.rebuild_from_if_recorded(source, version, Some(recorded))? {
                    Ok(Applied::Rebuilt)
                } else {
                    Ok(Applied::Stale)
                }
            }
        }
    }
}

fn apply(
    tx: &Transaction<'_>,
    source: &dyn IndexSource,
    changes: &[IndexChange],
    history: &[HistoryRecord],
    recorded: &[u8],
    version: &[u8],
) -> Result<Step, IndexError> {
    let current: Option<Vec<u8>> = tx.query_row(
        "SELECT doc_version FROM index_meta WHERE id = 1",
        [],
        |row| row.get(0),
    )?;
    if current.as_deref() != Some(recorded) {
        return Ok(Step::Stale);
    }

    let mut people = Vec::new();
    let mut workflows = Vec::new();
    let mut fields = Vec::new();
    let mut nodes: VecDeque<NodeId> = VecDeque::new();
    let mut seen_nodes: HashSet<NodeId> = HashSet::new();
    for change in changes {
        match *change {
            IndexChange::Person(id) => people.push(id),
            IndexChange::Workflow(id) => workflows.push(id),
            IndexChange::Field(id) => fields.push(id),
            IndexChange::Node(id) => {
                if seen_nodes.insert(id) {
                    nodes.push_back(id);
                }
            }
        }
    }

    if fields_need_a_rebuild(tx, source, &fields, &seen_nodes)? {
        return Ok(Step::Rebuild);
    }

    for id in people {
        tx.execute("DELETE FROM people WHERE id = ?1", [id.to_string()])?;
        if let Some(person) = source.person(id)? {
            insert_person(tx, &person)?;
        }
    }
    for id in workflows {
        let mut statuses = statuses_of(tx, id)?;
        tx.execute(
            "DELETE FROM statuses WHERE workflow_id = ?1",
            [id.to_string()],
        )?;
        tx.execute("DELETE FROM workflows WHERE id = ?1", [id.to_string()])?;
        if let Some(workflow) = source.workflow(id)? {
            insert_workflow(tx, &workflow)?;
            statuses.extend(workflow.statuses.iter().map(|status| status.id));
        }
        for status in statuses {
            for node in node_ids(
                tx,
                "SELECT id FROM nodes WHERE status_id = ?1",
                &status.to_string(),
            )? {
                if seen_nodes.insert(node) {
                    nodes.push_back(node);
                }
            }
        }
    }
    for id in fields {
        tx.execute(
            "DELETE FROM field_options WHERE field_id = ?1",
            [id.to_string()],
        )?;
        tx.execute("DELETE FROM fields WHERE id = ?1", [id.to_string()])?;
        if let Some(def) = source.field(id)? {
            insert_field(tx, &def)?;
        }
    }

    NodePass::new(tx, source)?.run(nodes, seen_nodes)?;
    insert_records(tx, history)?;

    tx.execute(
        "UPDATE index_meta SET doc_version = ?1 WHERE id = 1",
        [version],
    )?;
    Ok(Step::Done)
}

/// Whether what happened to `fields` changes rows of nodes this update cannot name (see the
/// module docs); `rewritten` are the nodes it writes again anyway.
fn fields_need_a_rebuild(
    tx: &Transaction<'_>,
    source: &dyn IndexSource,
    fields: &[FieldId],
    rewritten: &HashSet<NodeId>,
) -> Result<bool, IndexError> {
    for id in fields {
        let old: Option<String> = tx
            .query_row(
                "SELECT field_type FROM fields WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let (old, def) = match (old, source.field(*id)?) {
            (Some(old), Some(def)) => (old, def),
            // The field is no longer read: the rows of its values would stay.
            (Some(_), None) => return Ok(true),
            // The index did not hold it: a node holding a value for it has no row for that
            // value unless the node is written again.
            (None, Some(_)) => {
                let left_alone = source.nodes()?.iter().any(|entry| {
                    entry.node.field_values.contains_key(id) && !rewritten.contains(&entry.node.id)
                });
                if left_alone {
                    return Ok(true);
                }
                continue;
            }
            (None, None) => continue,
        };
        if old != field_type_tag(def.field_type) {
            return Ok(true);
        }
        let held = option_ids(tx, *id)?;
        if def
            .options
            .iter()
            .any(|option| !held.contains(&option.id.to_string()))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The IDs of the options the index holds for `field`, deleted ones included.
fn option_ids(tx: &Transaction<'_>, field: FieldId) -> Result<HashSet<String>, IndexError> {
    let mut query = tx.prepare_cached("SELECT id FROM field_options WHERE field_id = ?1")?;
    let ids = query
        .query_map([field.to_string()], |row| row.get::<_, String>(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(ids)
}

fn statuses_of(tx: &Transaction<'_>, workflow: WorkflowId) -> Result<Vec<StatusId>, IndexError> {
    let mut query = tx.prepare_cached("SELECT id FROM statuses WHERE workflow_id = ?1")?;
    let ids = query
        .query_map([workflow.to_string()], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter()
        .map(|id| id.parse().map_err(|_| bad_id("status", id)))
        .collect()
}

/// The IDs of the nodes `sql` selects for `key`.
fn node_ids(tx: &Transaction<'_>, sql: &str, key: &str) -> Result<Vec<NodeId>, IndexError> {
    let mut query = tx.prepare_cached(sql)?;
    let ids = query
        .query_map([key], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| parse_node(id)).collect()
}

fn parse_node(id: &str) -> Result<NodeId, IndexError> {
    id.parse().map_err(|_| bad_id("node", id))
}

fn bad_id(entity: &str, id: &str) -> IndexError {
    IndexError::Read(ReadError::new(format!(
        "the index holds {entity} ID {id:?}, which is not an ID"
    )))
}

/// What the index held of a node before it was written again.
struct OldRow {
    parent: Option<String>,
    position: i64,
    project: Option<String>,
    workflow: Option<String>,
    /// The time and person of the node's own deletion, if it holds one.
    own_tombstone: Option<(i64, String)>,
}

/// The children of one parent in the document's order, and from which position on the index's
/// `position` column has to be compared with it.
struct Siblings {
    order: Vec<NodeId>,
    index: HashMap<NodeId, usize>,
    from: usize,
}

impl Siblings {
    fn touch(&mut self, position: usize) {
        self.from = self.from.min(position);
    }
}

type Cached = Option<(Node, Option<NodeId>)>;

/// The nodes that are written again, with what they are written against.
struct NodePass<'a> {
    tx: &'a Transaction<'a>,
    source: &'a dyn IndexSource,
    writer: NodeWriter<'a>,
    fields: HashMap<FieldId, FieldDef>,
    missing_fields: HashSet<FieldId>,
    nodes: HashMap<NodeId, Cached>,
    siblings: HashMap<Option<NodeId>, Siblings>,
}

impl<'a> NodePass<'a> {
    fn new(tx: &'a Transaction<'a>, source: &'a dyn IndexSource) -> Result<Self, IndexError> {
        Ok(Self {
            tx,
            source,
            writer: NodeWriter::new(tx)?,
            fields: HashMap::new(),
            missing_fields: HashSet::new(),
            nodes: HashMap::new(),
            siblings: HashMap::new(),
        })
    }

    fn run(
        &mut self,
        mut queue: VecDeque<NodeId>,
        mut seen: HashSet<NodeId>,
    ) -> Result<(), IndexError> {
        while let Some(id) = queue.pop_front() {
            for next in self.write_node(id)? {
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        self.fix_positions()
    }

    fn node(&mut self, id: NodeId) -> Result<&Cached, IndexError> {
        if !self.nodes.contains_key(&id) {
            let read = self.source.node(id)?;
            self.nodes.insert(id, read);
        }
        Ok(&self.nodes[&id])
    }

    fn siblings(&mut self, parent: Option<NodeId>) -> Result<&mut Siblings, IndexError> {
        if !self.siblings.contains_key(&parent) {
            let order = self.source.children(parent)?;
            let index = order.iter().enumerate().map(|(at, id)| (*id, at)).collect();
            self.siblings.insert(
                parent,
                Siblings {
                    order,
                    index,
                    from: usize::MAX,
                },
            );
        }
        Ok(self
            .siblings
            .get_mut(&parent)
            .unwrap_or_else(|| unreachable!("inserted above")))
    }

    fn old_row(&self, id: NodeId) -> Result<Option<OldRow>, IndexError> {
        Ok(self
            .tx
            .query_row(
                "SELECT parent_id, position, project_id, workflow_id, deleted_at, deleted_by, \
                 cascaded_from FROM nodes WHERE id = ?1",
                [id.to_string()],
                |row| {
                    let at: Option<i64> = row.get(4)?;
                    let by: Option<String> = row.get(5)?;
                    let cascaded: Option<String> = row.get(6)?;
                    Ok(OldRow {
                        parent: row.get(0)?,
                        position: row.get(1)?,
                        project: row.get(2)?,
                        workflow: row.get(3)?,
                        own_tombstone: match (at, by, cascaded) {
                            (Some(at), Some(by), None) => Some((at, by)),
                            _ => None,
                        },
                    })
                },
            )
            .optional()?)
    }

    /// The project at the root of the tree `id` is in, or `None` when that root is not a
    /// project: the walk a rebuild makes over the whole document.
    fn project_of(&mut self, id: NodeId) -> Result<Option<NodeId>, IndexError> {
        let Some((node, mut parent)) = self.node(id)?.clone() else {
            return Ok(None);
        };
        let (mut top, mut kind) = (id, node.kind);
        let mut walked = HashSet::from([id]);
        while let Some(up) = parent {
            let Some((above, above_parent)) = self.node(up)?.clone() else {
                break;
            };
            if !walked.insert(up) {
                return Ok(None);
            }
            (top, kind, parent) = (up, above.kind, above_parent);
        }
        Ok((kind == NodeKind::Project).then_some(top))
    }

    /// The tag of the category of `status` for an item of `project`: the status of the
    /// project's own workflow if it has one, otherwise the first workflow that holds it.
    fn category(
        &mut self,
        project: Option<NodeId>,
        status: StatusId,
    ) -> Result<Option<String>, IndexError> {
        let flow = match project {
            Some(project) => self.node(project)?.as_ref().and_then(|(n, _)| n.workflow),
            None => None,
        };
        if let Some(flow) = flow {
            let own: Option<String> = self
                .tx
                .query_row(
                    "SELECT category FROM statuses WHERE workflow_id = ?1 AND id = ?2",
                    [flow.to_string(), status.to_string()],
                    |row| row.get(0),
                )
                .optional()?;
            if own.is_some() {
                return Ok(own);
            }
        }
        Ok(self
            .tx
            .query_row(
                "SELECT category FROM statuses WHERE id = ?1 ORDER BY workflow_id LIMIT 1",
                [status.to_string()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Loads the definitions the values of `node` are read against.
    fn load_fields(&mut self, node: &Node) -> Result<(), IndexError> {
        for id in node.field_values.keys() {
            if self.fields.contains_key(id) || self.missing_fields.contains(id) {
                continue;
            }
            match self.source.field(*id)? {
                Some(def) => {
                    self.fields.insert(*id, def);
                }
                None => {
                    self.missing_fields.insert(*id);
                }
            }
        }
        Ok(())
    }

    /// The nodes whose rows name `id` as their parent.
    fn held_children(&self, id: &str) -> Result<Vec<NodeId>, IndexError> {
        node_ids(self.tx, "SELECT id FROM nodes WHERE parent_id = ?1", id)
    }

    /// Every node below `id`, at any depth, in the index or in the document.
    fn nodes_below(&self, id: NodeId) -> Result<Vec<NodeId>, IndexError> {
        let mut found = Vec::new();
        let mut seen = HashSet::from([id]);
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            let held = self.held_children(&at.to_string())?;
            for child in held.into_iter().chain(self.source.children(Some(at))?) {
                if seen.insert(child) {
                    found.push(child);
                    stack.push(child);
                }
            }
        }
        Ok(found)
    }

    /// The nodes that are below `id` only in the index or only in the document.
    fn changed_children(&mut self, id: NodeId) -> Result<Vec<NodeId>, IndexError> {
        let held = self.held_children(&id.to_string())?;
        let current = &self.siblings(Some(id))?.index;
        let mut changed: Vec<NodeId> = held
            .iter()
            .filter(|child| !current.contains_key(child))
            .copied()
            .collect();
        let held: HashSet<NodeId> = held.into_iter().collect();
        changed.extend(current.keys().filter(|child| !held.contains(child)));
        Ok(changed)
    }

    /// Writes the rows of one node again and returns the nodes whose rows derive from what
    /// changed in it.
    fn write_node(&mut self, id: NodeId) -> Result<Vec<NodeId>, IndexError> {
        let old = self.old_row(id)?;
        let id_text = id.to_string();
        for sql in [
            "DELETE FROM key_aliases WHERE node_id = ?1",
            "DELETE FROM assignees WHERE node_id = ?1",
            "DELETE FROM field_values WHERE node_id = ?1",
            "DELETE FROM nodes_fts WHERE rowid = (SELECT rowid FROM search_rows WHERE node_id = ?1)",
            "DELETE FROM search_rows WHERE node_id = ?1",
            "DELETE FROM nodes WHERE id = ?1",
        ] {
            self.tx.prepare_cached(sql)?.execute([&id_text])?;
        }
        if let Some(old) = &old
            && let Some(parent) = &old.parent
        {
            let parent = parse_node(parent)?;
            let position = usize::try_from(old.position).unwrap_or(0);
            self.siblings(Some(parent))?.touch(position);
        } else if let Some(old) = &old {
            let position = usize::try_from(old.position).unwrap_or(0);
            self.siblings(None)?.touch(position);
        }

        let Some((node, parent)) = self.node(id)?.clone() else {
            if old.is_none() {
                return Ok(Vec::new());
            }
            // The document no longer answers this ID with a node: what the index held below it
            // is written again, and so are the nodes it marked, which read their tombstone
            // from it.
            let mut dependents = self.held_children(&id_text)?;
            dependents.extend(node_ids(
                self.tx,
                "SELECT id FROM nodes WHERE cascaded_from = ?1",
                &id_text,
            )?);
            return Ok(dependents);
        };
        let project = self.project_of(id)?;
        let category = match node.status {
            Some(status) => self.category(project, status)?,
            None => None,
        };
        let description = self.source.description(id)?.unwrap_or_default();
        self.load_fields(&node)?;
        let siblings = self.siblings(parent)?;
        let position = *siblings.index.get(&id).ok_or_else(|| {
            IndexError::Read(ReadError::new(format!(
                "node {id} is not among the children of its parent"
            )))
        })?;
        siblings.touch(position);
        let entry = keel_domain::NodeEntry {
            node,
            parent,
            position,
        };
        self.writer.write(
            &entry,
            &description,
            project,
            category.as_deref(),
            &self.fields,
        )?;

        let mut dependents = self.changed_children(id)?;
        // The nodes marked by this node's deletion read their tombstone from its row: when the
        // node's own deletion is not the one the index held (it was deleted, restored, or
        // deleted again by someone else), they are written again, whether or not the change
        // names them.
        let own_tombstone = entry
            .node
            .tombstone
            .filter(|t| t.cascaded_from.is_none())
            .map(|t| (t.deleted_at.as_millis(), t.deleted_by.to_string()));
        if old.as_ref().and_then(|old| old.own_tombstone.clone()) != own_tombstone {
            dependents.extend(node_ids(
                self.tx,
                "SELECT id FROM nodes WHERE cascaded_from = ?1",
                &id_text,
            )?);
        }
        if let Some(old) = old {
            // A node that moved takes what is below it to another level, which decides what of
            // it is read.
            if old.parent != entry.parent.map(|parent| parent.to_string()) {
                dependents.extend(self.nodes_below(id)?);
            }
            if old.project != project.map(|project| project.to_string()) {
                dependents.extend(self.source.children(Some(id))?);
            }
            if old.workflow != entry.node.workflow.map(|flow| flow.to_string()) {
                dependents.extend(node_ids(
                    self.tx,
                    "SELECT id FROM nodes WHERE project_id = ?1",
                    &id_text,
                )?);
            }
        }
        Ok(dependents)
    }

    /// Makes the `position` column of every sibling group that was touched equal to the
    /// document's order, from the first position that can have shifted.
    fn fix_positions(&mut self) -> Result<(), IndexError> {
        let mut select = self.tx.prepare_cached(
            "SELECT id, position FROM nodes WHERE parent_id IS ?1 AND position >= ?2",
        )?;
        let mut update = self
            .tx
            .prepare_cached("UPDATE nodes SET position = ?1 WHERE id = ?2")?;
        for (parent, siblings) in &self.siblings {
            if siblings.from >= siblings.order.len() {
                continue;
            }
            let rows: HashMap<String, i64> = select
                .query_map(
                    params![
                        parent.map(|parent| parent.to_string()),
                        sql_int(siblings.from)
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?
                .collect::<Result<_, _>>()?;
            for (position, child) in siblings.order.iter().enumerate().skip(siblings.from) {
                let child = child.to_string();
                let wanted = sql_int(position);
                if rows.get(&child).is_some_and(|held| *held != wanted) {
                    update.execute(params![wanted, child])?;
                }
            }
        }
        Ok(())
    }
}

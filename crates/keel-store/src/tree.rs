//! Nodes and the hierarchy.
//!
//! Every node is a node of the document's movable tree, and its fields are that tree node's
//! metadata map. The tree holds the parent links and the order among siblings: Loro resolves
//! concurrent moves (a move that would close a cycle becomes ineffective on every replica) and
//! gives siblings a fractional index, so concurrent inserts into one gap land in the same order
//! everywhere. A node's `rank` field is a separate order, for flat views and board columns.
//!
//! Nodes are never removed from the tree. A deleted node keeps its place and carries
//! `deleted_at` and `deleted_by` (ADR-0003: Loro's own delete would hide the node's whole
//! subtree, including children created concurrently). Deleting a node also marks the
//! descendants it has at that moment: each gets `deleted_with`, the ID of the node whose
//! deletion marked it. A node is deleted when it has a tombstone of its own or a mark; the two
//! are separate keys, so a node that was deleted on its own while an ancestor's deletion marked
//! it is restored by neither alone. The tombstone [`WorkspaceDoc::get_node`] returns is the
//! node's own, or else one built from the marking node's (`cascaded_from` names it).
//!
//! The metadata map of a node:
//!
//! | Key | Value |
//! |---|---|
//! | `id`, `kind`, `title`, `key`, `rank` | text |
//! | `status_id`, `workflow_id`, `priority`, `start_date`, `due_date` | text, absent when unset |
//! | `next_item_number` | integer, projects only |
//! | `field_ids` | list of field IDs, the project's enabled fields in display order |
//! | `assignee_ids`, `key_aliases` | map from member to `true`, merged as sets |
//! | `fields` | map from field ID to the stored value `{"type", "value"}`, one entry per field |
//! | `attachments` | list of `{sha256, file_name, size, media_type, added_by, added_at}`, read as one entry per `sha256` |
//! | `created_at/by`, `updated_at/by`, `deleted_at/by` | audit and tombstone |
//! | `deleted_with` | node ID of the ancestor whose deletion marked this node, absent when none |
//! | `description` | a text container holding Markdown (see [`text`](crate::text)) |

use std::collections::{BTreeMap, HashMap, HashSet};

use keel_domain::{
    AttachmentRef, Node, NodeId, NodeKey, Priority, Rank, Sha256Hex, Tombstone, TreeView,
    would_create_cycle,
};
use loro::{LoroValue, TreeID};

use crate::codec::{Reader, Result, Writer, enum_name};
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

/// Where a node goes among its new siblings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    First,
    Last,
    /// Right before this sibling.
    Before(NodeId),
    /// Right after this sibling.
    After(NodeId),
}

/// A node's fields as the values the document stores, built before anything is written so that
/// a node that cannot be stored changes nothing.
struct NodeRow {
    scalars: Vec<(&'static str, Option<LoroValue>)>,
    field_ids: Option<LoroValue>,
    assignees: std::collections::BTreeSet<String>,
    aliases: std::collections::BTreeSet<String>,
    custom: BTreeMap<String, LoroValue>,
    attachments: Vec<LoroValue>,
}

fn text(value: &impl ToString) -> LoroValue {
    LoroValue::from(value.to_string())
}

fn json_to_loro(value: &serde_json::Value) -> std::result::Result<LoroValue, String> {
    Ok(match value {
        serde_json::Value::Null => LoroValue::Null,
        serde_json::Value::Bool(flag) => LoroValue::from(*flag),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(whole) => LoroValue::from(whole),
            None if number.is_u64() => {
                return Err(format!("{number} does not fit a 64-bit signed integer"));
            }
            None => LoroValue::from(number.as_f64().ok_or("a number that is not finite")?),
        },
        serde_json::Value::String(string) => LoroValue::from(string.as_str()),
        serde_json::Value::Array(items) => LoroValue::from(
            items
                .iter()
                .map(json_to_loro)
                .collect::<std::result::Result<Vec<_>, _>>()?,
        ),
        serde_json::Value::Object(entries) => LoroValue::from(
            entries
                .iter()
                .map(|(key, entry)| Ok((key.clone(), json_to_loro(entry)?)))
                .collect::<std::result::Result<std::collections::HashMap<_, _>, String>>()?,
        ),
    })
}

pub(crate) fn loro_to_json(value: &LoroValue) -> std::result::Result<serde_json::Value, String> {
    Ok(match value {
        LoroValue::Null => serde_json::Value::Null,
        LoroValue::Bool(flag) => serde_json::Value::Bool(*flag),
        LoroValue::I64(number) => serde_json::Value::from(*number),
        LoroValue::Double(number) => serde_json::Number::from_f64(*number)
            .map(serde_json::Value::Number)
            .ok_or("a number that is not finite")?,
        LoroValue::String(string) => serde_json::Value::String(string.to_string()),
        LoroValue::List(items) => serde_json::Value::Array(
            items
                .iter()
                .map(loro_to_json)
                .collect::<std::result::Result<Vec<_>, _>>()?,
        ),
        LoroValue::Map(entries) => {
            let sorted: BTreeMap<&String, &LoroValue> = entries.iter().collect();
            let mut object = serde_json::Map::new();
            for (key, entry) in sorted {
                object.insert(key.clone(), loro_to_json(entry)?);
            }
            serde_json::Value::Object(object)
        }
        LoroValue::Binary(_) | LoroValue::Container(_) => {
            return Err("a value that is not plain data".to_owned());
        }
    })
}

fn attachment_value(attachment: &AttachmentRef) -> LoroValue {
    LoroValue::from(std::collections::HashMap::from([
        (
            "sha256".to_owned(),
            LoroValue::from(attachment.sha256.as_str()),
        ),
        (
            "file_name".to_owned(),
            LoroValue::from(attachment.file_name.as_str()),
        ),
        (
            "size".to_owned(),
            LoroValue::from(i64::try_from(attachment.size).unwrap_or(i64::MAX)),
        ),
        (
            "media_type".to_owned(),
            LoroValue::from(attachment.media_type.as_str()),
        ),
        (
            "added_by".to_owned(),
            LoroValue::from(attachment.added_by.to_string()),
        ),
        (
            "added_at".to_owned(),
            LoroValue::from(attachment.added_at.as_millis()),
        ),
    ]))
}

fn encode(node: &Node) -> Result<NodeRow> {
    let id = node.id;
    let malformed =
        |what: &str, reason: String| StoreError::malformed("node", id, format!("{what}: {reason}"));
    let mut custom = BTreeMap::new();
    for (field, value) in &node.field_values {
        let stored = json_to_loro(value).map_err(|reason| malformed("fields", reason))?;
        custom.insert(field.to_string(), stored);
    }
    if node
        .attachments
        .iter()
        .any(|a| i64::try_from(a.size).is_err())
    {
        return Err(malformed(
            "attachments",
            "a size does not fit a 64-bit signed integer".to_owned(),
        ));
    }
    let scalars = vec![
        ("id", Some(text(&node.id))),
        ("kind", Some(text(&enum_name(&node.kind)))),
        ("title", Some(text(&node.title))),
        ("key", Some(text(&node.key))),
        ("rank", Some(text(&node.rank))),
        ("status_id", node.status.as_ref().map(text)),
        ("workflow_id", node.workflow.as_ref().map(text)),
        (
            "next_item_number",
            node.next_item_number.map(|n| LoroValue::from(i64::from(n))),
        ),
        (
            "priority",
            node.priority.map(|p| LoroValue::from(enum_name(&p))),
        ),
        ("start_date", node.start_date.as_ref().map(text)),
        ("due_date", node.due_date.as_ref().map(text)),
    ];
    let field_ids = (!node.enabled_fields.is_empty()).then(|| {
        LoroValue::from(
            node.enabled_fields
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
    });
    Ok(NodeRow {
        scalars,
        field_ids,
        assignees: node.assignees.iter().map(ToString::to_string).collect(),
        aliases: node.key_aliases.iter().map(ToString::to_string).collect(),
        custom,
        attachments: node.attachments.iter().map(attachment_value).collect(),
    })
}

fn read_attachment(reader: &Reader, index: usize, value: &LoroValue) -> Result<AttachmentRef> {
    let LoroValue::Map(entries) = value else {
        return Err(reader.bad("attachments", format!("entry {index} is not a map")));
    };
    let get = |key: &str| entries.get(key);
    let text = |key: &str| match get(key) {
        Some(LoroValue::String(text)) => Ok(text.to_string()),
        _ => Err(reader.bad("attachments", format!("entry {index} has no text {key}"))),
    };
    let number = |key: &str| match get(key) {
        Some(LoroValue::I64(number)) => Ok(*number),
        _ => Err(reader.bad("attachments", format!("entry {index} has no integer {key}"))),
    };
    let size = u64::try_from(number("size")?)
        .map_err(|_| reader.bad("attachments", format!("entry {index} has a negative size")))?;
    let added_by = text("added_by")?
        .parse()
        .map_err(|err| reader.bad("attachments", err))?;
    AttachmentRef::new(
        &text("sha256")?,
        text("file_name")?,
        size,
        text("media_type")?,
        added_by,
        keel_domain::Timestamp::from_millis(number("added_at")?),
    )
    .map_err(|err| reader.bad("attachments", err))
}

impl WorkspaceDoc {
    fn tree_id(&self, node: NodeId) -> Result<TreeID> {
        self.by_id
            .get(&node)
            .copied()
            .ok_or(StoreError::UnknownNode(node))
    }

    /// The index at which a node goes among the children of `parent` for `position`, counted
    /// without `moving` (the node being moved, still among them when it stays under `parent`).
    fn index_for(
        &self,
        parent: Option<TreeID>,
        moving: Option<TreeID>,
        position: Position,
    ) -> Result<usize> {
        let siblings: Vec<TreeID> = self
            .tree
            .children(Self::parent_param(parent))
            .unwrap_or_default()
            .into_iter()
            .filter(|sibling| Some(*sibling) != moving)
            .collect();
        let anchor = |anchor: NodeId| {
            let bad = StoreError::BadAnchor { anchor };
            let tree_id = self
                .by_id
                .get(&anchor)
                .ok_or(StoreError::UnknownNode(anchor))?;
            siblings
                .iter()
                .position(|sibling| sibling == tree_id)
                .ok_or(bad)
        };
        match position {
            Position::First => Ok(0),
            Position::Last => Ok(siblings.len()),
            Position::Before(sibling) => anchor(sibling),
            Position::After(sibling) => anchor(sibling).map(|index| index + 1),
        }
    }

    /// Adds `node` to the tree under `parent` (a root when `None`) at `position`, with its
    /// fields. The node's description starts empty. A node written with a tombstone is stored as
    /// deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::NodeExists`] when the ID is taken, [`StoreError::UnknownNode`] for a missing
    /// parent or anchor, [`StoreError::BadAnchor`], [`StoreError::Malformed`] when a field value
    /// cannot be stored. Nothing is written when it fails for any of these reasons.
    pub fn create_node(
        &mut self,
        node: &Node,
        parent: Option<NodeId>,
        position: Position,
    ) -> Result<()> {
        if self.by_id.contains_key(&node.id) {
            return Err(StoreError::NodeExists(node.id));
        }
        let parent_tree = parent.map(|parent| self.tree_id(parent)).transpose()?;
        let index = self.index_for(parent_tree, None, position)?;
        let row = encode(node)?;
        let created = self
            .tree
            .create_at(Self::parent_param(parent_tree), index)
            .map_err(StoreError::crdt)?;
        let meta = self.tree.get_meta(created).map_err(StoreError::crdt)?;
        write_row(&meta, node, &row)?;
        Writer::new(&meta).tombstone(node.tombstone.as_ref())?;
        self.by_id.insert(node.id, created);
        self.by_tree.insert(created, node.id);
        Ok(())
    }

    /// The children of `parent` (the roots when `None`) in their resolved order, deleted ones
    /// included.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when `parent` does not exist.
    pub fn children(&self, parent: Option<NodeId>) -> Result<Vec<NodeId>> {
        let parent_tree = parent.map(|parent| self.tree_id(parent)).transpose()?;
        Ok(self
            .tree
            .children(Self::parent_param(parent_tree))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|child| self.by_tree.get(&child).copied())
            .collect())
    }

    /// Whether `node` already sits under `parent` (a root when `None`) at `position`, so that
    /// [`move_node`](Self::move_node) with the same arguments would change nothing.
    ///
    /// # Errors
    ///
    /// The errors of [`move_node`](Self::move_node) for a missing node, parent or anchor and for
    /// a bad anchor.
    pub fn is_placed(
        &self,
        node: NodeId,
        parent: Option<NodeId>,
        position: Position,
    ) -> Result<bool> {
        let tree_id = self.tree_id(node)?;
        let parent_tree = parent.map(|parent| self.tree_id(parent)).transpose()?;
        let index = self.index_for(parent_tree, Some(tree_id), position)?;
        if self.parent(node) != parent {
            return Ok(false);
        }
        let siblings = self
            .tree
            .children(Self::parent_param(parent_tree))
            .unwrap_or_default();
        Ok(siblings.iter().position(|sibling| *sibling == tree_id) == Some(index))
    }

    /// The node with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a node.
    pub fn get_node(&self, id: NodeId) -> Result<Option<Node>> {
        let Some(tree_id) = self.by_id.get(&id).copied() else {
            return Ok(None);
        };
        self.read_node(tree_id).map(Some)
    }

    pub(crate) fn read_node(&self, tree_id: TreeID) -> Result<Node> {
        let describe = format!("{}@{}", tree_id.peer, tree_id.counter);
        let meta = self
            .tree
            .get_meta(tree_id)
            .map_err(|err| StoreError::malformed("node", &describe, err))?;
        let row = Reader::new(meta, "node", &describe);
        let id: NodeId = row.parse("id")?;
        let row = row.with_id(id);
        let custom = match row.child_map("fields")? {
            Some(map) => {
                let mut values = BTreeMap::new();
                for key in map.keys() {
                    let value = match map.get(&key) {
                        Some(loro::ValueOrContainer::Value(value)) => loro_to_json(&value)
                            .map_err(|reason| row.bad("fields", format!("{key}: {reason}")))?,
                        _ => return Err(row.bad("fields", format!("{key} is not a value"))),
                    };
                    let field = key
                        .parse()
                        .map_err(|err| row.bad("fields", format!("{key}: {err}")))?;
                    values.insert(field, value);
                }
                values
            }
            None => BTreeMap::new(),
        };
        let attachments = match row.child_list("attachments")? {
            Some(list) => {
                let mut found = read_attachments(&row, &list)?;
                let stands: HashSet<usize> = standing(&found).into_values().collect();
                let mut index = 0;
                found.retain(|_| {
                    index += 1;
                    stands.contains(&(index - 1))
                });
                found
            }
            None => Vec::new(),
        };
        let enabled_fields = match row.value("field_ids") {
            None | Some(LoroValue::Null) => Vec::new(),
            Some(LoroValue::List(ids)) => ids
                .iter()
                .map(|entry| match entry {
                    LoroValue::String(text) => text
                        .parse()
                        .map_err(|err| row.bad("field_ids", format!("{err}"))),
                    _ => Err(row.bad("field_ids", "an entry is not text")),
                })
                .collect::<Result<Vec<_>>>()?,
            Some(_) => return Err(row.bad("field_ids", "not a list")),
        };
        let next_item_number = row
            .opt_i64("next_item_number")?
            .map(|n| u32::try_from(n).map_err(|_| row.bad("next_item_number", "out of range")))
            .transpose()?;
        let key: NodeKey = row.parse("key")?;
        let parse_members =
            |name: &str| -> Result<Vec<String>> { Ok(row.members(name)?.into_iter().collect()) };
        let mut key_aliases = Vec::new();
        for alias in parse_members("key_aliases")? {
            key_aliases.push(alias.parse().map_err(|err| row.bad("key_aliases", err))?);
        }
        let mut assignees = std::collections::BTreeSet::new();
        for person in parse_members("assignee_ids")? {
            assignees.insert(person.parse().map_err(|err| row.bad("assignee_ids", err))?);
        }
        Ok(Node {
            id,
            kind: row.named("kind")?,
            title: row.str("title")?,
            key,
            key_aliases,
            status: row.opt_parse("status_id")?,
            workflow: row.opt_parse("workflow_id")?,
            enabled_fields,
            next_item_number,
            assignees,
            start_date: row.opt_parse("start_date")?,
            due_date: row.opt_parse("due_date")?,
            priority: row.opt_named::<Priority>("priority")?,
            rank: row.parse::<Rank>("rank")?,
            field_values: custom,
            attachments,
            audit: row.audit()?,
            tombstone: self.tombstone_of(&row)?,
        })
    }

    /// The tombstone a node row stands for: its own, or else the one its mark stands for. A mark
    /// names the node whose deletion made it; that node's tombstone gives the time and the
    /// person, and a mark whose node has none (it was restored without clearing the mark) reads
    /// as a deletion at time 0 by the system person.
    fn tombstone_of(&self, row: &Reader) -> Result<Option<Tombstone>> {
        if let Some(own) = row.tombstone()? {
            return Ok(Some(own));
        }
        let Some(root) = row.opt_parse::<NodeId>("deleted_with")? else {
            return Ok(None);
        };
        let marking = match self.by_id.get(&root) {
            Some(tree_id) => {
                let meta = self.tree.get_meta(*tree_id).map_err(StoreError::crdt)?;
                Reader::new(meta, "node", root).tombstone()?
            }
            None => None,
        };
        Ok(Some(Tombstone::cascaded(
            marking.map_or(keel_domain::Timestamp::from_millis(0), |t| t.deleted_at),
            marking.map_or(keel_domain::SYSTEM_PERSON, |t| t.deleted_by),
            root,
        )))
    }

    /// The node whose deletion marked `node`, when one did. This is the stored mark, which a
    /// node with a tombstone of its own can hold as well.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist, [`StoreError::Malformed`] when
    /// the mark is not an ID.
    pub fn mark_of(&self, node: NodeId) -> Result<Option<NodeId>> {
        let tree_id = self.tree_id(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        Reader::new(meta, "node", node).opt_parse("deleted_with")
    }

    /// Marks `node` as deleted by the deletion of its ancestor `root`. The node's own tombstone
    /// is not touched.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist.
    pub fn set_mark(&mut self, node: NodeId, root: NodeId) -> Result<()> {
        let tree_id = self.tree_id(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        Writer::new(&meta).set("deleted_with", root.to_string())
    }

    /// Removes the mark of `node`; writes nothing when it has none. The node's own tombstone
    /// is not touched.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist.
    pub fn clear_mark(&mut self, node: NodeId) -> Result<()> {
        let tree_id = self.tree_id(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        Writer::new(&meta).clear("deleted_with")
    }

    /// Writes the fields of an existing node: every field of `node` except its place in the
    /// tree and its tombstone. A field the document already holds with the same value is left
    /// alone, so concurrent edits to other fields survive; a custom field value the node no
    /// longer lists is not removed.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist, [`StoreError::Malformed`] when a
    /// field value cannot be stored. Nothing is written when it fails for either reason.
    pub fn put_node_fields(&mut self, node: &Node) -> Result<()> {
        let tree_id = self.tree_id(node.id)?;
        let row = encode(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        write_row(&meta, node, &row)
    }

    /// Moves `node` under `parent` (a root when `None`) at `position`.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] for a missing node, parent or anchor,
    /// [`StoreError::WouldCreateCycle`] when `parent` is the node or inside its subtree,
    /// [`StoreError::BadAnchor`]. Nothing is written when it fails.
    pub fn move_node(
        &mut self,
        node: NodeId,
        parent: Option<NodeId>,
        position: Position,
    ) -> Result<()> {
        let tree_id = self.tree_id(node)?;
        let parent_tree = parent.map(|parent| self.tree_id(parent)).transpose()?;
        if let Some(parent) = parent
            && would_create_cycle(self, node, parent)
        {
            return Err(StoreError::WouldCreateCycle { node, parent });
        }
        let index = self.index_for(parent_tree, Some(tree_id), position)?;
        self.tree
            .mov_to(tree_id, Self::parent_param(parent_tree), index)
            .map_err(StoreError::crdt)
    }

    /// Marks a node deleted. The node stays in the tree, under its parent, with its fields and
    /// description.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist.
    pub fn set_tombstone(&mut self, node: NodeId, tombstone: &Tombstone) -> Result<()> {
        let tree_id = self.tree_id(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        Writer::new(&meta).tombstone(Some(tombstone))
    }

    /// Brings a deleted node back: removes its tombstone and leaves everything else as it is,
    /// including its place in the tree. Writes nothing when the node is not deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist.
    pub fn clear_tombstone(&mut self, node: NodeId) -> Result<()> {
        let tree_id = self.tree_id(node)?;
        let meta = self.tree.get_meta(tree_id).map_err(StoreError::crdt)?;
        Writer::new(&meta).tombstone(None)
    }
}

fn write_row(meta: &loro::LoroMap, node: &Node, row: &NodeRow) -> Result<()> {
    let writer = Writer::new(meta);
    for (key, value) in &row.scalars {
        writer.set_opt(key, value.clone())?;
    }
    writer.set_opt("field_ids", row.field_ids.clone())?;
    writer.audit(&node.audit)?;
    writer.set_members("assignee_ids", &row.assignees)?;
    writer.set_members("key_aliases", &row.aliases)?;
    let custom = writer.child_map("fields")?;
    let custom_writer = Writer::new(&custom);
    for (field, value) in &row.custom {
        custom_writer.set(field, value.clone())?;
    }
    write_attachments(meta, node.id, &node.attachments, &row.attachments)
}

/// Every entry of an attachment list, in list order.
fn read_attachments(reader: &Reader, list: &loro::LoroList) -> Result<Vec<AttachmentRef>> {
    (0..list.len())
        .map(|index| match list.get(index) {
            Some(loro::ValueOrContainer::Value(value)) => read_attachment(reader, index, &value),
            _ => Err(reader.bad("attachments", format!("entry {index} is not a value"))),
        })
        .collect()
}

/// Where in `entries` the entry that stands for each content is. Two replicas that attach one
/// content concurrently each add an entry; the one with the earliest `(added_at, added_by)`
/// stands for both, the first in list order among equals.
fn standing(entries: &[AttachmentRef]) -> HashMap<&Sha256Hex, usize> {
    let mut chosen = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let held = chosen.entry(&entry.sha256).or_insert(index);
        let other: &AttachmentRef = &entries[*held];
        if (entry.added_at, entry.added_by) < (other.added_at, other.added_by) {
            *held = index;
        }
    }
    chosen
}

/// Makes the attachment list read as `wanted`, whose stored forms are `values`. Only the
/// entries of a content that is no longer wanted, or wanted with other values, are deleted,
/// and what is missing is appended. An entry that stays is never written again: a list element
/// pushed anew would bring back what another replica removed concurrently.
fn write_attachments(
    meta: &loro::LoroMap,
    node: NodeId,
    wanted: &[AttachmentRef],
    values: &[LoroValue],
) -> Result<()> {
    let list = meta
        .ensure_mergeable_list("attachments")
        .map_err(StoreError::crdt)?;
    let current = read_attachments(&Reader::new(meta.clone(), "node", node), &list)?;
    let stands = standing(&current);
    let by_content: HashMap<&Sha256Hex, &AttachmentRef> =
        wanted.iter().map(|entry| (&entry.sha256, entry)).collect();
    let kept: Vec<bool> = current
        .iter()
        .map(|entry| by_content.get(&entry.sha256) == Some(&&current[stands[&entry.sha256]]))
        .collect();
    for index in (0..current.len()).rev() {
        if !kept[index] {
            list.delete(index, 1).map_err(StoreError::crdt)?;
        }
    }
    let held: HashSet<&Sha256Hex> = current
        .iter()
        .zip(&kept)
        .filter_map(|(entry, kept)| kept.then_some(&entry.sha256))
        .collect();
    for (entry, value) in wanted.iter().zip(values) {
        if !held.contains(&entry.sha256) {
            list.push(value.clone()).map_err(StoreError::crdt)?;
        }
    }
    Ok(())
}

impl TreeView for WorkspaceDoc {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        let tree_id = self.by_id.get(&node)?;
        match self.tree.parent(*tree_id)? {
            loro::TreeParentId::Node(parent) => self.by_tree.get(&parent).copied(),
            _ => None,
        }
    }
}

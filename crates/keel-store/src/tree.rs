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
//! A node whose row is not of this shape is left out of every read, with what hangs below it,
//! and reported by [`WorkspaceDoc::unreadable`]. So is a node no read can place: an item at the
//! top of the tree, a project below another node, and a node more than [`MAX_NODE_LEVEL`] levels
//! below its project. Of several nodes carrying one `id`, which Keel's ID sources cannot
//! produce, the reads answer with the one with the lowest tree ID (peer, then counter) among
//! those of the right shape and kind for their place, and leave the others out in the same way.
//! These rules depend on the document alone, so every replica applies them alike
//! (ARCHITECTURE.md section 4.1).
//!
//! # Enabled fields
//!
//! Which custom fields a project has enabled is decided field by field, so that two replicas
//! that each enable or disable a field keep both changes: `field_states` holds one entry per
//! field, its rank while it is enabled and `false` once it is disabled, and no entry is removed.
//! Up to schema version 5 the fields were one list, `field_ids`, which a later write replaced
//! whole. Nothing writes that list here, and it counts only for the fields `field_states` has no
//! entry for: a document keeps the fields it had when it was migrated, and a change a replica of
//! an older version makes to a field nobody has decided since still counts. The enabled fields
//! are read in this order: those only the list names, in list order and each once, then those
//! with a rank, by rank and then field ID. Two replicas that each enable a field give it the
//! same rank, and the ID orders the two alike on every replica.
//!
//! The metadata map of a node:
//!
//! | Key | Value |
//! |---|---|
//! | `id`, `kind`, `title`, `key`, `rank` | text |
//! | `status_id`, `workflow_id`, `priority`, `start_date`, `due_date` | text, absent when unset |
//! | `next_item_number` | integer, projects only |
//! | `field_states` | map from field ID to rank text (enabled) or `false` (disabled), projects only, see above |
//! | `field_ids` | list of field IDs, the enabled fields of schema version 5 and below; read, never written |
//! | `assignee_ids`, `key_aliases` | map from member to `true`, merged as sets |
//! | `fields` | map from field ID to the stored value `{"type", "value"}`, one entry per field |
//! | `attachments` | list of `{sha256, file_name, size, media_type, added_by, added_at}`, read as one entry per `sha256` |
//! | `created_at/by`, `updated_at/by`, `deleted_at/by` | audit and tombstone |
//! | `deleted_with` | node ID of the ancestor whose deletion marked this node, absent when none |
//! | `description` | a text container holding Markdown (see [`text`](crate::text)) |

use std::collections::{BTreeMap, HashMap, HashSet};

use keel_domain::{
    AttachmentRef, FieldId, MAX_HISTORY_VALUE_DEPTH, Node, NodeId, NodeKey, NodeKind, Priority,
    Rank, Sha256Hex, Tombstone, TreeView, would_create_cycle,
};
use loro::{Container, LoroValue, TreeID, TreeParentId, ValueOrContainer};

use crate::codec::{Reader, Result, Writer, enum_name};
use crate::doc::WorkspaceDoc;
use crate::entities::UnreadableRow;
use crate::error::StoreError;

/// The key of the map in a project's node that says which fields are enabled.
pub(crate) const FIELD_STATES: &str = "field_states";

/// The most levels a node that is read lies below its project. Keel writes three (an epic, its
/// task and that task's subtask); the rest is room for a newer client.
pub const MAX_NODE_LEVEL: usize = 64;

/// The nodes the reads answer with, and the ones they leave out.
pub(crate) struct Readable {
    /// The tree node of every node that is read.
    pub(crate) by_id: HashMap<NodeId, TreeID>,
    /// The nodes that are left out although the node above them is read, in outline order.
    pub(crate) skipped: Vec<UnreadableRow>,
}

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
    assignees: std::collections::BTreeSet<String>,
    aliases: std::collections::BTreeSet<String>,
    custom: BTreeMap<String, LoroValue>,
    attachments: Vec<LoroValue>,
}

fn text(value: &impl ToString) -> LoroValue {
    LoroValue::from(value.to_string())
}

/// The reason a value is neither stored nor read for how deep it nests.
fn nested_too_deep() -> String {
    format!("a value nested deeper than {MAX_HISTORY_VALUE_DEPTH} levels")
}

/// `value`, `depth` levels down (a field's value is one), as the document stores it. Past
/// [`MAX_HISTORY_VALUE_DEPTH`] levels it is refused, because [`loro_to_json`] would not read it.
fn json_to_loro(value: &serde_json::Value, depth: usize) -> std::result::Result<LoroValue, String> {
    if depth > MAX_HISTORY_VALUE_DEPTH {
        return Err(nested_too_deep());
    }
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
                .map(|item| json_to_loro(item, depth + 1))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        ),
        serde_json::Value::Object(entries) => LoroValue::from(
            entries
                .iter()
                .map(|(key, entry)| Ok((key.clone(), json_to_loro(entry, depth + 1)?)))
                .collect::<std::result::Result<std::collections::HashMap<_, _>, String>>()?,
        ),
    })
}

/// `value` as JSON, for a value nested no deeper than [`MAX_HISTORY_VALUE_DEPTH`] levels (the
/// value itself is one), so that the conversion recurses a bounded number of times.
pub(crate) fn loro_to_json(value: &LoroValue) -> std::result::Result<serde_json::Value, String> {
    bounded_json(value, 1)
}

fn bounded_json(value: &LoroValue, depth: usize) -> std::result::Result<serde_json::Value, String> {
    if depth > MAX_HISTORY_VALUE_DEPTH {
        return Err(nested_too_deep());
    }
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
                .map(|item| bounded_json(item, depth + 1))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        ),
        LoroValue::Map(entries) => {
            let sorted: BTreeMap<&String, &LoroValue> = entries.iter().collect();
            let mut object = serde_json::Map::new();
            for (key, entry) in sorted {
                object.insert(key.clone(), bounded_json(entry, depth + 1)?);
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
        let stored = json_to_loro(value, 1).map_err(|reason| malformed("fields", reason))?;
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
    Ok(NodeRow {
        scalars,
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
    pub(crate) fn readable(&self) -> &Readable {
        self.readable.get_or_init(|| self.scan_nodes())
    }

    /// The tree node the reads answer `node` with.
    pub(crate) fn lookup(&self, node: NodeId) -> Option<TreeID> {
        self.readable().by_id.get(&node).copied()
    }

    pub(crate) fn tree_id(&self, node: NodeId) -> Result<TreeID> {
        self.lookup(node).ok_or(StoreError::UnknownNode(node))
    }

    /// The ID of `tree_id`, when the reads answer that ID with this tree node.
    fn visible(&self, tree_id: TreeID) -> Option<NodeId> {
        self.by_tree
            .get(&tree_id)
            .copied()
            .filter(|node| self.lookup(*node) == Some(tree_id))
    }

    /// The children of `parent` that are read, in their resolved order.
    pub(crate) fn visible_children(&self, parent: TreeParentId) -> Vec<TreeID> {
        self.tree
            .children(parent)
            .unwrap_or_default()
            .into_iter()
            .filter(|child| self.visible(*child).is_some())
            .collect()
    }

    /// Reads every row once to tell which nodes the reads answer with.
    fn scan_nodes(&self) -> Readable {
        let rows: HashMap<TreeID, Result<NodeId>> = self
            .tree
            .get_nodes(false)
            .into_iter()
            .map(|node| {
                let at_top = node.parent == TreeParentId::Root;
                let read = self.parse_node(node.id).and_then(|(read, _)| {
                    if at_top == (read.kind == NodeKind::Project) {
                        return Ok(read.id);
                    }
                    let place = if at_top {
                        "an item that is under no project"
                    } else {
                        "a project below another node"
                    };
                    Err(StoreError::malformed("node", read.id, place))
                });
                (node.id, read)
            })
            .collect();
        let mut first: HashMap<NodeId, TreeID> = HashMap::new();
        for (tree_id, read) in &rows {
            if let Ok(id) = read {
                let held = first.entry(*id).or_insert(*tree_id);
                if (tree_id.peer, tree_id.counter) < (held.peer, held.counter) {
                    *held = *tree_id;
                }
            }
        }
        let mut found = Readable {
            by_id: HashMap::new(),
            skipped: Vec::new(),
        };
        // Pre-order, with an explicit stack: a node left out is not descended into.
        let children = |parent, level: usize| {
            let below = self.tree.children(parent).unwrap_or_default();
            below.into_iter().rev().map(move |child| (child, level))
        };
        let mut stack: Vec<(TreeID, usize)> = children(TreeParentId::Root, 0).collect();
        while let Some((tree_id, level)) = stack.pop() {
            let (id, reason) = match rows.get(&tree_id) {
                Some(Ok(id)) if level > MAX_NODE_LEVEL => (
                    id.to_string(),
                    format!("it lies more than {MAX_NODE_LEVEL} levels below its project"),
                ),
                Some(Ok(id)) if first.get(id) == Some(&tree_id) => {
                    found.by_id.insert(*id, tree_id);
                    stack.extend(children(TreeParentId::Node(tree_id), level + 1));
                    continue;
                }
                Some(Ok(id)) => (
                    id.to_string(),
                    "another node with this ID comes first in tree order".to_owned(),
                ),
                Some(Err(err)) => {
                    let id = self.by_tree.get(&tree_id).map_or_else(
                        || format!("{}@{}", tree_id.peer, tree_id.counter),
                        ToString::to_string,
                    );
                    (id, err.to_string())
                }
                None => continue,
            };
            found.skipped.push(UnreadableRow {
                entity: "node",
                id,
                reason,
            });
        }
        found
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
            let tree_id = self.tree_id(anchor)?;
            siblings
                .iter()
                .position(|sibling| *sibling == tree_id)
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
        if self.lookup(node.id).is_some() {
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
        self.by_tree.insert(created, node.id);
        if let Some(readable) = self.readable.get_mut() {
            readable.by_id.insert(node.id, created);
        }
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
            .filter_map(|child| self.visible(child))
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

    /// The node with this ID, live or deleted, or `None` when the reads answer none with it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the row has stopped being a node since the load or import
    /// that found it one.
    pub fn get_node(&self, id: NodeId) -> Result<Option<Node>> {
        let Some(tree_id) = self.lookup(id) else {
            return Ok(None);
        };
        self.read_node(tree_id).map(Some)
    }

    pub(crate) fn read_node(&self, tree_id: TreeID) -> Result<Node> {
        let (mut node, marked_by) = self.parse_node(tree_id)?;
        if node.tombstone.is_none() {
            node.tombstone = marked_by.map(|root| self.marked(root));
        }
        Ok(node)
    }

    /// The node a tree node's row holds, with its own tombstone only, and the node whose
    /// deletion marked it. It reads that row and nothing else.
    fn parse_node(&self, tree_id: TreeID) -> Result<(Node, Option<NodeId>)> {
        let describe = format!("{}@{}", tree_id.peer, tree_id.counter);
        let meta = self
            .tree
            .get_meta(tree_id)
            .map_err(|err| StoreError::malformed("node", &describe, err))?;
        let description = meta.get("description");
        let row = Reader::new(meta, "node", &describe);
        let id: NodeId = row.parse("id")?;
        let row = row.with_id(id);
        if !matches!(
            description,
            None | Some(ValueOrContainer::Container(Container::Text(_)))
        ) {
            return Err(row.bad("description", "not a text container"));
        }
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
        let enabled_fields = read_enabled_fields(&row)?
            .into_iter()
            .map(|(_, field)| field)
            .collect();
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
        let marked_by = row.opt_parse("deleted_with")?;
        let node = Node {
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
            tombstone: row.tombstone()?,
        };
        Ok((node, marked_by))
    }

    /// The tombstone a mark stands for. A mark names the node whose deletion made it; that
    /// node's tombstone gives the time and the person, and a mark whose node has none (it was
    /// restored without clearing the mark) or is not read reads as a deletion at time 0 by the
    /// system person.
    fn marked(&self, root: NodeId) -> Tombstone {
        let marking = self.lookup(root).and_then(|tree_id| {
            let meta = self.tree.get_meta(tree_id).ok()?;
            Reader::new(meta, "node", root).tombstone().ok()?
        });
        Tombstone::cascaded(
            marking.map_or(keel_domain::Timestamp::from_millis(0), |t| t.deleted_at),
            marking.map_or(keel_domain::SYSTEM_PERSON, |t| t.deleted_by),
            root,
        )
    }

    /// The node whose deletion marked `node`, when one did. This is the stored mark, which a
    /// node with a tombstone of its own can hold as well.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist or is not read, which is so for
    /// one whose mark is not an ID.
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
    write_enabled_fields(meta, node.id, &node.enabled_fields)?;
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

/// Where an enabled field stands in display order: the variants and their fields are in the
/// order they compare in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum FieldPlace {
    /// Named by `field_ids` only, at this index of it.
    Listed(usize),
    /// Given a rank by `field_states`.
    Ranked(Rank, FieldId),
}

/// The enabled fields of a node row with their places, in display order (see "Enabled fields"
/// in the module docs).
fn read_enabled_fields(row: &Reader) -> Result<Vec<(FieldPlace, FieldId)>> {
    let listed: Vec<FieldId> = match row.value("field_ids", "not a list")? {
        None | Some(LoroValue::Null) => Vec::new(),
        Some(LoroValue::List(ids)) => ids
            .iter()
            .map(|entry| match entry {
                LoroValue::String(text) => text
                    .parse()
                    .map_err(|err| row.bad("field_ids", format!("{err}"))),
                _ => Err(row.bad("field_ids", "an entry is not text")),
            })
            .collect::<Result<_>>()?,
        Some(_) => return Err(row.bad("field_ids", "not a list")),
    };
    let mut states: HashMap<FieldId, Option<Rank>> = HashMap::new();
    if let Some(map) = row.child_map(FIELD_STATES)? {
        for key in map.keys() {
            let bad = |reason: String| row.bad(FIELD_STATES, format!("{key}: {reason}"));
            let field: FieldId = key.parse().map_err(|err| bad(format!("{err}")))?;
            // Two spellings of one ID would be two entries for one field.
            if field.to_string() != *key {
                return Err(bad("not a field ID in canonical form".to_owned()));
            }
            let rank = match map.get(&key) {
                Some(ValueOrContainer::Value(LoroValue::String(text))) => {
                    Some(text.parse::<Rank>().map_err(|err| bad(err.to_string()))?)
                }
                Some(ValueOrContainer::Value(LoroValue::Bool(false))) => None,
                _ => return Err(bad("neither a rank nor false".to_owned())),
            };
            states.insert(field, rank);
        }
    }
    let mut seen = HashSet::new();
    let mut enabled: Vec<(FieldPlace, FieldId)> = listed
        .into_iter()
        .enumerate()
        .filter(|(_, field)| !states.contains_key(field) && seen.insert(*field))
        .map(|(at, field)| (FieldPlace::Listed(at), field))
        .collect();
    enabled.extend(
        states
            .into_iter()
            .filter_map(|(field, rank)| rank.map(|rank| (FieldPlace::Ranked(rank, field), field))),
    );
    enabled.sort();
    Ok(enabled)
}

/// Makes the enabled fields of a node read as `wanted`, a field named twice counting once. Only
/// the entry of a field whose state or place has to change is written, so what another replica
/// decides about another field holds.
fn write_enabled_fields(meta: &loro::LoroMap, node: NodeId, wanted: &[FieldId]) -> Result<()> {
    let held = read_enabled_fields(&Reader::new(meta.clone(), "node", node))?;
    let mut rest: BTreeMap<FieldId, FieldPlace> = held
        .into_iter()
        .map(|(place, field)| (field, place))
        .collect();
    let mut entries: Vec<(FieldId, LoroValue)> = Vec::new();
    let mut seen = HashSet::new();
    let mut last: Option<FieldPlace> = None;
    // A field stays as it is while it stands behind every field wanted before it; from the first
    // one that does not, each gets a rank behind the one before.
    let mut keeping = true;
    for &field in wanted {
        if !seen.insert(field) {
            continue;
        }
        let place = rest.remove(&field);
        keeping = keeping
            && place
                .as_ref()
                .is_some_and(|place| last.as_ref().is_none_or(|last| place > last));
        last = if keeping {
            place
        } else {
            let rank = match &last {
                Some(FieldPlace::Ranked(rank, _)) => Rank::after(rank),
                _ => Rank::first(),
            };
            entries.push((field, LoroValue::from(rank.as_str())));
            Some(FieldPlace::Ranked(rank, field))
        };
    }
    entries.extend(
        rest.into_keys()
            .map(|field| (field, LoroValue::from(false))),
    );
    if entries.is_empty() {
        return Ok(());
    }
    let states = Writer::new(meta).child_map(FIELD_STATES)?;
    let states = Writer::new(&states);
    for (field, value) in entries {
        states.set(&field.to_string(), value)?;
    }
    Ok(())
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
        match self.tree.parent(self.lookup(node)?)? {
            TreeParentId::Node(parent) => self.visible(parent),
            _ => None,
        }
    }
}

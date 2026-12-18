//! Merge normalization, the pure part: which domain rules a merged document breaks, how each
//! state is handled, and the repairs that fix the ones that are repaired (ARCHITECTURE.md
//! section 4.1).
//!
//! The CRDT converges, but the converged document can hold states the commands refuse to write.
//! [`analyze`] reads a [`Snapshot`] of the document and returns every such state as a
//! [`Violation`], each with a [`Handling`]:
//!
//! * **Repaired**: a duplicate display key, an item counter that is not past the numbers its
//!   project's items hold, equal ranks within a project, and an item key under another prefix
//!   than its project holds. [`Analysis::repairs`] holds the writes that fix the first three;
//!   the keys under a stale prefix are found by [`stale_key_prefixes`], which the core rewrites
//!   before it makes the analysis, because the analysis numbers past the keys under the project's
//!   prefix.
//! * **Tolerated**: the state is left in the document and has a read-time interpretation: a
//!   deleted status, a status of another workflow, an item under a deleted parent, a misplaced
//!   node, a project prefix or a status or field name used twice, a workflow without a live
//!   `todo` or `done` status, an item without a value for a required field, a value of a field's
//!   former type, a deletion mark whose node is not above the marked one any more and
//!   dependencies that form a cycle.
//!   [`markers`] lists the ones a client shows with a marker.
//! * **Unhandled**: a state no Keel command produces on any number of replicas (a node outside
//!   every project, a project without a usable workflow, ...). It is reported and left alone;
//!   it is tracked as a separate problem.
//!
//! # Determinism
//!
//! The analysis is a pure function of the snapshot: no clock, no random ID, no dependence on
//! the order of the lists it is given or on which replica runs it. Two replicas that hold the
//! same changes compute the same violations and the same repairs, so two replicas that both
//! repair write the same values and their repairs merge to what one repair writes.
//!
//! * A duplicate key is settled by `(created_at, id)`: the earliest item keeps the key, every
//!   other item of the group is renumbered, in that order, with the project's next free numbers
//!   (past the counter, every number of a key and every number of an alias the project's items
//!   hold), and the counter moves past them. The old key goes to the item's aliases.
//! * Equal ranks are settled by node ID: of the items that share a rank the highest ID keeps
//!   it, and the others get ranks strictly between the next smaller rank the project has
//!   (before it when none is smaller) and it, in ID order. That is the order every read already
//!   gives them (rank, then ID), so no item changes place, only the items that had to change
//!   are written, and the highest rank of a project, which `CreateItem` builds on, never
//!   changes.
//!
//! A repair does not touch an item's `updated_at` and `updated_by`: it is not an edit by anyone.
//! The commit it is made in names the system as the author.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;

use serde::{Deserialize, Serialize};

use crate::dependency::{Dependency, cycle_members};
use crate::fields::{Completeness, FieldDef, FieldRead, completeness, read_value};
use crate::hierarchy::{PlaceView, Placement, TreeView, allowed_parent, placement};
use crate::ids::{DependencyId, FieldId, NodeId, StatusId, WorkflowId};
use crate::keys::{ItemKey, NodeKey, ProjectKey};
use crate::node::{Node, NodeKind};
use crate::rank::Rank;
use crate::read::NodeEntry;
use crate::workflow::{StatusCategory, Workflow};

/// What normalization does about a [`Violation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handling {
    /// A system-authored command rewrites the document so that the state is gone.
    Repaired,
    /// The document keeps the state and reads it by a defined rule; nothing is written.
    Tolerated,
    /// The state is not one of the merged states the rules cover. It is reported and left as
    /// it is.
    Unhandled,
}

/// A way the document breaks a domain rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Violation {
    /// Several items of a project hold one display key. `items` is in `(created_at, id)` order:
    /// the first keeps the key.
    DuplicateKey {
        project: NodeId,
        key: ItemKey,
        items: Vec<NodeId>,
    },
    /// A project's item counter is not past the numbers its items hold: the next item would
    /// get a key an item has. `next_free` is the first number past all of them.
    CounterBehindKeys {
        project: NodeId,
        counter: u32,
        next_free: u32,
    },
    /// An item's key is under another prefix than the project the item is in holds: the prefix
    /// was changed while another replica created the item under the old one, or two replicas
    /// changed it to two prefixes and the item kept the key of the one that lost. `prefix` is the
    /// project's. A merge is the only way to this state, and normalization rewrites the key
    /// before it makes the analysis (see [`stale_key_prefixes`]).
    StaleKeyPrefix {
        item: NodeId,
        key: ItemKey,
        prefix: ProjectKey,
    },
    /// Several items of a project hold one rank, so a reorder between two of them is refused.
    /// `items` is in ID order: the last keeps the rank.
    TiedRanks {
        project: NodeId,
        rank: Rank,
        items: Vec<NodeId>,
    },
    /// An item's status was deleted from its workflow. It reads as the workflow's first live
    /// status of the same category.
    StatusDeleted { item: NodeId, status: StatusId },
    /// An item's status belongs to another workflow than its project's. It reads as the
    /// project's workflow's first live status of the same category.
    StatusOfOtherWorkflow {
        item: NodeId,
        status: StatusId,
        workflow: WorkflowId,
    },
    /// An item's status is in no workflow. It reads as the first live `todo` status.
    StatusUnknown { item: NodeId, status: StatusId },
    /// A live node's parent is deleted. The node got there when another replica moved or created
    /// it there before it saw the deletion (which marks the descendants it sees), or when a
    /// command restored a marked node on its own while the node above it was still deleted. The
    /// tree keeps it there; every query and command shows it under the nearest live ancestor
    /// (see [`placement`](crate::placement)), whatever the hierarchy allows there: a kind that
    /// does not fit is also reported as [`Violation::Misplaced`]. A node with no live ancestor
    /// (below a deleted project) is shown nowhere.
    UnderDeletedParent { node: NodeId, parent: NodeId },
    /// A live node's kind does not fit the node it is shown under, which is its parent or, when
    /// that is deleted, the nearest live ancestor: the hierarchy rules do not allow it there.
    /// `parent` is the node it is shown under. Nothing moves it.
    Misplaced { node: NodeId, parent: NodeId },
    /// A live project has the key prefix an earlier live project has. `first` is the project
    /// that is not marked.
    DuplicatePrefix {
        project: NodeId,
        prefix: ProjectKey,
        first: NodeId,
    },
    /// A live status has the name (ignoring case and surrounding spaces) of an earlier live
    /// status of its workflow. `first` is the status that is not marked.
    DuplicateStatusName {
        workflow: WorkflowId,
        status: StatusId,
        name: String,
        first: StatusId,
    },
    /// A live workflow has no live status in a required category (`todo` or `done`): two
    /// replicas each took a different one of the last two away, by deleting it or by moving it to
    /// another category. Every command on one replica keeps one. The workflow stays editable: an
    /// edit is refused only when it takes the last live status of a category away, and adding a
    /// status of the category or moving one into it clears the state. Items read as
    /// [`fallback_status_among`](crate::fallback_status_among) says, so with no `todo` status an
    /// item whose status is gone reads with none, and `CreateItem` without a status, which starts
    /// the item in the first live `todo` status, is refused for a project that follows the
    /// workflow.
    WorkflowWithoutCategory {
        workflow: WorkflowId,
        category: StatusCategory,
    },
    /// A live field has the name of an earlier live field. `first` is the field that is not
    /// marked.
    DuplicateFieldName {
        field: FieldId,
        name: String,
        first: FieldId,
    },
    /// A node is deleted by the deletion of `root`, which is not one of its ancestors (the node
    /// was moved out of the subtree concurrently with the deletion) or is not deleted now (it
    /// was restored concurrently). The node is deleted, as its mark says, wherever it is;
    /// restoring `root` clears the mark if `root` is deleted, and restoring the node does.
    StaleDeletionMark { node: NodeId, root: NodeId },
    /// A live item has no usable value for a live required field enabled for its project.
    Incomplete { item: NodeId, field: FieldId },
    /// A live item holds a value of a live field that does not read as a value of the field's
    /// current definition (the field's type changed after it was written). It reads as empty.
    StaleFieldValue { item: NodeId, field: FieldId },
    /// A live dependency lies on a cycle of live dependencies between items that are shown (two
    /// replicas each added one direction, or an item was restored whose dependencies close one).
    /// Two live rows of one pair are read as one, the earlier by `(created_at, id)`, which is
    /// the dependency named here. Nothing is written; the fix is to remove one dependency of the
    /// cycle.
    DependencyCycle { dependency: DependencyId },
    /// A node that no chain of parents connects to a project: a root that is not a project, a
    /// parent that is not in the tree or a loop.
    NotInProject { node: NodeId },
    /// A project that names no workflow.
    ProjectWithoutWorkflow { project: NodeId },
    /// A project that names a workflow the document does not hold, or one that is deleted.
    UnusableWorkflow {
        project: NodeId,
        workflow: WorkflowId,
    },
    /// A project without an item counter.
    ProjectWithoutCounter { project: NodeId },
    /// A project's item numbers are used up: no number is left to repair with.
    ItemNumbersExhausted { project: NodeId },
    /// Two ranks that cannot be given a rank between them.
    NoRoomForRank { project: NodeId, rank: Rank },
}

impl Violation {
    /// What normalization does about the violation.
    #[must_use]
    pub const fn handling(&self) -> Handling {
        match self {
            Self::DuplicateKey { .. }
            | Self::CounterBehindKeys { .. }
            | Self::StaleKeyPrefix { .. }
            | Self::TiedRanks { .. } => Handling::Repaired,
            Self::StatusDeleted { .. }
            | Self::StatusOfOtherWorkflow { .. }
            | Self::StatusUnknown { .. }
            | Self::UnderDeletedParent { .. }
            | Self::Misplaced { .. }
            | Self::DuplicatePrefix { .. }
            | Self::DuplicateStatusName { .. }
            | Self::WorkflowWithoutCategory { .. }
            | Self::DuplicateFieldName { .. }
            | Self::Incomplete { .. }
            | Self::StaleFieldValue { .. }
            | Self::StaleDeletionMark { .. }
            | Self::DependencyCycle { .. } => Handling::Tolerated,
            Self::NotInProject { .. }
            | Self::ProjectWithoutWorkflow { .. }
            | Self::UnusableWorkflow { .. }
            | Self::ProjectWithoutCounter { .. }
            | Self::ItemNumbersExhausted { .. }
            | Self::NoRoomForRank { .. } => Handling::Unhandled,
        }
    }
}

/// What a name marker is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NamedEntity {
    Status {
        workflow: WorkflowId,
        status: StatusId,
    },
    Field {
        field: FieldId,
    },
}

/// What a client shows next to an entity whose state is tolerated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Marker {
    /// The node's kind does not fit the node it is shown under; the fix is to move it, and
    /// nothing moves it.
    Misplaced { node: NodeId },
    /// The project has the prefix of an earlier project; the fix is to rename one.
    DuplicatePrefix { project: NodeId },
    /// The status or field has the name of an earlier one; the fix is to rename one.
    DuplicateName { entity: NamedEntity },
    /// The workflow has no live status of the category (`todo` or `done`); the fix is to add a
    /// status of the category, or to change the category of one.
    MissingCategory {
        workflow: WorkflowId,
        category: StatusCategory,
    },
    /// The item has no usable value for these required fields, in field ID order.
    Incomplete { item: NodeId, fields: Vec<FieldId> },
    /// The dependency lies on a cycle of dependencies; the fix is to remove one dependency of
    /// the cycle. Every dependency of the cycle has the marker.
    DependencyCycle { dependency: DependencyId },
}

/// The parts of the document normalization reads.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    pub nodes: &'a [NodeEntry],
    pub workflows: &'a [Workflow],
    pub fields: &'a [FieldDef],
    /// The readable dependencies, live and deleted.
    pub dependencies: &'a [Dependency],
}

/// A new display key for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renumber {
    pub item: NodeId,
    pub project: NodeId,
    pub from: ItemKey,
    pub to: ItemKey,
}

/// A new item counter for a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetCounter {
    pub project: NodeId,
    pub next: u32,
}

/// A new rank for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Respace {
    pub item: NodeId,
    pub from: Rank,
    pub to: Rank,
}

/// The writes that repair the repaired violations, each list in a fixed order (project ID, then
/// the order the repair is made in).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repairs {
    pub renumbers: Vec<Renumber>,
    pub counters: Vec<SetCounter>,
    pub respaces: Vec<Respace>,
}

impl Repairs {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.renumbers.is_empty() && self.counters.is_empty() && self.respaces.is_empty()
    }
}

/// Every violation of a snapshot, and the repairs for those that are repaired.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    pub violations: Vec<Violation>,
    pub repairs: Repairs,
}

struct Tree<'a> {
    by_id: HashMap<NodeId, &'a NodeEntry>,
}

impl<'a> Tree<'a> {
    fn new(nodes: &'a [NodeEntry]) -> Self {
        Self {
            by_id: nodes.iter().map(|entry| (entry.node.id, entry)).collect(),
        }
    }

    /// The node `entry` is shown under, as [`placement`] resolves it; `None` for a root and for a
    /// node that is shown nowhere.
    fn shown_under(&self, entry: &NodeEntry) -> Option<&'a NodeEntry> {
        match placement(self, entry.node.id) {
            Placement::Under(shown) => self.by_id.get(&shown).copied(),
            Placement::Root | Placement::Hidden => None,
        }
    }

    /// Whether `root` is a deleted ancestor of `entry`.
    fn is_deleted_ancestor(&self, entry: &NodeEntry, root: NodeId) -> bool {
        let mut current = entry;
        for _ in 0..=self.by_id.len() {
            let Some(parent) = current.parent.and_then(|id| self.by_id.get(&id)) else {
                return false;
            };
            if parent.node.id == root {
                return !parent.node.is_live();
            }
            current = parent;
        }
        false
    }

    /// The project at the top of the chain of parents of `entry`; `None` when the chain does
    /// not end at a project (a root of another kind, a parent that is not held, a loop).
    fn project_of(&self, entry: &NodeEntry) -> Option<NodeId> {
        let mut current = entry;
        for _ in 0..=self.by_id.len() {
            match current.parent {
                None => return (current.node.kind == NodeKind::Project).then_some(current.node.id),
                Some(parent) => current = self.by_id.get(&parent)?,
            }
        }
        None
    }
}

impl TreeView for Tree<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.by_id.get(&node).and_then(|entry| entry.parent)
    }
}

impl PlaceView for Tree<'_> {
    fn kind(&self, node: NodeId) -> Option<NodeKind> {
        self.by_id.get(&node).map(|entry| entry.node.kind)
    }

    fn is_live(&self, node: NodeId) -> bool {
        self.by_id
            .get(&node)
            .is_some_and(|entry| entry.node.is_live())
    }
}

/// An item whose key is under another prefix than the one its project holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rekey {
    pub item: NodeId,
    /// The key the item holds.
    pub key: ItemKey,
    /// The prefix of the project the item is in.
    pub prefix: ProjectKey,
}

/// The items, deleted and hidden ones included, whose key is not under the prefix of the project
/// they are in, in node ID order. Command `SetProjectKeyPrefix` rewrites the keys of the items it
/// sees, so a merge is the only way to this state. An item that no chain of parents connects to a
/// project is left out: [`analyze`] reports it as [`Violation::NotInProject`].
#[must_use]
pub fn stale_key_prefixes(nodes: &[NodeEntry]) -> Vec<Rekey> {
    let tree = Tree::new(nodes);
    let mut entries: Vec<&NodeEntry> = nodes.iter().collect();
    entries.sort_by_key(|entry| entry.node.id);
    entries
        .into_iter()
        .filter_map(|entry| {
            let NodeKey::Item(key) = &entry.node.key else {
                return None;
            };
            let project = tree.by_id.get(&tree.project_of(entry)?)?;
            let NodeKey::Project(prefix) = &project.node.key else {
                return None;
            };
            (key.project() != prefix).then(|| Rekey {
                item: entry.node.id,
                key: key.clone(),
                prefix: prefix.clone(),
            })
        })
        .collect()
}

fn by_creation(a: &Node, b: &Node) -> std::cmp::Ordering {
    a.audit
        .created_at
        .cmp(&b.audit.created_at)
        .then_with(|| a.id.cmp(&b.id))
}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Reads the snapshot and returns every violation it holds, in a fixed order, with the repairs
/// for the repaired ones. See the module docs.
#[must_use]
pub fn analyze(snapshot: &Snapshot<'_>) -> Analysis {
    let tree = Tree::new(snapshot.nodes);
    let mut analysis = Analysis::default();
    let mut members: BTreeMap<NodeId, Vec<&Node>> = BTreeMap::new();
    let mut projects: Vec<&Node> = Vec::new();
    for rekey in stale_key_prefixes(snapshot.nodes) {
        analysis.violations.push(Violation::StaleKeyPrefix {
            item: rekey.item,
            key: rekey.key,
            prefix: rekey.prefix,
        });
    }
    let mut entries: Vec<&NodeEntry> = snapshot.nodes.iter().collect();
    entries.sort_by_key(|entry| entry.node.id);
    for entry in entries {
        let node = &entry.node;
        let project = tree.project_of(entry);
        if node.kind == NodeKind::Project {
            projects.push(node);
        }
        // Where a live node is shown (see `placement`) does not depend on the project it is in,
        // so a node outside every project is checked too. A node that is shown nowhere is not
        // misplaced.
        let misplaced = tree
            .shown_under(entry)
            .filter(|shown| node.is_live() && !allowed_parent(node.kind, shown.node.kind))
            .map(|shown| Violation::Misplaced {
                node: node.id,
                parent: shown.node.id,
            });
        let Some(project) = project else {
            analysis
                .violations
                .push(Violation::NotInProject { node: node.id });
            analysis.violations.extend(misplaced);
            continue;
        };
        if node.kind != NodeKind::Project {
            members.entry(project).or_default().push(node);
        }
        if let Some(root) = node.tombstone.and_then(|t| t.cascaded_from)
            && !tree.is_deleted_ancestor(entry, root)
        {
            analysis.violations.push(Violation::StaleDeletionMark {
                node: node.id,
                root,
            });
        }
        if node.is_live()
            && let Some(parent) = entry.parent.and_then(|id| tree.by_id.get(&id))
            && !parent.node.is_live()
        {
            analysis.violations.push(Violation::UnderDeletedParent {
                node: node.id,
                parent: parent.node.id,
            });
        }
        analysis.violations.extend(misplaced);
    }
    projects.sort_by_key(|project| project.id);
    for project in &projects {
        let items = members.get(&project.id).map_or(&[][..], Vec::as_slice);
        project_violations(snapshot, project, items, &mut analysis);
    }
    prefixes(&projects, &mut analysis);
    names(snapshot, &mut analysis);
    required_categories(snapshot, &mut analysis);
    dependency_cycles(snapshot, &tree, &mut analysis);
    analysis
}

fn project_violations(
    snapshot: &Snapshot<'_>,
    project: &Node,
    items: &[&Node],
    analysis: &mut Analysis,
) {
    let workflow = match project.workflow {
        None => {
            analysis.violations.push(Violation::ProjectWithoutWorkflow {
                project: project.id,
            });
            None
        }
        Some(id) => {
            let found = snapshot
                .workflows
                .iter()
                .find(|workflow| workflow.id == id && workflow.is_live());
            if found.is_none() {
                analysis.violations.push(Violation::UnusableWorkflow {
                    project: project.id,
                    workflow: id,
                });
            }
            found
        }
    };
    keys(project, items, analysis);
    ranks(project, items, analysis);
    for item in items.iter().filter(|item| item.is_live()) {
        if let Some(workflow) = workflow {
            status(snapshot, workflow, item, analysis);
        }
        item_fields(snapshot, project, item, analysis);
    }
}

fn status(snapshot: &Snapshot<'_>, workflow: &Workflow, item: &Node, analysis: &mut Analysis) {
    let Some(held) = item.status else {
        return;
    };
    match workflow.status(held) {
        Some(found) if found.is_live() => {}
        Some(_) => analysis.violations.push(Violation::StatusDeleted {
            item: item.id,
            status: held,
        }),
        None => {
            let owner = snapshot
                .workflows
                .iter()
                .filter(|other| other.id != workflow.id && other.status(held).is_some())
                .map(|other| other.id)
                .min();
            analysis.violations.push(match owner {
                Some(owner) => Violation::StatusOfOtherWorkflow {
                    item: item.id,
                    status: held,
                    workflow: owner,
                },
                None => Violation::StatusUnknown {
                    item: item.id,
                    status: held,
                },
            });
        }
    }
}

/// The live required fields enabled for `project` that `item` has no usable value for, in field
/// ID order: what makes the item incomplete.
#[must_use]
pub fn incomplete_fields(project: &Node, item: &Node, fields: &[FieldDef]) -> Vec<FieldId> {
    let mut required: BTreeSet<FieldId> = BTreeSet::new();
    for id in &project.enabled_fields {
        let Some(def) = fields.iter().find(|def| def.id == *id && def.is_live()) else {
            continue;
        };
        let read = item
            .field_values
            .get(id)
            .map_or(FieldRead::Empty, |raw| read_value(def, raw));
        if completeness(def, &read) == Completeness::Incomplete {
            required.insert(*id);
        }
    }
    required.into_iter().collect()
}

/// Whether the live `project` has the key prefix of a live project among `projects` that was
/// created before it, by `(created_at, id)`: the one a marker is on.
#[must_use]
pub fn has_earlier_prefix(project: &Node, projects: &[Node]) -> bool {
    project.is_live()
        && projects.iter().any(|other| {
            other.is_live()
                && other.key == project.key
                && by_creation(other, project) == std::cmp::Ordering::Less
        })
}

fn item_fields(snapshot: &Snapshot<'_>, project: &Node, item: &Node, analysis: &mut Analysis) {
    for field in incomplete_fields(project, item, snapshot.fields) {
        analysis.violations.push(Violation::Incomplete {
            item: item.id,
            field,
        });
    }
    for (id, raw) in &item.field_values {
        let def = snapshot
            .fields
            .iter()
            .find(|def| def.id == *id && def.is_live());
        if let Some(def) = def
            && read_value(def, raw) == FieldRead::Invalid
        {
            analysis.violations.push(Violation::StaleFieldValue {
                item: item.id,
                field: *id,
            });
        }
    }
}

/// The numbers of the keys and aliases of `items` that carry `prefix`.
fn used_numbers(prefix: &ProjectKey, items: &[&Node]) -> BTreeSet<u32> {
    let mut used = BTreeSet::new();
    for item in items {
        if let NodeKey::Item(key) = &item.key
            && key.project() == prefix
        {
            used.insert(key.number());
        }
        for alias in &item.key_aliases {
            if alias.project() == prefix {
                used.insert(alias.number());
            }
        }
    }
    used
}

fn keys(project: &Node, items: &[&Node], analysis: &mut Analysis) {
    let NodeKey::Project(prefix) = &project.key else {
        return;
    };
    let Some(counter) = project.next_item_number else {
        analysis.violations.push(Violation::ProjectWithoutCounter {
            project: project.id,
        });
        return;
    };
    let mut groups: BTreeMap<&ItemKey, Vec<&Node>> = BTreeMap::new();
    for item in items {
        if let NodeKey::Item(key) = &item.key {
            groups.entry(key).or_default().push(item);
        }
    }
    let highest = used_numbers(prefix, items).last().copied().unwrap_or(0);
    let Some(floor) = highest.checked_add(1) else {
        analysis.violations.push(Violation::ItemNumbersExhausted {
            project: project.id,
        });
        return;
    };
    let mut losers: Vec<(&Node, &ItemKey)> = Vec::new();
    for (key, mut group) in groups {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|a, b| by_creation(a, b));
        analysis.violations.push(Violation::DuplicateKey {
            project: project.id,
            key: key.clone(),
            items: group.iter().map(|item| item.id).collect(),
        });
        losers.extend(group[1..].iter().map(|item| (*item, key)));
    }
    if counter < floor {
        analysis.violations.push(Violation::CounterBehindKeys {
            project: project.id,
            counter,
            next_free: floor,
        });
    }
    let start = counter.max(floor);
    let next = u32::try_from(losers.len())
        .ok()
        .and_then(|count| start.checked_add(count));
    let Some(next) = next else {
        analysis.violations.push(Violation::ItemNumbersExhausted {
            project: project.id,
        });
        return;
    };
    losers.sort_by(|(a, _), (b, _)| by_creation(a, b));
    let mut renumbers = Vec::with_capacity(losers.len());
    for (offset, (item, key)) in (0..).zip(&losers) {
        let Ok(to) = ItemKey::new(prefix.clone(), start + offset) else {
            analysis.violations.push(Violation::ItemNumbersExhausted {
                project: project.id,
            });
            return;
        };
        renumbers.push(Renumber {
            item: item.id,
            project: project.id,
            from: (*key).clone(),
            to,
        });
    }
    analysis.repairs.renumbers.extend(renumbers);
    if next != counter {
        analysis.repairs.counters.push(SetCounter {
            project: project.id,
            next,
        });
    }
}

/// `count` ranks in increasing order, strictly before `upper` and, with a `lower`, strictly
/// after it. Bisects between two ranks, so the ranks stay short.
fn spread(lower: Option<&Rank>, upper: &Rank, count: usize) -> Option<Vec<Rank>> {
    let mut made = Vec::with_capacity(count);
    let ok = match lower {
        None => {
            let mut at = upper.clone();
            for _ in 0..count {
                at = Rank::before(&at);
                made.push(at.clone());
            }
            made.reverse();
            true
        }
        Some(lower) => bisect(lower, upper, count, &mut made),
    };
    ok.then_some(made)
}

fn bisect(lower: &Rank, upper: &Rank, count: usize, out: &mut Vec<Rank>) -> bool {
    if count == 0 {
        return true;
    }
    let Ok(middle) = Rank::between(lower, upper) else {
        return false;
    };
    let before = count / 2;
    if !bisect(lower, &middle, before, out) {
        return false;
    }
    out.push(middle.clone());
    bisect(&middle, upper, count - 1 - before, out)
}

/// The groups of items that share a rank, each in ID order, and the writes that give every group
/// but its highest ID new ranks. This is the one rule for tied ranks: normalization applies it
/// after a merge, and `ReorderItem` applies it to the group its neighbours are in, so that a tie
/// repaired by the command and the same tie repaired by normalization on another replica write
/// the same ranks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ties {
    /// Each rank held by several items, with them, in rank order.
    pub groups: Vec<(Rank, Vec<NodeId>)>,
    /// The new ranks, group after group.
    pub respaces: Vec<Respace>,
    /// The ranks of the groups that could not be given room.
    pub no_room: Vec<Rank>,
}

/// Finds the tied ranks among `items` (the ranks of every item of one project, deleted ones
/// included) and says how to repair them (see [`Ties`]).
#[must_use]
pub fn respace_ties(items: &[(NodeId, Rank)]) -> Ties {
    let mut by_rank: BTreeMap<&Rank, Vec<NodeId>> = BTreeMap::new();
    for (id, rank) in items {
        by_rank.entry(rank).or_default().push(*id);
    }
    let mut ties = Ties::default();
    for (rank, group) in &by_rank {
        if group.len() < 2 {
            continue;
        }
        let mut group = group.clone();
        group.sort();
        let below = by_rank
            .range::<Rank, _>((Bound::Unbounded, Bound::Excluded(*rank)))
            .next_back()
            .map(|(below, _)| *below);
        // The item with the highest ID keeps the rank: the others go below it.
        let moved = &group[..group.len() - 1];
        match spread(below, rank, moved.len()) {
            Some(made) => {
                for (item, to) in moved.iter().zip(made) {
                    ties.respaces.push(Respace {
                        item: *item,
                        from: (*rank).clone(),
                        to,
                    });
                }
            }
            None => ties.no_room.push((*rank).clone()),
        }
        ties.groups.push(((*rank).clone(), group));
    }
    ties
}

fn ranks(project: &Node, items: &[&Node], analysis: &mut Analysis) {
    let held: Vec<(NodeId, Rank)> = items
        .iter()
        .map(|item| (item.id, item.rank.clone()))
        .collect();
    let ties = respace_ties(&held);
    for (rank, group) in ties.groups {
        analysis.violations.push(Violation::TiedRanks {
            project: project.id,
            rank,
            items: group,
        });
    }
    for rank in ties.no_room {
        analysis.violations.push(Violation::NoRoomForRank {
            project: project.id,
            rank,
        });
    }
    analysis.repairs.respaces.extend(ties.respaces);
}

fn prefixes(projects: &[&Node], analysis: &mut Analysis) {
    let mut by_prefix: BTreeMap<&ProjectKey, Vec<&Node>> = BTreeMap::new();
    for project in projects.iter().filter(|project| project.is_live()) {
        if let NodeKey::Project(prefix) = &project.key {
            by_prefix.entry(prefix).or_default().push(project);
        }
    }
    for (prefix, mut group) in by_prefix {
        group.sort_by(|a, b| by_creation(a, b));
        let first = group[0].id;
        for later in &group[1..] {
            analysis.violations.push(Violation::DuplicatePrefix {
                project: later.id,
                prefix: prefix.clone(),
                first,
            });
        }
    }
}

fn names(snapshot: &Snapshot<'_>, analysis: &mut Analysis) {
    let mut workflows: Vec<&Workflow> = snapshot
        .workflows
        .iter()
        .filter(|workflow| workflow.is_live())
        .collect();
    workflows.sort_by_key(|workflow| workflow.id);
    for workflow in workflows {
        let mut seen: HashMap<String, StatusId> = HashMap::new();
        for status in workflow.live_statuses() {
            match seen.get(&name_key(&status.name)) {
                None => {
                    seen.insert(name_key(&status.name), status.id);
                }
                Some(first) => analysis.violations.push(Violation::DuplicateStatusName {
                    workflow: workflow.id,
                    status: status.id,
                    name: status.name.trim().to_owned(),
                    first: *first,
                }),
            }
        }
    }
    let mut fields: Vec<&FieldDef> = snapshot
        .fields
        .iter()
        .filter(|field| field.is_live())
        .collect();
    fields.sort_by(|a, b| {
        a.audit
            .created_at
            .cmp(&b.audit.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut seen: HashMap<String, FieldId> = HashMap::new();
    for field in fields {
        match seen.get(&name_key(&field.name)) {
            None => {
                seen.insert(name_key(&field.name), field.id);
            }
            Some(first) => analysis.violations.push(Violation::DuplicateFieldName {
                field: field.id,
                name: field.name.trim().to_owned(),
                first: *first,
            }),
        }
    }
}

/// A live workflow without a live status of a required category, by workflow ID, `todo` first.
fn required_categories(snapshot: &Snapshot<'_>, analysis: &mut Analysis) {
    let mut workflows: Vec<&Workflow> = snapshot
        .workflows
        .iter()
        .filter(|workflow| workflow.is_live())
        .collect();
    workflows.sort_by_key(|workflow| workflow.id);
    for workflow in workflows {
        for category in workflow.missing_categories() {
            analysis
                .violations
                .push(Violation::WorkflowWithoutCategory {
                    workflow: workflow.id,
                    category,
                });
        }
    }
}

/// The live dependencies that lie on a cycle, by dependency ID.
///
/// Only a dependency that is listed counts (see `Query::ListDependencies` in `keel-core`): it is
/// live, both ends are live items that are shown somewhere, they are in one project, and of two
/// live rows of one pair the earlier by `(created_at, id)` is the one. A dependency that is
/// hidden because an end is deleted does not close a cycle until the end is restored.
fn dependency_cycles(snapshot: &Snapshot<'_>, tree: &Tree<'_>, analysis: &mut Analysis) {
    let shown_item = |id: NodeId| {
        tree.by_id.get(&id).is_some_and(|entry| {
            entry.node.kind != NodeKind::Project
                && entry.node.is_live()
                && tree.shown_under(entry).is_some()
        })
    };
    let mut live: Vec<&Dependency> = snapshot
        .dependencies
        .iter()
        .filter(|dependency| dependency.is_live())
        .collect();
    live.sort_by_key(|dependency| (dependency.created_at, dependency.id));
    let mut pairs = BTreeSet::new();
    let mut edges = Vec::new();
    for dependency in live {
        if !pairs.insert((dependency.from, dependency.to)) {
            continue;
        }
        let (Some(from), Some(to)) = (
            tree.by_id.get(&dependency.from),
            tree.by_id.get(&dependency.to),
        ) else {
            continue;
        };
        // Items below a root that is no project are in no project: two of them are not in one.
        let same_project = match (tree.project_of(from), tree.project_of(to)) {
            (Some(from_project), Some(to_project)) => from_project == to_project,
            _ => false,
        };
        if shown_item(dependency.from) && shown_item(dependency.to) && same_project {
            edges.push((dependency.id, dependency.from, dependency.to));
        }
    }
    for dependency in cycle_members(&edges) {
        analysis
            .violations
            .push(Violation::DependencyCycle { dependency });
    }
}

/// The markers the tolerated violations stand for, in a fixed order.
#[must_use]
pub fn markers(violations: &[Violation]) -> Vec<Marker> {
    let mut found = Vec::new();
    let mut incomplete: BTreeMap<NodeId, Vec<FieldId>> = BTreeMap::new();
    for violation in violations {
        match violation {
            Violation::Misplaced { node, .. } => found.push(Marker::Misplaced { node: *node }),
            Violation::DuplicatePrefix { project, .. } => {
                found.push(Marker::DuplicatePrefix { project: *project });
            }
            Violation::DuplicateStatusName {
                workflow, status, ..
            } => found.push(Marker::DuplicateName {
                entity: NamedEntity::Status {
                    workflow: *workflow,
                    status: *status,
                },
            }),
            Violation::DuplicateFieldName { field, .. } => found.push(Marker::DuplicateName {
                entity: NamedEntity::Field { field: *field },
            }),
            Violation::WorkflowWithoutCategory { workflow, category } => {
                found.push(Marker::MissingCategory {
                    workflow: *workflow,
                    category: *category,
                });
            }
            Violation::Incomplete { item, field } => {
                incomplete.entry(*item).or_default().push(*field);
            }
            Violation::DependencyCycle { dependency } => {
                found.push(Marker::DependencyCycle {
                    dependency: *dependency,
                });
            }
            _ => {}
        }
    }
    for (item, mut fields) in incomplete {
        fields.sort();
        found.push(Marker::Incomplete { item, fields });
    }
    found
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::collections::BTreeSet;

    use super::*;
    use crate::audit::{Audit, Tombstone};
    use crate::ids::PersonId;
    use crate::time::Timestamp;
    use crate::workflow::{Status, StatusCategory};

    fn id<T: std::str::FromStr>(n: u16) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap()
    }

    fn audit(created: i64) -> Audit {
        Audit::created(Timestamp::from_millis(created), id::<PersonId>(0x10))
    }

    fn node(n: u16, kind: NodeKind, key: &str, created: i64) -> Node {
        Node {
            id: id(n),
            kind,
            title: format!("N{n}"),
            key: key.parse().unwrap(),
            key_aliases: Vec::new(),
            status: (kind != NodeKind::Project).then(|| id(0x40)),
            workflow: (kind == NodeKind::Project).then(|| id(0x20)),
            enabled_fields: Vec::new(),
            next_item_number: (kind == NodeKind::Project).then_some(1),
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: audit(created),
            tombstone: None,
        }
    }

    fn entry(node: Node, parent: Option<u16>) -> NodeEntry {
        NodeEntry {
            node,
            parent: parent.map(id),
            position: 0,
        }
    }

    fn workflow() -> Workflow {
        let status = |n: u16, name: &str, category, rank: Rank| Status {
            id: id(n),
            name: name.to_owned(),
            category,
            color: String::new(),
            rank,
            tombstone: None,
        };
        let todo = Rank::first();
        let done = Rank::after(&todo);
        Workflow {
            id: id(0x20),
            name: "Default".to_owned(),
            statuses: vec![
                status(0x40, "To do", StatusCategory::Todo, todo),
                status(0x41, "Done", StatusCategory::Done, done),
            ],
            transitions: None,
            audit: audit(0),
            tombstone: None,
        }
    }

    fn run(nodes: &[NodeEntry]) -> Analysis {
        analyze(&Snapshot {
            nodes,
            workflows: &[workflow()],
            fields: &[],
            dependencies: &[],
        })
    }

    fn project(counter: u32) -> NodeEntry {
        let mut project = node(1, NodeKind::Project, "KEEL", 0);
        project.next_item_number = Some(counter);
        entry(project, None)
    }

    fn task(n: u16, number: u32, created: i64, rank: &Rank) -> NodeEntry {
        let mut task = node(n, NodeKind::Task, &format!("KEEL-{number}"), created);
        task.rank = rank.clone();
        entry(task, Some(1))
    }

    #[test]
    fn a_clean_document_has_no_violation() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let nodes = [project(3), task(2, 1, 10, &first), task(3, 2, 11, &second)];
        assert_eq!(run(&nodes), Analysis::default());
    }

    #[test]
    fn a_duplicate_key_renumbers_the_later_item_and_moves_the_counter() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let third = Rank::after(&second);
        // Listed in the order the document gives them, not the order of creation.
        let nodes = [
            project(8),
            task(3, 7, 20, &second),
            task(2, 7, 10, &first),
            task(4, 7, 30, &third),
        ];
        let analysis = run(&nodes);
        assert_eq!(
            analysis.violations,
            [Violation::DuplicateKey {
                project: id(1),
                key: "KEEL-7".parse().unwrap(),
                items: vec![id(2), id(3), id(4)],
            }]
        );
        let renumbers: Vec<(NodeId, String, String)> = analysis
            .repairs
            .renumbers
            .iter()
            .map(|r| (r.item, r.from.to_string(), r.to.to_string()))
            .collect();
        assert_eq!(
            renumbers,
            [
                (id(3), "KEEL-7".to_owned(), "KEEL-8".to_owned()),
                (id(4), "KEEL-7".to_owned(), "KEEL-9".to_owned()),
            ]
        );
        assert_eq!(
            analysis.repairs.counters,
            [SetCounter {
                project: id(1),
                next: 10
            }]
        );
    }

    #[test]
    fn the_next_free_number_is_past_every_key_and_alias() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let mut aliased = task(3, 2, 20, &second);
        aliased.node.key_aliases = vec!["KEEL-12".parse().unwrap()];
        let nodes = [project(3), task(2, 2, 10, &first), aliased];
        let analysis = run(&nodes);
        assert_eq!(analysis.repairs.renumbers[0].to.to_string(), "KEEL-13");
        assert_eq!(analysis.repairs.counters[0].next, 14);
    }

    #[test]
    fn a_counter_behind_the_keys_is_repaired_without_renumbering() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let nodes = [project(2), task(2, 1, 10, &first), task(3, 5, 11, &second)];
        let analysis = run(&nodes);
        assert_eq!(
            analysis.violations,
            [Violation::CounterBehindKeys {
                project: id(1),
                counter: 2,
                next_free: 6
            }]
        );
        assert_eq!(analysis.repairs.renumbers.len(), 0);
        assert_eq!(analysis.repairs.counters[0].next, 6);
    }

    #[test]
    fn tied_ranks_keep_the_highest_id_and_respace_the_others_below_it_in_id_order() {
        let before = Rank::first();
        let low = Rank::after(&before);
        let high = Rank::after(&low);
        let nodes = [
            project(6),
            task(6, 5, 14, &before),
            task(4, 3, 12, &low),
            task(2, 1, 10, &low),
            task(3, 2, 11, &low),
            task(5, 4, 13, &high),
        ];
        let analysis = run(&nodes);
        assert_eq!(
            analysis.violations,
            [Violation::TiedRanks {
                project: id(1),
                rank: low.clone(),
                items: vec![id(2), id(3), id(4)],
            }]
        );
        let respaces = &analysis.repairs.respaces;
        assert_eq!(
            respaces.iter().map(|r| r.item).collect::<Vec<_>>(),
            [id(2), id(3)]
        );
        assert!(before < respaces[0].to && respaces[0].to < respaces[1].to && respaces[1].to < low);
    }

    #[test]
    fn tied_ranks_at_the_start_are_respaced_before_the_tie() {
        let rank = Rank::first();
        let nodes = [project(4), task(2, 1, 10, &rank), task(3, 2, 11, &rank)];
        let respaces = run(&nodes).repairs.respaces;
        assert_eq!(respaces.len(), 1);
        assert_eq!(respaces[0].item, id(2));
        assert!(respaces[0].to < rank);
    }

    #[test]
    fn the_highest_rank_of_a_project_is_not_changed_by_a_repair() {
        let low = Rank::first();
        let high = Rank::after(&low);
        let nodes = [
            project(5),
            task(2, 1, 10, &low),
            task(3, 2, 11, &high),
            task(4, 3, 12, &high),
        ];
        let analysis = run(&nodes);
        assert_eq!(analysis.repairs.respaces.len(), 1);
        assert!(
            analysis.repairs.respaces.iter().all(|r| r.to < high),
            "{:?}",
            analysis.repairs.respaces
        );
    }

    #[test]
    fn many_tied_ranks_get_short_distinct_ranks() {
        let low = Rank::first();
        let high = Rank::after(&low);
        let mut nodes = vec![project(300), task(2, 1, 10, &low)];
        for n in 0..200_u16 {
            nodes.push(task(0x100 + n, u32::from(n) + 2, 20, &high));
        }
        let respaces = run(&nodes).repairs.respaces;
        assert_eq!(respaces.len(), 199);
        let distinct: BTreeSet<&Rank> = respaces.iter().map(|r| &r.to).collect();
        assert_eq!(distinct.len(), 199);
        assert!(
            respaces
                .iter()
                .all(|r| low < r.to && r.to < high && r.to.as_str().len() < 20)
        );
        let mut by_id = respaces.clone();
        by_id.sort_by_key(|r| r.item);
        assert!(
            by_id.windows(2).all(|pair| pair[0].to < pair[1].to),
            "ascending in ID order"
        );
    }

    #[test]
    fn the_rule_for_tied_ranks_is_the_one_the_analysis_applies() {
        let low = Rank::first();
        let high = Rank::after(&low);
        let held: Vec<(NodeId, Rank)> = vec![
            (id(4), low.clone()),
            (id(2), low.clone()),
            (id(3), low.clone()),
            (id(5), high),
        ];
        let ties = respace_ties(&held);
        assert_eq!(ties.groups, [(low.clone(), vec![id(2), id(3), id(4)])]);
        assert_eq!(ties.no_room, []);
        let nodes = [
            project(6),
            task(4, 3, 12, &low),
            task(2, 1, 10, &low),
            task(3, 2, 11, &low),
            task(5, 4, 13, &Rank::after(&low)),
        ];
        assert_eq!(run(&nodes).repairs.respaces, ties.respaces);
    }

    #[test]
    fn a_deletion_mark_whose_node_is_not_above_the_marked_one_is_tolerated() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let deleted = Tombstone::new(Timestamp::from_millis(50), id(0x10));
        let mut epic = node(2, NodeKind::Epic, "KEEL-1", 10);
        epic.tombstone = Some(deleted);
        epic.rank = first.clone();
        let mut other = node(3, NodeKind::Epic, "KEEL-2", 11);
        other.rank = Rank::after(&Rank::after(&second));
        let mut moved = node(4, NodeKind::Task, "KEEL-3", 12);
        moved.rank = second.clone();
        moved.tombstone = Some(Tombstone::cascaded(
            deleted.deleted_at,
            deleted.deleted_by,
            id(2),
        ));
        let mut below = node(5, NodeKind::Task, "KEEL-4", 13);
        below.rank = Rank::after(&second);
        below.tombstone = moved.tombstone;
        let nodes = [
            project(5),
            entry(epic, Some(1)),
            entry(other, Some(1)),
            // Marked by the epic and moved to the other epic: stale.
            entry(moved, Some(3)),
            // Marked by the epic and still in it: not a violation.
            entry(below, Some(2)),
        ];
        let analysis = run(&nodes);
        assert_eq!(
            analysis
                .violations
                .iter()
                .filter(|v| matches!(v, Violation::StaleDeletionMark { .. }))
                .collect::<Vec<_>>(),
            [&Violation::StaleDeletionMark {
                node: id(4),
                root: id(2)
            }]
        );
        assert!(
            analysis
                .violations
                .iter()
                .all(|v| v.handling() == Handling::Tolerated)
        );
    }

    #[test]
    fn a_subtask_below_a_deleted_task_is_under_a_deleted_parent_and_misplaced_under_the_epic() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let mut epic = node(2, NodeKind::Epic, "KEEL-1", 10);
        epic.rank = first.clone();
        let mut task = node(3, NodeKind::Task, "KEEL-2", 11);
        task.tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        task.rank = second.clone();
        let mut sub = node(4, NodeKind::Subtask, "KEEL-3", 12);
        sub.rank = Rank::after(&second);
        let nodes = [
            project(4),
            entry(epic, Some(1)),
            entry(task, Some(2)),
            entry(sub, Some(3)),
        ];
        let analysis = run(&nodes);
        assert_eq!(
            analysis.violations,
            [
                Violation::UnderDeletedParent {
                    node: id(4),
                    parent: id(3)
                },
                Violation::Misplaced {
                    node: id(4),
                    parent: id(2)
                },
            ]
        );
        assert_eq!(
            markers(&analysis.violations),
            [Marker::Misplaced { node: id(4) }]
        );
        // Below a deleted project there is no live ancestor to show it under.
        let mut hidden_project = node(1, NodeKind::Project, "KEEL", 0);
        hidden_project.tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        hidden_project.next_item_number = Some(4);
        let mut below = node(2, NodeKind::Task, "KEEL-1", 10);
        below.rank = first;
        let analysis = run(&[entry(hidden_project, None), entry(below, Some(1))]);
        assert!(
            analysis
                .violations
                .iter()
                .all(|v| !matches!(v, Violation::Misplaced { .. }))
        );
    }

    /// A project, a task below it, and an epic below the task: the epic is under a kind the
    /// hierarchy does not allow it under. `deleted_project` marks the project deleted.
    fn epic_under_a_task(deleted_project: bool) -> [NodeEntry; 3] {
        let first = Rank::first();
        let mut project = node(1, NodeKind::Project, "KEEL", 0);
        project.next_item_number = Some(3);
        if deleted_project {
            project.tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        }
        let mut task = node(2, NodeKind::Task, "KEEL-1", 10);
        task.rank = first.clone();
        let mut epic = node(3, NodeKind::Epic, "KEEL-2", 11);
        epic.rank = Rank::after(&first);
        [
            entry(project, None),
            entry(task, Some(1)),
            entry(epic, Some(2)),
        ]
    }

    #[test]
    fn a_misplaced_node_is_marked_only_where_it_is_shown() {
        let live = run(&epic_under_a_task(false));
        assert_eq!(
            markers(&live.violations),
            [Marker::Misplaced { node: id(3) }]
        );
        // Below a deleted project nothing is shown, so no marker is on the epic.
        let hidden = run(&epic_under_a_task(true));
        assert!(
            hidden
                .violations
                .iter()
                .all(|v| !matches!(v, Violation::Misplaced { .. })),
            "{:?}",
            hidden.violations
        );
        assert_eq!(markers(&hidden.violations), []);
    }

    #[test]
    fn a_node_outside_every_project_is_still_marked_when_its_kind_does_not_fit() {
        // A task at the root of the tree, and an epic below it: neither is in a project, and the
        // epic is shown under a kind the hierarchy does not allow it under.
        let mut epic = node(3, NodeKind::Epic, "KEEL-2", 11);
        epic.rank = Rank::after(&Rank::first());
        let analysis = run(&[
            project(3),
            entry(node(2, NodeKind::Task, "KEEL-1", 10), None),
            entry(epic, Some(2)),
        ]);
        assert_eq!(
            analysis.violations,
            [
                Violation::NotInProject { node: id(2) },
                Violation::NotInProject { node: id(3) },
                Violation::Misplaced {
                    node: id(3),
                    parent: id(2)
                },
            ]
        );
        assert_eq!(
            markers(&analysis.violations),
            [Marker::Misplaced { node: id(3) }]
        );
    }

    #[test]
    fn a_key_under_another_prefix_than_its_project_is_reported_on_its_own() {
        // The only defect: no duplicate key and a counter that is past every number.
        let mut stale = task(2, 1, 10, &Rank::first());
        stale.node.key = "OLD-1".parse().unwrap();
        let analysis = run(&[project(2), stale]);
        assert_eq!(
            analysis.violations,
            [Violation::StaleKeyPrefix {
                item: id(2),
                key: "OLD-1".parse().unwrap(),
                prefix: "KEEL".parse().unwrap(),
            }]
        );
        assert_eq!(analysis.violations[0].handling(), Handling::Repaired);
        // The keys are rewritten before the analysis is made, so it has nothing to write for them.
        assert!(analysis.repairs.is_empty());
    }

    #[test]
    fn a_key_under_another_prefix_is_found_for_deleted_and_nested_items_and_not_outside_a_project()
    {
        let first = Rank::first();
        let second = Rank::after(&first);
        let mut deleted = task(2, 1, 10, &first);
        deleted.node.key = "OLD-1".parse().unwrap();
        deleted.node.tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        let mut nested = node(3, NodeKind::Subtask, "OLD-2", 11);
        nested.rank = second;
        let mut orphan = node(4, NodeKind::Task, "OLD-3", 12);
        orphan.rank = first;
        let nodes = [
            project(3),
            deleted,
            entry(nested, Some(2)),
            entry(orphan, None),
        ];
        let found: Vec<NodeId> = stale_key_prefixes(&nodes)
            .into_iter()
            .map(|rekey| rekey.item)
            .collect();
        assert_eq!(found, [id(2), id(3)]);
    }

    #[test]
    fn the_analysis_does_not_depend_on_the_order_of_the_nodes() {
        let first = Rank::first();
        let nodes = vec![
            project(8),
            task(2, 7, 10, &first),
            task(3, 7, 10, &first),
            task(4, 7, 10, &first),
        ];
        let mut reversed = nodes.clone();
        reversed.reverse();
        assert_eq!(run(&nodes), run(&reversed));
    }

    #[test]
    fn tolerated_states_are_reported_and_not_repaired() {
        let first = Rank::first();
        let second = Rank::after(&first);
        let mut epic = node(2, NodeKind::Epic, "KEEL-1", 10);
        epic.tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        epic.rank = first.clone();
        let mut under = task(3, 2, 11, &second);
        under.parent = Some(id(2));
        let mut misplaced = node(4, NodeKind::Subtask, "KEEL-3", 12);
        misplaced.rank = Rank::after(&second);
        let mut other = task(5, 4, 13, &Rank::after(&misplaced.rank));
        other.node.status = Some(id(0x99));
        let nodes = [
            project(5),
            entry(epic, Some(1)),
            under,
            entry(misplaced, Some(1)),
            other,
        ];
        let analysis = run(&nodes);
        let mut reversed = nodes.to_vec();
        reversed.reverse();
        assert_eq!(
            run(&reversed),
            analysis,
            "the order of the nodes changes nothing"
        );
        assert!(analysis.repairs.is_empty());
        assert!(analysis.violations.iter().any(|v| matches!(
            v,
            Violation::UnderDeletedParent { node, parent } if *node == id(3) && *parent == id(2)
        )));
        assert!(analysis.violations.iter().any(|v| matches!(
            v,
            Violation::Misplaced { node, .. } if *node == id(4)
        )));
        assert!(analysis.violations.iter().any(|v| matches!(
            v,
            Violation::StatusUnknown { item, .. } if *item == id(5)
        )));
        assert!(
            analysis
                .violations
                .iter()
                .all(|v| v.handling() == Handling::Tolerated),
            "{:?}",
            analysis.violations
        );
        assert_eq!(
            markers(&analysis.violations),
            [Marker::Misplaced { node: id(4) }]
        );
    }

    #[test]
    fn duplicate_prefixes_and_names_mark_the_later_entity() {
        let mut later = node(2, NodeKind::Project, "KEEL", 5);
        later.workflow = Some(id(0x20));
        let mut workflow = workflow();
        workflow.statuses.push(Status {
            id: id(0x42),
            name: " done ".to_owned(),
            category: StatusCategory::InProgress,
            color: String::new(),
            rank: Rank::after(&workflow.statuses[1].rank),
            tombstone: None,
        });
        let nodes = [project(1), entry(later, None)];
        let analysis = analyze(&Snapshot {
            nodes: &nodes,
            workflows: &[workflow],
            fields: &[],
            dependencies: &[],
        });
        // The project created at 0 is the first; the one at 5 is marked.
        assert_eq!(
            markers(&analysis.violations),
            [
                Marker::DuplicatePrefix { project: id(2) },
                Marker::DuplicateName {
                    entity: NamedEntity::Status {
                        workflow: id(0x20),
                        status: id(0x42)
                    }
                },
            ]
        );
    }

    #[test]
    fn a_workflow_without_a_live_todo_or_done_status_is_tolerated_and_marked() {
        let tombstone = Some(Tombstone::new(Timestamp::from_millis(50), id(0x10)));
        let mut both = workflow();
        both.statuses[0].tombstone = tombstone;
        both.statuses[1].category = StatusCategory::InProgress;
        let mut done_only = workflow();
        done_only.id = id(0x21);
        done_only.statuses[1].tombstone = tombstone;
        let mut deleted = workflow();
        deleted.id = id(0x22);
        deleted.statuses[0].tombstone = tombstone;
        deleted.tombstone = tombstone;
        let analysis = analyze(&Snapshot {
            nodes: &[project(1)],
            workflows: &[deleted, done_only, both],
            fields: &[],
            dependencies: &[],
        });
        // A deleted workflow is not reported; the others in workflow ID order, `todo` first.
        let expected = [
            Violation::WorkflowWithoutCategory {
                workflow: id(0x20),
                category: StatusCategory::Todo,
            },
            Violation::WorkflowWithoutCategory {
                workflow: id(0x20),
                category: StatusCategory::Done,
            },
            Violation::WorkflowWithoutCategory {
                workflow: id(0x21),
                category: StatusCategory::Done,
            },
        ];
        assert_eq!(analysis.violations, expected);
        assert!(analysis.repairs.is_empty());
        assert!(
            analysis
                .violations
                .iter()
                .all(|violation| violation.handling() == Handling::Tolerated)
        );
        assert_eq!(
            markers(&analysis.violations),
            [
                Marker::MissingCategory {
                    workflow: id(0x20),
                    category: StatusCategory::Todo,
                },
                Marker::MissingCategory {
                    workflow: id(0x20),
                    category: StatusCategory::Done,
                },
                Marker::MissingCategory {
                    workflow: id(0x21),
                    category: StatusCategory::Done,
                },
            ]
        );
    }

    #[test]
    fn a_workflow_with_both_required_categories_reports_no_missing_category() {
        let analysis = run(&[project(1)]);
        assert_eq!(analysis.violations, []);
        assert_eq!(markers(&analysis.violations), []);
    }
    fn dependency(n: u16, from: u16, to: u16, created: i64) -> Dependency {
        Dependency {
            id: id(0x300 + n),
            from: id(from),
            to: id(to),
            kind: crate::dependency::DependencyKind::FinishToStart,
            created_at: Timestamp::from_millis(created),
            created_by: id(0x10),
            tombstone: None,
        }
    }

    /// The dependencies the analysis reports as lying on a cycle, by ID, and the analysis.
    fn cycles(nodes: &[NodeEntry], dependencies: &[Dependency]) -> (Vec<DependencyId>, Analysis) {
        let analysis = analyze(&Snapshot {
            nodes,
            workflows: &[workflow()],
            fields: &[],
            dependencies,
        });
        let found = analysis
            .violations
            .iter()
            .filter_map(|violation| match violation {
                Violation::DependencyCycle { dependency } => Some(*dependency),
                _ => None,
            })
            .collect();
        (found, analysis)
    }

    /// The project 1 with the tasks 2 to 5 below it.
    fn four_tasks() -> Vec<NodeEntry> {
        let mut nodes = vec![project(5)];
        let mut at = Rank::first();
        for n in 2..=5 {
            nodes.push(task(n, u32::from(n) - 1, i64::from(n), &at));
            at = Rank::after(&at);
        }
        nodes
    }

    #[test]
    fn dependencies_that_form_a_cycle_are_tolerated_and_each_is_marked() {
        let nodes = four_tasks();
        let rows = [
            dependency(1, 2, 3, 10),
            dependency(2, 3, 4, 11),
            dependency(3, 4, 2, 12),
            // Leaves the cycle: on no cycle itself.
            dependency(4, 4, 5, 13),
        ];
        let (found, analysis) = cycles(&nodes, &rows);
        assert_eq!(found, [id(0x301), id(0x302), id(0x303)]);
        assert!(analysis.violations.iter().all(|violation| {
            !matches!(violation, Violation::DependencyCycle { .. })
                || violation.handling() == Handling::Tolerated
        }));
        assert!(
            analysis.repairs.is_empty(),
            "nothing is written for a cycle"
        );
        assert_eq!(
            markers(&analysis.violations),
            [
                Marker::DependencyCycle {
                    dependency: id(0x301)
                },
                Marker::DependencyCycle {
                    dependency: id(0x302)
                },
                Marker::DependencyCycle {
                    dependency: id(0x303)
                },
            ]
        );
    }

    #[test]
    fn dependencies_without_a_cycle_report_nothing() {
        let nodes = four_tasks();
        let rows = [
            dependency(1, 2, 3, 10),
            dependency(2, 3, 4, 11),
            dependency(3, 2, 4, 12),
        ];
        assert_eq!(cycles(&nodes, &rows).0, []);
        assert_eq!(cycles(&nodes, &[]).0, []);
    }

    #[test]
    fn only_a_listed_dependency_closes_a_cycle() {
        let nodes = four_tasks();
        let cycle = [
            dependency(1, 2, 3, 10),
            dependency(2, 3, 4, 11),
            dependency(3, 4, 2, 12),
        ];
        assert_eq!(cycles(&nodes, &cycle).0.len(), 3);

        // A deleted dependency is not live.
        let mut removed = cycle.clone();
        removed[2].tombstone = Some(Tombstone::new(Timestamp::from_millis(20), id(0x10)));
        assert_eq!(cycles(&nodes, &removed).0, []);

        // An end that is deleted hides the dependencies through it.
        let mut deleted_end = nodes.clone();
        deleted_end[2].node.tombstone = Some(Tombstone::new(Timestamp::from_millis(20), id(0x10)));
        assert_eq!(cycles(&deleted_end, &cycle).0, []);

        // So does an end below a deleted project, which marks nothing below it.
        let mut deleted_project = nodes.clone();
        deleted_project[0].node.tombstone =
            Some(Tombstone::new(Timestamp::from_millis(20), id(0x10)));
        assert_eq!(cycles(&deleted_project, &cycle).0, []);

        // An end that the document does not hold, or a project, is no item.
        let unknown = [
            dependency(1, 2, 3, 10),
            dependency(2, 3, 99, 11),
            dependency(3, 99, 2, 12),
        ];
        assert_eq!(cycles(&nodes, &unknown).0, []);
        let project_ends = [dependency(1, 2, 1, 10), dependency(2, 1, 2, 11)];
        assert_eq!(cycles(&nodes, &project_ends).0, []);
    }

    #[test]
    fn two_live_rows_of_a_pair_count_once_and_the_earlier_one_is_marked() {
        let nodes = four_tasks();
        let rows = [
            dependency(1, 2, 3, 10),
            dependency(2, 3, 2, 11),
            // The same pair as row 1, created before it: this is the listed row.
            dependency(3, 2, 3, 9),
        ];
        let (found, _) = cycles(&nodes, &rows);
        assert_eq!(found, [id(0x302), id(0x303)]);
    }

    #[test]
    fn an_item_on_itself_is_a_cycle_of_one() {
        let nodes = four_tasks();
        let rows = [dependency(1, 2, 2, 10), dependency(2, 2, 3, 11)];
        assert_eq!(cycles(&nodes, &rows).0, [id(0x301)]);
    }

    #[test]
    fn dependencies_between_two_projects_close_no_cycle() {
        let mut nodes = four_tasks();
        let mut other = node(20, NodeKind::Project, "OTHER", 0);
        other.next_item_number = Some(2);
        nodes.push(entry(other, None));
        let mut away = node(21, NodeKind::Task, "OTHER-1", 3);
        away.rank = Rank::first();
        nodes.push(entry(away, Some(20)));
        let rows = [dependency(1, 2, 21, 10), dependency(2, 21, 2, 11)];
        assert_eq!(cycles(&nodes, &rows).0, []);
    }

    #[test]
    fn dependencies_below_a_root_that_is_no_project_close_no_cycle() {
        let mut nodes = four_tasks();
        // A live epic with no project above it, and two live tasks below it.
        nodes.push(entry(node(30, NodeKind::Epic, "ORPHAN-1", 5), None));
        let first = Rank::first();
        let second = Rank::after(&first);
        for (n, rank) in [(31, first), (32, second)] {
            let mut below = node(n, NodeKind::Task, &format!("ORPHAN-{}", n - 29), 6);
            below.rank = rank;
            nodes.push(entry(below, Some(30)));
        }
        let rows = [dependency(1, 31, 32, 10), dependency(2, 32, 31, 11)];
        assert_eq!(cycles(&nodes, &rows).0, []);
        // The same two dependencies between tasks of a project are a cycle.
        let rows = [dependency(1, 2, 3, 10), dependency(2, 3, 2, 11)];
        assert_eq!(cycles(&nodes, &rows).0.len(), 2);
    }

    #[test]
    fn a_node_outside_every_project_is_unhandled() {
        let orphan = entry(node(9, NodeKind::Epic, "KEEL-1", 1), None);
        let analysis = run(&[project(2), orphan]);
        assert_eq!(
            analysis.violations,
            [Violation::NotInProject { node: id(9) }]
        );
        assert_eq!(analysis.violations[0].handling(), Handling::Unhandled);
    }

    #[test]
    fn a_parent_loop_does_not_hang_the_checker() {
        let mut a = entry(node(2, NodeKind::Epic, "KEEL-1", 1), Some(3));
        let b = entry(node(3, NodeKind::Task, "KEEL-2", 1), Some(2));
        a.position = 1;
        let analysis = run(&[project(3), a, b]);
        assert_eq!(
            analysis
                .violations
                .iter()
                .filter(|v| matches!(v, Violation::NotInProject { .. }))
                .count(),
            2
        );
    }
}

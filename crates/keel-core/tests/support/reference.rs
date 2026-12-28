//! An in-memory reference evaluator of an item query over the nodes of a document, written from
//! the rules in `keel_domain::filter` and sharing no code with the SQL compiler or the index:
//! it reads nodes, workflows and fields through the core's queries and decides with plain Rust
//! (`str`, `Option`, `Ord`).
#![allow(dead_code, clippy::cast_precision_loss, clippy::float_cmp)]

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use keel_core::{
    Compare, CustomOp, DateFilter, Direction, FieldDef, FieldRead, FieldType, FieldValue, Filter,
    ItemQuery, LocalDate, Node, NodeId, NodeKind, Predicate, Priority, SortKey, StatusCategory,
    StatusId, TextOp, Workflow, fallback_status, read_value,
};

use crate::support::generator::World;

pub struct Reference<'a> {
    world: &'a World,
    nodes: Vec<(&'a Node, Option<NodeId>)>,
    by_id: HashMap<NodeId, usize>,
}

/// A row of a listing as the reference gives it: the node and what it is shown by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefRow {
    pub id: NodeId,
    pub shown_status: Option<StatusId>,
    pub shown_parent: Option<NodeId>,
    pub project: NodeId,
}

/// A value a sort key reads from a node: nothing, or something of one kind per key.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum Key {
    None,
    Number(f64),
    Text(String, String),
    /// The places from the root down, one per node on the way.
    Path(Vec<(u8, usize, String, Option<NodeId>)>),
}

impl<'a> Reference<'a> {
    pub fn new(world: &'a World) -> Self {
        let mut nodes: Vec<(&Node, Option<NodeId>)> =
            world.projects.iter().map(|node| (node, None)).collect();
        nodes.extend(
            world
                .nodes
                .iter()
                .map(|(node, parent)| (node, Some(*parent))),
        );
        let by_id = nodes
            .iter()
            .enumerate()
            .map(|(at, (node, _))| (node.id, at))
            .collect();
        Self {
            world,
            nodes,
            by_id,
        }
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[self.by_id[&id]].1
    }

    /// The top of the tree `id` is in, when that top is a project.
    fn project_of(&self, id: NodeId) -> Option<&'a Node> {
        let mut at = id;
        let mut seen = HashSet::from([id]);
        while let Some(up) = self.parent(at) {
            if !seen.insert(up) {
                return None;
            }
            at = up;
        }
        let top = self.nodes[self.by_id[&at]].0;
        (top.kind == NodeKind::Project).then_some(top)
    }

    /// The nearest live ancestor of `id`: the first live node on the way up through its
    /// parents, however many deleted nodes lie between.
    fn nearest_live_ancestor(&self, id: NodeId) -> Option<NodeId> {
        let mut at = self.parent(id);
        let mut seen = HashSet::from([id]);
        while let Some(up) = at {
            if !seen.insert(up) {
                return None;
            }
            if self.nodes[self.by_id[&up]].0.is_live() {
                return Some(up);
            }
            at = self.parent(up);
        }
        None
    }

    /// The parent a default listing shows the live node under: its parent when that is live,
    /// else its nearest live ancestor.
    fn effective_parent(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.parent(id)?;
        if self.nodes[self.by_id[&parent]].0.is_live() {
            Some(parent)
        } else {
            self.nearest_live_ancestor(id)
        }
    }

    /// The place of `id` among what is shown beside it: a root by rank and then ID; a child of
    /// the node it is shown under by its place among that node's children; after those, a node
    /// listed under an ancestor of its parent, by rank and then ID.
    fn place(&self, id: NodeId, listing: bool) -> (u8, usize, String, Option<NodeId>) {
        let node = self.nodes[self.by_id[&id]].0;
        let by_rank = |class| (class, 0, node.rank.as_str().to_owned(), Some(id));
        let Some(parent) = self.parent(id) else {
            return by_rank(0);
        };
        if listing && !self.nodes[self.by_id[&parent]].0.is_live() {
            return by_rank(1);
        }
        // The world holds the children of one parent in sibling order.
        let position = self
            .world
            .nodes
            .iter()
            .filter(|(_, above)| *above == parent)
            .position(|(child, _)| child.id == id)
            .expect("a child of its parent");
        (0, position, String::new(), None)
    }

    /// The places from the root of the tree down to `id`.
    fn path(&self, id: NodeId, listing: bool) -> Vec<(u8, usize, String, Option<NodeId>)> {
        let mut path = vec![self.place(id, listing)];
        let mut at = id;
        while let Some(up) = if listing {
            self.effective_parent(at)
        } else {
            self.parent(at)
        } {
            path.push(self.place(up, listing));
            at = up;
        }
        path.reverse();
        path
    }

    /// Whether a default listing leaves the live node out because of what is above it: it has
    /// no live ancestor above some deleted node (below a deleted project). A node whose parent
    /// is deleted is listed under the nearest live ancestor whatever the kinds are, and is
    /// hidden when that ancestor is.
    fn hidden(&self, id: NodeId) -> bool {
        let mut at = id;
        let mut seen = HashSet::from([id]);
        while let Some(parent) = self.parent(at) {
            if !seen.insert(parent) {
                return false;
            }
            if self.nodes[self.by_id[&parent]].0.is_live() {
                at = parent;
                continue;
            }
            let Some(anchor) = self.nearest_live_ancestor(at) else {
                return true;
            };
            at = anchor;
        }
        false
    }

    fn workflow_of(&self, node: &Node) -> Option<&'a Workflow> {
        let flow = self.project_of(node.id)?.workflow?;
        self.world
            .workflows
            .iter()
            .find(|workflow| workflow.id == flow)
    }

    /// The status the node is shown with, and the category it has in its project's workflow.
    fn shown_status(&self, node: &Node) -> (Option<StatusId>, Option<StatusCategory>) {
        let Some(stored) = node.status else {
            return (None, None);
        };
        let Some(workflow) = self.workflow_of(node) else {
            return (Some(stored), None);
        };
        // The workflow that holds a status the project's workflow does not know: the one with
        // the lowest ID, when several do.
        let owner = self
            .world
            .workflows
            .iter()
            .filter(|other| other.id != workflow.id && other.status(stored).is_some())
            .min_by_key(|other| other.id);
        let shown = fallback_status(workflow, stored, owner);
        let category = shown
            .and_then(|shown| workflow.statuses.iter().find(|status| status.id == shown))
            .map(|status| status.category);
        (shown, category)
    }

    fn field(&self, id: keel_core::FieldId) -> Option<&'a FieldDef> {
        self.world
            .fields
            .iter()
            .find(|field| field.id == id && field.is_live())
    }

    /// The value of a custom field as it reads: `None` when there is none to see.
    fn value(node: &Node, def: &FieldDef) -> Option<FieldValue> {
        match read_value(def, node.field_values.get(&def.id)?) {
            FieldRead::Value(FieldValue::MultiSelect(options)) if options.is_empty() => None,
            FieldRead::Value(value) => Some(value),
            FieldRead::Empty | FieldRead::Invalid => None,
        }
    }

    /// The item `Query::ItemByKey` resolves `text` to, decided from the rules alone: the text is
    /// 2 to 10 ASCII letters, a hyphen and a number from 1 to `u32::MAX` without a sign or
    /// leading zeros, read with the letters upper-cased; the candidates are the items that hold
    /// the key as their key or in their aliases, and (unless `include_deleted`) are live and not
    /// below a deleted project; a current key comes before an alias, then the earlier by
    /// creation time, then by ID.
    pub fn item_by_key(&self, text: &str, include_deleted: bool) -> Option<NodeId> {
        let (prefix, digits) = text.split_once('-')?;
        let prefix_fits =
            (2..=10).contains(&prefix.len()) && prefix.chars().all(|c| c.is_ascii_alphabetic());
        let number_fits = digits.chars().all(|c| c.is_ascii_digit())
            && !digits.starts_with('0')
            && digits.parse::<u32>().is_ok();
        if !prefix_fits || !number_fits {
            return None;
        }
        let wanted = format!("{}-{digits}", prefix.to_ascii_uppercase());
        self.nodes
            .iter()
            .filter(|(node, _)| node.kind != NodeKind::Project)
            .filter(|(node, _)| include_deleted || (node.is_live() && !self.hidden(node.id)))
            .filter_map(|(node, _)| {
                let held_as = if node.key.to_string() == wanted {
                    0
                } else if node
                    .key_aliases
                    .iter()
                    .any(|alias| alias.to_string() == wanted)
                {
                    1
                } else {
                    return None;
                };
                Some((held_as, node.audit.created_at, node.id))
            })
            .min()
            .map(|(_, _, id)| id)
    }

    /// The IDs of the page `query` asks for.
    pub fn run(&self, query: &ItemQuery) -> Vec<NodeId> {
        self.rows(query).0.into_iter().map(|row| row.id).collect()
    }

    /// The rows of the page `query` asks for, and how many nodes the query matches in all.
    pub fn rows(&self, query: &ItemQuery) -> (Vec<RefRow>, usize) {
        let found = self.matching(query);
        let total = found.len();
        let from = usize::try_from(query.page.offset).unwrap();
        let limit = usize::try_from(query.page.limit).unwrap();
        let rows = found
            .into_iter()
            .skip(from)
            .take(limit)
            .map(|node| self.row(node, !query.include_deleted))
            .collect();
        (rows, total)
    }

    /// The facts a row of a listing shows `node` by; `listing` is a default listing.
    pub fn row(&self, node: &Node, listing: bool) -> RefRow {
        RefRow {
            id: node.id,
            shown_status: self.shown_status(node).0,
            shown_parent: if listing {
                self.effective_parent(node.id)
            } else {
                self.parent(node.id)
            },
            project: self
                .project_of(node.id)
                .expect("every node is in a project")
                .id,
        }
    }

    /// Every node the query matches, in the order it gives, whatever its page.
    fn matching(&self, query: &ItemQuery) -> Vec<&Node> {
        let mut found: Vec<&Node> = self
            .nodes
            .iter()
            .map(|(node, _)| *node)
            .filter(|node| {
                (query.include_deleted || (node.is_live() && !self.hidden(node.id)))
                    && self.matches(node, &query.filter, !query.include_deleted)
            })
            .collect();
        found.sort_by(|a, b| {
            for spec in &query.sort {
                let listing = !query.include_deleted;
                let (left, right) = (
                    self.key(a, spec.key, listing),
                    self.key(b, spec.key, listing),
                );
                let order = match (&left, &right) {
                    (Key::None, Key::None) => Ordering::Equal,
                    (Key::None, _) => Ordering::Greater,
                    (_, Key::None) => Ordering::Less,
                    _ => {
                        let order = left.partial_cmp(&right).unwrap_or(Ordering::Equal);
                        match spec.direction {
                            Direction::Ascending => order,
                            Direction::Descending => order.reverse(),
                        }
                    }
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id))
        });
        found
    }

    /// Whether `node` matches `filter`; `listing` is a default listing (without
    /// `include_deleted`), which places a node under its nearest live ancestor.
    fn matches(&self, node: &Node, filter: &Filter, listing: bool) -> bool {
        match filter {
            Filter::And(all) => all.iter().all(|filter| self.matches(node, filter, listing)),
            Filter::Or(any) => any.iter().any(|filter| self.matches(node, filter, listing)),
            Filter::Not(inner) => !self.matches(node, inner, listing),
            Filter::Predicate(predicate) => self.predicate(node, predicate, listing),
        }
    }

    fn predicate(&self, node: &Node, predicate: &Predicate, listing: bool) -> bool {
        match predicate {
            Predicate::Title { op, value } => text_matches(&node.title, *op, value),
            Predicate::Kind { kinds } => kinds.contains(&node.kind),
            Predicate::Project { projects } => self
                .project_of(node.id)
                .is_some_and(|project| projects.contains(&project.id)),
            Predicate::Parent { parent } => {
                let held = if listing {
                    self.effective_parent(node.id)
                } else {
                    self.parent(node.id)
                };
                held == *parent
            }
            Predicate::Status { statuses } => self
                .shown_status(node)
                .0
                .is_some_and(|shown| statuses.contains(&shown)),
            Predicate::StatusCategory { categories } => self
                .shown_status(node)
                .1
                .is_some_and(|category| categories.contains(&category)),
            Predicate::Assignee { people } => {
                people.iter().any(|person| node.assignees.contains(person))
            }
            Predicate::Unassigned => node.assignees.is_empty(),
            Predicate::Priority { priorities } => node
                .priority
                .is_some_and(|priority| priorities.contains(&priority)),
            Predicate::NoPriority => node.priority.is_none(),
            Predicate::StartDate { date } => date_matches(node.start_date, date),
            Predicate::DueDate { date } => date_matches(node.due_date, date),
            Predicate::Deleted { deleted } => node.is_live() != *deleted,
            Predicate::Custom { field, op } => self.custom(node, *field, op),
        }
    }

    fn custom(&self, node: &Node, field: keel_core::FieldId, op: &CustomOp) -> bool {
        let Some(def) = self.field(field) else {
            return matches!(op, CustomOp::IsEmpty);
        };
        let value = Self::value(node, def);
        match (op, value) {
            (CustomOp::IsEmpty, value) => value.is_none(),
            (
                CustomOp::Date {
                    date: DateFilter::Empty,
                },
                value,
            ) => def.field_type == FieldType::Date && value.is_none(),
            (
                CustomOp::Text { op, value: wanted },
                Some(FieldValue::Text(held) | FieldValue::Url(held)),
            ) => text_matches(&held, *op, wanted),
            (CustomOp::Number { op, value: wanted }, Some(FieldValue::Number(held))) => match op {
                Compare::Equals => held == *wanted,
                Compare::Greater => held > *wanted,
                Compare::GreaterOrEqual => held >= *wanted,
                Compare::Less => held < *wanted,
                Compare::LessOrEqual => held <= *wanted,
            },
            (CustomOp::Date { date }, Some(FieldValue::Date(held))) => {
                date_matches(Some(held), date)
            }
            (CustomOp::Options { options }, Some(FieldValue::SingleSelect(held))) => {
                options.contains(&held)
            }
            (CustomOp::Options { options }, Some(FieldValue::MultiSelect(held))) => {
                held.iter().any(|option| options.contains(option))
            }
            (CustomOp::People { people }, Some(FieldValue::Person(held))) => people.contains(&held),
            (CustomOp::Checkbox { value: wanted }, Some(FieldValue::Checkbox(held))) => {
                held == *wanted
            }
            _ => false,
        }
    }

    fn key(&self, node: &Node, key: SortKey, listing: bool) -> Key {
        let text = |text: &str| Key::Text(text.to_ascii_lowercase(), text.to_owned());
        let date = |date: Option<LocalDate>| {
            date.map_or(Key::None, |date| {
                Key::Text(date.to_string(), date.to_string())
            })
        };
        match key {
            SortKey::Title => text(&node.title),
            SortKey::Status => {
                let Some(shown) = self.shown_status(node).0 else {
                    return Key::None;
                };
                let Some(workflow) = self.workflow_of(node) else {
                    return Key::None;
                };
                let mut statuses: Vec<_> = workflow.statuses.iter().collect();
                statuses.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                statuses
                    .iter()
                    .position(|status| status.id == shown)
                    .map_or(Key::None, |at| Key::Number(at as f64))
            }
            SortKey::Priority => node.priority.map_or(Key::None, |priority| {
                Key::Number(match priority {
                    Priority::Low => 0.0,
                    Priority::Medium => 1.0,
                    Priority::High => 2.0,
                    Priority::Urgent => 3.0,
                })
            }),
            SortKey::StartDate => date(node.start_date),
            SortKey::DueDate => date(node.due_date),
            SortKey::CreatedAt => Key::Number(node.audit.created_at.as_millis() as f64),
            SortKey::UpdatedAt => Key::Number(node.audit.updated_at.as_millis() as f64),
            SortKey::DeletedAt => node.tombstone.as_ref().map_or(Key::None, |tombstone| {
                Key::Number(tombstone.deleted_at.as_millis() as f64)
            }),
            SortKey::Rank => Key::Text(node.rank.as_str().to_owned(), String::new()),
            SortKey::Tree => Key::Path(self.path(node.id, listing)),
            SortKey::Custom { field } => {
                let Some(def) = self.field(field) else {
                    return Key::None;
                };
                match Self::value(node, def) {
                    Some(FieldValue::Text(held) | FieldValue::Url(held)) => text(&held),
                    Some(FieldValue::Number(held)) => Key::Number(held),
                    Some(FieldValue::Date(held)) => date(Some(held)),
                    Some(FieldValue::Checkbox(held)) => Key::Number(f64::from(u8::from(held))),
                    Some(FieldValue::SingleSelect(held)) => {
                        let mut options: Vec<_> = def.options.iter().collect();
                        options.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
                        options
                            .iter()
                            .position(|option| option.id == held)
                            .map_or(Key::None, |at| Key::Number(at as f64))
                    }
                    Some(FieldValue::MultiSelect(_) | FieldValue::Person(_)) | None => Key::None,
                }
            }
        }
    }
}

fn text_matches(held: &str, op: TextOp, wanted: &str) -> bool {
    let (held, wanted) = (held.to_ascii_lowercase(), wanted.to_ascii_lowercase());
    match op {
        TextOp::Equals => held == wanted,
        TextOp::Contains => held.contains(&wanted),
    }
}

fn date_matches(held: Option<LocalDate>, filter: &DateFilter) -> bool {
    match (held, filter) {
        (None, DateFilter::Empty) => true,
        (None, _) | (Some(_), DateFilter::Empty) => false,
        (Some(held), DateFilter::Before { date }) => held < *date,
        (Some(held), DateFilter::After { date }) => held > *date,
        (Some(held), DateFilter::Between { from, to }) => held >= *from && held <= *to,
    }
}

//! The item commands. An item is an epic, task or subtask: a node of the tree under a project
//! (ARCHITECTURE.md section 4). Its display key comes from the counter its project carries, its
//! status from the project's workflow, and its place from two separate orders: the tree's
//! sibling order (`MoveItem`, and `after` when creating) and the `rank` that orders flat views
//! and board columns (`ReorderItem`). Neither changes the other.
//!
//! # Keys
//!
//! `CreateItem` reads the project's counter from the draft, gives the item that number and
//! writes the project with the counter one higher, in the same plan. A command that is refused
//! plans no write, so it leaves the counter where it was, and keys are gapless within one core
//! and within one batch. Two replicas that create items at the same time can take the same
//! number; repairing such duplicates after a merge is not done here.
//!
//! # Deleted items and what hangs below them
//!
//! A deleted item carries a tombstone and keeps its place. Its descendants are hidden with it
//! without being written to: restoring the item brings back every descendant that was not
//! deleted itself, and one that was deleted before its ancestor stays deleted. A hidden
//! descendant cannot be changed: every command that edits, moves, deletes or restores it, and
//! every create or move under a deleted node, is refused ([`ValidationError::AncestorDeleted`])
//! until the ancestor is restored. An edit of a deleted item is refused too
//! ([`ValidationError::EntityDeleted`]).
//!
//! # What changes nothing
//!
//! Setting what an item holds writes nothing and leaves its audit fields alone: the same
//! title, dates, priority, status, assignees, description, rank gap or place. Moves and
//! reorders are changes of position, not edits of the item, so they leave its audit fields
//! alone as well; the commit's metadata says who made them and when.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use keel_domain::{
    Audit, FieldId, IdSourceExt, ItemKey, LocalDate, Node, NodeId, NodeKey, NodeKind, NodeLookup,
    PersonId, Priority, Rank, Status, StatusId, Tombstone, TreeView, Workflow, WorkflowError,
    Write, allowed_parent, check_required, check_transition, fallback_status, initial_status,
    validate_raw, would_create_cycle,
};
use keel_store::WorkspaceDoc;

use super::{Draft, Env, Patch, Step};
use crate::error::{KeelError, ValidationError};
use crate::query::ItemDetail;

/// What `UpdateItem` carries besides the item's ID.
pub(super) struct Edit {
    pub title: Option<String>,
    pub start_date: Patch<LocalDate>,
    pub due_date: Patch<LocalDate>,
    pub priority: Patch<Priority>,
}

/// What `CreateItem` carries.
pub(super) struct NewItem {
    pub kind: NodeKind,
    pub parent: NodeId,
    pub title: String,
    pub after: Option<NodeId>,
    pub status: Option<StatusId>,
    pub assignees: BTreeSet<PersonId>,
    pub start_date: Option<LocalDate>,
    pub due_date: Option<LocalDate>,
    pub priority: Option<Priority>,
    pub fields: BTreeMap<FieldId, serde_json::Value>,
}

fn invalid(err: impl Into<ValidationError>) -> KeelError {
    KeelError::Validation(err.into())
}

fn entity_name(kind: NodeKind) -> &'static str {
    if kind == NodeKind::Project {
        "project"
    } else {
        "item"
    }
}

/// Checks the item against the domain rules, accepting what it already holds: an assignee who
/// was deleted since, or a status that was deleted from the workflow, stays on the item and
/// must not make an unrelated edit fail.
struct Kept<'a, 'd> {
    draft: &'a Draft<'d>,
    item: &'a Node,
}

impl NodeLookup for Kept<'_, '_> {
    fn is_live_person(&self, person: PersonId) -> bool {
        self.item.assignees.contains(&person) || NodeLookup::is_live_person(self.draft, person)
    }

    fn is_live_status(&self, status: StatusId) -> bool {
        self.item.status == Some(status) || NodeLookup::is_live_status(self.draft, status)
    }
}

/// The item with this ID, live or deleted, hidden or not.
fn existing(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    draft
        .node(id)?
        .filter(|node| node.kind != NodeKind::Project)
        .ok_or_else(|| KeelError::NotFound {
            entity: "item",
            id: id.to_string(),
        })
}

/// The nearest deleted ancestor of `id`.
fn deleted_ancestor(draft: &Draft, id: NodeId) -> Result<Option<NodeId>, KeelError> {
    let mut seen = HashSet::from([id]);
    let mut current = draft.parent(id);
    while let Some(parent) = current {
        if !seen.insert(parent) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {parent}"
            )));
        }
        if draft.node(parent)?.is_some_and(|node| !node.is_live()) {
            return Ok(Some(parent));
        }
        current = draft.parent(parent);
    }
    Ok(None)
}

/// A live item that no deleted ancestor hides: the only kind the edits apply to.
pub(super) fn editable(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    let item = existing(draft, id)?;
    if !item.is_live() {
        return Err(invalid(ValidationError::EntityDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    hidden_check(draft, &item)?;
    Ok(item)
}

fn hidden_check(draft: &Draft, node: &Node) -> Result<(), KeelError> {
    match deleted_ancestor(draft, node.id)? {
        Some(ancestor) => Err(invalid(ValidationError::AncestorDeleted {
            id: node.id.to_string(),
            ancestor,
        })),
        None => Ok(()),
    }
}

/// A project or item a new child or a moved item can go under: live, and not hidden.
fn visible_parent(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    let parent = draft.node(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "parent",
        id: id.to_string(),
    })?;
    if !parent.is_live() {
        return Err(invalid(ValidationError::EntityDeleted {
            entity: entity_name(parent.kind),
            id: id.to_string(),
        }));
    }
    hidden_check(draft, &parent)?;
    Ok(parent)
}

/// The project the node is in: the root above it.
pub(super) fn project_of(draft: &Draft, id: NodeId) -> Result<NodeId, KeelError> {
    let mut seen = HashSet::from([id]);
    let mut current = id;
    while let Some(parent) = draft.parent(current) {
        if !seen.insert(parent) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {parent}"
            )));
        }
        current = parent;
    }
    match draft.node(current)? {
        Some(root) if root.kind == NodeKind::Project => Ok(current),
        _ => Err(KeelError::Conflict(format!("{id} is not in a project"))),
    }
}

pub(super) fn workflow_of(draft: &Draft, project: &Node) -> Result<Workflow, KeelError> {
    let id = project
        .workflow
        .ok_or_else(|| invalid(ValidationError::ProjectWithoutWorkflow(project.id)))?;
    draft
        .workflow(id)?
        .ok_or_else(|| invalid(ValidationError::UnknownWorkflow(id)))
}

fn put(draft: &mut Draft, item: Node, steps: &mut Vec<Step>) {
    draft.set_item(item.clone());
    steps.push(Step::PutItem(item));
}

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    new: NewItem,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let parent = draft.node(new.parent)?.ok_or_else(|| KeelError::NotFound {
        entity: "parent",
        id: new.parent.to_string(),
    })?;
    if !allowed_parent(new.kind, parent.kind) {
        return Err(invalid(ValidationError::ParentKind {
            kind: new.kind,
            parent: parent.kind,
        }));
    }
    visible_parent(draft, new.parent)?;
    if let Some(anchor) = new.after
        && draft.parent(anchor) != Some(new.parent)
    {
        return Err(invalid(ValidationError::NotASibling {
            anchor,
            parent: new.parent,
        }));
    }
    let project_id = project_of(draft, new.parent)?;
    let project = draft
        .project(project_id)?
        .ok_or_else(|| KeelError::NotFound {
            entity: "project",
            id: project_id.to_string(),
        })?;
    let workflow = workflow_of(draft, &project)?;
    let status = match new.status {
        Some(status) => {
            live_status(&workflow, status)?;
            status
        }
        None => {
            initial_status(&workflow).ok_or_else(|| invalid(WorkflowError::NoLiveTodoStatus))?
        }
    };
    let (NodeKey::Project(prefix), Some(number)) = (&project.key, project.next_item_number) else {
        return Err(KeelError::Conflict(format!(
            "project {project_id} has no key prefix or item counter"
        )));
    };
    let key = ItemKey::new(prefix.clone(), number).map_err(invalid)?;
    let next = number
        .checked_add(1)
        .ok_or_else(|| invalid(ValidationError::ItemNumbersExhausted))?;
    let field_values = field_values(draft, &project, &new.fields)?;
    let rank = draft.rank_after_last(project_id)?;

    let item = Node {
        id: env.ids.next_id(),
        kind: new.kind,
        title: new.title,
        key: NodeKey::Item(key),
        key_aliases: Vec::new(),
        status: Some(status),
        workflow: None,
        enabled_fields: Vec::new(),
        next_item_number: None,
        assignees: new.assignees,
        start_date: new.start_date,
        due_date: new.due_date,
        priority: new.priority,
        rank: rank.clone(),
        field_values,
        attachments: Vec::new(),
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    item.validate(&*draft).map_err(invalid)?;

    steps.push(Step::CreateItem {
        node: item.clone(),
        parent: new.parent,
        after: new.after,
    });
    let counted = Node {
        next_item_number: Some(next),
        ..project
    };
    steps.push(Step::PutProject(counted.clone()));
    draft.set_project(counted);
    draft.parents.insert(item.id, new.parent);
    draft.note_rank(project_id, &rank);
    draft.set_item(item);
    Ok(())
}

/// Checks that `status` is a live status of `workflow`.
pub(super) fn live_status(workflow: &Workflow, status: StatusId) -> Result<(), KeelError> {
    match workflow.status(status) {
        None => Err(invalid(WorkflowError::UnknownStatus(status))),
        Some(found) if !found.is_live() => Err(invalid(WorkflowError::StatusNotLive(status))),
        Some(_) => Ok(()),
    }
}

/// The custom field values a new item stores: each given value validated for its field, which
/// must be enabled for the project, and each live enabled field that is required given one.
fn field_values(
    draft: &Draft,
    project: &Node,
    given: &BTreeMap<FieldId, serde_json::Value>,
) -> Result<BTreeMap<FieldId, serde_json::Value>, KeelError> {
    if let Some(field) = given
        .keys()
        .find(|field| !project.enabled_fields.contains(field))
    {
        return Err(invalid(ValidationError::FieldNotEnabled(*field)));
    }
    let mut stored = BTreeMap::new();
    for field in &project.enabled_fields {
        let definition = draft.field(*field)?;
        match (given.get(field), definition) {
            (Some(raw), Some(definition)) => {
                let value = validate_raw(&definition, raw, draft).map_err(invalid)?;
                check_required(&definition, Some(&value), Write::Create).map_err(invalid)?;
                stored.insert(*field, value.to_json());
            }
            (Some(_), None) => {
                return Err(KeelError::NotFound {
                    entity: "field",
                    id: field.to_string(),
                });
            }
            (None, Some(definition)) => {
                check_required(&definition, None, Write::Create).map_err(invalid)?;
            }
            (None, None) => {}
        }
    }
    Ok(stored)
}

pub(super) fn update(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    edit: Edit,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    let updated = Node {
        title: edit.title.unwrap_or_else(|| current.title.clone()),
        start_date: edit.start_date.apply(current.start_date),
        due_date: edit.due_date.apply(current.due_date),
        priority: edit.priority.apply(current.priority),
        ..current.clone()
    };
    if updated == current {
        return Ok(());
    }
    changed(draft, env, &current, updated, steps)
}

/// Validates `updated`, an edit of `current`, stamps the edit and plans the write.
pub(super) fn changed(
    draft: &mut Draft,
    env: &Env,
    current: &Node,
    updated: Node,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let updated = Node {
        audit: current.audit.touched(env.at, env.by),
        ..updated
    };
    updated
        .validate(&Kept {
            draft,
            item: current,
        })
        .map_err(invalid)?;
    put(draft, updated, steps);
    Ok(())
}

pub(super) fn set_description(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    text: String,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    let held = match draft.descriptions.get(&id) {
        Some(held) => held.clone(),
        None => draft.doc.description_text(id)?,
    };
    if held == text {
        return Ok(());
    }
    let touched = Node {
        audit: current.audit.touched(env.at, env.by),
        ..current
    };
    put(draft, touched, steps);
    draft.descriptions.insert(id, text.clone());
    steps.push(Step::SetDescription { id, text });
    Ok(())
}

pub(super) fn set_status(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    status: StatusId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    let project = draft
        .project(project_of(draft, id)?)?
        .ok_or_else(|| KeelError::Conflict(format!("{id} is not in a project")))?;
    let workflow = workflow_of(draft, &project)?;
    // An item whose status was deleted, or came from another workflow, moves from the status
    // the workflow shows it with.
    let from = current
        .status
        .and_then(|held| fallback_status(&workflow, held, None))
        .or_else(|| initial_status(&workflow))
        .ok_or_else(|| invalid(WorkflowError::NoLiveTodoStatus))?;
    let live = workflow.status(status).is_some_and(Status::is_live);
    if !live || from != status {
        check_transition(&workflow, from, status).map_err(invalid)?;
    }
    if current.status == Some(status) {
        return Ok(());
    }
    let updated = Node {
        status: Some(status),
        ..current.clone()
    };
    changed(draft, env, &current, updated, steps)
}

pub(super) fn set_assignees(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    persons: BTreeSet<PersonId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    if current.assignees == persons {
        return Ok(());
    }
    let updated = Node {
        assignees: persons,
        ..current.clone()
    };
    changed(draft, env, &current, updated, steps)
}

pub(super) fn move_item(
    draft: &mut Draft,
    id: NodeId,
    new_parent: NodeId,
    after: Option<NodeId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let item = editable(draft, id)?;
    let parent = draft.node(new_parent)?.ok_or_else(|| KeelError::NotFound {
        entity: "parent",
        id: new_parent.to_string(),
    })?;
    if would_create_cycle(&*draft, id, new_parent) {
        return Err(invalid(ValidationError::MoveIntoOwnSubtree {
            id,
            parent: new_parent,
        }));
    }
    if !allowed_parent(item.kind, parent.kind) {
        return Err(invalid(ValidationError::ParentKind {
            kind: item.kind,
            parent: parent.kind,
        }));
    }
    visible_parent(draft, new_parent)?;
    if project_of(draft, id)? != project_of(draft, new_parent)? {
        return Err(invalid(ValidationError::OtherProject {
            node: id,
            other: new_parent,
        }));
    }
    if let Some(anchor) = after
        && (anchor == id || draft.parent(anchor) != Some(new_parent))
    {
        return Err(invalid(ValidationError::NotASibling {
            anchor,
            parent: new_parent,
        }));
    }
    draft.parents.insert(id, new_parent);
    steps.push(Step::MoveItem {
        id,
        parent: new_parent,
        after,
    });
    Ok(())
}

pub(super) fn reorder(
    draft: &mut Draft,
    id: NodeId,
    between: (Option<NodeId>, Option<NodeId>),
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    let project = project_of(draft, id)?;
    let lower = neighbour(draft, id, project, between.0)?;
    let upper = neighbour(draft, id, project, between.1)?;
    let lower = lower.as_ref().map(|node| &node.rank);
    let upper = upper.as_ref().map(|node| &node.rank);
    if lower.is_none_or(|lower| *lower < current.rank)
        && upper.is_none_or(|upper| current.rank < *upper)
    {
        return Ok(());
    }
    let rank = Rank::place(lower, upper).map_err(invalid)?;
    draft.note_rank(project, &rank);
    put(draft, Node { rank, ..current }, steps);
    Ok(())
}

/// The item a reorder is relative to: another item of the same project.
fn neighbour(
    draft: &Draft,
    id: NodeId,
    project: NodeId,
    neighbour: Option<NodeId>,
) -> Result<Option<Node>, KeelError> {
    let Some(other) = neighbour else {
        return Ok(None);
    };
    let found = draft
        .node(other)?
        .filter(|node| other != id && node.kind != NodeKind::Project)
        .ok_or_else(|| invalid(ValidationError::NotANeighbour(other)))?;
    if project_of(draft, other)? != project {
        return Err(invalid(ValidationError::NotANeighbour(other)));
    }
    Ok(Some(found))
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    hidden_check(draft, &current)?;
    put(
        draft,
        Node {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    Ok(())
}

pub(super) fn restore(
    draft: &mut Draft,
    id: NodeId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(invalid(ValidationError::NotDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    hidden_check(draft, &current)?;
    put(
        draft,
        Node {
            tombstone: None,
            ..current
        },
        steps,
    );
    Ok(())
}

/// The item with this ID. Without `include_deleted`, a deleted item and one hidden by a deleted
/// ancestor read as absent; a project is never an item.
pub(crate) fn get_item(
    doc: &WorkspaceDoc,
    id: NodeId,
    include_deleted: bool,
) -> Result<Option<ItemDetail>, KeelError> {
    let draft = Draft::new(doc);
    let Some(node) = doc
        .get_node(id)?
        .filter(|node| node.kind != NodeKind::Project)
    else {
        return Ok(None);
    };
    if !include_deleted && (!node.is_live() || deleted_ancestor(&draft, id)?.is_some()) {
        return Ok(None);
    }
    let parent = doc
        .parent(id)
        .ok_or_else(|| KeelError::Storage(format!("item {id} has no parent")))?;
    Ok(Some(ItemDetail {
        node,
        parent,
        description: doc.description_text(id)?,
    }))
}

/// The children of a project or item in the tree's sibling order. Without `include_deleted`
/// the deleted children are left out, and so is every child of a node that is deleted or hidden
/// by a deleted ancestor.
pub(crate) fn list_children(
    doc: &WorkspaceDoc,
    parent: NodeId,
    include_deleted: bool,
) -> Result<Vec<Node>, KeelError> {
    let draft = Draft::new(doc);
    let node = doc.get_node(parent)?.ok_or_else(|| KeelError::NotFound {
        entity: "node",
        id: parent.to_string(),
    })?;
    if !include_deleted && (!node.is_live() || deleted_ancestor(&draft, parent)?.is_some()) {
        return Ok(Vec::new());
    }
    let mut children = Vec::new();
    for child in doc.children(Some(parent))? {
        if let Some(found) = doc.get_node(child)?
            && (include_deleted || found.is_live())
        {
            children.push(found);
        }
    }
    Ok(children)
}

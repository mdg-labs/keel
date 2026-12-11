//! The workflow commands: editing a workflow's statuses and switching the workflow a project
//! follows (ARCHITECTURE.md section 4, Q13). The domain rules of `keel-domain` decide what a
//! valid workflow is; every edit here builds the workflow it would leave and checks it with
//! [`Workflow::validate`] before it plans a write, so a refused edit writes nothing.
//!
//! # Finding the workflow
//!
//! A status ID belongs to one workflow, so the commands that act on a status name only the
//! status and find the workflow that holds it. A workflow or a status that is deleted cannot be
//! edited ([`ValidationError::EntityDeleted`]), and deleting a deleted status is refused
//! ([`ValidationError::AlreadyDeleted`]). No command deletes a workflow, so the default
//! workflow a project without an explicit one gets (the oldest live workflow by
//! `(created_at, id)`) cannot change under it.
//!
//! # What changes nothing
//!
//! Setting what a workflow holds writes nothing and leaves its audit fields alone: the same
//! name, category or allow-list, or a rank that is already between the neighbours. An edit that
//! changes something touches the workflow's audit fields.
//!
//! # Deleting a status
//!
//! `DeleteStatus` writes the tombstone and moves the items in the same plan, so one commit holds
//! both. The items that move are every item, in every project (live or deleted) that follows the
//! workflow, whose status is the deleted one. That includes deleted items and items hidden under
//! a deleted ancestor: the commands refuse to write to those, but leaving them on a deleted
//! status would bring back an item on a status its workflow no longer has when it is restored.
//! Each moved item gets the target status and its audit fields touched, as for any edit of its
//! status. The workflow's allow-list does not apply: this is the workflow re-homing the items of
//! a status it no longer has, not a move a person makes, and an item may not have an allowed
//! way out of the status. Transitions that name the deleted status stay in the list and allow
//! nothing, because a transition needs live ends; the next `SetTransitions` drops them. Items
//! of a project that follows another workflow are left alone.
//!
//! # Switching a project's workflow
//!
//! `SetProjectWorkflow` moves every item of the project, deleted and hidden ones included, to
//! the mapped status of the status the item is shown with in the old workflow
//! ([`fallback_status_among`]), so the mapping asks for no status that only deleted items hold
//! unless the old workflow still shows them with it. The project's `workflow` field and every
//! item status change in the same plan. Asking for the workflow the project already follows is
//! refused, as the domain rule says: a switch needs a mapping and the caller's view is stale.
//! The new workflow's allow-list does not apply to the move.
//!
//! # Scale
//!
//! A command reads the whole node list a fixed number of times, however many items move: twice
//! for `DeleteStatus` (the projects, then the items), once for `SetProjectWorkflow` (the items)
//! and not at all for the other commands. Every moved item is one step of the one commit, not a
//! commit of its own.

use std::collections::{BTreeMap, BTreeSet};

use keel_domain::{
    Audit, IdSourceExt, Node, NodeId, NodeKind, Rank, Status, StatusCategory, StatusId, Tombstone,
    Workflow, WorkflowError, WorkflowId, WorkspaceRead, fallback_status_among, initial_status,
    validate_status_mapping,
};
use serde::{Deserialize, Serialize};

use super::item::{live_status, workflow_of};
use super::{Draft, Env, Step};
use crate::error::{KeelError, ValidationError};

/// A status to add to a new workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct NewStatus {
    pub name: String,
    pub category: StatusCategory,
    /// A display color token; the core does not interpret it.
    pub color: String,
}

fn invalid(err: impl Into<ValidationError>) -> KeelError {
    KeelError::Validation(err.into())
}

fn put(draft: &mut Draft, workflow: Workflow, steps: &mut Vec<Step>) {
    draft.set_workflow(workflow.clone());
    steps.push(Step::PutWorkflow(workflow));
}

/// The live workflow with this ID.
fn editable_workflow(draft: &Draft, id: WorkflowId) -> Result<Workflow, KeelError> {
    let workflow = draft.workflow(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "workflow",
        id: id.to_string(),
    })?;
    live(workflow)
}

fn live(workflow: Workflow) -> Result<Workflow, KeelError> {
    if workflow.is_live() {
        Ok(workflow)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "workflow",
            id: workflow.id.to_string(),
        }))
    }
}

/// The live workflow that holds the status, whether the status is live or not.
fn workflow_with(draft: &Draft, status: StatusId) -> Result<Workflow, KeelError> {
    let workflow = draft
        .workflows()?
        .into_iter()
        .find(|workflow| workflow.status(status).is_some())
        .ok_or_else(|| KeelError::NotFound {
            entity: "status",
            id: status.to_string(),
        })?;
    live(workflow)
}

/// The live workflow that holds the live status.
fn workflow_of_live_status(draft: &Draft, status: StatusId) -> Result<Workflow, KeelError> {
    let workflow = workflow_with(draft, status)?;
    if workflow.status(status).is_some_and(Status::is_live) {
        Ok(workflow)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "status",
            id: status.to_string(),
        }))
    }
}

/// Plans the write of `updated`, an edit of `current`: nothing when it changes nothing, and
/// otherwise the workflow stamped and checked against the domain rules.
fn edited(
    draft: &mut Draft,
    env: &Env,
    current: &Workflow,
    updated: Workflow,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    if updated == *current {
        return Ok(());
    }
    let updated = Workflow {
        audit: current.audit.touched(env.at, env.by),
        ..updated
    };
    updated.validate().map_err(invalid)?;
    put(draft, updated, steps);
    Ok(())
}

/// `current` with `change` applied to the status `id`.
fn with_status(current: &Workflow, id: StatusId, change: impl FnOnce(&mut Status)) -> Workflow {
    let mut updated = current.clone();
    if let Some(status) = updated.statuses.iter_mut().find(|status| status.id == id) {
        change(status);
    }
    updated
}

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    name: String,
    statuses: Vec<NewStatus>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let id: WorkflowId = env.ids.next_id();
    let mut previous: Option<Rank> = None;
    let mut made = Vec::with_capacity(statuses.len());
    for new in statuses {
        let rank = previous.as_ref().map_or_else(Rank::first, Rank::after);
        previous = Some(rank.clone());
        made.push(Status {
            id: env.ids.next_id(),
            name: new.name,
            category: new.category,
            color: new.color,
            rank,
            tombstone: None,
        });
    }
    let workflow = Workflow {
        id,
        name,
        statuses: made,
        transitions: None,
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    workflow.validate().map_err(invalid)?;
    put(draft, workflow, steps);
    Ok(())
}

pub(super) fn rename(
    draft: &mut Draft,
    env: &Env,
    id: WorkflowId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_workflow(draft, id)?;
    let updated = Workflow {
        name,
        ..current.clone()
    };
    edited(draft, env, &current, updated, steps)
}

pub(super) fn add_status(
    draft: &mut Draft,
    env: &Env,
    workflow: WorkflowId,
    new: NewStatus,
    after: Option<StatusId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_workflow(draft, workflow)?;
    let rank = match after {
        None => current
            .statuses
            .iter()
            .map(|status| &status.rank)
            .max()
            .map_or_else(Rank::first, Rank::after),
        Some(anchor) => {
            live_status(&current, anchor)?;
            let live = current.live_statuses();
            let at = live.iter().position(|status| status.id == anchor);
            let lower = at.map(|at| &live[at].rank);
            let upper = at.and_then(|at| live.get(at + 1)).map(|next| &next.rank);
            Rank::place(lower, upper).map_err(invalid)?
        }
    };
    let mut updated = current.clone();
    updated.statuses.push(Status {
        id: env.ids.next_id(),
        name: new.name,
        category: new.category,
        color: new.color,
        rank,
        tombstone: None,
    });
    edited(draft, env, &current, updated, steps)
}

pub(super) fn rename_status(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let updated = with_status(&current, status, |found| found.name = name);
    edited(draft, env, &current, updated, steps)
}

pub(super) fn set_category(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    category: StatusCategory,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let updated = with_status(&current, status, |found| found.category = category);
    edited(draft, env, &current, updated, steps)
}

pub(super) fn reorder_status(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    between: (Option<StatusId>, Option<StatusId>),
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let held = current
        .status(status)
        .map(|found| found.rank.clone())
        .ok_or_else(|| invalid(WorkflowError::UnknownStatus(status)))?;
    let lower = neighbour(&current, status, between.0)?;
    let upper = neighbour(&current, status, between.1)?;
    if lower.as_ref().is_none_or(|lower| *lower < held)
        && upper.as_ref().is_none_or(|upper| held < *upper)
    {
        return Ok(());
    }
    let rank = Rank::place(lower.as_ref(), upper.as_ref()).map_err(invalid)?;
    let updated = with_status(&current, status, |found| found.rank = rank);
    edited(draft, env, &current, updated, steps)
}

/// The rank of the live status a reorder is relative to: another status of the same workflow.
fn neighbour(
    workflow: &Workflow,
    status: StatusId,
    neighbour: Option<StatusId>,
) -> Result<Option<Rank>, KeelError> {
    let Some(other) = neighbour else {
        return Ok(None);
    };
    if other == status {
        return Err(invalid(ValidationError::StatusNotANeighbour(other)));
    }
    live_status(workflow, other)?;
    Ok(workflow.status(other).map(|found| found.rank.clone()))
}

pub(super) fn set_transitions(
    draft: &mut Draft,
    env: &Env,
    workflow: WorkflowId,
    transitions: Option<Vec<(StatusId, StatusId)>>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_workflow(draft, workflow)?;
    let wanted: Option<BTreeSet<(StatusId, StatusId)>> =
        transitions.map(|pairs| pairs.into_iter().collect());
    for &(from, to) in wanted.iter().flatten() {
        live_status(&current, from)?;
        live_status(&current, to)?;
    }
    let held: Option<BTreeSet<(StatusId, StatusId)>> = current
        .transitions
        .as_ref()
        .map(|pairs| pairs.iter().copied().collect());
    if held == wanted {
        return Ok(());
    }
    let updated = Workflow {
        transitions: wanted.map(|pairs| pairs.into_iter().collect()),
        ..current.clone()
    };
    edited(draft, env, &current, updated, steps)
}

pub(super) fn delete_status(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    move_items_to: StatusId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = workflow_with(draft, status)?;
    if !current.status(status).is_some_and(Status::is_live) {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "status",
            id: status.to_string(),
        }));
    }
    current.check_delete_status(status).map_err(invalid)?;
    if move_items_to == status {
        return Err(invalid(ValidationError::MoveToDeletedStatus(status)));
    }
    live_status(&current, move_items_to)?;

    let mut updated = current.clone();
    updated
        .delete_status(status, Tombstone::new(env.at, env.by))
        .map_err(invalid)?;
    updated.validate().map_err(invalid)?;

    // Every project that follows the workflow, deleted ones too: a restored project must not
    // hold an item on a deleted status.
    let following: BTreeSet<NodeId> = draft
        .projects()?
        .into_iter()
        .filter(|project| project.workflow == Some(current.id))
        .map(|project| project.id)
        .collect();
    let mut by_project = items_by_project(draft)?;
    let mut moved = Vec::new();
    for project in &following {
        for item in by_project.remove(project).unwrap_or_default() {
            if item.status == Some(status) {
                moved.push(item);
            }
        }
    }

    put(draft, updated, steps);
    for item in moved {
        move_item_status(draft, env, item, move_items_to, steps);
    }
    Ok(())
}

pub(super) fn set_project_workflow(
    draft: &mut Draft,
    env: &Env,
    project: NodeId,
    workflow: WorkflowId,
    mapping: &BTreeMap<StatusId, StatusId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = draft.project(project)?.ok_or_else(|| KeelError::NotFound {
        entity: "project",
        id: project.to_string(),
    })?;
    if !current.is_live() {
        return Err(invalid(ValidationError::EntityDeleted {
            entity: "project",
            id: project.to_string(),
        }));
    }
    let old = workflow_of(draft, &current)?;
    let new = draft
        .workflow(workflow)?
        .ok_or_else(|| invalid(ValidationError::UnknownWorkflow(workflow)))?;

    let items = items_by_project(draft)?
        .remove(&project)
        .unwrap_or_default();
    // The status each item is shown with in the old workflow; an item that holds a deleted
    // status, or none, is mapped from the status it falls back to.
    let workflows = draft.workflows()?;
    let mut shown = Vec::with_capacity(items.len());
    for item in items {
        let from = item
            .status
            .and_then(|held| fallback_status_among(&old, held, &workflows))
            .or_else(|| initial_status(&old))
            .ok_or_else(|| invalid(WorkflowError::NoLiveTodoStatus))?;
        shown.push((item, from));
    }
    let used: BTreeSet<StatusId> = shown.iter().map(|(_, from)| *from).collect();
    validate_status_mapping(&old, &new, mapping, &used).map_err(invalid)?;

    let switched = Node {
        workflow: Some(new.id),
        audit: current.audit.touched(env.at, env.by),
        ..current
    };
    switched.validate(&*draft).map_err(ValidationError::from)?;
    draft.set_project(switched.clone());
    steps.push(Step::PutProject(switched));
    for (item, from) in shown {
        if let Some(&to) = mapping.get(&from) {
            move_item_status(draft, env, item, to, steps);
        }
    }
    Ok(())
}

/// Plans `item` holding `status`, when it holds something else, with its audit fields touched.
fn move_item_status(
    draft: &mut Draft,
    env: &Env,
    item: Node,
    status: StatusId,
    steps: &mut Vec<Step>,
) {
    if item.status == Some(status) {
        return;
    }
    let moved = Node {
        status: Some(status),
        audit: item.audit.touched(env.at, env.by),
        ..item
    };
    draft.set_item(moved.clone());
    steps.push(Step::PutItem(moved));
}

/// Every item of the document as the commands so far would leave it, deleted and hidden ones
/// included, grouped by the project at the root above it.
pub(super) fn items_by_project(draft: &Draft) -> Result<BTreeMap<NodeId, Vec<Node>>, KeelError> {
    let mut nodes: BTreeMap<NodeId, (Node, Option<NodeId>)> = BTreeMap::new();
    for entry in draft.doc.nodes()? {
        nodes.insert(entry.node.id, (entry.node, entry.parent));
    }
    for (id, item) in &draft.items {
        let parent = nodes.get(id).and_then(|(_, parent)| *parent);
        nodes.insert(*id, (item.clone(), parent));
    }
    for (id, parent) in &draft.parents {
        if let Some(entry) = nodes.get_mut(id) {
            entry.1 = Some(*parent);
        }
    }
    let mut grouped: BTreeMap<NodeId, Vec<Node>> = BTreeMap::new();
    for (id, (node, _)) in &nodes {
        if node.kind == NodeKind::Project {
            continue;
        }
        let mut root = *id;
        let mut hops = 0;
        while let Some(parent) = nodes.get(&root).and_then(|(_, parent)| *parent) {
            root = parent;
            hops += 1;
            if hops > nodes.len() {
                return Err(KeelError::Conflict(format!(
                    "the tree has a loop through {id}"
                )));
            }
        }
        if nodes
            .get(&root)
            .is_some_and(|(top, _)| top.kind == NodeKind::Project)
        {
            grouped.entry(root).or_default().push(node.clone());
        }
    }
    Ok(grouped)
}

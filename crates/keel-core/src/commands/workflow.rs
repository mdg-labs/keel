//! The workflow commands: editing a workflow's statuses and switching the workflow a project
//! follows (ARCHITECTURE.md section 4, Q13). The domain rules of `keel-domain` decide what a
//! valid workflow is; every edit here builds the workflow it would leave and checks it with
//! [`Workflow::validate_edit`] before it plans a write, so a refused edit writes nothing.
//!
//! # A workflow a merge left without a `todo` or `done` status
//!
//! Two replicas that each take a different one of the last two live statuses of a category away
//! leave the merged workflow without one (ARCHITECTURE.md section 4.1). An edit of such a
//! workflow is judged by what it takes away: it is refused for a missing category only when the
//! workflow had a live status in it and the edit leaves none, so renaming, reordering and
//! setting the allow-list work, and adding a status of the category, or moving one into it,
//! brings the category back. `CreateItem` without a status, which starts the item in the
//! first live `todo` status, is refused while there is none; with a live status given it works.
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
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `RenameWorkflow` | `RenameWorkflow` with the old name |
//! | `RenameStatus` | `RenameStatus` with the old name |
//! | `ReorderStatus` | `ReorderStatus` between the live statuses that were right below and above it |
//! | `SetStatusCategory` | `SetStatusCategory` with the old category |
//! | `SetTransitions` | `SetTransitions` with the old allow-list (`None` allows every move) |
//!
//! An edit that changes nothing has none. These commands have none whatever they change, since no
//! command brings back what they remove or rewrites the items back: `CreateWorkflow` (no command
//! deletes a workflow), `AddStatus` (the command that takes a status away, `DeleteStatus`, needs a
//! status to move the items to, and none brings a deleted status back), `DeleteStatus` and
//! `SetProjectWorkflow` (they move the items of a status, or of a project, to other statuses).
//!
//! Some changes of the commands that have inverses have none either, rather than one that puts
//! back something else:
//!
//! * `ReorderStatus` of a status that has no place a rank between two live neighbours gives back
//!   whatever rank values they have when the inverse runs (a batch undoes its commands in the
//!   opposite order, which gives statuses other rank values in the same order): another status,
//!   live or deleted, has a rank from that of the live status right below it to that of the one
//!   right above it (the ends of the list are no bound), those two excepted, which is a deleted
//!   status in the gap or beyond the end the status sat at, or a status that shares a rank with
//!   it or with a neighbour;
//! * `SetTransitions` over an allow-list that names a deleted status (the next `SetTransitions`
//!   drops such pairs, and one that names a deleted status is refused), or that lists a pair twice
//!   or out of order (the command stores the pairs sorted and without repeats).
//!
//! An inverse is an ordinary command and is refused when the workflow or status has been deleted
//! since, when a name it restores is held by another live status of the workflow, or when a
//! category it restores would leave the workflow without a live `todo` or `done` status.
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
use super::{Command, Draft, Env, Inverse, Ranked, Step, reorder_inverse};
use crate::error::{KeelError, ValidationError};

/// A status to add to a new workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(deny_unknown_fields)]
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
/// otherwise the workflow stamped and checked against the domain rules. Says whether it wrote.
fn edited(
    draft: &mut Draft,
    env: &Env,
    current: &Workflow,
    updated: Workflow,
    steps: &mut Vec<Step>,
) -> Result<bool, KeelError> {
    if updated == *current {
        return Ok(false);
    }
    let updated = Workflow {
        audit: current.audit.touched(env.at, env.by),
        ..updated
    };
    updated.validate_edit(current).map_err(invalid)?;
    put(draft, updated, steps);
    Ok(true)
}

/// The inverse of an edit: `undo` when it wrote something, nothing to undo when it did not.
fn undoing(changed: bool, undo: impl FnOnce() -> Command) -> Inverse {
    if changed {
        Inverse::Command(undo())
    } else {
        Inverse::Nothing
    }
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
) -> Result<Inverse, KeelError> {
    let current = editable_workflow(draft, id)?;
    let updated = Workflow {
        name,
        ..current.clone()
    };
    let changed = edited(draft, env, &current, updated, steps)?;
    Ok(undoing(changed, || Command::RenameWorkflow {
        id,
        name: current.name.clone(),
    }))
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
    edited(draft, env, &current, updated, steps)?;
    Ok(())
}

pub(super) fn rename_status(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let old = status_in(&current, status)?.name.clone();
    let updated = with_status(&current, status, |found| found.name = name);
    let changed = edited(draft, env, &current, updated, steps)?;
    Ok(undoing(changed, || Command::RenameStatus {
        status,
        name: old,
    }))
}

fn status_in(workflow: &Workflow, status: StatusId) -> Result<&Status, KeelError> {
    workflow
        .status(status)
        .ok_or_else(|| invalid(WorkflowError::UnknownStatus(status)))
}

pub(super) fn set_category(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    category: StatusCategory,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let old = status_in(&current, status)?.category;
    let updated = with_status(&current, status, |found| found.category = category);
    let changed = edited(draft, env, &current, updated, steps)?;
    Ok(undoing(changed, || Command::SetStatusCategory {
        status,
        category: old,
    }))
}

pub(super) fn reorder_status(
    draft: &mut Draft,
    env: &Env,
    status: StatusId,
    between: (Option<StatusId>, Option<StatusId>),
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = workflow_of_live_status(draft, status)?;
    let held = status_in(&current, status)?.rank.clone();
    let lower = neighbour(&current, status, between.0)?;
    let upper = neighbour(&current, status, between.1)?;
    if lower.as_ref().is_none_or(|lower| *lower < held)
        && upper.as_ref().is_none_or(|upper| held < *upper)
    {
        return Ok(Inverse::Nothing);
    }
    let rank = Rank::place(lower.as_ref(), upper.as_ref()).map_err(invalid)?;
    let others: Vec<Ranked<StatusId>> = current
        .statuses
        .iter()
        .filter(|other| other.id != status)
        .map(|other| Ranked {
            id: other.id,
            rank: other.rank.clone(),
            live: other.is_live(),
        })
        .collect();
    let inverse = reorder_inverse(&held, &others);
    let updated = with_status(&current, status, |found| found.rank = rank);
    edited(draft, env, &current, updated, steps)?;
    Ok(inverse.map_or(Inverse::Unavailable, |between| {
        Inverse::Command(Command::ReorderStatus { status, between })
    }))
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
) -> Result<Inverse, KeelError> {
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
        return Ok(Inverse::Nothing);
    }
    let inverse = transitions_inverse(&current);
    let updated = Workflow {
        transitions: wanted.map(|pairs| pairs.into_iter().collect()),
        ..current.clone()
    };
    edited(draft, env, &current, updated, steps)?;
    Ok(inverse)
}

/// What sets the allow-list `current` holds back, exactly as it is stored. `SetTransitions` stores
/// the pairs sorted and without repeats and accepts only live ends, so a list that is stored
/// otherwise, or names a deleted status, cannot be set again: no inverse.
fn transitions_inverse(current: &Workflow) -> Inverse {
    let Some(pairs) = &current.transitions else {
        return Inverse::Command(Command::SetTransitions {
            workflow: current.id,
            transitions: None,
        });
    };
    let canonical = pairs.windows(2).all(|two| two[0] < two[1]);
    let live = |status: StatusId| current.status(status).is_some_and(Status::is_live);
    if canonical && pairs.iter().all(|&(from, to)| live(from) && live(to)) {
        Inverse::Command(Command::SetTransitions {
            workflow: current.id,
            transitions: Some(pairs.clone()),
        })
    } else {
        Inverse::Unavailable
    }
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
    updated.validate_edit(&current).map_err(invalid)?;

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
    for (id, project) in &draft.projects {
        nodes.insert(*id, (project.clone(), None));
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

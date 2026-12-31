//! The item commands. An item is an epic, task or subtask: a node of the tree under a project
//! (ARCHITECTURE.md section 4). Its display key comes from the counter its project carries, its
//! status from the project's workflow, and its place from two separate orders: the tree's
//! sibling order (`MoveItem`, and `place` when creating) and the `rank` that orders flat views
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
//! A deleted item carries a tombstone and keeps its place, and deleting it marks every
//! descendant it has at that moment (`deleted_with` names the deleted item; see `keel-store`).
//! A deleted descendant is as deleted as the item: it is listed nowhere and refuses every
//! command ([`ValidationError::EntityDeleted`]). Restoring the item clears its tombstone and
//! every mark that names it, wherever in the project the marked node is now (a node another
//! replica moved out of the subtree while the item was being deleted comes back too), so exactly
//! the nodes it deleted come back, and a descendant that was deleted on its own, before or at
//! the same time, stays deleted. A node marked by two deletions holds one mark, the one written
//! last: restoring the node it names clears it, and restoring the other leaves it deleted
//! until then. Both commands are one commit, whatever the size of the subtree; deleting reads
//! the subtree and restoring reads the nodes of the project.
//!
//! A node that is live below a deleted one got there by some other change: it was moved under
//! the node, or created there, by a replica that had not seen the deletion, or it is a marked
//! node that was restored on its own while the node above it was still deleted. It is not
//! hidden: it is shown under its nearest live ancestor, whatever its kind
//! ([`keel_domain::placement`]), is read and changed like any other, and returns under its
//! parent when the parent is restored. When the hierarchy does not allow its kind under the
//! node it is shown under (a subtask below a deleted task is shown under the epic) it is a
//! misplaced node: shown as it is, with the `misplaced` marker, and moved by nobody; moving it
//! under a node that allows it ([`MoveItem`](crate::Command::MoveItem), which checks the new
//! parent as for any item) clears the condition, and every other command applies to it as to
//! any live item. The only nodes shown nowhere are those with no live ancestor, below a deleted
//! project (deleting a project marks nothing: it hides the whole project), which no query lists
//! and `GetItem` does not return, and which refuse every command
//! ([`ValidationError::AncestorDeleted`]). An edit of a deleted item is refused
//! ([`ValidationError::EntityDeleted`]).
//!
//! # Inverses
//!
//! Every item command returns the command that undoes it, read from the state the command saw (for
//! a command in a batch, the draft the commands before it left), so that the inverse is computed
//! in the same call and from the same checks. Executed on the state the command left, it brings
//! back what the command changed:
//!
//! | Command | Inverse |
//! |---|---|
//! | `CreateItem` | `DeleteItem` of the created item (its redo is `RestoreItem`, not a second creation) |
//! | `UpdateItem` | `UpdateItem` with the old value of each part that changed |
//! | `SetDescription` | `SetDescription` with the old text |
//! | `SetStatus` | `SetStatus` with the status the item stored, which the workflow's allow-list checks like any move |
//! | `SetAssignees` | `SetAssignees` with the old set |
//! | `SetFieldValue` | `SetFieldValue` with the old value, or a clear when the item held none |
//! | `MoveItem` | `MoveItem` under the old parent, right after the sibling that was before the item, or first when there was none |
//! | `ReorderItem` | `ReorderItem` between the items right below and right above it by rank |
//! | `DeleteItem` | `RestoreItem` |
//! | `RestoreItem` | `DeleteItem`, and a `RestoreItem` of each node that was live below the item before |
//! | `Batch` | `Batch` of the inverses of its commands, in the opposite order |
//!
//! A command that changes nothing has none. Some changes no command puts back exactly, and those
//! commands have none either, rather than one that puts back something else:
//!
//! * `MoveItem` of an item whose parent is deleted or shown nowhere (no move goes under one);
//! * `ReorderItem` of an item whose rank another item holds, and one that gives two neighbours
//!   that held one rank new ones (no command ties them again);
//! * `SetAssignees` that takes away a person who is not live (the inverse would add them back, and
//!   a person who is not live is not accepted as a new assignee);
//! * `SetFieldValue` over a value written as another type, which no command writes, and over a
//!   value the write rules refuse in the state the write leaves;
//! * `SetStatus` of an item that stores no status;
//! * `DeleteItem` while another node holds a mark that names the item (the restore would clear
//!   that mark too);
//! * `RestoreItem` of a node that holds a mark itself (a deletion writes the node's own
//!   tombstone, not a mark), and a restore that clears the mark of a node that is not below the
//!   item, of a node that keeps its own tombstone (a deletion marks only live nodes), or that
//!   leaves live a node that a mark names, among those that were live below the item before
//!   (restoring them again clears that mark too).
//!
//! A batch has an inverse only when the inverse of each of its commands is known; an item
//! command that changes nothing needs none.
//!
//! An inverse is an ordinary command and no exception to any rule: it is refused when the item has
//! been deleted since, the status or person it names has, or the workflow forbids the move back.
//! The deletion that undoes a restore is a new one, so the tombstone it writes names the time and
//! person of the undo.
//!
//! # What changes nothing
//!
//! Setting what an item holds writes nothing and leaves its audit fields alone: the same
//! title, dates, priority, status, assignees, description, rank gap or place. Moves and
//! reorders are changes of position, not edits of the item, so they leave its audit fields
//! alone as well; the commit's metadata says who made them and when.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use keel_domain::{
    Audit, FieldId, FieldRead, IdSourceExt, ItemKey, LocalDate, Node, NodeId, NodeKey, NodeKind,
    NodeLookup, PersonId, PlaceView, Placement, Priority, Rank, RankError, Status, StatusId,
    Tombstone, TreeView, Workflow, WorkflowError, WorkspaceRead, Write, allowed_parent,
    check_required, check_transition, fallback_status_among, initial_status, placement, read_value,
    respace_ties, validate_raw, would_create_cycle,
};
use keel_store::{MAX_NODE_LEVEL, WorkspaceDoc};

use super::{Command, Draft, Env, Inverse, Patch, Place, Step};
use crate::error::{KeelError, ValidationError};
use crate::query::{ItemDetail, ItemPage, ItemRow};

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
    pub place: Place,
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

/// A live item that is shown somewhere: the only kind the edits apply to.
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

/// Refuses a node that is shown nowhere (see [`keel_domain::placement`]), naming the nearest
/// deleted ancestor that hides it.
pub(super) fn hidden_check(draft: &Draft, node: &Node) -> Result<(), KeelError> {
    if placement(draft, node.id) != Placement::Hidden {
        return Ok(());
    }
    let ancestor = match deleted_ancestor(draft, node.id)? {
        Some(ancestor) => ancestor,
        None => draft.parent(node.id).unwrap_or(node.id),
    };
    Err(invalid(ValidationError::AncestorDeleted {
        id: node.id.to_string(),
        ancestor,
    }))
}

/// A project or item a new child or a moved item can go under: live, and shown.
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

/// How many levels below its project `node` lies.
fn level(draft: &Draft, node: NodeId) -> usize {
    std::iter::successors(draft.parent(node), |at| draft.parent(*at)).count()
}

/// How many levels of nodes are below `node`.
fn height(draft: &Draft, node: NodeId) -> Result<usize, KeelError> {
    let mut row = draft.children(node)?;
    let mut levels = 0;
    while !row.is_empty() {
        levels += 1;
        let mut below = Vec::new();
        for node in row {
            below.extend(draft.children(node)?);
        }
        row = below;
    }
    Ok(levels)
}

/// Refuses a command that writes at level `deepest` below a project when that is the last level
/// that is read ([`MAX_NODE_LEVEL`]) or below it: it could change which nodes are read. Keel's
/// own hierarchy is far shallower, so this meets only what another client built.
fn check_level(node: NodeId, deepest: usize) -> Result<(), KeelError> {
    if deepest < MAX_NODE_LEVEL {
        return Ok(());
    }
    Err(KeelError::Conflict(format!(
        "{node} reaches level {deepest} below its project, and nodes are read down to level \
         {MAX_NODE_LEVEL}"
    )))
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
) -> Result<Inverse, KeelError> {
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
    check_level(new.parent, level(draft, new.parent) + 1)?;
    if let Some(anchor) = new.place.anchor()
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
        place: new.place,
    });
    let counted = Node {
        next_item_number: Some(next),
        ..project
    };
    steps.push(Step::PutProject(counted.clone()));
    draft.set_project(counted);
    draft.place(item.id, new.parent, new.place);
    draft.note_rank(project_id, &rank);
    let id = item.id;
    draft.set_item(item);
    Ok(Inverse::Command(Command::DeleteItem { id }))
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
    // An enabled field that cannot be read is not among these, and asks nothing of a new item.
    let mut definitions: BTreeMap<_, _> = draft
        .fields()?
        .into_iter()
        .map(|definition| (definition.id, definition))
        .collect();
    for field in &project.enabled_fields {
        let definition = definitions.remove(field);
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
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    let updated = Node {
        title: edit.title.unwrap_or_else(|| current.title.clone()),
        start_date: edit.start_date.apply(current.start_date),
        due_date: edit.due_date.apply(current.due_date),
        priority: edit.priority.apply(current.priority),
        ..current.clone()
    };
    if updated == current {
        return Ok(Inverse::Nothing);
    }
    // Each part that changes goes back to what it held; a part that does not is left out, so the
    // inverse does not overwrite a later edit of it.
    let inverse = Command::UpdateItem {
        id,
        title: (updated.title != current.title).then(|| current.title.clone()),
        start_date: undo_patch(current.start_date, updated.start_date),
        due_date: undo_patch(current.due_date, updated.due_date),
        priority: undo_patch(current.priority, updated.priority),
    };
    changed(draft, env, &current, updated, steps)?;
    Ok(Inverse::Command(inverse))
}

/// The patch that gives a part that held `old` and was set to `new` its value back.
fn undo_patch<T: PartialEq>(old: Option<T>, new: Option<T>) -> Patch<T> {
    match (old, new) {
        (old, new) if old == new => Patch::Keep,
        (Some(old), _) => Patch::Set(old),
        (None, _) => Patch::Clear,
    }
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
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    let held = draft.description_text(id)?;
    if held == text {
        return Ok(Inverse::Nothing);
    }
    let touched = Node {
        audit: current.audit.touched(env.at, env.by),
        ..current
    };
    put(draft, touched, steps);
    draft.descriptions.insert(id, text.clone());
    steps.push(Step::SetDescription { id, text });
    Ok(Inverse::Command(Command::SetDescription { id, text: held }))
}

pub(super) fn set_status(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    status: StatusId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    let project = draft
        .project(project_of(draft, id)?)?
        .ok_or_else(|| KeelError::Conflict(format!("{id} is not in a project")))?;
    let workflow = workflow_of(draft, &project)?;
    // An item whose status was deleted, or came from another workflow, moves from the status
    // the workflow shows it with.
    let workflows = draft.workflows()?;
    let from = current
        .status
        .and_then(|held| fallback_status_among(&workflow, held, &workflows))
        .or_else(|| initial_status(&workflow))
        .ok_or_else(|| invalid(WorkflowError::NoLiveTodoStatus))?;
    let live = workflow.status(status).is_some_and(Status::is_live);
    if !live || from != status {
        check_transition(&workflow, from, status).map_err(invalid)?;
    }
    if current.status == Some(status) {
        return Ok(Inverse::Nothing);
    }
    let updated = Node {
        status: Some(status),
        ..current.clone()
    };
    changed(draft, env, &current, updated, steps)?;
    // The status the item stores, which is not always the one it is shown with (see
    // `fallback_status_among`). Moving back goes through the workflow's allow-list like any
    // other move.
    Ok(current.status.map_or(Inverse::Unavailable, |old| {
        Inverse::Command(Command::SetStatus { id, status: old })
    }))
}

pub(super) fn set_assignees(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    persons: BTreeSet<PersonId>,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    if current.assignees == persons {
        return Ok(Inverse::Nothing);
    }
    // The inverse adds back those it removed, and a person who is not live is not accepted as a
    // new assignee.
    let restorable = current
        .assignees
        .difference(&persons)
        .all(|person| NodeLookup::is_live_person(&*draft, *person));
    let updated = Node {
        assignees: persons,
        ..current.clone()
    };
    changed(draft, env, &current, updated, steps)?;
    if !restorable {
        return Ok(Inverse::Unavailable);
    }
    Ok(Inverse::Command(Command::SetAssignees {
        id,
        persons: current.assignees,
    }))
}

pub(super) fn move_item(
    draft: &mut Draft,
    id: NodeId,
    new_parent: NodeId,
    place: Place,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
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
    let deepest = level(draft, id).max(level(draft, new_parent) + 1) + height(draft, id)?;
    check_level(id, deepest)?;
    if let Some(anchor) = place.anchor()
        && (anchor == id || draft.parent(anchor) != Some(new_parent))
    {
        return Err(invalid(ValidationError::NotASibling {
            anchor,
            parent: new_parent,
        }));
    }
    let inverse = move_inverse(draft, id, new_parent, place)?;
    draft.place(id, new_parent, place);
    steps.push(Step::MoveItem {
        id,
        parent: new_parent,
        place,
    });
    Ok(inverse)
}

/// What undoes moving `id` under `new_parent` to `place`, read before the move: a move back
/// under the parent it has now, right after the sibling that is before it now, or first when
/// none is.
///
/// There is nothing to undo when the item already sits there. The inverse is
/// [`Inverse::Unavailable`] for an item that cannot be put back: one that is live below a deleted
/// parent (no move goes under one).
fn move_inverse(
    draft: &Draft,
    id: NodeId,
    new_parent: NodeId,
    place: Place,
) -> Result<Inverse, KeelError> {
    let old_parent = draft
        .parent(id)
        .ok_or_else(|| KeelError::Conflict(format!("{id} has no parent")))?;
    // An item live below a deleted parent cannot be moved back under it: no move goes under a
    // parent that is deleted or shown nowhere.
    if visible_parent(draft, old_parent).is_err() {
        return Ok(Inverse::Unavailable);
    }
    let siblings = draft.siblings(old_parent)?;
    let Some(at) = siblings.iter().position(|sibling| *sibling == id) else {
        return Err(KeelError::Conflict(format!(
            "{id} is not among the children of {old_parent}"
        )));
    };
    if old_parent == new_parent {
        let others: Vec<NodeId> = siblings
            .iter()
            .copied()
            .filter(|sibling| *sibling != id)
            .collect();
        if place.index_among(&others) == at {
            return Ok(Inverse::Nothing);
        }
    }
    let back = match at.checked_sub(1) {
        Some(before) => Place::After(siblings[before]),
        None => Place::First,
    };
    Ok(Inverse::Command(Command::MoveItem {
        id,
        new_parent: old_parent,
        place: back,
    }))
}

pub(super) fn reorder(
    draft: &mut Draft,
    id: NodeId,
    between: (Option<NodeId>, Option<NodeId>),
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let mut current = editable(draft, id)?;
    let project = project_of(draft, id)?;
    let lower = neighbour(draft, id, project, between.0)?;
    let upper = neighbour(draft, id, project, between.1)?;
    let old_neighbours = rank_neighbours(draft, project, &current)?;
    let mut lower_rank = lower.as_ref().map(|node| node.rank.clone());
    let mut upper_rank = upper.as_ref().map(|node| node.rank.clone());
    let mut respaced = false;
    if let (Some(lower), Some(upper)) = (&lower, &upper)
        && lower.rank == upper.rank
    {
        // The tied neighbours are shown by ID, so the item is between them already when its
        // place in that order is: nothing is respaced or written then.
        let (below, above) = if lower.id < upper.id {
            (lower, upper)
        } else {
            (upper, lower)
        };
        let place = |node: &Node| (node.rank.clone(), node.id);
        if place(below) < place(&current) && place(&current) < place(above) {
            return Ok(Inverse::Nothing);
        }
        // Two neighbours with one rank (a merge made them) leave no room between them. The group
        // they are in is given ranks by the rule normalization uses, in this commit, and the item
        // goes between them as they are now.
        let shared = lower.rank.clone();
        let held = project_ranks(draft, project)?;
        let ties = respace_ties(&held);
        if ties.no_room.contains(&shared) {
            return Err(invalid(RankError::NoRoom {
                lower: shared.clone(),
                upper: shared,
            }));
        }
        for respace in ties.respaces.iter().filter(|r| r.from == shared) {
            let node = draft
                .node(respace.item)?
                .ok_or_else(|| KeelError::NotFound {
                    entity: "item",
                    id: respace.item.to_string(),
                })?;
            if respace.item == lower.id {
                lower_rank = Some(respace.to.clone());
            }
            if respace.item == upper.id {
                upper_rank = Some(respace.to.clone());
            }
            put(
                draft,
                Node {
                    rank: respace.to.clone(),
                    ..node
                },
                steps,
            );
            respaced = true;
        }
        current = editable(draft, id)?;
        // The group is in ID order, which is the order it was shown in; a caller that named
        // the two the other way round gets the item between them all the same.
        if let (Some(low), Some(high)) = (&lower_rank, &upper_rank)
            && low > high
        {
            std::mem::swap(&mut lower_rank, &mut upper_rank);
        }
    }
    let (lower, upper) = (lower_rank.as_ref(), upper_rank.as_ref());
    if lower.is_none_or(|lower| *lower < current.rank)
        && upper.is_none_or(|upper| current.rank < *upper)
    {
        return Ok(if respaced {
            Inverse::Unavailable
        } else {
            Inverse::Nothing
        });
    }
    let rank = Rank::place(lower, upper).map_err(invalid)?;
    draft.note_rank(project, &rank);
    put(draft, Node { rank, ..current }, steps);
    // No command puts back the tie the neighbours had.
    if respaced {
        return Ok(Inverse::Unavailable);
    }
    Ok(old_neighbours.map_or(Inverse::Unavailable, |between| {
        Inverse::Command(Command::ReorderItem { id, between })
    }))
}

/// The two items a reorder puts an item between: below it and above it, `None` for an end.
type Between = (Option<NodeId>, Option<NodeId>);

/// The items of `project` right below and right above `item` by rank, which a reorder puts it
/// back between. `None` when another item holds the rank of `item`: their order is by ID, which
/// no rank put between two neighbours reproduces. Reads the nodes of the project.
fn rank_neighbours(
    draft: &Draft,
    project: NodeId,
    item: &Node,
) -> Result<Option<Between>, KeelError> {
    let held = project_ranks(draft, project)?;
    let others = || held.iter().filter(|(other, _)| *other != item.id);
    if others().any(|(_, rank)| *rank == item.rank) {
        return Ok(None);
    }
    let lower = others()
        .filter(|(_, rank)| *rank < item.rank)
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|(other, _)| *other);
    let upper = others()
        .filter(|(_, rank)| *rank > item.rank)
        .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|(other, _)| *other);
    Ok(Some((lower, upper)))
}

/// The rank of every item below `project`, deleted ones and those at any depth included, in the
/// tree as the commands planned so far leave it.
fn project_ranks(draft: &Draft, project: NodeId) -> Result<Vec<(NodeId, Rank)>, KeelError> {
    let mut found = Vec::new();
    let mut stack = draft.children(project)?;
    let mut seen = HashSet::from([project]);
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {node}"
            )));
        }
        stack.extend(draft.children(node)?);
        if let Some(item) = draft.node(node)? {
            found.push((node, item.rank));
        }
    }
    Ok(found)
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
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    hidden_check(draft, &current)?;
    // `RestoreItem` clears every mark that names the node, wherever it is in the project. It
    // puts back what this deletion removes only when no node holds such a mark already (a state
    // a merge can leave); otherwise it would bring those back too.
    let project = project_of(draft, id)?;
    let named = marks_name_any(draft, project, &HashSet::from([id]))?;
    let inverse = if named {
        Inverse::Unavailable
    } else {
        Inverse::Command(Command::RestoreItem { id })
    };
    // A node that holds such a mark and no tombstone of its own reads as deleted with the
    // tombstone of the node the mark names (see `keel_store`'s tree module), so what it reads
    // changes with the tombstone written here, wherever it is in the project, although nothing of
    // it is written.
    let mut rederived = Vec::new();
    if named {
        for node in project_nodes_below(draft, project)? {
            if node.id != id && is_marked_by(draft, &node, id)? {
                rederived.push(node.id);
            }
        }
    }
    // The descendants the node has now, in the draft's tree: those that are live are marked, and
    // those that are deleted already keep the tombstone or the mark they have.
    let mut below = draft.children(id)?;
    let mut seen = HashSet::from([id]);
    let mut at = 0;
    let mut marked = Vec::new();
    while at < below.len() {
        let node = below[at];
        at += 1;
        if !seen.insert(node) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {node}"
            )));
        }
        below.extend(draft.children(node)?);
        if let Some(descendant) = draft.node(node)?.filter(Node::is_live) {
            marked.push(descendant);
        }
    }
    put(
        draft,
        Node {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    for node in rederived {
        steps.push(Step::Rederived { node });
    }
    for descendant in marked {
        steps.push(Step::Mark {
            node: descendant.id,
            root: id,
        });
        draft.set_mark(descendant.id, id);
        draft.set_item(Node {
            tombstone: Some(Tombstone::cascaded(env.at, env.by, id)),
            ..descendant
        });
    }
    Ok(inverse)
}

/// Whether `node` was deleted by the deletion of `root`: it holds a mark that names it.
fn is_marked_by(draft: &Draft, node: &Node, root: NodeId) -> Result<bool, KeelError> {
    // A node that is not deleted holds no mark.
    Ok(node.tombstone.is_some()
        && (node
            .tombstone
            .is_some_and(|t| t.cascaded_from == Some(root))
            || draft.mark_of(node.id)? == Some(root)))
}

/// Every node below `project`, at any depth, in the tree as the commands planned so far leave
/// it. Reads the nodes of the project.
fn project_nodes_below(draft: &Draft, project: NodeId) -> Result<Vec<Node>, KeelError> {
    let mut found = Vec::new();
    let mut below = draft.children(project)?;
    let mut seen = HashSet::from([project]);
    let mut at = 0;
    while at < below.len() {
        let node = below[at];
        at += 1;
        if !seen.insert(node) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {node}"
            )));
        }
        below.extend(draft.children(node)?);
        if let Some(item) = draft.node(node)? {
            found.push(item);
        }
    }
    Ok(found)
}

/// Whether a node of `project` holds a mark that names one of `roots`. Reads the mark of every
/// node of the project, not the nodes: a node that holds a mark reads as deleted, and a command
/// that marks one gives it a tombstone in the same plan, so a mark names a root exactly when
/// [`is_marked_by`] says so.
fn marks_name_any(
    draft: &Draft,
    project: NodeId,
    roots: &HashSet<NodeId>,
) -> Result<bool, KeelError> {
    let mut below = draft.children(project)?;
    let mut seen = HashSet::from([project]);
    let mut at = 0;
    while at < below.len() {
        let node = below[at];
        at += 1;
        if !seen.insert(node) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {node}"
            )));
        }
        below.extend(draft.children(node)?);
        if draft
            .mark_of(node)?
            .is_some_and(|root| roots.contains(&root))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn restore(
    draft: &mut Draft,
    id: NodeId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(invalid(ValidationError::NotDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    // The node comes back where it is shown, which has to be somewhere.
    hidden_check(draft, &current)?;
    // What is live below the node now, which a deletion of it would mark.
    let below = subtree(draft, id)?;
    let below_set: HashSet<NodeId> = below.iter().copied().collect();
    let mut live_below = Vec::new();
    for node in &below {
        if draft.node(*node)?.is_some_and(|found| found.is_live()) {
            live_below.push(*node);
        }
    }
    // Clearing a mark the node holds itself is not undone by a deletion of it, which writes the
    // node's own tombstone.
    let marked_itself = draft.mark_of(id)?.is_some();
    // The nodes that were live below it are restored again after the deletion marked them, which
    // also clears every mark that names them: a mark that does is not put back.
    let project = project_of(draft, id)?;
    let live_marked = !live_below.is_empty()
        && marks_name_any(draft, project, &live_below.iter().copied().collect())?;
    // The node itself: its own tombstone and a mark it holds go.
    put(
        draft,
        Node {
            tombstone: None,
            ..current
        },
        steps,
    );
    steps.push(Step::Unmark {
        node: id,
        root: None,
    });
    draft.clear_mark(id);
    // Every mark that names the node is cleared, wherever the marked node is now: below the node,
    // or moved elsewhere in the project by a replica that had not seen the deletion (an item
    // never leaves its project). That reads the nodes of the project, as `ReorderItem` does for
    // tied ranks; the cost follows the project, not the workspace. A mark that names another
    // node (on a node that was marked by two deletions, the last write is the one it holds)
    // stays.
    let mut unmarked = Vec::new();
    let mut kept_own = false;
    for descendant in project_nodes_below(draft, project)? {
        let node = descendant.id;
        if node == id || !is_marked_by(draft, &descendant, id)? {
            continue;
        }
        steps.push(Step::Unmark {
            node,
            root: Some(id),
        });
        draft.clear_mark(node);
        unmarked.push(node);
        // What it holds after the mark is gone: its own tombstone, when it has one.
        let own = descendant.tombstone.filter(|t| t.cascaded_from.is_none());
        kept_own |= own.is_some();
        draft.set_item(Node {
            tombstone: own,
            ..descendant
        });
    }
    // A deletion of the node marks what is live below it, so it puts back what this restore
    // brought back only when every node the restore unmarked is below the node. The nodes that
    // were live below it before are restored again, in the same batch, after the deletion
    // marked them.
    let all_below = unmarked.iter().all(|node| below_set.contains(node));
    // A node that keeps its own tombstone is not live, so a deletion does not mark it again.
    if marked_itself || live_marked || kept_own || !all_below {
        return Ok(Inverse::Unavailable);
    }
    let delete = Command::DeleteItem { id };
    Ok(Inverse::Command(if live_below.is_empty() {
        delete
    } else {
        Command::Batch {
            commands: std::iter::once(delete)
                .chain(live_below.into_iter().map(|id| Command::RestoreItem { id }))
                .collect(),
        }
    }))
}

/// The descendants of `id` at any depth, in the tree as the commands planned so far leave it.
fn subtree(draft: &Draft, id: NodeId) -> Result<Vec<NodeId>, KeelError> {
    let mut below = draft.children(id)?;
    let mut seen = HashSet::from([id]);
    let mut at = 0;
    while at < below.len() {
        let node = below[at];
        at += 1;
        if !seen.insert(node) {
            return Err(KeelError::Conflict(format!(
                "the tree has a loop through {node}"
            )));
        }
        below.extend(draft.children(node)?);
    }
    Ok(below)
}

/// The document as [`keel_domain::placement`] reads it.
struct DocPlace<'a>(&'a WorkspaceDoc);

impl TreeView for DocPlace<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0.parent(node)
    }
}

impl PlaceView for DocPlace<'_> {
    fn kind(&self, node: NodeId) -> Option<NodeKind> {
        // A document that cannot be read holds no node.
        self.0.get_node(node).ok().flatten().map(|found| found.kind)
    }

    fn is_live(&self, node: NodeId) -> bool {
        self.0
            .get_node(node)
            .ok()
            .flatten()
            .is_some_and(|found| found.is_live())
    }
}

/// The project a node is in and the workflows that decide the status its nodes are shown with,
/// read from the document: the facts a row of `GetItem` and `ListChildren` carries that are not
/// on the node. The index gives the same facts to the rows of `Items` and `Search` (`keel-index`,
/// `query::compile::SHOWN_STATUS`); a test compares the two.
pub(crate) struct ShownIn {
    pub(crate) project: NodeId,
    /// The position in `workflows` of the project's workflow, when the document holds it.
    workflow: Option<usize>,
    workflows: Vec<Workflow>,
}

impl ShownIn {
    /// The project at the top of the tree `node` is in, and the workflows of the document.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when `node` is in no project (its top is not a project, or the
    /// tree loops above it) or the document cannot be read.
    pub(crate) fn of(doc: &WorkspaceDoc, node: NodeId) -> Result<Self, KeelError> {
        let mut at = node;
        let mut top = None;
        for _ in 0..MAX_ANCESTORS {
            let Some(parent) = doc.parent(at) else {
                top = Some(at);
                break;
            };
            at = parent;
        }
        let project = top
            .map(|top| doc.get_node(top))
            .transpose()?
            .flatten()
            .filter(|top| top.kind == NodeKind::Project)
            .ok_or_else(|| KeelError::Storage(format!("{node} is in no project")))?;
        let workflows = doc.workflows()?;
        let workflow = project
            .workflow
            .and_then(|held| workflows.iter().position(|flow| flow.id == held));
        Ok(Self {
            project: project.id,
            workflow,
            workflows,
        })
    }

    /// The status `node` is shown with: its stored status when its project has no workflow the
    /// document holds, otherwise what [`fallback_status_among`] resolves it to. `None` for a node
    /// with no stored status, and for a workflow with no live status to show.
    pub(crate) fn status(&self, node: &Node) -> Option<StatusId> {
        let stored = node.status?;
        match self.workflow {
            None => Some(stored),
            Some(at) => fallback_status_among(&self.workflows[at], stored, &self.workflows),
        }
    }
}

/// The most ancestors [`ShownIn::of`] climbs: more than any tree the hierarchy allows holds, so
/// that a tree that loops ends the walk.
const MAX_ANCESTORS: usize = 4_096;

/// The rows of a listing of the children of `parent`, which `nodes` are: each is shown under
/// `parent` (the nodes below its deleted children included), whatever its place in the tree.
pub(crate) fn child_page(
    doc: &WorkspaceDoc,
    parent: NodeId,
    nodes: Vec<Node>,
) -> Result<ItemPage, KeelError> {
    if nodes.is_empty() {
        return Ok(ItemPage {
            rows: Vec::new(),
            total: 0,
        });
    }
    let shown = ShownIn::of(doc, parent)?;
    let total = nodes.len() as u64;
    let rows = nodes
        .into_iter()
        .map(|node| ItemRow {
            shown_status: shown.status(&node),
            shown_parent: Some(parent),
            project: shown.project,
            search: None,
            node,
        })
        .collect();
    Ok(ItemPage { rows, total })
}

/// The item with this ID. Without `include_deleted`, a deleted item and one that is shown
/// nowhere read as absent, and `parent` is the node it is shown under (its parent in the tree
/// unless that is deleted); with it, every item is there and `parent` is its parent in the tree.
/// A project is never an item.
pub(crate) fn get_item(
    doc: &WorkspaceDoc,
    id: NodeId,
    include_deleted: bool,
) -> Result<Option<ItemDetail>, KeelError> {
    let Some(node) = doc
        .get_node(id)?
        .filter(|node| node.kind != NodeKind::Project)
    else {
        return Ok(None);
    };
    let tree_parent = doc
        .parent(id)
        .ok_or_else(|| KeelError::Storage(format!("item {id} has no parent")))?;
    let parent = if include_deleted {
        tree_parent
    } else if !node.is_live() {
        return Ok(None);
    } else {
        match placement(&DocPlace(doc), id) {
            Placement::Under(shown) => shown,
            Placement::Root | Placement::Hidden => return Ok(None),
        }
    };
    let shown = ShownIn::of(doc, id)?;
    let unreadable_fields = unreadable_fields(doc, &node)?;
    Ok(Some(ItemDetail {
        shown_status: shown.status(&node),
        project: shown.project,
        node,
        parent,
        description: doc.description_text(id)?,
        unreadable_fields,
        version: version_text(doc)?,
    }))
}

/// The version of the document as a client is sent it: the lower-case hex of its bytes, as
/// [`Version`](crate::event::Version) serializes.
fn version_text(doc: &WorkspaceDoc) -> Result<String, KeelError> {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in doc.version()?.to_bytes() {
        write!(hex, "{byte:02x}").map_err(|error| KeelError::Storage(error.to_string()))?;
    }
    Ok(hex)
}

/// The fields `node` holds a stored value for that `read_value` does not read for the field's
/// current definition, in field ID order.
fn unreadable_fields(doc: &WorkspaceDoc, node: &Node) -> Result<Vec<FieldId>, KeelError> {
    if node.field_values.is_empty() {
        return Ok(Vec::new());
    }
    let defs = doc.fields()?;
    Ok(node
        .field_values
        .iter()
        .filter(|(id, raw)| {
            defs.iter()
                .find(|def| def.id == **id)
                .is_some_and(|def| read_value(def, raw) == FieldRead::Invalid)
        })
        .map(|(id, _)| *id)
        .collect())
}

/// The children of a project or item. With `include_deleted` they are the tree's children in
/// sibling order, deleted ones included. Without it, a project or item that is deleted or shown
/// nowhere has none, and every other has the live nodes shown under it: its live children in
/// sibling order, then the live nodes below its deleted children, whatever their kind (a task
/// moved under an epic that was deleted at the same time is listed under the project, and a
/// subtask below a deleted task under the epic), by rank and then ID.
pub(crate) fn list_children(
    doc: &WorkspaceDoc,
    parent: NodeId,
    include_deleted: bool,
) -> Result<Vec<Node>, KeelError> {
    let node = doc.get_node(parent)?.ok_or_else(|| KeelError::NotFound {
        entity: "node",
        id: parent.to_string(),
    })?;
    if include_deleted {
        let mut children = Vec::new();
        for child in doc.children(Some(parent))? {
            if let Some(found) = doc.get_node(child)? {
                children.push(found);
            }
        }
        return Ok(children);
    }
    if !node.is_live() || placement(&DocPlace(doc), parent) == Placement::Hidden {
        return Ok(Vec::new());
    }
    let mut own = Vec::new();
    let mut deleted = Vec::new();
    for child in doc.children(Some(parent))? {
        match doc.get_node(child)? {
            Some(found) if found.is_live() => own.push(found),
            Some(_) => deleted.push(child),
            None => {}
        }
    }
    let mut adopted = Vec::new();
    let mut seen = HashSet::new();
    let mut at = 0;
    while at < deleted.len() {
        let below = deleted[at];
        at += 1;
        if !seen.insert(below) {
            continue;
        }
        for child in doc.children(Some(below))? {
            match doc.get_node(child)? {
                Some(found) if found.is_live() => adopted.push(found),
                Some(_) => deleted.push(child),
                None => {}
            }
        }
    }
    adopted.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    own.extend(adopted);
    Ok(own)
}

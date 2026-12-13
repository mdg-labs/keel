//! The project commands. A project is a root node of the tree (ARCHITECTURE.md section 4): its
//! title is the project's name, its key is the prefix of its items' display keys, and it carries
//! the counter that numbers them (Q6).
//!
//! A deleted project stays in the tree with its prefix and counter, so the keys of its items
//! remain resolvable: its prefix stays reserved and no live project can take it. The workspace's
//! default workflow, which a project without an explicit one gets, is the oldest live workflow
//! by `(created_at, id)`, the same on every replica. No command deletes a workflow, so that
//! workflow does not change once a newer one is added.
//!
//! `SetProjectKeyPrefix` changes the prefix of a live project and rewrites, in the same plan, the
//! key of every item of the project (deleted and hidden ones included) to the new prefix with the
//! same number. The key an item had and the key it gets are added to its `key_aliases`, which
//! only ever grow, so the old key still resolves and so does the key of a prefix that another
//! replica's concurrent change of the prefix overwrites (see [`rekeyed`]). Neither the item
//! counter nor the items' audit fields change: the command edits no item, it renames the prefix
//! they are shown under. The old prefix is not reserved: once the project has left it, another
//! project can take it, and a key under it resolves to the item that holds it as its current key
//! before one that has it as an alias (`Query::ItemByKey`).
//!
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `CreateProject` | `DeleteProject` of the new project (its redo is `RestoreProject`) |
//! | `RenameProject` | `RenameProject` with the old name |
//! | `DeleteProject` | `RestoreProject` |
//! | `RestoreProject` | `DeleteProject` |
//! | `SetProjectKeyPrefix` | none: it rewrites the key of every item of the project and adds aliases that no command removes |
//!
//! A rename that changes nothing has none. A project is one row: creating it writes nothing else,
//! and deleting and restoring it write its tombstone and nothing else (the items, views and
//! fields that belong to it are not touched), so deleting and restoring undo each other exactly.
//! A project that was created and undone stays as a deleted project and keeps its key prefix, so
//! no other project can take the prefix in between and the restore that redoes the creation is
//! never refused for it.

use std::collections::BTreeSet;

use keel_domain::{
    Audit, IdSourceExt, Node, NodeId, NodeKey, NodeKind, ProjectKey, Rank, Tombstone, Workflow,
    WorkflowId, WorkspaceRead,
};
use keel_store::WorkspaceDoc;

use super::workflow::items_by_project;
use super::{Command, Draft, Env, Inverse, Step};
use crate::error::{KeelError, ValidationError};

/// Every project of the document, live and deleted, in list order: by rank, then ID.
pub(crate) fn project_nodes(doc: &WorkspaceDoc) -> Result<Vec<Node>, KeelError> {
    let mut projects: Vec<Node> = doc
        .nodes()?
        .into_iter()
        .filter(|entry| entry.parent.is_none() && entry.node.kind == NodeKind::Project)
        .map(|entry| entry.node)
        .collect();
    projects.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    Ok(projects)
}

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    name: String,
    key_prefix: &str,
    workflow: Option<WorkflowId>,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let key: ProjectKey = key_prefix
        .to_ascii_uppercase()
        .parse()
        .map_err(ValidationError::from)?;
    let projects = draft.projects()?;
    let wanted = NodeKey::Project(key.clone());
    if projects.iter().any(|project| project.key == wanted) {
        return Err(ValidationError::KeyPrefixTaken(key).into());
    }
    // After every project, deleted ones included: a restored project never shares a rank.
    let rank = projects
        .iter()
        .map(|project| &project.rank)
        .max()
        .map_or_else(Rank::first, Rank::after);
    let project = Node {
        id: env.ids.next_id(),
        kind: NodeKind::Project,
        title: name,
        key: wanted,
        key_aliases: Vec::new(),
        status: None,
        workflow: Some(workflow_for(draft, workflow)?),
        enabled_fields: Vec::new(),
        next_item_number: Some(1),
        assignees: BTreeSet::new(),
        start_date: None,
        due_date: None,
        priority: None,
        rank,
        field_values: std::collections::BTreeMap::new(),
        attachments: Vec::new(),
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    project.validate(&*draft).map_err(ValidationError::from)?;
    let id = project.id;
    put(draft, project, steps);
    Ok(Inverse::Command(Command::DeleteProject { id }))
}

pub(super) fn rename(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::EntityDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into());
    }
    let changes = current.title != name;
    let audit = if changes {
        current.audit.touched(env.at, env.by)
    } else {
        current.audit
    };
    let inverse = if changes {
        Inverse::Command(Command::RenameProject {
            id,
            name: current.title.clone(),
        })
    } else {
        Inverse::Nothing
    };
    let renamed = Node {
        title: name,
        audit,
        ..current
    };
    renamed.validate(&*draft).map_err(ValidationError::from)?;
    put(draft, renamed, steps);
    Ok(inverse)
}

/// Plans the new prefix of a live project and the new key of each of its items, project first.
/// The inverse is [`Inverse::Nothing`] for the prefix the project has, which writes nothing, and
/// [`Inverse::Unavailable`] otherwise.
pub(super) fn set_key_prefix(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    key_prefix: &str,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::EntityDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into());
    }
    let wanted: ProjectKey = key_prefix
        .to_ascii_uppercase()
        .parse()
        .map_err(ValidationError::from)?;
    let key = NodeKey::Project(wanted.clone());
    if current.key == key {
        return Ok(Inverse::Nothing);
    }
    if draft
        .projects()?
        .iter()
        .any(|project| project.id != id && project.key == key)
    {
        return Err(ValidationError::KeyPrefixTaken(wanted).into());
    }
    let mut moved = Vec::new();
    for item in items_by_project(draft)?.remove(&id).unwrap_or_default() {
        moved.extend(rekeyed(item, &wanted)?);
    }
    let renamed = Node {
        key,
        audit: current.audit.touched(env.at, env.by),
        ..current
    };
    renamed.validate(&*draft).map_err(ValidationError::from)?;
    put(draft, renamed, steps);
    for item in moved {
        draft.set_item(item.clone());
        steps.push(Step::PutItem(item));
    }
    Ok(Inverse::Unavailable)
}

/// `item` under `prefix`, with the number it holds, or `None` when its key is under it already.
/// The key it holds now and the key it gets are both added to its aliases, which only ever
/// grow: another replica that changes the prefix to a third one at the same time writes the item
/// a key of its own, and the register that holds the key keeps only one of the two, so an alias
/// is what keeps the key that lost resolving. This is the one rule of the command and of the
/// repair of an item that a merge left under a prefix its project left.
pub(crate) fn rekeyed(item: Node, prefix: &ProjectKey) -> Result<Option<Node>, KeelError> {
    let NodeKey::Item(held) = &item.key else {
        return Err(KeelError::Conflict(format!(
            "item {} holds the key {}, which is not an item key",
            item.id, item.key
        )));
    };
    if held.project() == prefix {
        return Ok(None);
    }
    let new = held.with_project(prefix.clone());
    let mut aliases = item.key_aliases.clone();
    for key in [held, &new] {
        if !aliases.contains(key) {
            aliases.push(key.clone());
        }
    }
    aliases.sort();
    Ok(Some(Node {
        key: NodeKey::Item(new),
        key_aliases: aliases,
        ..item
    }))
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::AlreadyDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into());
    }
    put(
        draft,
        Node {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    Ok(Inverse::Command(Command::RestoreProject { id }))
}

pub(super) fn restore(
    draft: &mut Draft,
    id: NodeId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(ValidationError::NotDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into());
    }
    put(
        draft,
        Node {
            tombstone: None,
            ..current
        },
        steps,
    );
    Ok(Inverse::Command(Command::DeleteProject { id }))
}

/// The workflow a new project gets: the one asked for, which must be live, or the default.
fn workflow_for(draft: &Draft, wanted: Option<WorkflowId>) -> Result<WorkflowId, KeelError> {
    match wanted {
        Some(id) => match draft.workflow(id)? {
            Some(workflow) if workflow.is_live() => Ok(id),
            _ => Err(ValidationError::UnknownWorkflow(id).into()),
        },
        None => draft
            .workflows()?
            .into_iter()
            .filter(Workflow::is_live)
            .min_by_key(|workflow| (workflow.audit.created_at, workflow.id))
            .map(|workflow| workflow.id)
            .ok_or_else(|| ValidationError::NoDefaultWorkflow.into()),
    }
}

fn existing(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    draft.project(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "project",
        id: id.to_string(),
    })
}

fn put(draft: &mut Draft, project: Node, steps: &mut Vec<Step>) {
    draft.set_project(project.clone());
    steps.push(Step::PutProject(project));
}

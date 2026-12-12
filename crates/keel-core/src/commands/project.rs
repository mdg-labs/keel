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
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `CreateProject` | `DeleteProject` of the new project (its redo is `RestoreProject`) |
//! | `RenameProject` | `RenameProject` with the old name |
//! | `DeleteProject` | `RestoreProject` |
//! | `RestoreProject` | `DeleteProject` |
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

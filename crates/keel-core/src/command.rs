//! The writes of the core: typed values a client builds, how they are checked and how they
//! change the document.
//!
//! A command runs in two phases (ADR-0004). [`plan`] checks the whole command against the
//! document and the domain rules and writes nothing. [`apply`] then writes the planned steps in
//! order, inside the one commit [`Core::execute`](crate::Core::execute) makes. The library has
//! no rollback, so everything that can be refused is refused in `plan`, and what can still fail
//! in `apply` is the library refusing a write; the core then reloads the document from disk.
//!
//! A batch is planned as a whole, each of its commands against the document as it was before
//! the batch, and applied as one commit: all of it or none of it. A step decides at apply time,
//! against what the steps before it wrote, whether it changes anything, so a step that sets what
//! the document already holds writes nothing.

use keel_domain::{Audit, PersonId, Timestamp, Workspace, WorkspaceId, WorkspaceRead};
use keel_store::{CURRENT_SCHEMA_VERSION, StoreError, WorkspaceDoc};
use serde::{Deserialize, Serialize};

use crate::error::{KeelError, ValidationError};
use crate::event::ChangedEntity;

/// A write. Every command family adds the variants it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Command {
    /// Gives the workspace its name; the first one also writes the workspace row.
    RenameWorkspace { name: String },
    /// Several commands as one: validated as a whole, one commit, all or nothing. A batch holds
    /// at least one command and no other batch.
    Batch { commands: Vec<Command> },
}

impl Command {
    /// The command's name, as its commit records it.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::RenameWorkspace { .. } => "rename_workspace",
            Self::Batch { .. } => "batch",
        }
    }
}

/// A checked command: the commit's command name and the writes, in order.
#[derive(Debug)]
pub(crate) struct Plan {
    pub name: &'static str,
    steps: Vec<Step>,
}

#[derive(Debug)]
enum Step {
    RenameWorkspace { name: String },
}

/// What [`apply`] wrote.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub entities: Vec<ChangedEntity>,
}

/// Checks that `name` is a valid name for the workspace `id` before the workspace is created.
pub(crate) fn check_name(
    id: WorkspaceId,
    name: &str,
    at: Timestamp,
    by: PersonId,
) -> Result<(), KeelError> {
    Workspace {
        id,
        name: name.to_owned(),
        schema_version: CURRENT_SCHEMA_VERSION,
        audit: Audit::created(at, by),
    }
    .validate()
    .map_err(|err| ValidationError::from(err).into())
}

/// Checks `command` against `doc` and the domain rules. Writes nothing.
pub(crate) fn plan(
    command: Command,
    doc: &WorkspaceDoc,
    at: Timestamp,
    by: PersonId,
) -> Result<Plan, KeelError> {
    let name = command.name();
    let mut steps = Vec::new();
    match command {
        Command::Batch { commands } => {
            if commands.is_empty() {
                return Err(ValidationError::EmptyBatch.into());
            }
            for inner in commands {
                plan_one(inner, doc, at, by, &mut steps)?;
            }
        }
        single => plan_one(single, doc, at, by, &mut steps)?,
    }
    Ok(Plan { name, steps })
}

fn plan_one(
    command: Command,
    doc: &WorkspaceDoc,
    at: Timestamp,
    by: PersonId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    match command {
        Command::RenameWorkspace { name } => {
            let (renamed, _) = rename(doc, &name, at, by)?;
            renamed.validate().map_err(ValidationError::from)?;
            steps.push(Step::RenameWorkspace { name });
        }
        Command::Batch { .. } => return Err(ValidationError::NestedBatch.into()),
    }
    Ok(())
}

/// The workspace row after naming it `name`, and whether that differs from the document.
fn rename(
    doc: &WorkspaceDoc,
    name: &str,
    at: Timestamp,
    by: PersonId,
) -> Result<(Workspace, bool), StoreError> {
    let current = doc.workspace().map_err(|err| unreadable(&err))?;
    Ok(match current {
        Some(row) => {
            let changes = row.name != name;
            let audit = if changes {
                row.audit.touched(at, by)
            } else {
                row.audit
            };
            (
                Workspace {
                    name: name.to_owned(),
                    audit,
                    ..row
                },
                changes,
            )
        }
        None => (
            Workspace {
                id: doc.workspace_id()?,
                name: name.to_owned(),
                schema_version: doc.schema_version()?,
                audit: Audit::created(at, by),
            },
            true,
        ),
    })
}

fn unreadable(err: &keel_domain::ReadError) -> StoreError {
    StoreError::Malformed {
        entity: "workspace",
        id: "meta".to_owned(),
        reason: err.to_string(),
    }
}

/// Writes the steps of `plan` into `doc`, uncommitted. With `fail_after`, fails once that many
/// steps have been written, which leaves them pending (a test hook).
pub(crate) fn apply(
    doc: &mut WorkspaceDoc,
    plan: &Plan,
    at: Timestamp,
    by: PersonId,
    fail_after: Option<usize>,
) -> Result<Applied, StoreError> {
    let mut applied = Applied::default();
    for (written, step) in plan.steps.iter().enumerate() {
        match step {
            Step::RenameWorkspace { name } => {
                let (row, changes) = rename(doc, name, at, by)?;
                if changes {
                    doc.put_workspace(&row)?;
                    let entity = ChangedEntity::Workspace(row.id);
                    if !applied.entities.contains(&entity) {
                        applied.entities.push(entity);
                    }
                }
            }
        }
        if fail_after == Some(written + 1) {
            return Err(StoreError::Crdt("a step failed after writing".to_owned()));
        }
    }
    Ok(applied)
}

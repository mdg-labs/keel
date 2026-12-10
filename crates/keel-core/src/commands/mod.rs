//! The writes of the core: typed values a client builds, how they are checked and how they
//! change the document.
//!
//! A command runs in two phases (ADR-0004). [`plan`] checks the whole command against the
//! document and the domain rules and writes nothing. [`apply`] then writes the planned steps in
//! order, inside the one commit [`Core::execute`](crate::Core::execute) makes. The library has
//! no rollback, so everything that can be refused is refused in `plan`, and what can still fail
//! in `apply` is the library refusing a write; the core then reloads the document from disk.
//!
//! A batch is planned as a whole and applied as one commit: all of it or none of it. Each of its
//! commands is checked against the document as the commands before it in the batch would leave
//! it (a [`Draft`]), so a batch cannot create two projects with one key prefix, or delete one
//! project twice. The steps carry the rows they write; a step decides at apply time, against what
//! the steps before it wrote, whether it changes anything, so a step that sets what the document
//! already holds writes nothing.
//!
//! # What changes nothing, and what is refused
//!
//! Setting what the document already holds is not an error and writes nothing: renaming the
//! workspace or a project to the name it has, updating a person to the values it has. Asking for
//! a state change that cannot apply is refused, because the caller's view of the document is out
//! of date: deleting what is deleted, restoring what is not deleted, and editing or renaming
//! what is deleted.
//!
//! Deleting and restoring set and clear the tombstone and leave the audit fields alone, so a
//! restored entity is the row it was before it was deleted; the commit's metadata says who
//! deleted or restored it and when.

mod person;
mod project;
mod workspace;

use std::collections::BTreeMap;

use keel_domain::{
    Audit, Node, NodeId, NodeKind, NodeLookup, Person, PersonId, PersonKind, Status, Timestamp,
    Workflow, WorkflowId, Workspace, WorkspaceId, WorkspaceRead,
};
use keel_store::{CURRENT_SCHEMA_VERSION, Position, StoreError, WorkspaceDoc};
use serde::{Deserialize, Serialize};

use crate::config::SharedIds;
use crate::error::{KeelError, ValidationError};
use crate::event::ChangedEntity;

pub(crate) use project::project_nodes;
pub(crate) use workspace::plan_create;
pub use workspace::{NewPerson, default_data_dir, default_data_dir_with};

/// A write. Every command family adds the variants it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Command {
    /// Gives the workspace its name; the first one also writes the workspace row.
    RenameWorkspace { name: String },
    /// Adds a person, human or agent identity, with a new ID.
    CreatePerson {
        kind: PersonKind,
        display_name: String,
        email: Option<String>,
    },
    /// Sets the display name and email of a live person. The kind of a person never changes.
    /// `SYSTEM_PERSON` cannot be edited.
    UpdatePerson {
        id: PersonId,
        display_name: String,
        email: Option<String>,
    },
    /// Deletes a person (a tombstone). Assignments to the person stay and read as a deleted
    /// person. `SYSTEM_PERSON` cannot be deleted; deleting a deleted person is refused.
    DeletePerson { id: PersonId },
    /// Brings a deleted person back; restoring a person that is not deleted is refused.
    RestorePerson { id: PersonId },
    /// Adds a project at the end of the project list. `key_prefix` is read case-insensitively
    /// and stored in capitals; it must not be the prefix of any project, live or deleted. A
    /// project with no `workflow` gets the workspace's default one.
    CreateProject {
        name: String,
        key_prefix: String,
        workflow: Option<WorkflowId>,
    },
    /// Renames a live project. Its key prefix does not change.
    RenameProject { id: NodeId, name: String },
    /// Deletes a project (a tombstone): the project keeps its node, key prefix and item
    /// counter. Deleting a deleted project is refused.
    DeleteProject { id: NodeId },
    /// Brings a deleted project back as it was; restoring a project that is not deleted is
    /// refused.
    RestoreProject { id: NodeId },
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
            Self::CreatePerson { .. } => "create_person",
            Self::UpdatePerson { .. } => "update_person",
            Self::DeletePerson { .. } => "delete_person",
            Self::RestorePerson { .. } => "restore_person",
            Self::CreateProject { .. } => "create_project",
            Self::RenameProject { .. } => "rename_project",
            Self::DeleteProject { .. } => "delete_project",
            Self::RestoreProject { .. } => "restore_project",
            Self::Batch { .. } => "batch",
        }
    }
}

/// What a command is planned with: the time and author it will be committed with, and where
/// new IDs come from.
pub(crate) struct Env<'a> {
    pub at: Timestamp,
    pub by: PersonId,
    pub ids: &'a SharedIds,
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
    PutPerson(Person),
    PutWorkflow(Workflow),
    PutProject(Node),
}

/// What [`apply`] wrote.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub entities: Vec<ChangedEntity>,
}

impl Applied {
    fn record(&mut self, entity: ChangedEntity) {
        if !self.entities.contains(&entity) {
            self.entities.push(entity);
        }
    }
}

/// The document as the commands planned so far would leave it: the rows they write, over what
/// the document holds.
pub(crate) struct Draft<'a> {
    pub doc: &'a WorkspaceDoc,
    people: BTreeMap<PersonId, Person>,
    projects: BTreeMap<NodeId, Node>,
}

impl<'a> Draft<'a> {
    fn new(doc: &'a WorkspaceDoc) -> Self {
        Self {
            doc,
            people: BTreeMap::new(),
            projects: BTreeMap::new(),
        }
    }

    /// The person with this ID, live or deleted.
    fn person(&self, id: PersonId) -> Result<Option<Person>, KeelError> {
        match self.people.get(&id) {
            Some(person) => Ok(Some(person.clone())),
            None => Ok(self.doc.get_person(id)?),
        }
    }

    /// The project with this ID, live or deleted.
    fn project(&self, id: NodeId) -> Result<Option<Node>, KeelError> {
        match self.projects.get(&id) {
            Some(project) => Ok(Some(project.clone())),
            None => Ok(self
                .doc
                .get_node(id)?
                .filter(|node| node.kind == NodeKind::Project)),
        }
    }

    /// Every project, live and deleted.
    fn projects(&self) -> Result<Vec<Node>, KeelError> {
        let mut found: BTreeMap<NodeId, Node> = project_nodes(self.doc)?
            .into_iter()
            .map(|node| (node.id, node))
            .collect();
        found.extend(self.projects.clone());
        Ok(found.into_values().collect())
    }

    fn set_person(&mut self, person: Person) {
        self.people.insert(person.id, person);
    }

    fn set_project(&mut self, project: Node) {
        self.projects.insert(project.id, project);
    }
}

impl NodeLookup for Draft<'_> {
    fn is_live_person(&self, person: PersonId) -> bool {
        // A document that cannot be read has no live person.
        self.person(person)
            .ok()
            .flatten()
            .is_some_and(|found| found.is_live())
    }

    fn is_live_status(&self, status: keel_domain::StatusId) -> bool {
        self.doc.workflows().is_ok_and(|workflows| {
            workflows.iter().any(|workflow| {
                workflow.is_live() && workflow.status(status).is_some_and(Status::is_live)
            })
        })
    }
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
pub(crate) fn plan(command: Command, doc: &WorkspaceDoc, env: &Env) -> Result<Plan, KeelError> {
    let name = command.name();
    let mut draft = Draft::new(doc);
    let mut steps = Vec::new();
    match command {
        Command::Batch { commands } => {
            if commands.is_empty() {
                return Err(ValidationError::EmptyBatch.into());
            }
            for inner in commands {
                plan_one(inner, &mut draft, env, &mut steps)?;
            }
        }
        single => plan_one(single, &mut draft, env, &mut steps)?,
    }
    Ok(Plan { name, steps })
}

fn plan_one(
    command: Command,
    draft: &mut Draft,
    env: &Env,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    match command {
        Command::RenameWorkspace { name } => {
            let (renamed, _) = rename(draft.doc, &name, env.at, env.by)?;
            renamed.validate().map_err(ValidationError::from)?;
            steps.push(Step::RenameWorkspace { name });
        }
        Command::CreatePerson {
            kind,
            display_name,
            email,
        } => person::create(draft, env, kind, display_name, email, steps)?,
        Command::UpdatePerson {
            id,
            display_name,
            email,
        } => person::update(draft, env, id, display_name, email, steps)?,
        Command::DeletePerson { id } => person::delete(draft, env, id, steps)?,
        Command::RestorePerson { id } => person::restore(draft, id, steps)?,
        Command::CreateProject {
            name,
            key_prefix,
            workflow,
        } => project::create(draft, env, name, &key_prefix, workflow, steps)?,
        Command::RenameProject { id, name } => project::rename(draft, env, id, name, steps)?,
        Command::DeleteProject { id } => project::delete(draft, env, id, steps)?,
        Command::RestoreProject { id } => project::restore(draft, id, steps)?,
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
                    applied.record(ChangedEntity::Workspace(row.id));
                }
            }
            Step::PutPerson(person) => {
                if doc.get_person(person.id)?.as_ref() != Some(person) {
                    doc.put_person(person)?;
                    applied.record(ChangedEntity::Person(person.id));
                }
            }
            Step::PutWorkflow(workflow) => {
                if doc.get_workflow(workflow.id)?.as_ref() != Some(workflow) {
                    doc.put_workflow(workflow)?;
                    applied.record(ChangedEntity::Workflow(workflow.id));
                }
            }
            Step::PutProject(project) => {
                if put_project(doc, project)? {
                    applied.record(ChangedEntity::Project(project.id));
                }
            }
        }
        if fail_after == Some(written + 1) {
            return Err(StoreError::Crdt("a step failed after writing".to_owned()));
        }
    }
    Ok(applied)
}

/// Makes the document hold `wanted` as a root node, and says whether that wrote anything. A new
/// project goes last among the roots.
fn put_project(doc: &mut WorkspaceDoc, wanted: &Node) -> Result<bool, StoreError> {
    let Some(current) = doc.get_node(wanted.id)? else {
        doc.create_node(wanted, None, Position::Last)?;
        return Ok(true);
    };
    if current == *wanted {
        return Ok(false);
    }
    let mut same_fields = current.clone();
    same_fields.tombstone = wanted.tombstone;
    if same_fields != *wanted {
        doc.put_node_fields(wanted)?;
    }
    if current.tombstone != wanted.tombstone {
        match &wanted.tombstone {
            Some(tombstone) => doc.set_tombstone(wanted.id, tombstone)?,
            None => doc.clear_tombstone(wanted.id)?,
        }
    }
    Ok(true)
}

//! The write tools: one for each core command that creates or changes a project or a task. Each
//! one resolves the names its arguments use through the core's `resolve_*` functions, builds the
//! command and runs it as the agent the server was opened as; nothing here holds a rule of the
//! product, so what a title, a date, a status or a value may be is the command's decision and a
//! refusal is the core's, with its kind.
//!
//! # One tool, one command
//!
//! A tool runs exactly one core command. That is why `create_task` takes no description: the
//! description is a command of its own, `set_description`, and a creation that wrote the task and
//! then failed to describe it would be an answer that is neither a success nor a failure. Every
//! name is resolved before the command runs, so a refusal while resolving makes no commit of the
//! agent's. A command that changes the document is one commit; the first one of an agent whose
//! person the document does not hold is preceded by a commit of its own that writes the person
//! (the core's doing, ADR-0005), and that commit stays if the command's commit then fails, whose
//! error the call answers. A refused command, and one that changes nothing (`changed: false`),
//! write neither.
//!
//! # Names
//!
//! The entity a call acts on (the project or the task of every tool but `create_*`) is resolved
//! with deleted entities included, so that a deleted one reaches the core, which says that it is
//! deleted, and so that the restore tools can name what was deleted. What it is put next to or
//! given (a parent, the sibling a place names, a status, a workflow) is resolved among live
//! entities only. The people of `set_assignees` are resolved with deleted ones included: the set
//! is the whole set, and an item that still has a deleted person can only keep them by naming
//! them; the core refuses a deleted person the item does not have. Custom field values go through
//! `resolve_field_values`, which reads names of fields, options and people and refuses one field
//! named in two ways.
//!
//! # Answers
//!
//! An answer says whether the command changed anything (`changed`: `false` for a call that asked
//! for what was already so, which writes nothing and makes no history entry), what it did
//! (`action`), the `kind`, `key` and `id` of the project or task, the document `version` after
//! it, and the project or task as the read tools show it (a task with its dependencies), read after
//! the command. A delete also says how it is undone (`restore`: the tool and its arguments), and so
//! does `remove_dependency`, whose `restore` is the `add_dependency` that brings the dependency
//! back; it has none when the core cannot undo the removal that way (an end is deleted).
//! The two dependency tools also name the task the dependency starts from (`predecessor`: its key and
//! ID), while `key`, `id` and `task` are the task that waits.
//!
//! When the command was committed and the answer could not be completed (the read after it
//! failed), the call is a tool error that says so: its message names what was done, `changed` is
//! `true` and `written` holds the action, kind and, when known, the key and ID. A client must not
//! repeat such a call.
//!
//! # When the write fails
//!
//! A write that fails is one of three tool errors, told apart by `kind`, and only the first says
//! that nothing was written:
//!
//! - `storage` (no `changed`): the core read the workspace again and it holds nothing of the
//!   command, so the call may be repeated.
//! - `recovered`: the command's commit reached the log and the write failed after that (its flush
//!   may not have completed); the workspace read again holds the commit, found by the command's
//!   ID. `changed` is `true`, and `command_id`, `version` (the document version after the command)
//!   and `created` (the entities the command created, each with its type and ID: `project` for
//!   `create_project`, `item` for `create_task`, `dependency` for `add_dependency`; empty for a
//!   call that creates nothing) say what the command did. The error has none of a successful
//!   answer's `key`, `id` or view. A client must not repeat the call; it reads the workspace to
//!   see the result, a created project or task by the `project` or `item` ID in `created` and a
//!   dependency through `get_task`.
//! - `outcome_unknown` (no `changed`): the commit was made and the core cannot say whether the log
//!   holds it (the workspace could not be read again, or it changed in other ways too). A client
//!   reads the workspace before it repeats the call; when the workspace is closed it is opened
//!   again first.
//!
//! `changed: true` is told only when the core found the command's commit; the core never infers
//! it from a version alone.
//!
//! # Dependencies
//!
//! `add_dependency` and `remove_dependency` take the task that waits (`task`) and the task it waits
//! for (`depends_on`), so `add_dependency {task: A, depends_on: B}` is the core's `AddDependency
//! {from: B, to: A}`. A removed dependency stays in the document; adding the pair again writes a new
//! one, which is how it is brought back.
//!
//! # What the arguments mean
//!
//! A dated or prioritised field is changed by `update_task` only when the argument is given; to
//! take a date or the priority away the call says so with a `clear_*` flag, never with `null`,
//! because a client that sends `null` for every argument it leaves out would otherwise clear
//! them. A top-level argument that is `null` is the same as leaving it out, in the read tools too
//! (`read::parse_keeping_null`), and a `clear_*` flag that is `null` clears nothing; the one
//! exception is `value` of `set_field_value`, where `null` clears the field and the argument is
//! still required. `set_assignees` and `set_description` replace the whole set and the whole
//! text: the description is written as the difference to the text the task holds when the
//! command runs, so a text made from an old read takes back what someone wrote since. The tool
//! descriptions say so.

use std::collections::BTreeSet;

use keel_core::{
    ChangedEntity, Command, Core, Executed, ItemDetail, KeelError, NodeId, NodeKind, Patch,
    PersonId, Place, resolve_field_values, resolve_item, resolve_person, resolve_project,
    resolve_status, resolve_workflow, view_project,
};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::read::{
    Committed, KindArg, PriorityArg, Refusal, date, parse, parse_keeping_null, resolve_located,
    task_view, to_json,
};

type Result<T> = std::result::Result<T, Refusal>;

const ADD_DEPENDENCY: &str = "Make a task wait for another one: `task` depends on `depends_on`, its \
     predecessor (a finish-to-start dependency: `task` is to start after `depends_on` is due). \
     Both have to be epics, tasks or subtasks of one project and neither deleted; a project, a \
     task on itself, tasks of two projects, a pair that has a dependency already and a \
     dependency that would close a cycle are refused. Answers {changed, action, kind, key, id, \
     version, task, predecessor}: key and task are the task that waits, predecessor is the task \
     it waits for, and the task lists its dependencies as get_task does.";

const REMOVE_DEPENDENCY: &str = "Remove the dependency of `task` on `depends_on`. This is a soft \
     delete: the history stays, and nothing else changes. Undo it with add_dependency, which the \
     answer names as restore when the removal can be undone that way; it cannot while one of the \
     two tasks is deleted, and then the answer has no restore. Removing a dependency that does \
     not exist changes nothing and answers changed: false. Answers {changed, action, kind, key, \
     id, version, task, predecessor, restore}: key and task are the task that waited, \
     predecessor the task it waited for.";

/// The tools, in the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    CreateProject,
    RenameProject,
    DeleteProject,
    RestoreProject,
    CreateTask,
    UpdateTask,
    SetDescription,
    SetStatus,
    SetAssignees,
    SetFieldValue,
    MoveTask,
    AddDependency,
    RemoveDependency,
    DeleteTask,
    RestoreTask,
}

impl Op {
    pub const ALL: [Self; 15] = [
        Self::CreateProject,
        Self::RenameProject,
        Self::DeleteProject,
        Self::RestoreProject,
        Self::CreateTask,
        Self::UpdateTask,
        Self::SetDescription,
        Self::SetStatus,
        Self::SetAssignees,
        Self::SetFieldValue,
        Self::MoveTask,
        Self::AddDependency,
        Self::RemoveDependency,
        Self::DeleteTask,
        Self::RestoreTask,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CreateProject => "create_project",
            Self::RenameProject => "rename_project",
            Self::DeleteProject => "delete_project",
            Self::RestoreProject => "restore_project",
            Self::CreateTask => "create_task",
            Self::UpdateTask => "update_task",
            Self::SetDescription => "set_description",
            Self::SetStatus => "set_status",
            Self::SetAssignees => "set_assignees",
            Self::SetFieldValue => "set_field_value",
            Self::MoveTask => "move_task",
            Self::AddDependency => "add_dependency",
            Self::RemoveDependency => "remove_dependency",
            Self::DeleteTask => "delete_task",
            Self::RestoreTask => "restore_task",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::CreateProject => "Create a project",
            Self::RenameProject => "Rename a project",
            Self::DeleteProject => "Delete a project",
            Self::RestoreProject => "Restore a deleted project",
            Self::CreateTask => "Create an epic, task or subtask",
            Self::UpdateTask => "Change a task's title, dates or priority",
            Self::SetDescription => "Set a task's description",
            Self::SetStatus => "Set a task's status",
            Self::SetAssignees => "Set a task's assignees",
            Self::SetFieldValue => "Set a custom field value of a task",
            Self::MoveTask => "Move a task",
            Self::AddDependency => "Make a task depend on another",
            Self::RemoveDependency => "Remove a dependency between two tasks",
            Self::DeleteTask => "Delete a task",
            Self::RestoreTask => "Restore a deleted task",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::CreateProject => {
                "Create a project at the end of the project list. Its key prefix (KEEL for \
                 KEEL-7) is read case-insensitively, stored in capitals, and cannot be changed \
                 here; it must not be the prefix of any project, deleted ones included. Without \
                 workflow it follows the workspace's default one. Answers {changed, action, kind, \
                 key, id, version, project}."
            }
            Self::RenameProject => {
                "Rename a project; its key prefix does not change. Asking for the name it has \
                 changes nothing and answers changed: false. A name that a deleted \
                 project also has is refused as ambiguous, listing the IDs: use the key prefix \
                 or ID. Answers {changed, action, kind, key, id, version, project}."
            }
            Self::DeleteProject => {
                "Delete a project. This is a soft delete: the project keeps its key prefix and \
                 its tasks stay in the workspace, shown nowhere, and nothing is lost. Undo it \
                 with restore_project, which the answer names. Deleting a deleted project is \
                 refused. A name that a deleted project also has is refused as ambiguous, \
                 listing the IDs: use the key prefix or ID. Answers {changed, action, kind, \
                 key, id, version, project, restore}."
            }
            Self::RestoreProject => {
                "Bring a deleted project back as it was (the undo of delete_project). Restoring \
                 a project that is not deleted is refused. A name that another \
                 project also has is refused as ambiguous, listing the IDs: use the key prefix \
                 or ID. Answers {changed, action, kind, key, id, version, project}."
            }
            Self::CreateTask => {
                "Create an epic, task or subtask under a project, epic or task; the hierarchy \
                 decides which kind fits where (an epic or task under a project, a task also \
                 under an epic, a subtask under a task). It gets the project's next key \
                 (KEEL-8), goes last among its siblings unless first or after says otherwise, \
                 and starts in the workflow's initial status unless status is given. Custom \
                 field values go in fields, by field name; every required field needs one. It \
                 takes no description: write it afterwards with set_description. Answers \
                 {changed, action, kind, key, id, version, task}."
            }
            Self::UpdateTask => {
                "Change the title, the start date, the due date or the priority of a task; what \
                 is not given stays as it is. To take a date or the priority away, set the \
                 matching clear_ argument; null does not clear anything. Setting what the task \
                 already holds changes nothing and answers changed: false. Answers {changed, \
                 action, kind, key, id, version, task}."
            }
            Self::SetDescription => {
                "Replace the whole description (Markdown) of a task with text; an empty text \
                 removes it. The change is written as the difference to the text the task holds \
                 now, so a text made from an old read takes back whatever someone wrote since: \
                 read the task with get_task right before this call and write the text from \
                 that read. Answers {changed, action, kind, key, id, version, task}."
            }
            Self::SetStatus => {
                "Move a task to a status of its project's workflow, by name or ID, if the \
                 workflow allows the move from its current status. A status that was deleted, \
                 including a moment ago by another process, is refused. Setting the status the \
                 task has changes nothing and answers changed: false. Answers {changed, action, \
                 kind, key, id, version, task}."
            }
            Self::SetAssignees => {
                "Replace the whole set of assignees of a task with these people (name, email or \
                 ID); an empty list removes every assignee. Anyone left out is taken off, so \
                 read the task with get_task right before this call and name everyone who \
                 should stay. A deleted person can only be named to keep them. A name or email \
                 that a deleted person shares is refused as ambiguous, listing the IDs: use the \
                 ID. Answers {changed, action, kind, key, id, version, task}."
            }
            Self::SetFieldValue => {
                "Set the value of a custom field on a task, or clear it with null. The field is \
                 named as list_fields shows it (name or ID) and has to be enabled for the \
                 task's project. The value is JSON of the field's type: text, a number, a \
                 checkbox as true or false, a date as YYYY-MM-DD, a url, a person by name, email \
                 or ID, a single select by option name or ID, a multi select as an array of \
                 option names or IDs. Setting what the task holds changes nothing and answers \
                 changed: false. Answers {changed, action, kind, key, id, version, task}."
            }
            Self::MoveTask => {
                "Move a task under the project it is in, or under an epic or task of that project, \
                 to the place among its children that first or after names (last by default). \
                 A move to another project is refused. The hierarchy decides where it may go: \
                 not under itself or below its own subtasks, and a subtask only under a task. It \
                 keeps its key, status and everything below it. Putting it where it already is \
                 changes nothing and answers changed: false. \
                 Answers {changed, action, kind, key, id, version, task}."
            }
            Self::AddDependency => ADD_DEPENDENCY,
            Self::RemoveDependency => REMOVE_DEPENDENCY,
            Self::DeleteTask => {
                "Delete a task together with everything below it. This is a soft delete: \
                 nothing is lost and the history stays. Undo it with restore_task, which the \
                 answer names. Deleting a deleted task is refused. Answers {changed, action, \
                 kind, key, id, version, task, restore}."
            }
            Self::RestoreTask => {
                "Bring a deleted task back as it was, with what its deletion took with it (the \
                 undo of delete_task). Restoring a task that is not deleted is refused. Answers \
                 {changed, action, kind, key, id, version, task}."
            }
        }
    }

    /// Whether the tool can remove something that is there: the soft deletes, and the tools whose
    /// input can empty a value (an empty description, no assignees, a cleared field value, a
    /// date or the priority taken away). MCP calls a tool that makes only additive updates not
    /// destructive.
    const fn destructive(self) -> bool {
        matches!(
            self,
            Self::DeleteProject
                | Self::DeleteTask
                | Self::RemoveDependency
                | Self::SetDescription
                | Self::SetAssignees
                | Self::SetFieldValue
                | Self::UpdateTask
        )
    }

    const fn idempotent(self) -> bool {
        !matches!(self, Self::CreateProject | Self::CreateTask)
    }

    /// The tool as `tools/list` shows it: it writes, the tools that can remove something are
    /// marked destructive, and the schema of its arguments is closed.
    #[must_use]
    pub fn definition(self) -> Tool {
        let base = Tool::new(self.name(), self.description(), JsonObject::new());
        let tool = match self {
            Self::CreateProject => base.with_input_schema::<CreateProjectArgs>(),
            Self::RenameProject => base.with_input_schema::<RenameProjectArgs>(),
            Self::DeleteProject | Self::RestoreProject => base.with_input_schema::<ProjectArgs>(),
            Self::CreateTask => base.with_input_schema::<CreateTaskArgs>(),
            Self::UpdateTask => base.with_input_schema::<UpdateTaskArgs>(),
            Self::SetDescription => base.with_input_schema::<SetDescriptionArgs>(),
            Self::SetStatus => base.with_input_schema::<SetStatusArgs>(),
            Self::SetAssignees => base.with_input_schema::<SetAssigneesArgs>(),
            Self::SetFieldValue => base.with_input_schema::<SetFieldValueArgs>(),
            Self::MoveTask => base.with_input_schema::<MoveTaskArgs>(),
            Self::AddDependency | Self::RemoveDependency => {
                base.with_input_schema::<DependencyArgs>()
            }
            Self::DeleteTask | Self::RestoreTask => base.with_input_schema::<TaskArgs>(),
        };
        tool.with_title(self.title()).with_annotations(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(self.destructive())
                .idempotent(self.idempotent())
                .open_world(false),
        )
    }
}

/// Runs the tool `op` with `arguments` against `core`, as the agent the core was opened as.
///
/// # Errors
///
/// [`Refusal::Usage`] for arguments that cannot be read, the core's refusal or failure
/// otherwise (nothing is written then, except after [`KeelError::Recovered`], which says that the
/// command was, and [`KeelError::OutcomeUnknown`], which says it is not known), and
/// [`Refusal::Committed`] when the command was committed and the answer could not be completed.
pub fn run(core: &mut Core, op: Op, arguments: Option<JsonObject>) -> Result<Value> {
    match op {
        Op::CreateProject => create_project(core, parse(arguments)?),
        Op::RenameProject => rename_project(core, &parse(arguments)?),
        Op::DeleteProject => delete_project(core, &parse(arguments)?),
        Op::RestoreProject => restore_project(core, &parse(arguments)?),
        Op::CreateTask => create_task(core, parse(arguments)?),
        Op::UpdateTask => update_task(core, parse(arguments)?),
        Op::SetDescription => set_description(core, parse(arguments)?),
        Op::SetStatus => set_status(core, &parse(arguments)?),
        Op::SetAssignees => set_assignees(core, &parse(arguments)?),
        Op::SetFieldValue => set_field_value(core, parse_keeping_null(arguments, &["value"])?),
        Op::MoveTask => move_task(core, &parse(arguments)?),
        Op::AddDependency => depend(core, &parse(arguments)?, true),
        Op::RemoveDependency => depend(core, &parse(arguments)?, false),
        Op::DeleteTask => delete_task(core, &parse(arguments)?),
        Op::RestoreTask => restore_task(core, &parse(arguments)?),
    }
}

// ---------------------------------------------------------------------------------------------
// Running a command and answering

/// Runs `command` as the agent the core was opened as.
fn execute(core: &mut Core, command: Command) -> Result<Executed> {
    let author = core.author();
    Ok(core.execute(&author, command)?)
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Created,
    Renamed,
    Edited,
    Described,
    StatusSet,
    Assigned,
    FieldSet,
    Moved,
    DependencyAdded,
    DependencyRemoved,
    Deleted,
    Restored,
}

impl Action {
    /// What the call did, for the sentence of a refusal after the commit.
    const fn done(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Renamed => "renamed",
            Self::Edited => "edited",
            Self::Described => "described",
            Self::StatusSet => "set the status of",
            Self::Assigned => "set the assignees of",
            Self::FieldSet => "set a field value of",
            Self::Moved => "moved",
            Self::DependencyAdded => "added a dependency to",
            Self::DependencyRemoved => "removed a dependency of",
            Self::Deleted => "deleted",
            Self::Restored => "restored",
        }
    }
}

/// The project or the task a call is about.
#[derive(Clone, Copy)]
enum Subject {
    Project(NodeId),
    Task(NodeId),
}

impl Subject {
    const fn id(self) -> NodeId {
        match self {
            Self::Project(id) | Self::Task(id) => id,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Project(_) => "project",
            Self::Task(_) => "task",
        }
    }
}

/// The answer of a command: `executed` is what the command did to `subject`, read back now. A
/// failure to read it back after a command that changed something is a [`Refusal::Committed`],
/// which says that the change was made.
fn answer(
    core: &Core,
    action: Action,
    subject: Subject,
    key: Option<&str>,
    executed: &Executed,
) -> Result<Value> {
    let changed = executed.change.is_some();
    let built = read_back(core, action, subject, executed);
    match built {
        Ok(answer) => Ok(answer),
        Err(refusal) if !changed => Err(refusal),
        Err(refusal) => {
            let error = match refusal {
                Refusal::Keel(error) => error,
                Refusal::Committed(done) => done.error,
                Refusal::Usage(message) => KeelError::Storage(message),
            };
            let id = subject.id();
            let named = key.map_or_else(|| id.to_string(), |key| format!("{key}, {id}"));
            let mut found = json!({
                "action": action,
                "kind": subject.name(),
                "id": id,
            });
            if let Some(key) = key {
                found["key"] = json!(key);
            }
            Err(Refusal::Committed(Box::new(Committed {
                error,
                what: format!("{} {} {named}", action.done(), subject.name()),
                found,
            })))
        }
    }
}

fn read_back(core: &Core, action: Action, subject: Subject, executed: &Executed) -> Result<Value> {
    let (kind, key, view) = match subject {
        Subject::Project(id) => {
            let project = resolve_project(core, &id.to_string(), true)?;
            let view = to_json(&view_project(core, &project)?)?;
            (
                NodeKind::Project,
                project.key.to_string(),
                ("project", view),
            )
        }
        Subject::Task(id) => {
            let detail = resolve_item(core, &id.to_string(), true)?;
            let view = task_view(core, &detail, true)?;
            (
                detail.node.kind,
                detail.node.key.to_string(),
                ("task", view),
            )
        }
    };
    let mut answer = json!({
        "changed": executed.change.is_some(),
        "action": action,
        "kind": kind,
        "key": key,
        "id": subject.id(),
        "version": executed.version,
    });
    answer[view.0] = view.1;
    if executed.change.is_some() && matches!(action, Action::Deleted) {
        answer["restore"] = match subject {
            Subject::Project(_) => {
                json!({"tool": "restore_project", "arguments": {"project": key}})
            }
            Subject::Task(_) => json!({"tool": "restore_task", "arguments": {"task": key}}),
        };
    }
    Ok(answer)
}

/// The ID of the entity a command created, found by `pick` among the entities it reports. A
/// command that changed something and reports none is a failure after the commit.
fn created(
    executed: &Executed,
    action: Action,
    kind: &str,
    pick: impl Fn(&ChangedEntity) -> Option<NodeId>,
) -> Result<NodeId> {
    executed.created.iter().find_map(pick).ok_or_else(|| {
        Refusal::Committed(Box::new(Committed {
            error: KeelError::Storage(
                "the core reported no entity for what was created".to_owned(),
            ),
            what: format!("{} a {kind}, which the core did not name", action.done()),
            found: json!({"action": action, "kind": kind}),
        }))
    })
}

/// A project of the arguments, resolved with deleted ones included.
fn project_named(core: &Core, text: &str) -> Result<keel_core::Node> {
    Ok(resolve_project(core, text, true)?)
}

/// A task of the arguments, resolved with deleted ones included.
fn task_named(core: &Core, text: &str) -> Result<ItemDetail> {
    Ok(resolve_item(core, text, true)?)
}

/// Where among its siblings an item goes: after the sibling named, first, or last.
fn place(core: &Core, first: bool, after: Option<&str>) -> Result<Place> {
    match (after, first) {
        (Some(_), true) => Err(Refusal::Usage(
            "first and after cannot be combined".to_owned(),
        )),
        (Some(sibling), false) => Ok(Place::After(resolve_item(core, sibling, false)?.node.id)),
        (None, true) => Ok(Place::First),
        (None, false) => Ok(Place::Last),
    }
}

fn people(core: &Core, names: &[String], include_deleted: bool) -> Result<BTreeSet<PersonId>> {
    names
        .iter()
        .map(|name| Ok(resolve_person(core, name, include_deleted)?.id))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Projects

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateProjectArgs {
    /// The project's name
    name: String,
    /// The key prefix of the project's tasks (KEEL for KEEL-7); letters are stored in capitals
    key_prefix: String,
    /// The workflow the project follows, by name or ID (default: the workspace's default one)
    workflow: Option<String>,
}

fn create_project(core: &mut Core, args: CreateProjectArgs) -> Result<Value> {
    let workflow = args
        .workflow
        .as_deref()
        .map(|text| resolve_workflow(core, text, false).map(|workflow| workflow.id))
        .transpose()?;
    let executed = execute(
        core,
        Command::CreateProject {
            name: args.name,
            key_prefix: args.key_prefix,
            workflow,
        },
    )?;
    let id = created(
        &executed,
        Action::Created,
        "project",
        |entity| match entity {
            ChangedEntity::Project(id) => Some(*id),
            _ => None,
        },
    )?;
    answer(core, Action::Created, Subject::Project(id), None, &executed)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProjectArgs {
    /// The project's key prefix (KEEL), name or ID; a deleted project is found too
    project: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RenameProjectArgs {
    /// The project's key prefix (KEEL), name or ID; a deleted project is found too
    project: String,
    /// The new name
    name: String,
}

fn rename_project(core: &mut Core, args: &RenameProjectArgs) -> Result<Value> {
    let project = project_named(core, &args.project)?;
    let executed = execute(
        core,
        Command::RenameProject {
            id: project.id,
            name: args.name.clone(),
        },
    )?;
    let key = project.key.to_string();
    answer(
        core,
        Action::Renamed,
        Subject::Project(project.id),
        Some(&key),
        &executed,
    )
}

fn delete_project(core: &mut Core, args: &ProjectArgs) -> Result<Value> {
    let project = project_named(core, &args.project)?;
    let executed = execute(core, Command::DeleteProject { id: project.id })?;
    let key = project.key.to_string();
    answer(
        core,
        Action::Deleted,
        Subject::Project(project.id),
        Some(&key),
        &executed,
    )
}

fn restore_project(core: &mut Core, args: &ProjectArgs) -> Result<Value> {
    let project = project_named(core, &args.project)?;
    let executed = execute(core, Command::RestoreProject { id: project.id })?;
    let key = project.key.to_string();
    answer(
        core,
        Action::Restored,
        Subject::Project(project.id),
        Some(&key),
        &executed,
    )
}

// ---------------------------------------------------------------------------------------------
// Tasks

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateTaskArgs {
    /// The project, epic or task to create it under: a project's key prefix, name or ID, or an
    /// item's key (KEEL-7) or ID
    parent: String,
    /// The title
    title: String,
    /// What it is: `epic`, `task` or `subtask` (default `task`)
    kind: Option<KindArg>,
    /// The status, by name or ID (default: the workflow's initial status)
    status: Option<String>,
    /// The people it is assigned to (name, email or ID)
    #[serde(default)]
    assignees: Vec<String>,
    /// The priority
    priority: Option<PriorityArg>,
    /// The start date (YYYY-MM-DD, a calendar date in no time zone)
    start_date: Option<String>,
    /// The due date (YYYY-MM-DD, a calendar date in no time zone)
    due_date: Option<String>,
    /// Custom field values by field name or ID, as `list_fields` shows the fields: an object such
    /// as {"Estimate": 3, "Area": "Web"}
    fields: Option<JsonObject>,
    /// Put it before every other child of its parent; cannot be combined with `after`
    #[serde(default)]
    first: bool,
    /// Put it right after this child of its parent (a task's key or ID)
    after: Option<String>,
}

fn create_task(core: &mut Core, args: CreateTaskArgs) -> Result<Value> {
    let parent = resolve_located(core, &args.parent, false)?;
    let start_date = args.start_date.as_deref().map(date).transpose()?;
    let due_date = args.due_date.as_deref().map(date).transpose()?;
    let status = args
        .status
        .as_deref()
        .map(|text| resolve_status(core, parent.project, text, false).map(|status| status.id))
        .transpose()?;
    let assignees = people(core, &args.assignees, false)?;
    let fields = resolve_field_values(core, parent.project, &args.fields.unwrap_or_default())?;
    let place = place(core, args.first, args.after.as_deref())?;
    let executed = execute(
        core,
        Command::CreateItem {
            kind: args.kind.map_or(NodeKind::Task, Into::into),
            parent: parent.id,
            title: args.title,
            place,
            status,
            assignees,
            start_date,
            due_date,
            priority: args.priority.map(Into::into),
            fields,
        },
    )?;
    let id = created(&executed, Action::Created, "task", |entity| match entity {
        ChangedEntity::Item(id) => Some(*id),
        _ => None,
    })?;
    answer(core, Action::Created, Subject::Task(id), None, &executed)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaskArgs {
    /// The task's key (KEEL-7) or ID; a deleted task is found too
    task: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateTaskArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// The new title
    title: Option<String>,
    /// The new start date (YYYY-MM-DD, a calendar date in no time zone)
    start_date: Option<String>,
    /// Remove the start date; cannot be combined with `start_date`
    #[serde(default)]
    clear_start_date: bool,
    /// The new due date (YYYY-MM-DD, a calendar date in no time zone)
    due_date: Option<String>,
    /// Remove the due date; cannot be combined with `due_date`
    #[serde(default)]
    clear_due_date: bool,
    /// The new priority
    priority: Option<PriorityArg>,
    /// Remove the priority; cannot be combined with `priority`
    #[serde(default)]
    clear_priority: bool,
}

/// What an update does to a field that may be empty: sets it, clears it, or leaves it.
fn patch<T>(set: Option<T>, clear: bool, name: &str) -> Result<Patch<T>> {
    match (set, clear) {
        (Some(_), true) => Err(Refusal::Usage(format!(
            "{name} and clear_{name} cannot be combined"
        ))),
        (Some(value), false) => Ok(Patch::Set(value)),
        (None, true) => Ok(Patch::Clear),
        (None, false) => Ok(Patch::Keep),
    }
}

fn update_task(core: &mut Core, args: UpdateTaskArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let start_date = args.start_date.as_deref().map(date).transpose()?;
    let due_date = args.due_date.as_deref().map(date).transpose()?;
    let priority = args.priority.map(keel_core::Priority::from);
    let command = Command::UpdateItem {
        id: item.node.id,
        title: args.title,
        start_date: patch(start_date, args.clear_start_date, "start_date")?,
        due_date: patch(due_date, args.clear_due_date, "due_date")?,
        priority: patch(priority, args.clear_priority, "priority")?,
    };
    let executed = execute(core, command)?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Edited,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetDescriptionArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// The whole description in Markdown, as it is to be stored; an empty text removes it
    text: String,
}

fn set_description(core: &mut Core, args: SetDescriptionArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let executed = execute(
        core,
        Command::SetDescription {
            id: item.node.id,
            text: args.text,
        },
    )?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Described,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetStatusArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// The status, by name or ID, of the workflow of the task's project
    status: String,
}

fn set_status(core: &mut Core, args: &SetStatusArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let status = resolve_status(core, item.project, &args.status, false)?.id;
    let executed = execute(
        core,
        Command::SetStatus {
            id: item.node.id,
            status,
        },
    )?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::StatusSet,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAssigneesArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// Everyone the task is to be assigned to afterwards (name, email or ID); an empty list
    /// removes every assignee
    assignees: Vec<String>,
}

fn set_assignees(core: &mut Core, args: &SetAssigneesArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let persons = people(core, &args.assignees, true)?;
    let executed = execute(
        core,
        Command::SetAssignees {
            id: item.node.id,
            persons,
        },
    )?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Assigned,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetFieldValueArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// The custom field, by name or ID, enabled for the task's project
    field: String,
    /// The value, as JSON of the field's type; null clears the value
    value: Value,
}

fn set_field_value(core: &mut Core, args: SetFieldValueArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let named = JsonObject::from_iter([(args.field, args.value)]);
    let resolved = resolve_field_values(core, item.project, &named)?;
    let Some((field, value)) = resolved.into_iter().next() else {
        return Err(KeelError::Storage("the core resolved no field".to_owned()).into());
    };
    let executed = execute(
        core,
        Command::SetFieldValue {
            item: item.node.id,
            field,
            value: (!value.is_null()).then_some(value),
        },
    )?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::FieldSet,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveTaskArgs {
    /// The task's key (KEEL-7) or ID
    task: String,
    /// The project of the task, or an epic or task of that project, to move it under: a project's
    /// key prefix, name or ID, or an item's key or ID
    parent: String,
    /// Put it before every other child of the parent; cannot be combined with `after`
    #[serde(default)]
    first: bool,
    /// Put it right after this child of the parent (a task's key or ID)
    after: Option<String>,
}

fn move_task(core: &mut Core, args: &MoveTaskArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let new_parent = resolve_located(core, &args.parent, false)?.id;
    let place = place(core, args.first, args.after.as_deref())?;
    let executed = execute(
        core,
        Command::MoveItem {
            id: item.node.id,
            new_parent,
            place,
        },
    )?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Moved,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DependencyArgs {
    /// The task that waits: its key (KEEL-7) or ID; a deleted task is found too
    task: String,
    /// The task it waits for, the predecessor: its key (KEEL-6) or ID; a deleted task is found too
    depends_on: String,
}

/// `add_dependency` and `remove_dependency`: `args.task` waits for `args.depends_on`, so the
/// predecessor of the core's command (`from`) is `depends_on` and its successor (`to`) is `task`.
/// Both ends are resolved with deleted tasks included, so that the core says that one is deleted,
/// and so that a dependency on a deleted task can still be removed.
fn depend(core: &mut Core, args: &DependencyArgs, add: bool) -> Result<Value> {
    let task = task_named(core, &args.task)?;
    let predecessor = task_named(core, &args.depends_on)?;
    let (from, to) = (predecessor.node.id, task.node.id);
    let (action, command) = if add {
        (Action::DependencyAdded, Command::AddDependency { from, to })
    } else {
        (
            Action::DependencyRemoved,
            Command::RemoveDependency { from, to },
        )
    };
    let executed = execute(core, command)?;
    let key = task.node.key.to_string();
    let on = predecessor.node.key.to_string();
    let mut done = answer(core, action, Subject::Task(to), Some(&key), &executed)?;
    done["predecessor"] = json!({"key": on, "id": from});
    // The core names the command that adds the pair again only when it would be accepted now.
    if let Some(Command::AddDependency { .. }) = &executed.inverse {
        done["restore"] = json!({
            "tool": "add_dependency",
            "arguments": {"task": key, "depends_on": on},
        });
    }
    Ok(done)
}

fn delete_task(core: &mut Core, args: &TaskArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let executed = execute(core, Command::DeleteItem { id: item.node.id })?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Deleted,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

fn restore_task(core: &mut Core, args: &TaskArgs) -> Result<Value> {
    let item = task_named(core, &args.task)?;
    let executed = execute(core, Command::RestoreItem { id: item.node.id })?;
    let key = item.node.key.to_string();
    answer(
        core,
        Action::Restored,
        Subject::Task(item.node.id),
        Some(&key),
        &executed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(op: Op) -> Value {
        op.definition().schema_as_json_value()
    }

    #[test]
    fn every_write_tool_is_described_and_the_tools_that_can_remove_a_value_are_destructive() {
        for op in Op::ALL {
            let tool = op.definition();
            assert_eq!(tool.name, op.name());
            let description = tool.description.as_deref().unwrap_or_default();
            assert!(description.len() > 80, "{}", op.name());
            let annotations = tool.annotations.unwrap_or_default();
            assert_eq!(annotations.read_only_hint, Some(false), "{}", op.name());
            assert_eq!(annotations.open_world_hint, Some(false), "{}", op.name());
            let delete = op.name().starts_with("delete_") || op == Op::RemoveDependency;
            let removes = delete
                || [
                    Op::SetDescription,
                    Op::SetAssignees,
                    Op::SetFieldValue,
                    Op::UpdateTask,
                ]
                .contains(&op);
            assert_eq!(annotations.destructive_hint, Some(removes), "{}", op.name());
            if delete {
                let restore = if op == Op::RemoveDependency {
                    "add_dependency".to_owned()
                } else {
                    op.name().replace("delete_", "restore_")
                };
                assert!(description.contains("soft delete"), "{}", op.name());
                assert!(description.contains(&restore), "{}", op.name());
                assert!(
                    Op::ALL.iter().any(|other| other.name() == restore),
                    "{restore}"
                );
            }
        }
    }

    #[test]
    fn the_tool_that_sets_a_description_says_that_it_replaces_the_text() {
        let description = Op::SetDescription.definition().description.unwrap();
        assert!(description.contains("Replace the whole description"));
        assert!(description.contains("read the task with get_task right before"));
        let assignees = Op::SetAssignees.definition().description.unwrap();
        assert!(assignees.contains("Replace the whole set"));
    }

    #[test]
    fn every_argument_object_is_closed_and_every_property_described() {
        for op in Op::ALL {
            let schema = schema(op);
            assert_eq!(schema["type"], "object", "{}", op.name());
            assert_eq!(schema["additionalProperties"], false, "{}", op.name());
            for (name, property) in schema["properties"].as_object().unwrap() {
                assert!(
                    property
                        .get("description")
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.trim().is_empty()),
                    "{}.{name}: {property}",
                    op.name()
                );
            }
        }
    }

    #[test]
    fn no_write_tool_takes_a_raw_command_raw_data_or_sql() {
        for op in Op::ALL {
            let schema = schema(op);
            for name in schema["properties"].as_object().unwrap().keys() {
                for forbidden in ["command", "sql", "query", "document", "raw", "json"] {
                    assert!(!name.contains(forbidden), "{} takes {name}", op.name());
                }
            }
        }
    }

    #[test]
    fn a_patch_is_set_cleared_or_kept_and_never_both() {
        assert!(matches!(patch(Some(1), false, "x").unwrap(), Patch::Set(1)));
        assert!(matches!(
            patch::<u8>(None, true, "x").unwrap(),
            Patch::Clear
        ));
        assert!(matches!(
            patch::<u8>(None, false, "x").unwrap(),
            Patch::Keep
        ));
        let both = patch(Some(1), true, "due_date").unwrap_err();
        assert_eq!(both.json()["kind"], "usage");
    }

    #[test]
    fn a_refusal_after_the_commit_says_that_the_change_was_made() {
        let refusal = Refusal::Committed(Box::new(Committed {
            error: KeelError::Storage("the index cannot be read".to_owned()),
            what: "created task KEEL-7, 01900000-0000-7000-8000-000000000001".to_owned(),
            found: json!({"action": "created", "kind": "task", "key": "KEEL-7"}),
        }))
        .json();
        assert_eq!(refusal["kind"], "storage");
        assert_eq!(refusal["changed"], true);
        assert_eq!(refusal["written"]["key"], "KEEL-7");
        let message = refusal["message"].as_str().unwrap();
        assert!(
            message.contains("the change was made (created task KEEL-7"),
            "{message}"
        );
        assert!(message.contains("the index cannot be read"), "{message}");
        assert!(message.contains("do not repeat"), "{message}");
    }

    /// A workspace "Home" opened as the MCP agent "Claude".
    fn open(data: &crate::temp_dir::TempDir) -> Core {
        use keel_core::{
            AgentIdentity, AuthorContext, Client, CoreConfig, NewPerson, choose_workspace,
        };
        let creator = AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        );
        drop(
            Core::create(
                &data.path("workspaces").join("Home"),
                "Home",
                &NewPerson {
                    display_name: "Ada".to_owned(),
                    email: None,
                },
                CoreConfig::new(creator),
            )
            .unwrap(),
        );
        let summary = choose_workspace(&data.path(""), None).unwrap();
        Core::open_as_agent(
            &summary,
            &AgentIdentity::new("Claude", Client::Mcp).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn an_answer_that_cannot_be_read_back_says_that_the_change_was_made_only_if_it_was() {
        let data = crate::temp_dir::TempDir::new();
        let mut core = open(&data);
        let created = execute(
            &mut core,
            Command::CreateProject {
                name: "Keel".to_owned(),
                key_prefix: "KEEL".to_owned(),
                workflow: None,
            },
        )
        .unwrap();
        assert!(created.change.is_some());
        // A subject the workspace does not hold stands for a read that fails.
        let missing: NodeId = "01900000-0000-7000-8000-0000000000aa".parse().unwrap();

        let refusal = answer(
            &core,
            Action::Created,
            Subject::Task(missing),
            Some("KEEL-9"),
            &created,
        )
        .unwrap_err()
        .json();
        assert_eq!(refusal["changed"], true, "{refusal}");
        assert_eq!(refusal["written"]["key"], "KEEL-9");
        assert_eq!(refusal["written"]["id"], json!(missing));
        assert_eq!(refusal["written"]["action"], "created");
        assert!(
            refusal["message"]
                .as_str()
                .unwrap()
                .contains("the change was made"),
            "{refusal}"
        );

        // A command that changed nothing leaves nothing to warn about: the plain refusal.
        let keel = resolve_project(&core, "KEEL", false).unwrap().id;
        let unchanged = execute(
            &mut core,
            Command::RenameProject {
                id: keel,
                name: "Keel".to_owned(),
            },
        )
        .unwrap();
        assert!(unchanged.change.is_none());
        let refusal = answer(
            &core,
            Action::Renamed,
            Subject::Task(missing),
            None,
            &unchanged,
        )
        .unwrap_err()
        .json();
        assert!(refusal.get("changed").is_none(), "{refusal}");
        assert!(refusal.get("written").is_none(), "{refusal}");
    }
    /// Puts what `from` holds over `to`, as a folder replaced by a copy of another workspace
    /// would be, except for the lock files, which the process that has `to` open holds.
    fn replace_with(from: &std::path::Path, to: &std::path::Path) {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                std::fs::create_dir_all(&target).unwrap();
                replace_with(&entry.path(), &target);
            } else if !entry.file_name().to_string_lossy().ends_with(".lock") {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn arguments(value: &Value) -> Option<JsonObject> {
        value.as_object().cloned()
    }

    fn create_keel() -> Option<JsonObject> {
        arguments(&json!({"name": "Keel", "key_prefix": "KEEL"}))
    }

    #[test]
    fn a_write_that_fails_after_its_record_was_written_says_that_it_was_made() {
        let data = crate::temp_dir::TempDir::new();
        let mut core = open(&data);

        // The first command of the agent: its person is written first, and the hook is for the
        // command that follows.
        core.fail_next_command_append(true);
        let refusal = run(&mut core, Op::CreateProject, create_keel())
            .unwrap_err()
            .json();

        assert_eq!(refusal["kind"], "recovered", "{refusal}");
        assert_eq!(refusal["changed"], true, "{refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(message.contains("do not repeat it"), "{message}");
        assert!(refusal["command_id"].is_string(), "{refusal}");
        assert!(refusal["version"].is_string(), "{refusal}");
        let project = resolve_project(&core, "KEEL", false).unwrap();
        assert_eq!(refusal["created"].as_array().unwrap().len(), 1, "{refusal}");
        assert_eq!(
            refusal["created"][0],
            json!({"type": "project", "id": project.id}),
            "{refusal}"
        );
    }

    #[test]
    fn a_write_that_fails_before_its_record_was_written_is_a_plain_storage_error() {
        let data = crate::temp_dir::TempDir::new();
        let mut core = open(&data);

        core.fail_next_command_append(false);
        let refusal = run(&mut core, Op::CreateProject, create_keel())
            .unwrap_err()
            .json();

        assert_eq!(refusal["kind"], "storage", "{refusal}");
        assert!(refusal.get("changed").is_none(), "{refusal}");
        assert!(resolve_project(&core, "KEEL", false).is_err());
        // Repeating the call is what the error allows.
        let answer = run(&mut core, Op::CreateProject, create_keel()).unwrap();
        assert_eq!(answer["changed"], true);
    }

    #[test]
    fn a_write_whose_workspace_cannot_be_read_again_does_not_know_whether_it_was_made() {
        use keel_core::{AuthorContext, Client, CoreConfig, NewPerson};
        let data = crate::temp_dir::TempDir::new();
        let mut core = open(&data);
        // The folder the core has open is replaced by the files of another workspace, which the
        // reopen after the failure refuses.
        let creator = AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        );
        let other = data.path("other");
        drop(
            Core::create(
                &other,
                "Other",
                &NewPerson {
                    display_name: "Ada".to_owned(),
                    email: None,
                },
                CoreConfig::new(creator),
            )
            .unwrap(),
        );
        replace_with(&other, &data.path("workspaces").join("Home"));

        core.fail_next_command_append(true);
        let refusal = run(&mut core, Op::CreateProject, create_keel())
            .unwrap_err()
            .json();

        assert_eq!(refusal["kind"], "outcome_unknown", "{refusal}");
        assert!(refusal.get("changed").is_none(), "{refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(
            message.contains("read the workspace before repeating it"),
            "{message}"
        );
    }
}

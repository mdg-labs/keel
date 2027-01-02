//! The writes: open the workspace as the agent, resolve the names the arguments use through the
//! core, build the core command and run it. The CLI holds no rule of the product: what a title, a
//! date, a status or a value may be is decided by the command, and a refusal is printed as the
//! core words it.
//!
//! `workspace restore` is the one write that opens no workspace and runs no command: it calls
//! `keel_core::restore` on the data folder, records no author and writes no person.
//!
//! `import csv` hands the file to the core, which plans it and applies the plan as one batch; a
//! plan with problems is not applied, and with `--dry-run` none is.
//!
//! Every command of the core is one commit, and so is every invocation that needs several of them
//! on entities that exist (`task field` with several fields is one `Command::Batch`). The one
//! invocation that is two commits is `task create` with a description: a batch cannot name the
//! task an earlier command of it creates, because the core draws the ID, so the task is created
//! and then described. When the second fails the task exists, and the failure is a [`Partial`]
//! that names it.
//!
//! # When a write fails
//!
//! The error of a write is one of three kinds, and only `storage` says that nothing was written
//! (the core read the workspace again and it holds nothing of the command, so the command may be
//! run again). `recovered` says that the command's commit reached the log and the write failed
//! after that: `changed` is `true`, and `command_id`, `version` and `created` (the entities the
//! command created, with their IDs) say what the command did; the command must not be run again,
//! and the workspace is read to see the result.
//! `outcome_unknown` says that the commit was made and the core cannot say whether the log holds
//! it: the workspace is read before the command is run again. The text of each says so, and the
//! JSON carries the kind, so a script does not have to read the message.
//!
//! The agent's person is written by the core, by the first command that changes the document, and
//! not by an open, a refused command or one that changes nothing; every name is resolved before
//! the first command runs, so a refusal there leaves the workspace as it was.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use keel_core::{
    AttachmentRef, ChangedEntity, Command, Core, CsvImportOptions, CsvImportPlan, CsvImportedItem,
    Executed, FieldType, ItemDetail, KeelError, NodeId, NodeKind, Patch, PersonId, Place,
    RestoreOptions, Sha256Hex, ValidationError, Version, WorkspaceId, default_data_dir,
    resolve_attachment, resolve_field, resolve_field_values, resolve_item, resolve_person,
    resolve_project, resolve_status, resolve_workflow, restore,
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::Failure;
use crate::args::{
    Command as Cli, FieldValue, ImportCommand, ImportCsvArgs, PlaceArgs, ProjectCommand,
    ProjectCreateArgs, TaskAssignArgs, TaskCommand, TaskCreateArgs, TaskDependArgs,
    TaskDescribeArgs, TaskEditArgs, TaskFieldArgs, TaskMoveArgs, WorkspaceCommand,
};
use crate::output::{Answer, clean};
use crate::read::{self, Done, Settings, resolve_located};

type Result<T> = std::result::Result<T, Failure>;

/// What `import csv` created.
#[derive(Debug, Serialize)]
pub struct Imported {
    /// Whether anything was created; `false` for a file without rows.
    pub changed: bool,
    /// The key prefix of the project.
    pub project: String,
    /// The items, in the order they were created, which is the order of their keys.
    pub items: Vec<CsvImportedItem>,
    /// The columns of the file that were not read.
    pub ignored_columns: Vec<String>,
    /// The document version after the import.
    pub version: Version,
}

/// The refusal of a file whose plan has problems: every problem, as text and as JSON.
pub fn refused_import_message(plan: &CsvImportPlan) -> String {
    let mut message = ValidationError::ImportProblems(plan.problems.len()).to_string();
    for problem in &plan.problems {
        message.push('\n');
        message.push_str(&crate::output::problem_line(problem));
    }
    message
}

pub fn refused_import_json(plan: &CsvImportPlan) -> String {
    serde_json::json!({
        "kind": "validation",
        "message": refused_import_message(plan),
        "problems": plan.problems,
        "ignored_columns": plan.ignored_columns,
    })
    .to_string()
}

/// What a write did, for the one JSON value it prints and for its text.
#[derive(Debug, Serialize)]
pub struct Written {
    /// Whether the command changed the workspace; `false` when it asked for what was already so.
    pub changed: bool,
    pub action: Action,
    pub kind: NodeKind,
    /// A project's key prefix, or a task's key.
    pub key: String,
    pub id: NodeId,
    /// For an attachment: the one that was attached or taken off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attached>,
    /// For a dependency: the task the task of `key` waits for (the predecessor).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Predecessor>,
    /// The command that undoes a delete, or adds a removed dependency again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore: Option<String>,
    /// The document version after the command.
    pub version: Version,
}

/// An attachment a write names.
#[derive(Debug, Serialize)]
pub struct Attached {
    pub file_name: String,
    pub sha256: Sha256Hex,
    pub size: u64,
}

impl From<&AttachmentRef> for Attached {
    fn from(held: &AttachmentRef) -> Self {
        Self {
            file_name: held.file_name.clone(),
            sha256: held.sha256.clone(),
            size: held.size,
        }
    }
}

/// The task a dependency's task waits for.
#[derive(Debug, Serialize)]
pub struct Predecessor {
    pub key: String,
    pub id: NodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Created,
    Renamed,
    Edited,
    Described,
    StatusSet,
    Assigned,
    FieldsSet,
    Moved,
    DependencyAdded,
    DependencyRemoved,
    Attached,
    Detached,
    Deleted,
    Restored,
}

/// A command line for the user to run again, as the CLI prints it. It names the workspace this
/// run chose by its ID and every entity by its ID, because the folder's other workspaces can
/// hold the same keys and a key can change or be renumbered, while an ID names the same entity
/// whatever the environment holds. A workspace without a readable ID cannot be named.
fn command_line(workspace: Option<WorkspaceId>, words: &str) -> String {
    match workspace {
        Some(workspace) => format!("keel --workspace {workspace} {words}"),
        None => format!("keel {words}"),
    }
}

/// A `task create` that made the task and then failed to describe it.
#[derive(Debug)]
pub struct Partial {
    key: String,
    id: NodeId,
    workspace: Option<WorkspaceId>,
    error: KeelError,
}

impl Partial {
    pub fn message(&self) -> String {
        let describe = command_line(self.workspace, &format!("task describe {} <TEXT>", self.id));
        match &self.error {
            KeelError::Recovered { .. } => format!(
                "created {} ({}) and its description was written all the same: {}",
                self.key, self.id, self.error
            ),
            KeelError::OutcomeUnknown(_) => format!(
                "created {} ({}), and it is not known whether its description was written: {}\n\
                 if the task has none, set it with: {describe}",
                self.key, self.id, self.error
            ),
            _ => format!(
                "created {} ({}) but its description is missing: {}\n\
                 set it with: {describe}",
                self.key, self.id, self.error
            ),
        }
    }

    /// The core's error object with the message of [`message`](Self::message) and the task that
    /// was created.
    pub fn json(&self) -> String {
        let mut error = serde_json::to_value(&self.error).unwrap_or_else(
            |_| serde_json::json!({"kind": "storage", "message": self.error.to_string()}),
        );
        if let Value::Object(object) = &mut error {
            object.insert("message".to_owned(), Value::String(self.message()));
            object.insert(
                "created".to_owned(),
                serde_json::json!({"key": self.key, "id": self.id}),
            );
            if !matches!(
                self.error,
                KeelError::Recovered { .. } | KeelError::OutcomeUnknown(_)
            ) {
                object.insert(
                    "missing".to_owned(),
                    Value::String("description".to_owned()),
                );
            }
        }
        error.to_string()
    }
}

pub fn run(command: &Cli, settings: &Settings) -> Done {
    let mut notes = Vec::new();
    let answer = answer(command, settings, &mut notes);
    Done { answer, notes }
}

fn answer(command: &Cli, settings: &Settings, notes: &mut Vec<String>) -> Result<Answer> {
    // There is no workspace to open: the restore makes one.
    if let Cli::Workspace {
        command:
            WorkspaceCommand::Restore {
                file,
                set_aside_existing,
            },
    } = command
    {
        return restore_workspace(file, *set_aside_existing, notes);
    }
    if let Cli::Import {
        command: ImportCommand::Csv(args),
    } = command
    {
        return import_csv(args, settings, notes);
    }
    let (mut core, workspace) = read::connect(settings, notes)?;
    let written = match command {
        Cli::Project { command } => project(&mut core, command, workspace)?,
        Cli::Task { command } => task(&mut core, command, workspace)?,
        _ => {
            return Err(KeelError::Storage("a read was run as a write".to_owned()).into());
        }
    };
    Ok(Answer::Written(Box::new(written)))
}

/// Makes a workspace of the data folder from the backup file.
fn restore_workspace(
    file: &Path,
    set_aside_existing: bool,
    notes: &mut Vec<String>,
) -> Result<Answer> {
    let options = RestoreOptions { set_aside_existing };
    match restore(&default_data_dir()?, file, options) {
        Ok(report) => Ok(Answer::Restored(Box::new(report))),
        Err(error) => {
            if matches!(
                error,
                KeelError::Validation(ValidationError::WorkspaceExists { .. })
            ) {
                notes.push(
                    "--set-aside-existing moves that folder to `replaced` in the data folder and \
                     restores; nothing is deleted"
                        .to_owned(),
                );
            }
            Err(error.into())
        }
    }
}

/// Plans the import of the file and, unless the plan has problems or only the plan is asked for,
/// applies it.
fn import_csv(
    args: &ImportCsvArgs,
    settings: &Settings,
    notes: &mut Vec<String>,
) -> Result<Answer> {
    let file = File::open(&args.file)
        .map_err(|error| Failure::Usage(format!("cannot read {}: {error}", args.file.display())))?;
    let (mut core, _) = read::connect(settings, notes)?;
    let project = resolve_project(&core, &args.project, false)?;
    let options = CsvImportOptions {
        map: args.map.clone(),
        map_at: Vec::new(),
        delimiter: args.delimiter,
    };
    let plan = core.plan_csv_import(project.id, file, &options)?;
    if args.dry_run {
        return Ok(Answer::ImportPlan(Box::new(plan)));
    }
    if !plan.problems.is_empty() {
        return Err(Failure::Import(Box::new(plan)));
    }
    let author = core.author();
    let done = core.apply_csv_import(&author, &plan)?;
    Ok(Answer::Imported(Box::new(Imported {
        changed: done.executed.change.is_some(),
        project: project.key.to_string(),
        items: done.items,
        ignored_columns: plan.ignored_columns,
        version: done.executed.version,
    })))
}

/// Runs `command` as the agent the core was opened as.
fn execute(core: &mut Core, command: Command) -> std::result::Result<Executed, KeelError> {
    let author = core.author();
    core.execute(&author, command)
}

/// One command as it is, several as one batch.
fn one_or_batch(mut commands: Vec<Command>) -> Command {
    if commands.len() == 1 {
        commands.remove(0)
    } else {
        Command::Batch { commands }
    }
}

fn project(
    core: &mut Core,
    command: &ProjectCommand,
    workspace: Option<WorkspaceId>,
) -> Result<Written> {
    match command {
        ProjectCommand::Create(args) => create_project(core, args),
        ProjectCommand::Rename { project, name } => {
            let found = resolve_project(core, project, true)?;
            let executed = execute(
                core,
                Command::RenameProject {
                    id: found.id,
                    name: name.clone(),
                },
            )?;
            Ok(written(
                Action::Renamed,
                NodeKind::Project,
                found.key.to_string(),
                found.id,
                &executed,
            ))
        }
        ProjectCommand::Delete { project } => {
            let found = resolve_project(core, project, true)?;
            let executed = execute(core, Command::DeleteProject { id: found.id })?;
            let key = found.key.to_string();
            let mut done = written(
                Action::Deleted,
                NodeKind::Project,
                key.clone(),
                found.id,
                &executed,
            );
            done.restore = Some(command_line(
                workspace,
                &format!("project restore {}", found.id),
            ));
            Ok(done)
        }
        ProjectCommand::Restore { project } => {
            let found = resolve_project(core, project, true)?;
            let executed = execute(core, Command::RestoreProject { id: found.id })?;
            Ok(written(
                Action::Restored,
                NodeKind::Project,
                found.key.to_string(),
                found.id,
                &executed,
            ))
        }
        // `main` runs the commands that read through `read`.
        ProjectCommand::List(_) | ProjectCommand::Show { .. } => Err(not_a_write()),
    }
}

fn create_project(core: &mut Core, args: &ProjectCreateArgs) -> Result<Written> {
    let workflow = args
        .workflow
        .as_deref()
        .map(|text| resolve_workflow(core, text, false).map(|workflow| workflow.id))
        .transpose()?;
    let executed = execute(
        core,
        Command::CreateProject {
            name: args.name.clone(),
            key_prefix: args.key.clone(),
            workflow,
        },
    )?;
    let id = created(&executed, |entity| match entity {
        ChangedEntity::Project(id) => Some(*id),
        _ => None,
    })?;
    let key = resolve_project(core, &id.to_string(), true)?
        .key
        .to_string();
    Ok(written(
        Action::Created,
        NodeKind::Project,
        key,
        id,
        &executed,
    ))
}

fn task(core: &mut Core, command: &TaskCommand, workspace: Option<WorkspaceId>) -> Result<Written> {
    match command {
        TaskCommand::Create(args) => create_task(core, args, workspace),
        TaskCommand::Edit(args) => edit_task(core, args),
        TaskCommand::Describe(args) => describe_task(core, args),
        TaskCommand::Status { task, status } => {
            let item = resolve_item(core, task, true)?;
            let status = resolve_status(core, item.project, status, false)?.id;
            let executed = execute(
                core,
                Command::SetStatus {
                    id: item.node.id,
                    status,
                },
            )?;
            Ok(item_written(Action::StatusSet, &item, &executed))
        }
        TaskCommand::Assign(args) => assign_task(core, args),
        TaskCommand::Field(args) => field_task(core, args),
        TaskCommand::Move(args) => move_task(core, args),
        TaskCommand::Depend(args) => depend_task(core, args, true, workspace),
        TaskCommand::Undepend(args) => depend_task(core, args, false, workspace),
        TaskCommand::Attach { task, file } => attach_file(core, task, file),
        TaskCommand::Detach { task, name } => detach(core, task, name),
        TaskCommand::Delete { task } => {
            let item = resolve_item(core, task, true)?;
            let executed = execute(core, Command::DeleteItem { id: item.node.id })?;
            let mut done = item_written(Action::Deleted, &item, &executed);
            done.restore = Some(command_line(
                workspace,
                &format!("task restore {}", item.node.id),
            ));
            Ok(done)
        }
        TaskCommand::Restore { task } => {
            let item = resolve_item(core, task, true)?;
            let executed = execute(core, Command::RestoreItem { id: item.node.id })?;
            Ok(item_written(Action::Restored, &item, &executed))
        }
        // `main` runs the commands that read through `read`.
        TaskCommand::List(_)
        | TaskCommand::Show { .. }
        | TaskCommand::Children { .. }
        | TaskCommand::Attachments { .. }
        | TaskCommand::Attachment { .. } => Err(not_a_write()),
    }
}

/// A task as `task create` made it, until its description is written.
struct Added {
    id: NodeId,
    key: String,
    kind: NodeKind,
    executed: Executed,
}

fn create_task(
    core: &mut Core,
    args: &TaskCreateArgs,
    workspace: Option<WorkspaceId>,
) -> Result<Written> {
    let under = match (&args.project, &args.parent) {
        (Some(project), None) => {
            let project = resolve_project(core, project, false)?;
            read::Located {
                id: project.id,
                project: project.id,
            }
        }
        (None, Some(parent)) => resolve_located(core, parent, false)?,
        // The argument group takes exactly one of them.
        _ => {
            return Err(Failure::Usage(
                "name the parent with --project or --parent".to_owned(),
            ));
        }
    };
    let status = args
        .status
        .as_deref()
        .map(|text| resolve_status(core, under.project, text, false).map(|status| status.id))
        .transpose()?;
    let assignees = args
        .assignee
        .iter()
        .map(|text| resolve_person(core, text, false).map(|person| person.id))
        .collect::<std::result::Result<BTreeSet<PersonId>, _>>()?;
    let fields = field_values(core, under.project, &args.field, &[])?;
    let place = place(core, &args.place)?;
    let description = match (&args.description, &args.description_file) {
        (Some(text), _) => Some(text.clone()),
        (None, Some(path)) => Some(read_text(path)?),
        (None, None) => None,
    };
    let added = add_task(
        core,
        Command::CreateItem {
            kind: args.kind.into(),
            parent: under.id,
            title: args.title.clone(),
            place,
            status,
            assignees,
            start_date: args.start_date,
            due_date: args.due_date,
            priority: args.priority.map(Into::into),
            fields: fields.into_iter().collect(),
        },
    )?;
    // The creation is the change, whether or not the description changes anything (an empty one
    // does not); the version is the one after the last command.
    let mut done = written(
        Action::Created,
        added.kind,
        added.key.clone(),
        added.id,
        &added.executed,
    );
    if let Some(text) = description {
        done.version = add_description(core, &added, text, workspace)?.version;
    }
    Ok(done)
}

/// Runs the creation and reads back the key the task got.
fn add_task(core: &mut Core, command: Command) -> Result<Added> {
    let executed = execute(core, command)?;
    let id = created(&executed, |entity| match entity {
        ChangedEntity::Item(id) => Some(*id),
        _ => None,
    })?;
    let item = resolve_item(core, &id.to_string(), true).map_err(|error| {
        KeelError::Storage(format!("created {id}, but reading it back failed: {error}"))
    })?;
    Ok(Added {
        id,
        key: item.node.key.to_string(),
        kind: item.node.kind,
        executed,
    })
}

/// Writes the description of a task `add_task` made; a failure is the one that says the task
/// exists without it.
fn add_description(
    core: &mut Core,
    added: &Added,
    text: String,
    workspace: Option<WorkspaceId>,
) -> Result<Executed> {
    execute(core, Command::SetDescription { id: added.id, text }).map_err(|error| {
        Failure::Partial(Box::new(Partial {
            key: added.key.clone(),
            id: added.id,
            workspace,
            error,
        }))
    })
}

fn edit_task(core: &mut Core, args: &TaskEditArgs) -> Result<Written> {
    let item = resolve_item(core, &args.task, true)?;
    let executed = execute(
        core,
        Command::UpdateItem {
            id: item.node.id,
            title: args.title.clone(),
            start_date: patch(args.start_date, args.clear_start_date),
            due_date: patch(args.due_date, args.clear_due_date),
            priority: patch(args.priority.map(Into::into), args.clear_priority),
        },
    )?;
    Ok(item_written(Action::Edited, &item, &executed))
}

fn describe_task(core: &mut Core, args: &TaskDescribeArgs) -> Result<Written> {
    let item = resolve_item(core, &args.task, true)?;
    let text = match (&args.text, &args.file) {
        (Some(text), _) => text.clone(),
        (None, Some(path)) => read_text(path)?,
        // The argument group takes one of them.
        (None, None) => return Err(Failure::Usage("give the text or --file".to_owned())),
    };
    let executed = execute(
        core,
        Command::SetDescription {
            id: item.node.id,
            text,
        },
    )?;
    Ok(item_written(Action::Described, &item, &executed))
}

fn assign_task(core: &mut Core, args: &TaskAssignArgs) -> Result<Written> {
    let item = resolve_item(core, &args.task, true)?;
    let people = |texts: &[String], include_deleted: bool| {
        texts
            .iter()
            .map(|text| resolve_person(core, text, include_deleted).map(|person| person.id))
            .collect::<std::result::Result<BTreeSet<PersonId>, KeelError>>()
    };
    let persons = if args.clear {
        BTreeSet::new()
    } else if !args.set.is_empty() {
        people(&args.set, false)?
    } else {
        let add = people(&args.add, false)?;
        // A deleted person can still be taken off a task.
        let remove = people(&args.remove, true)?;
        if let Some(both) = add.intersection(&remove).next() {
            return Err(Failure::Usage(format!(
                "person {both} is both added and removed"
            )));
        }
        let mut persons = item.node.assignees.clone();
        persons.extend(add);
        persons.retain(|person| !remove.contains(person));
        persons
    };
    let executed = execute(
        core,
        Command::SetAssignees {
            id: item.node.id,
            persons,
        },
    )?;
    Ok(item_written(Action::Assigned, &item, &executed))
}

fn field_task(core: &mut Core, args: &TaskFieldArgs) -> Result<Written> {
    let item = resolve_item(core, &args.task, true)?;
    let values = field_values(core, item.project, &args.set, &args.clear)?;
    let commands: Vec<Command> = values
        .into_iter()
        .map(|(field, value)| Command::SetFieldValue {
            item: item.node.id,
            field,
            value: (!value.is_null()).then_some(value),
        })
        .collect();
    let executed = execute(core, one_or_batch(commands))?;
    Ok(item_written(Action::FieldsSet, &item, &executed))
}

fn move_task(core: &mut Core, args: &TaskMoveArgs) -> Result<Written> {
    let item = resolve_item(core, &args.task, true)?;
    let new_parent = resolve_located(core, &args.parent, false)?.id;
    let place = place(core, &args.place)?;
    let executed = execute(
        core,
        Command::MoveItem {
            id: item.node.id,
            new_parent,
            place,
        },
    )?;
    Ok(item_written(Action::Moved, &item, &executed))
}

/// `keel task depend` and `undepend`: `args.task` waits for `args.on`, so the predecessor of the
/// core's command (`from`) is the `--on` task and its successor (`to`) the task. Both ends are
/// resolved with deleted tasks included, so that the core says that one is deleted, and so that a
/// dependency on a deleted task can still be removed.
fn depend_task(
    core: &mut Core,
    args: &TaskDependArgs,
    add: bool,
    workspace: Option<WorkspaceId>,
) -> Result<Written> {
    let task = resolve_item(core, &args.task, true)?;
    let predecessor = resolve_item(core, &args.on, true)?;
    let (from, to) = (predecessor.node.id, task.node.id);
    let on = predecessor.node.key.to_string();
    let (action, command) = if add {
        (Action::DependencyAdded, Command::AddDependency { from, to })
    } else {
        (
            Action::DependencyRemoved,
            Command::RemoveDependency { from, to },
        )
    };
    let executed = execute(core, command)?;
    let mut done = item_written(action, &task, &executed);
    // The core names the command that adds the pair again only when it would be accepted now: it
    // would be refused while an end is deleted.
    if let Some(Command::AddDependency { from, to }) = &executed.inverse {
        done.restore = Some(command_line(
            workspace,
            &format!("task depend {to} --on {from}"),
        ));
    }
    done.depends_on = Some(Predecessor { key: on, id: from });
    Ok(done)
}

/// Stores the file and attaches it under its name. The task is resolved first, without the
/// deleted ones, so that nothing is stored for a task that cannot take it.
fn attach_file(core: &mut Core, task: &str, file: &Path) -> Result<Written> {
    let unreadable = |why: String| Failure::Usage(format!("cannot read {}: {why}", file.display()));
    let metadata = std::fs::metadata(file).map_err(|error| unreadable(error.to_string()))?;
    if !metadata.is_file() {
        return Err(unreadable("it is not a file".to_owned()));
    }
    File::open(file).map_err(|error| unreadable(error.to_string()))?;
    let item = resolve_item(core, task, false)?;
    let blob = core.store_blob(file)?;
    let executed = execute(
        core,
        Command::AddAttachment {
            node: item.node.id,
            sha256: blob.sha256.clone(),
            file_name: blob.file_name.clone(),
            media_type: blob.media_type,
        },
    )?;
    let mut done = item_written(Action::Attached, &item, &executed);
    // A task that holds the content already keeps the name it has for it.
    let held = item
        .node
        .attachments
        .iter()
        .find(|held| held.sha256 == blob.sha256);
    done.attachment = Some(held.map_or(
        Attached {
            file_name: blob.file_name,
            sha256: blob.sha256,
            size: blob.size,
        },
        Attached::from,
    ));
    Ok(done)
}

fn detach(core: &mut Core, task: &str, name: &str) -> Result<Written> {
    let item = resolve_item(core, task, true)?;
    let held = resolve_attachment(&item.node, name)?;
    let executed = execute(
        core,
        Command::RemoveAttachment {
            node: item.node.id,
            sha256: held.sha256.clone(),
        },
    )?;
    let mut done = item_written(Action::Detached, &item, &executed);
    done.attachment = Some(Attached::from(&held));
    Ok(done)
}

fn place(core: &Core, args: &PlaceArgs) -> Result<Place> {
    match (&args.after, args.first) {
        (Some(sibling), _) => Ok(Place::After(resolve_item(core, sibling, false)?.node.id)),
        (None, true) => Ok(Place::First),
        (None, false) => Ok(Place::Last),
    }
}

/// The values of `set` and the fields of `clear` (a `null`), by the names the arguments gave,
/// resolved by the core against the fields enabled for `project`. A value is read as JSON where
/// the field's type needs it (a number, a checkbox, the options of a multi select) and is
/// otherwise text; whether it is valid for the field is the command's decision.
fn field_values(
    core: &Core,
    project: NodeId,
    set: &[FieldValue],
    clear: &[String],
) -> Result<BTreeMap<keel_core::FieldId, Value>> {
    let mut named = Map::new();
    let mut give = |field: &str, value: Value| {
        // A map keeps one entry for a key: a field named twice the same way has to be refused
        // here, since the core never sees the first. One named in two ways the core refuses.
        if named.insert(field.to_owned(), value).is_some() {
            return Err(Failure::Usage(format!(
                "the field {field:?} is given twice"
            )));
        }
        Ok(())
    };
    for entry in set {
        let definition = resolve_field(core, project, &entry.field, false)?;
        give(&entry.field, field_json(definition.field_type, &entry.text))?;
    }
    for field in clear {
        give(field, Value::Null)?;
    }
    Ok(resolve_field_values(core, project, &named)?)
}

fn field_json(field_type: FieldType, text: &str) -> Value {
    let text_value = || Value::String(text.to_owned());
    match field_type {
        FieldType::Number => serde_json::from_str::<serde_json::Number>(text.trim())
            .map_or_else(|_| text_value(), Value::Number),
        FieldType::Checkbox => match text.trim() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => text_value(),
        },
        FieldType::MultiSelect => serde_json::from_str::<Vec<String>>(text.trim()).map_or_else(
            |_| {
                if text.trim_start().starts_with('[') {
                    text_value()
                } else {
                    Value::Array(vec![text_value()])
                }
            },
            |names| Value::Array(names.into_iter().map(Value::String).collect()),
        ),
        FieldType::Text
        | FieldType::SingleSelect
        | FieldType::Person
        | FieldType::Date
        | FieldType::Url => text_value(),
    }
}

fn patch<T>(set: Option<T>, clear: bool) -> Patch<T> {
    if clear {
        Patch::Clear
    } else {
        set.map_or(Patch::Keep, Patch::Set)
    }
}

/// The text of a file, or of standard input for `-`, exactly as it is.
pub fn read_text(path: &Path) -> Result<String> {
    let cannot = |what: &str, error: &dyn std::fmt::Display| {
        Failure::Usage(format!("cannot read {what}: {error}"))
    };
    let bytes = if path.as_os_str() == "-" {
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut bytes)
            .map_err(|error| cannot("standard input", &error))?;
        bytes
    } else {
        std::fs::read(path).map_err(|error| cannot(&path.display().to_string(), &error))?
    };
    String::from_utf8(bytes).map_err(|_| {
        let what = if path.as_os_str() == "-" {
            "standard input".to_owned()
        } else {
            path.display().to_string()
        };
        Failure::Usage(format!("{what} is not valid UTF-8 text"))
    })
}

/// The ID of the entity a command created, found by `pick` among the entities it reports.
fn created(
    executed: &Executed,
    pick: impl Fn(&ChangedEntity) -> Option<NodeId>,
) -> std::result::Result<NodeId, KeelError> {
    executed.created.iter().find_map(pick).ok_or_else(|| {
        KeelError::Storage("the core reported no entity for what was created".to_owned())
    })
}

fn written(
    action: Action,
    kind: NodeKind,
    key: String,
    id: NodeId,
    executed: &Executed,
) -> Written {
    Written {
        changed: executed.change.is_some(),
        action,
        kind,
        key,
        id,
        attachment: None,
        depends_on: None,
        restore: None,
        version: executed.version.clone(),
    }
}

fn item_written(action: Action, item: &ItemDetail, executed: &Executed) -> Written {
    written(
        action,
        item.node.kind,
        item.node.key.to_string(),
        item.node.id,
        executed,
    )
}

fn not_a_write() -> Failure {
    KeelError::Storage("a read was run as a write".to_owned()).into()
}

impl Written {
    /// The name of the attachment, as text; empty for a write that is about none.
    fn file_name(&self) -> String {
        self.attachment
            .as_ref()
            .map_or_else(String::new, |held| clean(&held.file_name))
    }

    /// The task a dependency's task waits for, as text; empty for a write that is no dependency.
    fn predecessor(&self) -> String {
        self.depends_on
            .as_ref()
            .map_or_else(String::new, |on| format!("{} ({})", clean(&on.key), on.id))
    }

    /// The text a person reads, ending in a line break.
    pub fn text(&self) -> String {
        let kind = match self.kind {
            NodeKind::Project => "project",
            NodeKind::Epic => "epic",
            NodeKind::Task => "task",
            NodeKind::Subtask => "subtask",
        };
        let what = format!("{kind} {} ({})", clean(&self.key), self.id);
        let mut text = if self.changed {
            match self.action {
                Action::Created => format!("Created {what}."),
                Action::Renamed => format!("Renamed {what}."),
                Action::Edited => format!("Changed {what}."),
                Action::Described => format!("Described {what}."),
                Action::StatusSet => format!("Changed the status of {what}."),
                Action::Assigned => format!("Changed the assignees of {what}."),
                Action::FieldsSet => format!("Changed the field values of {what}."),
                Action::Moved => format!("Moved {what}."),
                Action::DependencyAdded => {
                    format!("Made {what} depend on {}.", self.predecessor())
                }
                Action::DependencyRemoved => {
                    format!(
                        "Removed the dependency of {what} on {}.",
                        self.predecessor()
                    )
                }
                Action::Attached => format!("Attached {} to {what}.", self.file_name()),
                Action::Detached => format!("Detached {} from {what}.", self.file_name()),
                Action::Deleted => format!("Deleted {what}, with everything below it."),
                Action::Restored => format!("Restored {what}."),
            }
        } else if matches!(self.action, Action::Attached) {
            format!(
                "No change: {what} already holds this content, as {}.",
                self.file_name()
            )
        } else if matches!(self.action, Action::DependencyRemoved) {
            format!(
                "No change: {what} does not depend on {}.",
                self.predecessor()
            )
        } else {
            format!("No change: {what} is already as asked.")
        };
        text.push('\n');
        if let (true, Some(restore)) = (self.changed, &self.restore) {
            let _ = writeln!(text, "Restore it with: {}", clean(restore));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use keel_core::{
        AgentIdentity, AuthorContext, Client, CoreConfig, NewPerson, Place, choose_workspace,
    };

    use super::*;
    use crate::temp_dir::TempDir;

    #[test]
    fn a_task_whose_description_fails_is_reported_with_its_key_and_stays() {
        let data = TempDir::new();
        let data_dir = data.path("data");
        let human = AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        );
        let mut human_core = Core::create(
            &data_dir.join("workspaces").join("Home"),
            "Home",
            &NewPerson {
                display_name: "Ada".to_owned(),
                email: None,
            },
            CoreConfig::new(human),
        )
        .unwrap();
        human_core
            .execute(
                &human,
                Command::CreateProject {
                    name: "Keel".to_owned(),
                    key_prefix: "KEEL".to_owned(),
                    workflow: None,
                },
            )
            .unwrap();
        drop(human_core);

        let summary = choose_workspace(&data_dir, None).unwrap();
        let identity = AgentIdentity::new("Claude", Client::Cli).unwrap();
        let mut core = Core::open_as_agent(&summary, &identity).unwrap();
        let project = resolve_project(&core, "KEEL", false).unwrap().id;
        let added = add_task(
            &mut core,
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "Half".to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        )
        .unwrap();
        assert_eq!(added.key, "KEEL-1");

        core.fail_next_command_after(1);
        let workspace = summary.id;
        assert!(workspace.is_some());
        let failure =
            add_description(&mut core, &added, "the text".to_owned(), workspace).unwrap_err();
        assert_eq!(failure.code(), 1);
        let Failure::Partial(partial) = &failure else {
            panic!("not a partial failure: {}", failure.text());
        };
        assert_eq!((partial.key.as_str(), partial.id), ("KEEL-1", added.id));
        let text = failure.text();
        assert!(
            text.contains("created KEEL-1") && text.contains("description is missing"),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "set it with: keel --workspace {} task describe {} <TEXT>",
                workspace.unwrap(),
                added.id
            )),
            "{text}"
        );
        let json: Value = serde_json::from_str(&failure.json()).unwrap();
        assert_eq!(json["kind"], "storage");
        assert_eq!(json["created"]["key"], "KEEL-1");
        assert_eq!(json["created"]["id"], added.id.to_string());
        assert_eq!(json["missing"], "description");

        // The task exists without its description, and the workspace goes on working.
        let held = resolve_item(&core, "KEEL-1", false).unwrap();
        assert_eq!(
            (held.node.title.as_str(), held.description.as_str()),
            ("Half", "")
        );
        add_description(&mut core, &added, "the text".to_owned(), workspace).unwrap();
        assert_eq!(
            resolve_item(&core, "KEEL-1", false).unwrap().description,
            "the text"
        );
    }
    /// The workspace "Home" with the project KEEL, opened as the CLI agent "Claude".
    fn agent_home(data: &TempDir) -> (Core, keel_core::WorkspaceSummary) {
        let data_dir = data.path("data");
        let human = AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        );
        let mut human_core = Core::create(
            &data_dir.join("workspaces").join("Home"),
            "Home",
            &NewPerson {
                display_name: "Ada".to_owned(),
                email: None,
            },
            CoreConfig::new(human),
        )
        .unwrap();
        human_core
            .execute(
                &human,
                Command::CreateProject {
                    name: "Keel".to_owned(),
                    key_prefix: "KEEL".to_owned(),
                    workflow: None,
                },
            )
            .unwrap();
        drop(human_core);
        let summary = choose_workspace(&data_dir, None).unwrap();
        let identity = AgentIdentity::new("Claude", Client::Cli).unwrap();
        (Core::open_as_agent(&summary, &identity).unwrap(), summary)
    }

    fn create_args(name: &str, key: &str) -> ProjectCreateArgs {
        ProjectCreateArgs {
            name: name.to_owned(),
            key: key.to_owned(),
            workflow: None,
        }
    }

    #[test]
    fn a_write_that_fails_after_its_record_was_written_says_that_it_was_made() {
        let data = TempDir::new();
        let (mut core, _) = agent_home(&data);

        core.fail_next_command_append(true);
        let failure = create_project(&mut core, &create_args("Support", "SUP")).unwrap_err();

        assert_eq!(failure.code(), 1);
        let text = failure.text();
        assert!(text.contains("do not repeat it"), "{text}");
        let json: Value = serde_json::from_str(&failure.json()).unwrap();
        assert_eq!(json["kind"], "recovered", "{json}");
        assert_eq!(json["changed"], true, "{json}");
        let project = resolve_project(&core, "SUP", false).unwrap();
        assert_eq!(
            json["created"],
            serde_json::json!([{"type": "project", "id": project.id}]),
            "{json}"
        );
        assert!(json["command_id"].is_string(), "{json}");
        assert!(json["version"].is_string(), "{json}");
    }

    #[test]
    fn a_write_that_fails_before_its_record_was_written_is_a_plain_storage_error() {
        let data = TempDir::new();
        let (mut core, _) = agent_home(&data);

        core.fail_next_command_append(false);
        let failure = create_project(&mut core, &create_args("Support", "SUP")).unwrap_err();

        let json: Value = serde_json::from_str(&failure.json()).unwrap();
        assert_eq!(json["kind"], "storage", "{json}");
        assert!(json.get("changed").is_none(), "{json}");
        assert!(resolve_project(&core, "SUP", false).is_err());
        let text = failure.text();
        assert!(!text.contains("do not repeat"), "{text}");
        assert!(!text.contains("not known"), "{text}");
    }

    #[test]
    fn a_write_whose_outcome_is_not_known_says_to_read_before_repeating_it() {
        let failure = Failure::Keel(KeelError::OutcomeUnknown("the disk is gone".to_owned()));

        let text = failure.text();
        assert!(
            text.contains("not known whether the command was written"),
            "{text}"
        );
        assert!(
            text.contains("read the workspace before repeating it"),
            "{text}"
        );
        let json: Value = serde_json::from_str(&failure.json()).unwrap();
        assert_eq!(json["kind"], "outcome_unknown", "{json}");
        assert!(json.get("changed").is_none(), "{json}");
    }

    #[test]
    fn a_description_whose_write_outcome_is_known_or_not_is_told_as_such() {
        let data = TempDir::new();
        let (mut core, summary) = agent_home(&data);
        let project = resolve_project(&core, "KEEL", false).unwrap().id;
        let added = add_task(
            &mut core,
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "Half".to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        )
        .unwrap();

        // The description's record reached the log: it exists, and the error says so.
        core.fail_next_command_append(true);
        let failure =
            add_description(&mut core, &added, "the text".to_owned(), summary.id).unwrap_err();
        let text = failure.text();
        assert!(
            text.contains("its description was written all the same"),
            "{text}"
        );
        assert!(!text.contains("description is missing"), "{text}");
        let json: Value = serde_json::from_str(&failure.json()).unwrap();
        assert_eq!(json["kind"], "recovered", "{json}");
        assert_eq!(json["changed"], true, "{json}");
        assert!(json.get("missing").is_none(), "{json}");
        assert_eq!(
            resolve_item(&core, "KEEL-1", false).unwrap().description,
            "the text"
        );

        // An outcome that is not known does not claim the description is missing.
        let Failure::Partial(partial) = failure else {
            panic!("not a partial failure");
        };
        let unknown = Partial {
            error: KeelError::OutcomeUnknown("the disk is gone".to_owned()),
            ..*partial
        };
        let text = unknown.message();
        assert!(
            text.contains("not known whether its description was written"),
            "{text}"
        );
        assert!(
            text.contains("read the workspace before repeating it"),
            "{text}"
        );
        assert!(!text.contains("description is missing"), "{text}");
        let json: Value = serde_json::from_str(&unknown.json()).unwrap();
        assert_eq!(json["kind"], "outcome_unknown", "{json}");
        assert!(json.get("missing").is_none(), "{json}");
        assert!(json.get("changed").is_none(), "{json}");
        assert_eq!(json["created"]["key"], "KEEL-1", "{json}");
    }
}

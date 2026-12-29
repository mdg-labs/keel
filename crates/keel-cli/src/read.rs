//! The reads: open the workspace as the agent, turn the arguments into a core query, and view
//! what it answers. Nothing here changes a workspace.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use keel_core::{
    AgentIdentity, AttachmentContent, AttachmentRef, BackupOptions, Client, CompactionPolicy, Core,
    DateFilter, ExportScope, Filter, HistoryEntity, ItemKey, ItemQuery, KeelError, NodeId,
    NodeKind, Page, Predicate, Query, QueryResult, SearchQuery, ValidationError, WorkspaceId,
    WorkspaceSummary, choose_workspace, default_data_dir, lies_in_workspace, list_workspaces,
    resolve_attachment, resolve_item, resolve_person, resolve_project, resolve_status,
    view_history, view_item, view_item_page, view_project, view_projects,
};
use serde::Serialize;

use crate::Failure;
use crate::args::{
    Command, ExportCommand, ExportCsvArgs, ExportJsonArgs, FieldCommand, HistoryArgs, PageArgs,
    PersonCommand, ProjectCommand, SearchArgs, TaskCommand, TaskListArgs, ViewCommand,
    WorkflowCommand, WorkspaceCommand,
};
use crate::dependencies;
use crate::output::Answer;

/// The name an agent reads as when `--agent` and `KEEL_AGENT` name none.
pub const DEFAULT_AGENT: &str = "Claude";

/// Who reads, and which workspace, as the command line and the environment settled it.
pub struct Settings {
    pub workspace: Option<String>,
    pub agent: String,
}

/// What a command came to: its answer or why it has none, and what it has to tell on standard
/// error. The notes are those of an open that succeeded, so they are there when the command then
/// fails.
pub struct Done {
    pub answer: std::result::Result<Answer, Failure>,
    pub notes: Vec<String>,
}

type Result<T> = std::result::Result<T, KeelError>;

pub fn run(command: &Command, settings: &Settings) -> Done {
    let mut notes = Vec::new();
    let answer = answer(command, settings, &mut notes);
    Done { answer, notes }
}

fn answer(
    command: &Command,
    settings: &Settings,
    notes: &mut Vec<String>,
) -> std::result::Result<Answer, Failure> {
    if matches!(
        command,
        Command::Workspace {
            command: WorkspaceCommand::List
        }
    ) {
        return Ok(Answer::Workspaces(list_workspaces(&default_data_dir()?)?));
    }
    let (mut core, _) = connect(settings, notes)?;
    if let Command::Workspace {
        command: WorkspaceCommand::Backup { file, force },
    } = command
    {
        let report = core.backup(
            file,
            BackupOptions {
                replace: *force,
                ..BackupOptions::default()
            },
        )?;
        return Ok(Answer::Backup(Box::new(report)));
    }
    if let Command::Task {
        command: TaskCommand::Attachment { task, name, output },
    } = command
    {
        return attachment_content(&core, task, name, output);
    }
    if let Command::Export { command } = command {
        return match command {
            ExportCommand::Json(args) => export_json(&core, args),
            ExportCommand::Csv(args) => export_csv(&core, args),
        };
    }
    Ok(ask(&core, command)?)
}

/// The export as the core builds it, printed or written to the file `-o` names.
fn export_json(core: &Core, args: &ExportJsonArgs) -> std::result::Result<Answer, Failure> {
    let project = named_project(core, args.project.as_deref(), args.include_deleted)?;
    let export = core.export_json(ExportScope {
        project,
        include_deleted: args.include_deleted,
    })?;
    let json = serde_json::to_string_pretty(&export)
        .map_err(|error| Failure::Output(format!("cannot write the export as JSON: {error}")))?;
    let Some(path) = &args.output else {
        return Ok(Answer::Json(json));
    };
    into_file(core, path, "an export", (json + "\n").as_bytes())
}

/// The CSV as the core builds it, without its byte order mark under `--no-bom`, printed or
/// written to the file `-o` names.
fn export_csv(core: &Core, args: &ExportCsvArgs) -> std::result::Result<Answer, Failure> {
    let project = resolve_project(core, &args.project, false)?.id;
    let mut csv = core.export_csv(project)?;
    if args.no_bom && csv.starts_with('\u{feff}') {
        csv.remove(0);
    }
    let Some(path) = &args.output else {
        return Ok(Answer::Csv(csv));
    };
    into_file(core, path, "an export", csv.as_bytes())
}

/// One attachment of a task, and whether its content can be read.
#[derive(Debug, Serialize)]
pub struct AttachmentShown {
    #[serde(flatten)]
    pub attachment: AttachmentRef,
    /// `false` when the attachment store does not hold the content.
    pub stored: bool,
}

/// Writes the content of the attachment `name` of the task `task` to the file `output`.
fn attachment_content(
    core: &Core,
    task: &str,
    name: &str,
    output: &Path,
) -> std::result::Result<Answer, Failure> {
    let detail = resolve_item(core, task, false)?;
    let held = resolve_attachment(&detail.node, name)?;
    match core.open_attachment(&held.sha256)? {
        AttachmentContent::Present(content) => into_file(core, output, "an attachment", content),
        AttachmentContent::Missing => Err(KeelError::NotFound {
            entity: "attachment content",
            id: held.sha256.to_string(),
        }
        .into()),
    }
}

/// Writes `content`, which is `written`, to the file at `path`, unless that is in the folder of
/// the workspace `core` has open.
fn into_file(
    core: &Core,
    path: &Path,
    written: &'static str,
    content: impl io::Read,
) -> std::result::Result<Answer, Failure> {
    let unwritable =
        |error: io::Error| Failure::Output(format!("cannot write {}: {error}", path.display()));
    if lies_in_workspace(core.folder(), path).map_err(unwritable)? {
        return Err(KeelError::from(ValidationError::InsideWorkspace {
            destination: path.display().to_string(),
            written,
        })
        .into());
    }
    replace_file(path, content).map_err(unwritable)?;
    Ok(Answer::InFile)
}

/// Puts `content` in the file at `path`, replacing one that is there. It is written to a new
/// file next to it, which is then moved over it, so a failure leaves what was there as it was.
fn replace_file(path: &Path, mut content: impl io::Read) -> io::Result<()> {
    let mut name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it names no file"))?
        .to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let mut file = File::create_new(&temporary)?;
    let written = io::copy(&mut content, &mut file).and_then(|_| file.sync_all());
    drop(file);
    let moved = written.and_then(|()| fs::rename(&temporary, path));
    if moved.is_err() {
        // The temporary file is this call's own; what is reported is why the export failed.
        let _ = fs::remove_file(&temporary);
    }
    moved
}

/// The workspace `settings` names, opened as the agent, with its ID. The notes of the open are
/// added to `notes` before anything else is done with the workspace.
pub fn connect(
    settings: &Settings,
    notes: &mut Vec<String>,
) -> Result<(Core, Option<WorkspaceId>)> {
    let data_dir = default_data_dir()?;
    let summary = choose_workspace(&data_dir, settings.workspace.as_deref())?;
    let (core, opened) = open(&summary, &settings.agent)?;
    notes.extend(opened);
    Ok((core, summary.id))
}

/// Opens `summary` as the agent. A process that runs once never compacts, since another process
/// that has the workspace open would make it wait for a lock and fail.
fn open(summary: &WorkspaceSummary, agent: &str) -> Result<(Core, Vec<String>)> {
    let identity = AgentIdentity::new(agent, Client::Cli)?;
    let core = Core::open_as_agent_with(summary, &identity, |config| {
        config.with_compaction(CompactionPolicy::never())
    })?;
    let mut notes = Vec::new();
    if let Some(notice) = core
        .damaged_snapshot_notice()
        .or_else(|| core.older_writer_notice())
    {
        notes.push(notice);
    } else if core.is_read_only() {
        notes.push(
            "this workspace was written by a newer Keel and is opened read-only; what this \
             version understands is shown"
                .to_owned(),
        );
    }
    let repaired = core.normalization();
    if repaired.commits > 0 {
        notes.push(format!(
            "opening the workspace repaired it with {} commit(s) of the system author",
            repaired.commits
        ));
    }
    if let Some(error) = &repaired.error {
        notes.push(format!(
            "opening the workspace could not repair it: {error}"
        ));
    }
    Ok((core, notes))
}

fn ask(core: &Core, command: &Command) -> Result<Answer> {
    match command {
        // `answer` answers them itself.
        Command::Workspace { .. } => Err(KeelError::Storage(
            "`workspace list` does not read inside a workspace".to_owned(),
        )),
        // `main` runs them through `json`.
        Command::Query(_) | Command::Exec(_) => Err(KeelError::Storage(
            "`query` and `exec` do not run as a read of the commands".to_owned(),
        )),
        // `main` runs it through `write`.
        Command::Import { .. } => Err(KeelError::Storage(
            "`import` does not run as a read of the workspace".to_owned(),
        )),
        // `answer` runs it: it can fail to write a file, which is no error of the core.
        Command::Export { .. } => Err(KeelError::Storage(
            "`export` does not run as a query of the workspace".to_owned(),
        )),
        Command::Project { command } => project(core, command),
        Command::Task { command } => task(core, command),
        Command::Search(args) => search(core, args),
        Command::Workflow {
            command: WorkflowCommand::List(deleted),
        } => match query(
            core,
            &Query::ListWorkflows {
                include_deleted: deleted.deleted,
            },
        )? {
            QueryResult::Workflows(workflows) => Ok(Answer::Workflows(workflows, deleted.deleted)),
            _ => Err(unexpected()),
        },
        Command::Field {
            command: FieldCommand::List { project, deleted },
        } => {
            let project = named_project(core, project.as_deref(), deleted.deleted)?;
            match query(
                core,
                &Query::ListFields {
                    project,
                    include_deleted: deleted.deleted,
                },
            )? {
                QueryResult::Fields(fields) => Ok(Answer::Fields(fields, deleted.deleted)),
                _ => Err(unexpected()),
            }
        }
        Command::Person {
            command: PersonCommand::List(deleted),
        } => match query(
            core,
            &Query::ListPeople {
                include_deleted: deleted.deleted,
            },
        )? {
            QueryResult::People(people) => Ok(Answer::People(people)),
            _ => Err(unexpected()),
        },
        Command::View {
            command: ViewCommand::List { project, deleted },
        } => {
            let scope = named_project(core, project.as_deref(), deleted.deleted)?;
            match query(
                core,
                &Query::ListViews {
                    scope,
                    include_deleted: deleted.deleted,
                },
            )? {
                QueryResult::Views(views) => Ok(Answer::Views(views)),
                _ => Err(unexpected()),
            }
        }
        Command::History(args) => history(core, args),
    }
}

/// The ID of the project `text` names, if it names one.
fn named_project(core: &Core, text: Option<&str>, include_deleted: bool) -> Result<Option<NodeId>> {
    text.map(|text| resolve_project(core, text, include_deleted).map(|project| project.id))
        .transpose()
}

fn project(core: &Core, command: &ProjectCommand) -> Result<Answer> {
    match command {
        ProjectCommand::List(deleted) => {
            let QueryResult::Projects(projects) = query(
                core,
                &Query::ListProjects {
                    include_deleted: deleted.deleted,
                },
            )?
            else {
                return Err(unexpected());
            };
            Ok(Answer::Projects(view_projects(core, &projects)?))
        }
        ProjectCommand::Show { project, deleted } => {
            let project = resolve_project(core, project, deleted.deleted)?;
            Ok(Answer::Project(Box::new(view_project(core, &project)?)))
        }
        ProjectCommand::Create(_)
        | ProjectCommand::Rename { .. }
        | ProjectCommand::Delete { .. }
        | ProjectCommand::Restore { .. } => Err(not_a_read()),
    }
}

fn task(core: &Core, command: &TaskCommand) -> Result<Answer> {
    match command {
        TaskCommand::List(args) => task_list(core, args),
        TaskCommand::Show { task, deleted } => {
            let detail = resolve_item(core, task, deleted.deleted)?;
            let view = view_item(core, &detail)?;
            Ok(Answer::Item(Box::new(dependencies::shown(
                core,
                view,
                &detail,
                deleted.deleted,
            )?)))
        }
        TaskCommand::Children { parent, deleted } => {
            let parent = resolve_node(core, parent, deleted.deleted)?;
            let QueryResult::Items(page) = query(
                core,
                &Query::ListChildren {
                    parent,
                    include_deleted: deleted.deleted,
                },
            )?
            else {
                return Err(unexpected());
            };
            Ok(Answer::Items(view_item_page(core, &page)?, 0))
        }
        TaskCommand::Attachments { task } => {
            let detail = resolve_item(core, task, false)?;
            let shown = detail
                .node
                .attachments
                .into_iter()
                .map(|attachment| {
                    let stored = matches!(
                        core.open_attachment(&attachment.sha256)?,
                        AttachmentContent::Present(_)
                    );
                    Ok(AttachmentShown { attachment, stored })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Answer::Attachments(shown))
        }
        // Written to a file by `attachment_content`, before this.
        TaskCommand::Attachment { .. } => Err(unexpected()),
        TaskCommand::Create(_)
        | TaskCommand::Edit(_)
        | TaskCommand::Describe(_)
        | TaskCommand::Status { .. }
        | TaskCommand::Assign(_)
        | TaskCommand::Field(_)
        | TaskCommand::Move(_)
        | TaskCommand::Depend(_)
        | TaskCommand::Undepend(_)
        | TaskCommand::Attach { .. }
        | TaskCommand::Detach { .. }
        | TaskCommand::Delete { .. }
        | TaskCommand::Restore { .. } => Err(not_a_read()),
    }
}

fn query(core: &Core, query: &Query) -> Result<QueryResult> {
    core.query(query)
}

/// `main` runs the commands that write through `write`; one that reaches a read is a bug.
fn not_a_read() -> KeelError {
    KeelError::Storage("a command that writes was run as a read".to_owned())
}

fn unexpected() -> KeelError {
    KeelError::Storage("the core answered a query with an answer of another kind".to_owned())
}

fn page(args: PageArgs) -> Page {
    Page {
        limit: args.limit,
        offset: args.offset,
    }
}

fn predicate(predicate: Predicate) -> Filter {
    Filter::Predicate(predicate)
}

/// A project or an item, and the project it is in (its own ID for a project).
pub struct Located {
    pub id: NodeId,
    pub project: NodeId,
}

/// The project or the item `text` names: an item's key reads as an item, an ID as an item or a
/// project, anything else as a project. A project's name is free text, so a text that reads as an
/// item's key and names no item is looked up as a project; when that finds none either, the
/// answer is the one for the item.
pub fn resolve_located(core: &Core, text: &str, include_deleted: bool) -> Result<Located> {
    let wanted = text.trim();
    let item = |detail: keel_core::ItemDetail| Located {
        id: detail.node.id,
        project: detail.project,
    };
    if wanted.to_ascii_uppercase().parse::<ItemKey>().is_ok() {
        return match resolve_item(core, wanted, include_deleted) {
            Ok(detail) => Ok(item(detail)),
            Err(no_item @ KeelError::Validation(ValidationError::NoMatch { .. })) => {
                match resolve_project(core, wanted, include_deleted) {
                    Ok(project) => Ok(Located {
                        id: project.id,
                        project: project.id,
                    }),
                    Err(KeelError::Validation(ValidationError::NoMatch { .. })) => Err(no_item),
                    Err(other) => Err(other),
                }
            }
            Err(other) => Err(other),
        };
    }
    if wanted.to_ascii_lowercase().parse::<NodeId>().is_ok() {
        match resolve_item(core, wanted, include_deleted) {
            Ok(detail) => return Ok(item(detail)),
            Err(KeelError::Validation(ValidationError::NoMatch { .. })) => {}
            Err(other) => return Err(other),
        }
    }
    let project = resolve_project(core, wanted, include_deleted)?.id;
    Ok(Located {
        id: project,
        project,
    })
}

fn resolve_node(core: &Core, text: &str, include_deleted: bool) -> Result<NodeId> {
    resolve_located(core, text, include_deleted).map(|located| located.id)
}

fn task_list(core: &Core, args: &TaskListArgs) -> Result<Answer> {
    let include_deleted = args.deleted.deleted;
    let mut filters = Vec::new();
    let kinds: Vec<NodeKind> = if args.kind.is_empty() {
        vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask]
    } else {
        args.kind.iter().map(|kind| (*kind).into()).collect()
    };
    filters.push(predicate(Predicate::Kind { kinds }));
    if let Some(text) = &args.project {
        let project = resolve_project(core, text, include_deleted)?;
        filters.push(predicate(Predicate::Project {
            projects: vec![project.id],
        }));
        if !args.status.is_empty() {
            let statuses = args
                .status
                .iter()
                .map(|text| resolve_status(core, project.id, text, include_deleted).map(|s| s.id))
                .collect::<Result<Vec<_>>>()?;
            filters.push(predicate(Predicate::Status { statuses }));
        }
    }
    if !args.category.is_empty() {
        filters.push(predicate(Predicate::StatusCategory {
            categories: args
                .category
                .iter()
                .map(|category| (*category).into())
                .collect(),
        }));
    }
    if !args.assignee.is_empty() {
        let people = args
            .assignee
            .iter()
            .map(|text| resolve_person(core, text, include_deleted).map(|person| person.id))
            .collect::<Result<Vec<_>>>()?;
        filters.push(predicate(Predicate::Assignee { people }));
    }
    if args.unassigned {
        filters.push(predicate(Predicate::Unassigned));
    }
    if let Some(text) = &args.parent {
        filters.push(predicate(Predicate::Parent {
            parent: Some(resolve_node(core, text, include_deleted)?),
        }));
    }
    if !args.priority.is_empty() {
        filters.push(predicate(Predicate::Priority {
            priorities: args
                .priority
                .iter()
                .map(|priority| (*priority).into())
                .collect(),
        }));
    }
    if let Some(date) = args.due_before {
        filters.push(predicate(Predicate::DueDate {
            date: DateFilter::Before { date },
        }));
    }
    if let Some(date) = args.due_after {
        filters.push(predicate(Predicate::DueDate {
            date: DateFilter::After { date },
        }));
    }
    let items = ItemQuery {
        filter: Filter::And(filters),
        sort: args.sort.clone(),
        page: page(args.page),
        include_deleted,
    };
    let QueryResult::Items(found) = query(core, &Query::Items(items))? else {
        return Err(unexpected());
    };
    Ok(Answer::Items(
        view_item_page(core, &found)?,
        args.page.offset,
    ))
}

fn search(core: &Core, args: &SearchArgs) -> Result<Answer> {
    let include_deleted = args.deleted.deleted;
    let mut filters = Vec::new();
    if let Some(text) = &args.project {
        let project = resolve_project(core, text, include_deleted)?;
        filters.push(predicate(Predicate::Project {
            projects: vec![project.id],
        }));
    }
    let search = SearchQuery {
        text: args.text.join(" "),
        filter: Filter::And(filters),
        page: page(args.page),
        include_deleted,
    };
    let QueryResult::Items(found) = query(core, &Query::Search(search))? else {
        return Err(unexpected());
    };
    Ok(Answer::Items(
        view_item_page(core, &found)?,
        args.page.offset,
    ))
}

fn history(core: &Core, args: &HistoryArgs) -> Result<Answer> {
    let page = page(args.page);
    let asked = match &args.entity {
        Some(text) => Query::History {
            entity: HistoryEntity::Node(resolve_node(core, text, true)?),
            page,
        },
        None => Query::Activity {
            since: args.since,
            page,
        },
    };
    let QueryResult::History(found) = query(core, &asked)? else {
        return Err(unexpected());
    };
    Ok(Answer::History(
        view_history(core, &found)?,
        args.page.offset,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp_dir::TempDir;

    /// A workspace "Home" under `data` of the document schema before this build's, which an older
    /// `keel-mcp` has open for writing: it holds the workspace lock and the lock of its peer slot,
    /// for as long as the returned files live.
    fn held_by_an_older_build(data: &std::path::Path) -> [std::fs::File; 2] {
        let dir = data.join("workspaces").join("Home");
        let slot = dir.join("doc").join("updates").join("12345");
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::write(
            dir.join("workspace.json"),
            r#"{"format_version":1,"workspace_id":"01900000-0000-7000-8000-000000000001","created_at":1}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../keel-store/tests/fixtures/schema-v4.bin"
            )),
        )
        .unwrap();
        std::fs::write(
            slot.join("owner"),
            "mcp\n01900000-0000-7000-8000-000000000011\n",
        )
        .unwrap();
        let lock = |path: std::path::PathBuf| {
            std::fs::File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)
                .unwrap()
        };
        let held = [
            lock(dir.join("workspace.lock")),
            lock(slot.join("peer.lock")),
        ];
        held[0].lock_shared().unwrap();
        held[1].lock().unwrap();
        held
    }

    #[test]
    fn an_open_of_a_workspace_an_older_build_holds_notes_that_process() {
        let data = TempDir::new();
        let data_dir = data.path("data");
        let _older = held_by_an_older_build(&data_dir);
        let summary = choose_workspace(&data_dir, None).unwrap();

        let (core, notes) = open(&summary, "Claude").unwrap();

        assert_eq!(core.older_writer(), Some(Client::Mcp));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("older Keel (keel-mcp)"), "{notes:?}");
    }
}

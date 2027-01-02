//! The command line: what `keel` takes, as `clap` reads it.
//!
//! Nothing here holds a rule of the product. A value that names an entity stays text until
//! `read` or `write` resolves it through the core; the values this module does read (dates, a
//! sort, a page size, the `NAME=VALUE` of a custom field) are the ones that are about the command
//! line itself.

use std::path::PathBuf;

use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use keel_core::{
    CsvColumnMapping, CsvDelimiter, DEFAULT_PAGE_LIMIT, Direction, LocalDate, MAX_PAGE_LIMIT,
    NodeKind, Priority, SortKey, SortSpec, StatusCategory, Timestamp,
};

use crate::when;

const EXIT_CODES: &str = "\
Exit codes:
  0  success
  1  a refusal or a failure: an unknown or ambiguous name, a workspace that cannot be
     opened, a read or a write that the core refuses or that fails, output that cannot be
     written
  2  wrong usage: an unknown command or option, a value that is not valid, options that
     contradict each other, a description file or standard input that cannot be read

Output:
  By default the output is text for people. With --json, standard output holds exactly one
  JSON value (the core's view types; a page has `total`) and nothing else. An error is one JSON
  object on standard error, {\"kind\": ..., \"message\": ...}: the kind is one of the core's
  (validation, not_found, read_only, conflict, storage), `usage` for exit code 2 (an unknown
  command or option, a value that is not valid, options that contradict each other, a bad
  environment variable) or `output` when the output cannot be written. A note that is not an
  error (a workspace written by a newer Keel, or one whose newest snapshot is damaged or of
  another workspace, opened read-only; a repair the open made or could not make) is told once the
  workspace is open, before the answer and also when the command then
  fails: a `keel: note: ...` line, or with --json one {\"kind\": \"note\", \"message\": ...}
  object per line. With --json, standard error is then zero or more note objects and, last, the
  error if there is one; its kind is never `note`. Text output shows a title, name or description
  with every control character, line break and direction mark written as an escape such as \\n
  or \\u{1b}; JSON output holds them exactly.

Environment:
  KEEL_DATA_DIR   the folder that holds the workspaces (default: the Keel folder of the user's
                  data directory, the same the app uses)
  KEEL_WORKSPACE  --workspace; an empty value counts as not set
  KEEL_AGENT      --agent; an empty value counts as not set

Reading changes no task and writes no person. Like the app, opening a workspace migrates a
document of an older version (after writing a backup of it to `backups` in the data folder; if
that cannot be written, nothing is migrated and the command fails), repairs the states a merge
left (a commit of the system author, reported in a note) and rebuilds an index that is missing.
While an older Keel has that workspace open for writing, it is not migrated: it opens read-only,
with a note that names that process. If another process holds on to a workspace that is still to
be migrated without being recognised like that (an older Keel that is still opening it, for
example), the open fails instead and changes nothing: close that process, or wait for it, and run
the command again.

Writing: every project and task command that changes something runs as the agent (--agent) and
the client `cli`, and is one commit of the core, so it happens as a whole or not at all. The
agent's person (\"<name> via CLI\") is written by the first command that changes something; a
command that is refused or changes nothing writes no person. Names and keys are resolved by the
core, and what a value may be is the core's rule: a refusal is printed as the core words it, with
exit code 1. Deletes are soft: `keel project restore` and `keel task restore` bring back what a
delete took, and `keel task undepend` removes a dependency that `keel task depend` adds again. A
workspace written by a newer Keel is read-only and refuses every write. So is one whose newest
snapshot is damaged, or belongs to another workspace, while an older one loads: it is opened
from the older one, with a note that names the file and says that changes made after the older
snapshot may be missing, and `keel workspace list` marks it read-only with that reason. When no
workspace name matches --workspace and there is such a workspace, the error says that the name
may be among what is missing: name the workspace by its ID. With
--json a write prints one JSON value that says whether anything changed (`changed`); a command
that changed nothing says so and exits with 0. `keel task create` with a description is two
commands of the core (the task, then its description): when the second fails the task exists, the
error names its key and says the description is missing, and the exit code is 1.

`keel workspace restore` is not a change inside a workspace: it makes a workspace folder from
a backup, and no history entry records it. A folder it replaces is moved to `replaced` in the
data folder and never removed.

`keel import csv` creates the tasks of a CSV file in a project, in one commit, or nothing: a file
with any problem is refused with every problem, and no person, status, field or option is
created. With --dry-run it prints the plan with its problems, writes nothing and exits with 0.

`keel export json` prints a workspace or one project as the documented export format
(docs/export-format.md), and `keel export csv` one project's tasks as a CSV table, each with or
without --json; with -o they write the file and print nothing. CSV holds titles, names and
descriptions exactly, but for the ' before a cell a spreadsheet would run as a formula.

`keel query` and `keel exec` run any query or command of the core given as JSON, so that workflows,
fields, people, views and batches are reachable too; see `keel exec --help`. Their answer is
always one JSON value on standard output, with or without --json. JSON that is not a query or a
command of the core (a key it does not have or repeats, a value of the wrong type, the other
kind) is refused before anything runs, with exit code 1 and the kind `validation`.";

/// `keel`: reads and changes a Keel workspace, as text or as JSON.
#[derive(Debug, Parser)]
#[command(name = "keel", version, about, after_help = EXIT_CODES, arg_required_else_help = true)]
#[command(disable_help_subcommand = true)]
pub struct Cli {
    /// The workspace to read, by name or ID. Without it the only workspace of the data folder is
    /// used; with several, the command fails and lists them
    #[arg(long, global = true, value_name = "NAME_OR_ID")]
    pub workspace: Option<String>,
    /// The name of the agent that reads and writes; its person is "<name> via CLI" [default:
    /// Claude]
    #[arg(long, global = true, value_name = "NAME")]
    pub agent: Option<String>,
    /// Print one JSON value on standard output instead of text (`export csv` prints CSV either
    /// way)
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// The workspaces of the data folder
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommand,
    },
    /// Projects
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Epics, tasks and subtasks
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// Search the titles and descriptions of projects and tasks
    Search(SearchArgs),
    /// Status workflows
    Workflow {
        #[command(subcommand)]
        command: WorkflowCommand,
    },
    /// Custom fields
    Field {
        #[command(subcommand)]
        command: FieldCommand,
    },
    /// People
    Person {
        #[command(subcommand)]
        command: PersonCommand,
    },
    /// Saved views
    View {
        #[command(subcommand)]
        command: ViewCommand,
    },
    /// What changed, newest first: one task or project, or the whole workspace
    History(HistoryArgs),
    /// Hand the data of a workspace to other tools
    Export {
        #[command(subcommand)]
        command: ExportCommand,
    },
    /// Create tasks from the data of other tools
    Import {
        #[command(subcommand)]
        command: ImportCommand,
    },
    /// Run one core query given as JSON and print its result as JSON
    #[command(after_help = QUERY_HELP)]
    Query(QueryArgs),
    /// Run one core command given as JSON, as the agent, and print what it did as JSON
    #[command(after_help = EXEC_HELP)]
    Exec(ExecArgs),
}

impl Command {
    /// Whether `write` runs the command: one that changes a workspace or makes one, and `import`,
    /// which with --dry-run only says what it would change.
    #[must_use]
    pub const fn writes(&self) -> bool {
        match self {
            Self::Project { command } => matches!(
                command,
                ProjectCommand::Create(_)
                    | ProjectCommand::Rename { .. }
                    | ProjectCommand::Delete { .. }
                    | ProjectCommand::Restore { .. }
            ),
            Self::Task { command } => !matches!(
                command,
                TaskCommand::List(_)
                    | TaskCommand::Show { .. }
                    | TaskCommand::Children { .. }
                    | TaskCommand::Attachments { .. }
                    | TaskCommand::Attachment { .. }
            ),
            Self::Exec(args) => !args.list,
            Self::Import { .. } => true,
            Self::Workspace { command } => matches!(command, WorkspaceCommand::Restore { .. }),
            Self::Query(_)
            | Self::Search(_)
            | Self::Workflow { .. }
            | Self::Field { .. }
            | Self::Person { .. }
            | Self::View { .. }
            | Self::History(_)
            | Self::Export { .. } => false,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum WorkspaceCommand {
    /// List the workspaces of the data folder
    List,
    /// Write the workspace, its history and its attachments to one backup file
    ///
    /// Opening the workspace for it is the same open as for any read: it can first back up and
    /// migrate a document of an older version and repair what a merge left.
    Backup {
        /// The file to write, by convention named *.keelbackup
        file: PathBuf,
        /// Replace the file if it exists
        #[arg(long)]
        force: bool,
    },
    /// Create a workspace in the data folder from a backup file
    ///
    /// The workspace keeps its ID: it is the same workspace, not a copy. The whole backup is
    /// checked before anything is written. When the workspace is in the data folder already the
    /// restore is refused. No workspace folder is ever deleted. It takes no --workspace and no
    /// --agent, and it records no author.
    Restore {
        /// The backup file, as `workspace backup` or Keel before a migration wrote it
        file: PathBuf,
        /// When the workspace is there already, move its folder to `replaced` in the data
        /// folder and restore; only while no process has that workspace open
        #[arg(long)]
        set_aside_existing: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// List the projects
    List(DeletedArgs),
    /// Show one project
    Show {
        /// The project's key prefix, name or ID
        project: String,
        #[command(flatten)]
        deleted: DeletedArgs,
    },
    /// Create a project
    Create(ProjectCreateArgs),
    /// Rename a project; its key prefix does not change
    Rename {
        /// The project's key prefix, name or ID
        project: String,
        /// The new name
        #[arg(allow_hyphen_values = true, value_parser = parse_text)]
        name: String,
    },
    /// Delete a project (it can be restored with `keel project restore`)
    Delete {
        /// The project's key prefix, name or ID
        project: String,
    },
    /// Bring a deleted project back as it was
    Restore {
        /// The project's key prefix, name or ID
        project: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// List epics, tasks and subtasks, one page at a time
    List(TaskListArgs),
    /// Show one task with its description
    Show {
        /// The task's key (KEEL-7) or ID
        task: String,
        #[command(flatten)]
        deleted: DeletedArgs,
    },
    /// List everything shown under a project or a task
    Children {
        /// A project's key prefix, name or ID, or a task's key or ID
        parent: String,
        #[command(flatten)]
        deleted: DeletedArgs,
    },
    /// Create an epic, task or subtask
    Create(TaskCreateArgs),
    /// Change the title, priority or dates of a task
    Edit(TaskEditArgs),
    /// Set the description of a task, from an argument, a file or standard input
    Describe(TaskDescribeArgs),
    /// Move a task to a status of its project's workflow
    Status {
        /// The task's key (KEEL-7) or ID
        task: String,
        /// The status, by name or ID
        status: String,
    },
    /// Set, add, remove or clear the assignees of a task
    Assign(TaskAssignArgs),
    /// Set or clear the custom field values of a task
    Field(TaskFieldArgs),
    /// Move a task under another parent, or to another place under its parent
    Move(TaskMoveArgs),
    /// Make a task wait for another one (it starts after the other is due)
    Depend(TaskDependArgs),
    /// Take away a dependency (add it again with `keel task depend`)
    Undepend(TaskDependArgs),
    /// Attach a file to a task (at most 100 MiB); the workspace keeps a copy
    Attach {
        /// The task's key (KEEL-7) or ID
        task: String,
        /// The file to attach, under its own name
        file: PathBuf,
    },
    /// List the attachments of a task
    Attachments {
        /// The task's key (KEEL-7) or ID
        task: String,
    },
    /// Write the content of one attachment of a task to a file
    Attachment {
        /// The task's key (KEEL-7) or ID
        task: String,
        /// The attachment, by its file name or SHA-256
        name: String,
        /// The file to write; one that is there is replaced
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Take an attachment off a task (the workspace keeps its content)
    Detach {
        /// The task's key (KEEL-7) or ID
        task: String,
        /// The attachment, by its file name or SHA-256
        name: String,
    },
    /// Delete a task and what is below it (it can be restored with `keel task restore`)
    Delete {
        /// The task's key (KEEL-7) or ID
        task: String,
    },
    /// Bring a deleted task back as it was, with what its deletion took
    Restore {
        /// The task's key (KEEL-7) or ID
        task: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum WorkflowCommand {
    /// List the workflows with their statuses (text shows deleted statuses only with
    /// --deleted; --json always holds them, with their tombstones)
    List(DeletedArgs),
}

#[derive(Debug, Subcommand)]
pub enum FieldCommand {
    /// List the custom fields (text shows deleted options only with --deleted; --json always
    /// holds them, with their tombstones)
    List {
        /// Only the fields enabled for this project (key prefix, name or ID)
        #[arg(long, value_name = "PROJECT")]
        project: Option<String>,
        #[command(flatten)]
        deleted: DeletedArgs,
    },
}

#[derive(Debug, Subcommand)]
pub enum PersonCommand {
    /// List the people
    List(DeletedArgs),
}

#[derive(Debug, Subcommand)]
pub enum ViewCommand {
    /// List the saved views
    List {
        /// Only the views of this project (key prefix, name or ID); without it, only the views
        /// whose scope is the workspace, none of a project's
        #[arg(long, value_name = "PROJECT")]
        project: Option<String>,
        #[command(flatten)]
        deleted: DeletedArgs,
    },
}

#[derive(Debug, Subcommand)]
pub enum ExportCommand {
    /// The whole workspace, or one project, as JSON in the format of docs/export-format.md
    Json(ExportJsonArgs),
    /// The tasks of one project as a CSV table, with the columns of docs/export-format.md
    Csv(ExportCsvArgs),
}

#[derive(Debug, Subcommand)]
pub enum ImportCommand {
    /// Create the tasks of a CSV file in a project, checked in full before anything is written
    Csv(ImportCsvArgs),
}

#[derive(Debug, Args)]
pub struct ImportCsvArgs {
    /// The file: UTF-8, with a header row, separated by , or ; (docs/agent-access.md has the
    /// columns)
    pub file: PathBuf,
    /// The project the tasks are created in (key prefix, name or ID)
    #[arg(long, value_name = "KEY")]
    pub project: String,
    /// Read a column as this target: key, title, type, parent, status, priority, assignees,
    /// start, due, description or a field of the project (field:NAME for a field named like one
    /// of those, so field:priority for a field called priority). With no target (COLUMN=) the
    /// column is not read. Repeat for several columns
    #[arg(long, value_name = "COLUMN=TARGET", value_parser = parse_mapping)]
    pub map: Vec<CsvColumnMapping>,
    /// What separates the cells, , or ; [default: read from the header line]
    #[arg(long, value_name = "DELIMITER", value_parser = parse_delimiter)]
    pub delimiter: Option<CsvDelimiter>,
    /// Print what would be created and every problem, and write nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct ExportCsvArgs {
    /// The project (key prefix, name or ID)
    #[arg(long, value_name = "KEY")]
    pub project: String,
    /// Leave out the byte order mark, without which Excel on Windows misreads non-ASCII text
    #[arg(long)]
    pub no_bom: bool,
    /// Write to this file instead of standard output; a file that is there is replaced
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ExportJsonArgs {
    /// Only this project (key prefix, name or ID), with the people, the workflow and the fields it
    /// uses
    #[arg(long, value_name = "KEY")]
    pub project: Option<String>,
    /// Include what is deleted, each entity saying who deleted it and when
    #[arg(long)]
    pub include_deleted: bool,
    /// Write to this file instead of standard output; a file that is there is replaced
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Args)]
pub struct DeletedArgs {
    /// Include deleted entities, marked as deleted
    #[arg(long)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Copy, Args)]
pub struct PageArgs {
    /// The most rows to show (1 to 1000)
    #[arg(
        long,
        default_value_t = DEFAULT_PAGE_LIMIT,
        value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_PAGE_LIMIT))
    )]
    pub limit: u32,
    /// How many rows to skip
    #[arg(long, default_value_t = 0)]
    pub offset: u32,
}

#[derive(Debug, Args)]
pub struct TaskListArgs {
    /// Only tasks of this project (key prefix, name or ID)
    #[arg(long, value_name = "PROJECT")]
    pub project: Option<String>,
    /// Only tasks in this status of the project's workflow; repeat for any of several. Needs
    /// --project, because statuses belong to a project's workflow
    #[arg(long, value_name = "STATUS", requires = "project")]
    pub status: Vec<String>,
    /// Only tasks whose status is of this category; repeat for any of several
    #[arg(long, value_enum, value_name = "CATEGORY")]
    pub category: Vec<CategoryArg>,
    /// Only tasks assigned to this person (name, email or ID); repeat for any of several
    #[arg(long, value_name = "PERSON")]
    pub assignee: Vec<String>,
    /// Only tasks without an assignee
    #[arg(long, conflicts_with = "assignee")]
    pub unassigned: bool,
    /// Only this kind of item; repeat for any of several [default: every kind]
    #[arg(long, value_enum, value_name = "KIND")]
    pub kind: Vec<KindArg>,
    /// Only what is shown directly under this project or task
    #[arg(long, value_name = "PARENT")]
    pub parent: Option<String>,
    /// Only tasks of this priority; repeat for any of several
    #[arg(long, value_enum, value_name = "PRIORITY")]
    pub priority: Vec<PriorityArg>,
    /// Only tasks due before this date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date)]
    pub due_before: Option<LocalDate>,
    /// Only tasks due after this date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date)]
    pub due_after: Option<LocalDate>,
    /// Sort by a key, ascending unless :desc is added (title, status, priority, start-date,
    /// due-date, created, updated, deleted, rank); repeat to break ties
    #[arg(long, value_name = "KEY[:asc|:desc]", value_parser = parse_sort)]
    pub sort: Vec<SortSpec>,
    #[command(flatten)]
    pub page: PageArgs,
    #[command(flatten)]
    pub deleted: DeletedArgs,
}

#[derive(Debug, Args)]
pub struct ProjectCreateArgs {
    /// The project's name
    #[arg(allow_hyphen_values = true, value_parser = parse_text)]
    pub name: String,
    /// The key prefix of the project's tasks (KEEL for KEEL-7); letters are stored in capitals
    #[arg(long, value_name = "PREFIX")]
    pub key: String,
    /// The workflow the project follows (name or ID) [default: the workspace's default one]
    #[arg(long, value_name = "WORKFLOW")]
    pub workflow: Option<String>,
}

/// Where a task goes among its siblings: last unless one of these is given.
#[derive(Debug, Clone, Args)]
pub struct PlaceArgs {
    /// Put it before every other child of its parent
    #[arg(long, conflicts_with = "after")]
    pub first: bool,
    /// Put it right after this child of its parent (a task's key or ID)
    #[arg(long, value_name = "SIBLING")]
    pub after: Option<String>,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("under").required(true).args(["project", "parent"]))]
#[command(group = ArgGroup::new("description_from").args(["description", "description_file"]))]
pub struct TaskCreateArgs {
    /// The title
    #[arg(allow_hyphen_values = true, value_parser = parse_text)]
    pub title: String,
    /// Create it directly under this project (key prefix, name or ID)
    #[arg(long, value_name = "PROJECT")]
    pub project: Option<String>,
    /// Create it under this project, epic or task (a key prefix, name, key or ID); the hierarchy
    /// decides which kinds fit
    #[arg(long, value_name = "PARENT")]
    pub parent: Option<String>,
    /// What it is
    #[arg(long, value_enum, default_value = "task", value_name = "KIND")]
    pub kind: KindArg,
    /// The description, in Markdown, as given
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true, value_parser = parse_text)]
    pub description: Option<String>,
    /// Read the description from this file, as it is; - reads standard input
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// The status, by name or ID [default: the workflow's initial status]
    #[arg(long, value_name = "STATUS")]
    pub status: Option<String>,
    /// An assignee (name, email or ID); repeat for several
    #[arg(long, value_name = "PERSON", allow_hyphen_values = true, value_parser = parse_text)]
    pub assignee: Vec<String>,
    /// The priority
    #[arg(long, value_enum, value_name = "PRIORITY")]
    pub priority: Option<PriorityArg>,
    /// The start date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date)]
    pub start_date: Option<LocalDate>,
    /// The due date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date)]
    pub due_date: Option<LocalDate>,
    /// A custom field value; repeat for several fields, not for one (a multi select value that
    /// begins with [ is read as a JSON array of option names, any other as one option name)
    #[arg(long, value_name = "FIELD=VALUE", value_parser = parse_field)]
    pub field: Vec<FieldValue>,
    #[command(flatten)]
    pub place: PlaceArgs,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("change").required(true).multiple(true).args([
    "title", "priority", "clear_priority", "start_date", "clear_start_date", "due_date",
    "clear_due_date",
]))]
pub struct TaskEditArgs {
    /// The task's key (KEEL-7) or ID
    pub task: String,
    /// The new title
    #[arg(long, value_name = "TITLE", allow_hyphen_values = true, value_parser = parse_text)]
    pub title: Option<String>,
    /// The new priority
    #[arg(
        long,
        value_enum,
        value_name = "PRIORITY",
        conflicts_with = "clear_priority"
    )]
    pub priority: Option<PriorityArg>,
    /// Remove the priority
    #[arg(long)]
    pub clear_priority: bool,
    /// The new start date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date, conflicts_with = "clear_start_date")]
    pub start_date: Option<LocalDate>,
    /// Remove the start date
    #[arg(long)]
    pub clear_start_date: bool,
    /// The new due date (YYYY-MM-DD, a calendar date in no time zone)
    #[arg(long, value_name = "DATE", value_parser = parse_date, conflicts_with = "clear_due_date")]
    pub due_date: Option<LocalDate>,
    /// Remove the due date
    #[arg(long)]
    pub clear_due_date: bool,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("source").required(true).args(["text", "file"]))]
pub struct TaskDescribeArgs {
    /// The task's key (KEEL-7) or ID
    pub task: String,
    /// The description, in Markdown, as given; an empty text removes the description
    #[arg(value_name = "TEXT", allow_hyphen_values = true, value_parser = parse_text)]
    pub text: Option<String>,
    /// Read the description from this file, as it is; - reads standard input
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("change").required(true).multiple(true).args([
    "set", "add", "remove", "clear",
]))]
pub struct TaskAssignArgs {
    /// The task's key (KEEL-7) or ID
    pub task: String,
    /// Make these the assignees (name, email or ID); repeat for several
    #[arg(
        long,
        value_name = "PERSON",
        allow_hyphen_values = true,
        value_parser = parse_text,
        conflicts_with_all = ["add", "remove", "clear"]
    )]
    pub set: Vec<String>,
    /// Add an assignee; repeat for several
    #[arg(
        long,
        value_name = "PERSON",
        allow_hyphen_values = true,
        value_parser = parse_text,
        conflicts_with = "clear"
    )]
    pub add: Vec<String>,
    /// Remove an assignee; repeat for several
    #[arg(
        long,
        value_name = "PERSON",
        allow_hyphen_values = true,
        value_parser = parse_text,
        conflicts_with = "clear"
    )]
    pub remove: Vec<String>,
    /// Remove every assignee
    #[arg(long)]
    pub clear: bool,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("change").required(true).multiple(true).args(["set", "clear"]))]
pub struct TaskFieldArgs {
    /// The task's key (KEEL-7) or ID
    pub task: String,
    /// A value to set, each field once (a multi select value that begins with [ is read as a
    /// JSON array of option names, any other as one option name)
    #[arg(value_name = "FIELD=VALUE", value_parser = parse_field)]
    pub set: Vec<FieldValue>,
    /// A field whose value to remove; repeat for several
    #[arg(long, value_name = "FIELD")]
    pub clear: Vec<String>,
}

#[derive(Debug, Args)]
pub struct TaskMoveArgs {
    /// The task's key (KEEL-7) or ID
    pub task: String,
    /// The new parent: a project, epic or task (a key prefix, name, key or ID); the task's own
    /// parent to reorder it among its siblings
    #[arg(long, value_name = "PARENT")]
    pub parent: String,
    #[command(flatten)]
    pub place: PlaceArgs,
}

#[derive(Debug, Args)]
pub struct TaskDependArgs {
    /// The task that waits (a key such as KEEL-7, or an ID)
    pub task: String,
    /// The task it waits for, the predecessor (a key such as KEEL-6, or an ID)
    #[arg(long, value_name = "TASK")]
    pub on: String,
}

/// A `FIELD=VALUE` of the command line: the field as the user named it, and the text.
#[derive(Debug, Clone)]
pub struct FieldValue {
    pub field: String,
    pub text: String,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// The words to find; every one must be found, a word matches the start of a word
    #[arg(required = true, num_args = 1.., value_name = "TEXT")]
    pub text: Vec<String>,
    /// Only matches in this project (key prefix, name or ID)
    #[arg(long, value_name = "PROJECT")]
    pub project: Option<String>,
    #[command(flatten)]
    pub page: PageArgs,
    #[command(flatten)]
    pub deleted: DeletedArgs,
}

/// How the JSON of `keel query` and `keel exec` is given and read; `$what` is `query` or `command`.
macro_rules! json_input_help {
    ($what:literal) => {
        concat!(
            "The JSON is one object, read as the core reads it: its `type` names the ",
            $what,
            " (in snake_case) and the other keys are that variant's fields. A key the variant \
             does not have, a key that is repeated, a value of the wrong type and text after the \
             object are refused, with exit code 1, before anything runs. Entities are named by \
             ID: the names and keys the other commands resolve are not resolved here.

Give the JSON as the argument, from a file with --file, or on standard input with - (or \
             --file -). A file or standard input is the safe way on a Windows command line, where \
             quotes inside an argument are easily lost. A UTF-8 byte order mark at the start of a \
             file or of standard input, which PowerShell writes, is ignored; a file in another \
             encoding (PowerShell 5 writes UTF-16 with its > redirection) is refused with exit \
             code 2."
        )
    };
}

const QUERY_HELP: &str = concat!(
    "The query is a value of the core's `Query` (crates/keel-core/src/query.rs; `cargo doc -p \
     keel-core` renders what each variant takes and returns). The result is the core's \
     `QueryResult`, printed as one JSON value on standard output whether or not --json is given; \
     --json makes the errors and notes on standard error JSON as well. A query changes nothing \
     and writes no person. A command is refused: use `keel exec`.

",
    json_input_help!("query"),
    "

Example:
  keel query '{\"type\": \"list_workflows\", \"include_deleted\": false}'"
);

const EXEC_HELP: &str = concat!(
    "The command is a value of the core's `Command` (crates/keel-core/src/commands/mod.rs and \
     docs/adr/0004-single-write-path.md; `cargo doc -p keel-core` renders what each variant \
     takes); --list prints the names of all of them. It runs as the agent (--agent) and the \
     client `cli`, exactly like the other write commands: the same checks, one commit (a \
     `batch` is one commit of all its commands or none), the same refusals with exit code 1, and \
     the agent's person is written only by a command that changes something. What the core \
     answers, its `Executed`, is printed as one JSON value on standard output whether or not \
     --json is given; --json makes the errors and notes on standard error JSON as well (and \
     --list a JSON array). A query is refused: use `keel query`.

",
    json_input_help!("command"),
    "

Example:
  keel exec '{\"type\": \"create_project\", \"name\": \"Garden\", \"key_prefix\": \"GRD\", \
     \"workflow\": null}'"
);

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("source").required(true).args(["json_text", "file"]))]
pub struct QueryArgs {
    /// The query as JSON; - reads it from standard input
    #[arg(value_name = "JSON")]
    pub json_text: Option<String>,
    /// Read the JSON from this file; - reads standard input
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("source").required(true).args(["json_text", "file", "list"]))]
pub struct ExecArgs {
    /// The command as JSON; - reads it from standard input
    #[arg(value_name = "JSON")]
    pub json_text: Option<String>,
    /// Read the JSON from this file; - reads standard input
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
    /// Print the names of all commands and run nothing; no workspace is opened
    #[arg(long)]
    pub list: bool,
}

#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// A project's key prefix, name or ID, or a task's key or ID; without it, the history of
    /// the whole workspace
    pub entity: Option<String>,
    /// Only entries at or after this instant: a date (the day starts at 00:00 UTC) or a
    /// timestamp with a zone (2026-12-17T09:30:00+02:00). The whole workspace only: the cut is
    /// by the clock of the machine that wrote each entry
    #[arg(long, value_name = "WHEN", conflicts_with = "entity", value_parser = parse_since)]
    pub since: Option<Timestamp>,
    #[command(flatten)]
    pub page: PageArgs,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CategoryArg {
    Todo,
    #[value(alias = "in_progress")]
    InProgress,
    Done,
}

impl From<CategoryArg> for StatusCategory {
    fn from(arg: CategoryArg) -> Self {
        match arg {
            CategoryArg::Todo => Self::Todo,
            CategoryArg::InProgress => Self::InProgress,
            CategoryArg::Done => Self::Done,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum KindArg {
    Epic,
    Task,
    Subtask,
}

impl From<KindArg> for NodeKind {
    fn from(arg: KindArg) -> Self {
        match arg {
            KindArg::Epic => Self::Epic,
            KindArg::Task => Self::Task,
            KindArg::Subtask => Self::Subtask,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum PriorityArg {
    Low,
    Medium,
    High,
    Urgent,
}

impl From<PriorityArg> for Priority {
    fn from(arg: PriorityArg) -> Self {
        match arg {
            PriorityArg::Low => Self::Low,
            PriorityArg::Medium => Self::Medium,
            PriorityArg::High => Self::High,
            PriorityArg::Urgent => Self::Urgent,
        }
    }
}

/// The value of an option or positional that takes free text, which may begin with a dash
/// (`- [ ] a step`). Two shapes are refused rather than stored, because each is the sign of a
/// mistyped command line: one word shaped like an option (`--status`, a forgotten value), and a
/// text that begins with an option name and `=` (`--title=Fix the bug`, an option this command
/// does not have, glued to its value). A description that really begins that way can be given
/// with `--description-file` or `--file`.
fn parse_text(text: &str) -> Result<String, String> {
    let name = text
        .strip_prefix("--")
        .or_else(|| text.strip_prefix('-'))
        .unwrap_or("");
    let looks_like_option = !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && !text.contains(char::is_whitespace);
    if looks_like_option {
        return Err(format!(
            "{text:?} looks like an option, so a value may be missing; a text that is one dashed \
             word cannot be given here"
        ));
    }
    let name_len = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(name.len());
    let begins_with_option_and_value =
        name.starts_with(|c: char| c.is_ascii_alphabetic()) && name[name_len..].starts_with('=');
    if begins_with_option_and_value {
        return Err(format!(
            "{text:?} begins like an option with a value (--name=value), but this command has \
             no such option here; check the option's name. A description that really begins \
             that way can be read from a file with --description-file or --file"
        ));
    }
    Ok(text.to_owned())
}

fn parse_date(text: &str) -> Result<LocalDate, String> {
    text.parse::<LocalDate>().map_err(|err| err.to_string())
}

fn parse_field(text: &str) -> Result<FieldValue, String> {
    let Some((field, value)) = text.split_once('=') else {
        return Err(format!("{text:?} is not FIELD=VALUE"));
    };
    if field.trim().is_empty() {
        return Err(format!("{text:?} names no field before the ="));
    }
    Ok(FieldValue {
        field: field.to_owned(),
        text: value.to_owned(),
    })
}

/// A column and its target, split at the last `=`, so that a column whose name holds one can be
/// mapped. An empty target leaves the column out.
fn parse_mapping(text: &str) -> Result<CsvColumnMapping, String> {
    match text.rsplit_once('=') {
        Some((column, target)) if !column.trim().is_empty() => Ok(CsvColumnMapping {
            column: column.to_owned(),
            target: target.to_owned(),
        }),
        _ => Err(format!("{text:?} is not COLUMN=TARGET")),
    }
}

fn parse_delimiter(text: &str) -> Result<CsvDelimiter, String> {
    match text {
        "," => Ok(CsvDelimiter::Comma),
        ";" => Ok(CsvDelimiter::Semicolon),
        _ => Err(format!("{text:?} is not a delimiter: use , or ;")),
    }
}

fn parse_since(text: &str) -> Result<Timestamp, String> {
    when::parse_since(text)
}

fn parse_sort(text: &str) -> Result<SortSpec, String> {
    let (name, direction) = match text.rsplit_once(':') {
        Some((name, "asc")) => (name, Direction::Ascending),
        Some((name, "desc")) => (name, Direction::Descending),
        _ => (text, Direction::Ascending),
    };
    let key = match name {
        "title" => SortKey::Title,
        "status" => SortKey::Status,
        "priority" => SortKey::Priority,
        "start-date" => SortKey::StartDate,
        "due-date" => SortKey::DueDate,
        "created" => SortKey::CreatedAt,
        "updated" => SortKey::UpdatedAt,
        "deleted" => SortKey::DeletedAt,
        "rank" => SortKey::Rank,
        _ => {
            return Err(format!(
                "{text:?} is not a sort key: use title, status, priority, start-date, due-date, \
                 created, updated, deleted or rank, optionally followed by :asc or :desc"
            ));
        }
    };
    Ok(SortSpec { key, direction })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn a_sort_takes_a_key_and_a_direction() {
        let spec = parse_sort("due-date:desc").unwrap();
        assert_eq!(spec.key, SortKey::DueDate);
        assert_eq!(spec.direction, Direction::Descending);
        let spec = parse_sort("title").unwrap();
        assert_eq!(
            (spec.key, spec.direction),
            (SortKey::Title, Direction::Ascending)
        );
        assert!(parse_sort("title:sideways").is_err());
        assert!(parse_sort("colour").is_err());
    }
}

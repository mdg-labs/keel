//! The command line: what `keel` takes, as `clap` reads it.
//!
//! Nothing here holds a rule of the product. A value that names an entity stays text until
//! `read` resolves it through the core; the values this module does read (dates, a sort, a page
//! size) are the ones that are about the command line itself.

use clap::{Args, Parser, Subcommand, ValueEnum};
use keel_core::{
    DEFAULT_PAGE_LIMIT, Direction, LocalDate, MAX_PAGE_LIMIT, NodeKind, Priority, SortKey,
    SortSpec, StatusCategory, Timestamp,
};

use crate::when;

const EXIT_CODES: &str = "\
Exit codes:
  0  success
  1  a refusal or a failure: an unknown or ambiguous name, a workspace that cannot be
     opened, a read that fails, output that cannot be written
  2  wrong usage: an unknown command or option, a value that is not valid, options that
     contradict each other

Output:
  By default the output is text for people. With --json, standard output holds exactly one
  JSON value (the core's view types; a page has `total`) and nothing else. An error is one JSON
  object on standard error, {\"kind\": ..., \"message\": ...}: the kind is one of the core's
  (validation, not_found, read_only, conflict, storage), `usage` for exit code 2 (an unknown
  command or option, a value that is not valid, options that contradict each other, a bad
  environment variable) or `output` when the output cannot be written. A note that is not an
  error (a workspace written by a newer Keel, opened read-only; a repair the open made or could
  not make) is told once the workspace is open, before the answer and also when the command then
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
document of an older version, repairs the states a merge left (a commit of the system author,
reported in a note) and rebuilds an index that is missing.";

/// `keel`: reads a Keel workspace, as text or as JSON.
#[derive(Debug, Parser)]
#[command(name = "keel", version, about, after_help = EXIT_CODES, arg_required_else_help = true)]
#[command(disable_help_subcommand = true)]
pub struct Cli {
    /// The workspace to read, by name or ID. Without it the only workspace of the data folder is
    /// used; with several, the command fails and lists them
    #[arg(long, global = true, value_name = "NAME_OR_ID")]
    pub workspace: Option<String>,
    /// The name of the agent that reads; its person is "<name> via CLI" [default: Claude]
    #[arg(long, global = true, value_name = "NAME")]
    pub agent: Option<String>,
    /// Print one JSON value on standard output instead of text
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
}

#[derive(Debug, Subcommand)]
pub enum WorkspaceCommand {
    /// List the workspaces of the data folder
    List,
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

fn parse_date(text: &str) -> Result<LocalDate, String> {
    text.parse::<LocalDate>().map_err(|err| err.to_string())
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

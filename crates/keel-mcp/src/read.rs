//! The read tools: what each one takes, which core query it asks and what it answers. No read
//! tool changes a workspace, and nothing here holds a rule of the product: names are resolved by
//! the core's `resolve_*` functions, a limit or a filter is checked by the core, and an answer is
//! the core's view type. The types for arguments and refusals are the write tools' too (`write`).
//!
//! # Arguments
//!
//! A tool's arguments are one JSON object. Every argument that names an entity takes what a
//! person would write for it (a project's key prefix, name or ID; a task's key or ID), as `keel`
//! does, and the same option means the same in both adapters. Every argument object, nested ones
//! included, refuses a key it does not know, and every property of every input schema has a
//! description (`tests` below check both). A top-level argument that is `null` counts as left
//! out, in every tool (`parse_keeping_null`; the one exception is `value` of `set_field_value`),
//! and a `null` for a key the tool does not know is refused like any other value.
//! A call that cannot be read as the tool's arguments, or whose arguments contradict each other,
//! is a refusal of kind `usage`; what the core refuses is a refusal of its own kind (see
//! [`Refusal`]).
//!
//! # Answers
//!
//! An answer is one JSON object, because structured content has to be one. A listing the core
//! pages (tasks, search, history, activity) is the core's page: `rows` (or `entries`) and
//! `total`, the number of matches over every page. A listing the core answers whole (projects,
//! the children of a node, workflows, fields, people, views) is cut here into the page asked for,
//! with the same limit rules (1 to 1000, 100 when none is given) and the same names: `rows` and
//! `total`.

use std::str::FromStr;

use keel_core::{Core, Filter, resolve_item, resolve_person, resolve_project, resolve_status};
use keel_core::{
    DEFAULT_PAGE_LIMIT, DateFilter, DependencyRow, DependencyState, Direction, FilterError,
    HistoryEntity, ItemDetail, ItemKey, ItemPage, ItemQuery, KeelError, LocalDate, MAX_PAGE_LIMIT,
    Node, NodeId, NodeKind, Page, Predicate, Priority, Query, QueryResult, SearchQuery, SortKey,
    SortSpec, StatusCategory, ValidationError, view_history, view_item, view_item_page,
    view_project, view_projects,
};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::when;

/// Why a call has no answer.
#[derive(Debug)]
pub enum Refusal {
    /// The arguments cannot be read, or contradict each other: kind `usage`, as `keel` reports
    /// a command line it cannot read.
    Usage(String),
    /// A refusal or a failure of the core, with the kind the core gives it (`validation`,
    /// `not_found`, `read_only`, `conflict`, `storage`).
    Keel(KeelError),
    /// A write whose command was committed and whose answer then could not be completed. The
    /// refusal says what the write did, so that the client does not make it twice.
    Committed(Box<Committed>),
}

/// What a write did before its answer failed; see [`Refusal::Committed`].
#[derive(Debug)]
pub struct Committed {
    pub error: KeelError,
    /// What was done, as words: "created task KEEL-7 (<id>)".
    pub what: String,
    /// What was done, as the client reads it: `action`, `kind` and, when known, `key` and `id`.
    pub found: Value,
}

impl Refusal {
    /// The refusal as the object a tool error carries: `kind` and `message`, and the other
    /// fields the core's error has.
    #[must_use]
    pub fn json(&self) -> Value {
        match self {
            Self::Usage(message) => json!({"kind": "usage", "message": message}),
            Self::Keel(error) => error_json(error),
            Self::Committed(done) => {
                let Committed { error, what, found } = &**done;
                let mut refusal = error_json(error);
                if let Value::Object(object) = &mut refusal {
                    let reason = object
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    object.insert(
                        "message".to_owned(),
                        json!(format!(
                            "the change was made ({what}), but the answer could not be \
                             completed: {reason}; do not repeat the call, read the task or \
                             project to see the result"
                        )),
                    );
                    object.insert("changed".to_owned(), json!(true));
                    object.insert("written".to_owned(), found.clone());
                }
                refusal
            }
        }
    }
}

impl From<KeelError> for Refusal {
    fn from(error: KeelError) -> Self {
        Self::Keel(error)
    }
}

/// A core error as the object a client reads (`kind`, `message`, and what else the kind has).
#[must_use]
pub fn error_json(error: &KeelError) -> Value {
    serde_json::to_value(error)
        .unwrap_or_else(|_| json!({"kind": "storage", "message": error.to_string()}))
}

type Result<T> = std::result::Result<T, Refusal>;

/// The tools, in the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    ListProjects,
    GetProject,
    ListTasks,
    GetTask,
    ListChildren,
    Search,
    ListWorkflows,
    ListFields,
    ListPeople,
    ListViews,
    GetHistory,
    GetActivity,
}

impl Op {
    pub const ALL: [Self; 12] = [
        Self::ListProjects,
        Self::GetProject,
        Self::ListTasks,
        Self::GetTask,
        Self::ListChildren,
        Self::Search,
        Self::ListWorkflows,
        Self::ListFields,
        Self::ListPeople,
        Self::ListViews,
        Self::GetHistory,
        Self::GetActivity,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ListProjects => "list_projects",
            Self::GetProject => "get_project",
            Self::ListTasks => "list_tasks",
            Self::GetTask => "get_task",
            Self::ListChildren => "list_children",
            Self::Search => "search",
            Self::ListWorkflows => "list_workflows",
            Self::ListFields => "list_fields",
            Self::ListPeople => "list_people",
            Self::ListViews => "list_views",
            Self::GetHistory => "get_history",
            Self::GetActivity => "get_activity",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::ListProjects => "List projects",
            Self::GetProject => "Get a project",
            Self::ListTasks => "List tasks",
            Self::GetTask => "Get a task",
            Self::ListChildren => "List children",
            Self::Search => "Search",
            Self::ListWorkflows => "List workflows",
            Self::ListFields => "List custom fields",
            Self::ListPeople => "List people",
            Self::ListViews => "List saved views",
            Self::GetHistory => "History of a project or task",
            Self::GetActivity => "Activity of the workspace",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::ListProjects => {
                "List the projects of the workspace in list order, one page at a time. Answers \
                 {rows, total}: each row is a project with its key prefix, name, workflow and \
                 enabled custom fields; total counts every project, the other pages included."
            }
            Self::GetProject => {
                "Get one project by key prefix, name or ID, with its workflow, its enabled \
                 custom fields and who created and last changed it."
            }
            Self::ListTasks => {
                "List epics, tasks and subtasks, one page at a time, filtered and sorted. Every \
                 filter given must hold; a filter that takes a list matches any of its values. \
                 Answers {rows, total}: each row is an item with its key, title, status, \
                 assignees, priority, dates and parent by name and ID; total counts every match, \
                 the other pages included. Without sort the order is the core's default."
            }
            Self::GetTask => {
                "Get one epic, task or subtask by key (KEEL-7) or ID, with its description in \
                 Markdown, custom field values, the names of its status, project, parent and \
                 assignees, and its dependencies: depends_on lists the tasks it waits for and \
                 blocks the tasks that wait for it, each with its key, title and state (kept: \
                 the dates keep the dependency, violated: the waiting task starts on or before \
                 the other is due, unscheduled: a date is missing)."
            }
            Self::ListChildren => {
                "List everything shown directly under a project or a task, in sibling order, one \
                 page at a time. Answers {rows, total} like list_tasks."
            }
            Self::Search => {
                "Search the titles and descriptions of projects and tasks, best match first, one \
                 page at a time. Every word must be found and a word matches the start of a \
                 word. Answers {rows, total} like list_tasks; a row also says where it matched."
            }
            Self::ListWorkflows => {
                "List the status workflows with their statuses (name, category and order), one \
                 page at a time. Answers {rows, total}. A workflow's `statuses` always holds \
                 every status it ever had: one with a non-null `tombstone` is deleted, so it is \
                 not available and no task can be given it. A deleted workflow has a non-null \
                 `tombstone` too and is listed only with include_deleted."
            }
            Self::ListFields => {
                "List the custom fields with their type and options, one page at a time: every \
                 field, or only the ones enabled for one project, in the project's order. \
                 Answers {rows, total}. A field's `options` always holds every option it ever \
                 had: one with a non-null `tombstone` is deleted and cannot be chosen. A \
                 deleted field has a non-null `tombstone` too, cannot be set, and is listed only \
                 with include_deleted."
            }
            Self::ListPeople => {
                "List the people of the workspace (humans and agents), one page at a time. \
                 Answers {rows, total}. A deleted person has a non-null `tombstone` and is \
                 listed only with include_deleted."
            }
            Self::ListViews => {
                "List the saved views of the workspace, or of one project, one page at a time. \
                 Answers {rows, total, unreadable}; unreadable names the views of the document \
                 that this version cannot read. A deleted view has a non-null `tombstone` and is \
                 listed only with include_deleted."
            }
            Self::GetHistory => {
                "Get the history of one project or task, newest first, one page at a time: what \
                 each change did, by whom, through which client and command, field by field with \
                 old and new values. Answers {entries, total}."
            }
            Self::GetActivity => {
                "Get what changed anywhere in the workspace, newest first, one page at a time, \
                 optionally only since an instant. Answers {entries, total} like get_history."
            }
        }
    }

    /// The tool as `tools/list` shows it: read-only, in a closed world, and with the schema of
    /// its arguments.
    #[must_use]
    pub fn definition(self) -> Tool {
        let base = Tool::new(self.name(), self.description(), JsonObject::new());
        let tool = match self {
            Self::ListProjects => base.with_input_schema::<ListProjectsArgs>(),
            Self::GetProject => base.with_input_schema::<GetProjectArgs>(),
            Self::ListTasks => base.with_input_schema::<ListTasksArgs>(),
            Self::GetTask => base.with_input_schema::<GetTaskArgs>(),
            Self::ListChildren => base.with_input_schema::<ListChildrenArgs>(),
            Self::Search => base.with_input_schema::<SearchArgs>(),
            Self::ListWorkflows => base.with_input_schema::<ListWorkflowsArgs>(),
            Self::ListFields => base.with_input_schema::<ListFieldsArgs>(),
            Self::ListPeople => base.with_input_schema::<ListPeopleArgs>(),
            Self::ListViews => base.with_input_schema::<ListViewsArgs>(),
            Self::GetHistory => base.with_input_schema::<GetHistoryArgs>(),
            Self::GetActivity => base.with_input_schema::<GetActivityArgs>(),
        };
        tool.with_title(self.title()).with_annotations(
            ToolAnnotations::new()
                .read_only(true)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
        )
    }
}

/// Runs the tool `op` with `arguments` against `core`.
///
/// # Errors
///
/// [`Refusal::Usage`] for arguments that cannot be read, and the core's refusal or failure
/// otherwise. Nothing is written in any case.
pub fn run(core: &Core, op: Op, arguments: Option<JsonObject>) -> Result<Value> {
    match op {
        Op::ListProjects => list_projects(core, &parse(arguments)?),
        Op::GetProject => get_project(core, &parse(arguments)?),
        Op::ListTasks => list_tasks(core, parse(arguments)?),
        Op::GetTask => get_task(core, &parse(arguments)?),
        Op::ListChildren => list_children(core, &parse(arguments)?),
        Op::Search => search(core, &parse(arguments)?),
        Op::ListWorkflows => list_workflows(core, &parse(arguments)?),
        Op::ListFields => list_fields(core, &parse(arguments)?),
        Op::ListPeople => list_people(core, &parse(arguments)?),
        Op::ListViews => list_views(core, &parse(arguments)?),
        Op::GetHistory => get_history(core, &parse(arguments)?),
        Op::GetActivity => get_activity(core, &parse(arguments)?),
    }
}

/// The arguments of a call as the tool's argument type. An argument of the type (a property of
/// its schema, the one source of the names) that is `null` is left out, in every tool: a client
/// that sends `null` for what it does not use gets what it would get without it, and a flag or a
/// list that is `null` is not an error; a required one that is `null` is missing. An argument
/// the type does not have stays whatever its value, and the type refuses it. `keep_null` names
/// the arguments for which `null` is a value (the one of `set_field_value`).
pub(crate) fn parse_keeping_null<T: DeserializeOwned + JsonSchema>(
    arguments: Option<JsonObject>,
    keep_null: &[&str],
) -> Result<T> {
    let mut arguments = arguments.unwrap_or_default();
    let schema = schemars::schema_for!(T);
    let known = schema
        .as_value()
        .get("properties")
        .and_then(Value::as_object);
    arguments.retain(|name, value| {
        !value.is_null()
            || keep_null.contains(&name.as_str())
            || !known.is_some_and(|known| known.contains_key(name))
    });
    serde_json::from_value(Value::Object(arguments))
        .map_err(|error| Refusal::Usage(error.to_string()))
}

pub(crate) fn parse<T: DeserializeOwned + JsonSchema>(arguments: Option<JsonObject>) -> Result<T> {
    parse_keeping_null(arguments, &[])
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| {
        Refusal::Keel(KeelError::Storage(format!(
            "an answer cannot be written as JSON: {error}"
        )))
    })
}

fn unexpected() -> Refusal {
    Refusal::Keel(KeelError::Storage(
        "the core answered a query with an answer of another kind".to_owned(),
    ))
}

fn page(limit: Option<u32>, offset: Option<u32>) -> Page {
    Page {
        limit: limit.unwrap_or(DEFAULT_PAGE_LIMIT),
        offset: offset.unwrap_or(0),
    }
}

/// The rows of `page` out of a listing the core answers whole, and how many there are in all. A
/// limit outside 1 to 1000 is refused as the core refuses it for a listing it pages itself.
fn cut<T>(all: Vec<T>, page: Page) -> Result<(Vec<T>, u64)> {
    if page.limit == 0 || page.limit > MAX_PAGE_LIMIT {
        return Err(KeelError::from(ValidationError::Filter(FilterError::PageLimit)).into());
    }
    let total = all.len() as u64;
    let rows = all
        .into_iter()
        .skip(page.offset as usize)
        .take(page.limit as usize)
        .collect();
    Ok((rows, total))
}

/// A listing cut by [`cut`].
#[derive(Serialize)]
struct Listing<T> {
    rows: Vec<T>,
    total: u64,
}

fn listing<T: Serialize>(all: Vec<T>, page: Page) -> Result<Value> {
    let (rows, total) = cut(all, page)?;
    to_json(&Listing { rows, total })
}

/// The ID of the project `text` names, if it names one.
fn named_project(core: &Core, text: Option<&str>, include_deleted: bool) -> Result<Option<NodeId>> {
    Ok(text
        .map(|text| resolve_project(core, text, include_deleted).map(|project| project.id))
        .transpose()?)
}

/// A project or an item a text names, and the project it belongs to (itself, for a project).
pub(crate) struct Located {
    pub id: NodeId,
    pub project: NodeId,
}

/// The project or the item `text` names: an item's key reads as an item, an ID as an item or a
/// project, anything else as a project. A project's name is free text, so a text that reads as an
/// item's key and names no item is looked up as a project; when that finds none either, the
/// answer is the one for the item.
pub(crate) fn resolve_located(core: &Core, text: &str, include_deleted: bool) -> Result<Located> {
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
                    Err(KeelError::Validation(ValidationError::NoMatch { .. })) => {
                        Err(no_item.into())
                    }
                    Err(other) => Err(other.into()),
                }
            }
            Err(other) => Err(other.into()),
        };
    }
    if wanted.to_ascii_lowercase().parse::<NodeId>().is_ok() {
        match resolve_item(core, wanted, include_deleted) {
            Ok(detail) => return Ok(item(detail)),
            Err(KeelError::Validation(ValidationError::NoMatch { .. })) => {}
            Err(other) => return Err(other.into()),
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

// ---------------------------------------------------------------------------------------------
// Projects

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListProjectsArgs {
    /// Also list deleted projects, marked `deleted`
    #[serde(default)]
    include_deleted: bool,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn list_projects(core: &Core, args: &ListProjectsArgs) -> Result<Value> {
    let QueryResult::Projects(projects) = core.query(&Query::ListProjects {
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    let (rows, total) = cut(projects, page(args.limit, args.offset))?;
    to_json(&Listing {
        rows: view_projects(core, &rows)?,
        total,
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetProjectArgs {
    /// The project's key prefix (KEEL), name or ID
    project: String,
    /// Also find a deleted project
    #[serde(default)]
    include_deleted: bool,
}

fn get_project(core: &Core, args: &GetProjectArgs) -> Result<Value> {
    let project = resolve_project(core, &args.project, args.include_deleted)?;
    to_json(&view_project(core, &project)?)
}

// ---------------------------------------------------------------------------------------------
// Tasks

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CategoryArg {
    Todo,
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

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KindArg {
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

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PriorityArg {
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

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SortKeyArg {
    Title,
    Status,
    Priority,
    StartDate,
    DueDate,
    Created,
    Updated,
    Deleted,
    Rank,
}

impl From<SortKeyArg> for SortKey {
    fn from(arg: SortKeyArg) -> Self {
        match arg {
            SortKeyArg::Title => Self::Title,
            SortKeyArg::Status => Self::Status,
            SortKeyArg::Priority => Self::Priority,
            SortKeyArg::StartDate => Self::StartDate,
            SortKeyArg::DueDate => Self::DueDate,
            SortKeyArg::Created => Self::CreatedAt,
            SortKeyArg::Updated => Self::UpdatedAt,
            SortKeyArg::Deleted => Self::DeletedAt,
            SortKeyArg::Rank => Self::Rank,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DirectionArg {
    Asc,
    Desc,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SortArg {
    /// What to order by; `status` orders by the status's place in its project's workflow
    key: SortKeyArg,
    /// `asc` (the default) or `desc`
    direction: Option<DirectionArg>,
}

impl From<SortArg> for SortSpec {
    fn from(arg: SortArg) -> Self {
        Self {
            key: arg.key.into(),
            direction: match arg.direction {
                None | Some(DirectionArg::Asc) => Direction::Ascending,
                Some(DirectionArg::Desc) => Direction::Descending,
            },
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListTasksArgs {
    /// Only items of this project (key prefix, name or ID)
    project: Option<String>,
    /// Only items in one of these statuses of the project's workflow, by name or ID; needs
    /// `project`, because statuses belong to a project's workflow
    #[serde(default)]
    status: Vec<String>,
    /// Only items whose status is of one of these categories
    #[serde(default)]
    category: Vec<CategoryArg>,
    /// Only items assigned to one of these people (name, email or ID)
    #[serde(default)]
    assignee: Vec<String>,
    /// Only items without an assignee; cannot be combined with `assignee`
    #[serde(default)]
    unassigned: bool,
    /// Only these kinds of item (default: epics, tasks and subtasks)
    #[serde(default)]
    kind: Vec<KindArg>,
    /// Only what is shown directly under this project or task (key prefix, name, key or ID)
    parent: Option<String>,
    /// Only items of one of these priorities
    #[serde(default)]
    priority: Vec<PriorityArg>,
    /// Only items due before this date (YYYY-MM-DD, a calendar date in no time zone)
    due_before: Option<String>,
    /// Only items due after this date (YYYY-MM-DD, a calendar date in no time zone)
    due_after: Option<String>,
    /// The order, most significant key first; ties are broken by the order of the project
    #[serde(default)]
    sort: Vec<SortArg>,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
    /// Also list deleted items, marked `deleted`
    #[serde(default)]
    include_deleted: bool,
}

pub(crate) fn date(text: &str) -> Result<LocalDate> {
    LocalDate::from_str(text).map_err(|error| Refusal::Usage(format!("{text:?}: {error}")))
}

fn predicate(predicate: Predicate) -> Filter {
    Filter::Predicate(predicate)
}

fn list_tasks(core: &Core, args: ListTasksArgs) -> Result<Value> {
    if !args.status.is_empty() && args.project.is_none() {
        return Err(Refusal::Usage(
            "status needs project, because statuses belong to a project's workflow".to_owned(),
        ));
    }
    if args.unassigned && !args.assignee.is_empty() {
        return Err(Refusal::Usage(
            "unassigned cannot be combined with assignee".to_owned(),
        ));
    }
    let due_before = args.due_before.as_deref().map(date).transpose()?;
    let due_after = args.due_after.as_deref().map(date).transpose()?;
    let include_deleted = args.include_deleted;
    let mut filters = Vec::new();
    let kinds: Vec<NodeKind> = if args.kind.is_empty() {
        vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask]
    } else {
        args.kind.into_iter().map(Into::into).collect()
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
                .collect::<std::result::Result<Vec<_>, _>>()?;
            filters.push(predicate(Predicate::Status { statuses }));
        }
    }
    if !args.category.is_empty() {
        filters.push(predicate(Predicate::StatusCategory {
            categories: args.category.into_iter().map(Into::into).collect(),
        }));
    }
    if !args.assignee.is_empty() {
        let people = args
            .assignee
            .iter()
            .map(|text| resolve_person(core, text, include_deleted).map(|person| person.id))
            .collect::<std::result::Result<Vec<_>, _>>()?;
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
            priorities: args.priority.into_iter().map(Into::into).collect(),
        }));
    }
    if let Some(date) = due_before {
        filters.push(predicate(Predicate::DueDate {
            date: DateFilter::Before { date },
        }));
    }
    if let Some(date) = due_after {
        filters.push(predicate(Predicate::DueDate {
            date: DateFilter::After { date },
        }));
    }
    let items = ItemQuery {
        filter: Filter::And(filters),
        sort: args.sort.into_iter().map(Into::into).collect(),
        page: page(args.limit, args.offset),
        include_deleted,
    };
    let QueryResult::Items(found) = core.query(&Query::Items(items))? else {
        return Err(unexpected());
    };
    to_json(&view_item_page(core, &found)?)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetTaskArgs {
    /// The item's key (KEEL-7) or ID
    task: String,
    /// Also find a deleted item
    #[serde(default)]
    include_deleted: bool,
}

fn get_task(core: &Core, args: &GetTaskArgs) -> Result<Value> {
    let detail = resolve_item(core, &args.task, args.include_deleted)?;
    task_view(core, &detail, args.include_deleted)
}

/// The task at the other end of a dependency.
#[derive(Serialize)]
struct Related {
    key: String,
    id: NodeId,
    title: String,
    /// Whether that task is deleted (only a read that includes deleted tasks lists one).
    deleted: bool,
    /// Whether the dates keep the dependency: `kept`, `violated` or `unscheduled`.
    state: DependencyState,
}

fn related(row: &DependencyRow, other: Option<&Node>) -> Option<Related> {
    let other = other?;
    Some(Related {
        key: other.key.to_string(),
        id: other.id,
        title: other.title.clone(),
        deleted: !other.is_live(),
        state: row.state,
    })
}

/// A task as the read tools show it: the core's view, and under `depends_on` the tasks it waits
/// for (its predecessors) and under `blocks` the tasks that wait for it, oldest dependency first,
/// each with its key, ID, title and the dependency's state. A removed dependency is not listed,
/// and one whose other end is deleted only with `include_deleted`.
pub(crate) fn task_view(core: &Core, detail: &ItemDetail, include_deleted: bool) -> Result<Value> {
    let mut view = to_json(&view_item(core, detail)?)?;
    let QueryResult::Dependencies(list) = core.query(&Query::ListDependencies {
        project: detail.project,
        include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    let id = detail.node.id;
    let mut depends_on = Vec::new();
    let mut blocks = Vec::new();
    for row in list
        .dependencies
        .iter()
        .filter(|row| row.dependency.is_live())
    {
        if row.dependency.to == id {
            depends_on.extend(related(row, row.predecessor.as_ref()));
        }
        if row.dependency.from == id {
            blocks.extend(related(row, row.successor.as_ref()));
        }
    }
    view["depends_on"] = to_json(&depends_on)?;
    view["blocks"] = to_json(&blocks)?;
    Ok(view)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListChildrenArgs {
    /// A project's key prefix, name or ID, or an item's key or ID
    parent: String,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
    /// Also list deleted children, marked `deleted`
    #[serde(default)]
    include_deleted: bool,
}

fn list_children(core: &Core, args: &ListChildrenArgs) -> Result<Value> {
    let parent = resolve_node(core, &args.parent, args.include_deleted)?;
    let QueryResult::Items(all) = core.query(&Query::ListChildren {
        parent,
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    let (rows, _) = cut(all.rows, page(args.limit, args.offset))?;
    to_json(&view_item_page(
        core,
        &ItemPage {
            rows,
            total: all.total,
        },
    )?)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    /// The words to find; every one must be found and a word matches the start of a word
    text: String,
    /// Only matches in this project (key prefix, name or ID)
    project: Option<String>,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
    /// Also search deleted items, marked `deleted`
    #[serde(default)]
    include_deleted: bool,
}

fn search(core: &Core, args: &SearchArgs) -> Result<Value> {
    let mut filters = Vec::new();
    if let Some(text) = &args.project {
        let project = resolve_project(core, text, args.include_deleted)?;
        filters.push(predicate(Predicate::Project {
            projects: vec![project.id],
        }));
    }
    let query = SearchQuery {
        text: args.text.clone(),
        filter: Filter::And(filters),
        page: page(args.limit, args.offset),
        include_deleted: args.include_deleted,
    };
    let QueryResult::Items(found) = core.query(&Query::Search(query))? else {
        return Err(unexpected());
    };
    to_json(&view_item_page(core, &found)?)
}

// ---------------------------------------------------------------------------------------------
// Workflows, fields, people and views

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListWorkflowsArgs {
    /// Also list deleted workflows, marked by a non-null `tombstone`. It does not change
    /// `statuses`: a workflow's deleted statuses (non-null `tombstone`) are always listed
    #[serde(default)]
    include_deleted: bool,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn list_workflows(core: &Core, args: &ListWorkflowsArgs) -> Result<Value> {
    let QueryResult::Workflows(workflows) = core.query(&Query::ListWorkflows {
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    listing(workflows, page(args.limit, args.offset))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListFieldsArgs {
    /// Only the fields enabled for this project (key prefix, name or ID)
    project: Option<String>,
    /// Also list deleted fields, marked by a non-null `tombstone`. It does not change `options`: a
    /// field's deleted options (non-null `tombstone`) are always listed
    #[serde(default)]
    include_deleted: bool,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn list_fields(core: &Core, args: &ListFieldsArgs) -> Result<Value> {
    let project = named_project(core, args.project.as_deref(), args.include_deleted)?;
    let QueryResult::Fields(fields) = core.query(&Query::ListFields {
        project,
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    listing(fields, page(args.limit, args.offset))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListPeopleArgs {
    /// Also list deleted people, marked by a non-null `tombstone`
    #[serde(default)]
    include_deleted: bool,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn list_people(core: &Core, args: &ListPeopleArgs) -> Result<Value> {
    let QueryResult::People(people) = core.query(&Query::ListPeople {
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    listing(people, page(args.limit, args.offset))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListViewsArgs {
    /// Only the views of this project (key prefix, name or ID); without it, only the views
    /// whose scope is the workspace, none of a project's
    project: Option<String>,
    /// Also list deleted views, marked by a non-null `tombstone`
    #[serde(default)]
    include_deleted: bool,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

/// The views of one scope, the page asked for, and the ones of the document this version cannot
/// read.
#[derive(Serialize)]
struct ViewListing<T, U> {
    rows: Vec<T>,
    total: u64,
    unreadable: Vec<U>,
}

fn list_views(core: &Core, args: &ListViewsArgs) -> Result<Value> {
    let scope = named_project(core, args.project.as_deref(), args.include_deleted)?;
    let QueryResult::Views(list) = core.query(&Query::ListViews {
        scope,
        include_deleted: args.include_deleted,
    })?
    else {
        return Err(unexpected());
    };
    let (rows, total) = cut(list.views, page(args.limit, args.offset))?;
    to_json(&ViewListing {
        rows,
        total,
        unreadable: list.unreadable,
    })
}

// ---------------------------------------------------------------------------------------------
// History

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetHistoryArgs {
    /// A project's key prefix, name or ID, or an item's key or ID; deleted ones are found too
    entity: String,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn get_history(core: &Core, args: &GetHistoryArgs) -> Result<Value> {
    let query = Query::History {
        entity: HistoryEntity::Node(resolve_node(core, &args.entity, true)?),
        page: page(args.limit, args.offset),
    };
    history(core, &query)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetActivityArgs {
    /// Only entries at or after this instant: a date (the day starts at 00:00 UTC) or a
    /// timestamp with a zone (2026-12-17T09:30:00+02:00). The cut is by the clock of the machine
    /// that wrote each entry
    since: Option<String>,
    /// The most rows to return, from 1 to 1000 (default 100)
    #[schemars(range(min = 1, max = 1000))]
    limit: Option<u32>,
    /// How many rows to skip (default 0)
    offset: Option<u32>,
}

fn get_activity(core: &Core, args: &GetActivityArgs) -> Result<Value> {
    let since = args
        .since
        .as_deref()
        .map(when::parse_since)
        .transpose()
        .map_err(Refusal::Usage)?;
    let query = Query::Activity {
        since,
        page: page(args.limit, args.offset),
    };
    history(core, &query)
}

fn history(core: &Core, query: &Query) -> Result<Value> {
    let QueryResult::History(found) = core.query(query)? else {
        return Err(unexpected());
    };
    to_json(&view_history(core, &found)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(op: Op) -> Value {
        op.definition().schema_as_json_value()
    }

    /// Every `properties` object anywhere in `schema`, with the path it was found at.
    fn property_objects<'a>(schema: &'a Value, path: &str, found: &mut Vec<(String, &'a Value)>) {
        match schema {
            Value::Object(map) => {
                for (key, value) in map {
                    if key == "properties" {
                        found.push((format!("{path}/properties"), value));
                    }
                    property_objects(value, &format!("{path}/{key}"), found);
                }
            }
            Value::Array(items) => {
                for (at, item) in items.iter().enumerate() {
                    property_objects(item, &format!("{path}/{at}"), found);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn every_tool_is_read_only_and_described() {
        for op in Op::ALL {
            let tool = op.definition();
            assert_eq!(tool.name, op.name());
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|text| text.len() > 40),
                "{}",
                op.name()
            );
            let annotations = tool.annotations.unwrap_or_default();
            assert_eq!(annotations.read_only_hint, Some(true), "{}", op.name());
        }
    }

    #[test]
    fn every_property_of_every_schema_is_described_and_unknown_ones_are_refused() {
        for op in Op::ALL {
            let schema = schema(op);
            assert_eq!(schema["type"], "object", "{}", op.name());
            let mut found = Vec::new();
            property_objects(&schema, "", &mut found);
            assert!(!found.is_empty(), "{}", op.name());
            for (path, properties) in found {
                for (name, property) in properties.as_object().unwrap() {
                    assert!(
                        property
                            .get("description")
                            .and_then(Value::as_str)
                            .is_some_and(|text| !text.trim().is_empty()),
                        "{}: {path}/{name} has no description: {property}",
                        op.name()
                    );
                }
            }
        }
    }

    #[test]
    fn every_object_the_schemas_accept_refuses_unknown_keys() {
        for op in Op::ALL {
            let schema = schema(op);
            assert_eq!(schema["additionalProperties"], false, "{}", op.name());
        }
        let tasks = schema(Op::ListTasks);
        assert_eq!(
            tasks["$defs"]["SortArg"]["additionalProperties"], false,
            "{tasks}"
        );
    }

    #[test]
    fn the_limits_the_schemas_state_are_the_cores() {
        assert_eq!(DEFAULT_PAGE_LIMIT, 100);
        for op in [
            Op::ListProjects,
            Op::ListTasks,
            Op::ListChildren,
            Op::Search,
            Op::ListWorkflows,
            Op::ListFields,
            Op::ListPeople,
            Op::ListViews,
            Op::GetHistory,
            Op::GetActivity,
        ] {
            let limit = &schema(op)["properties"]["limit"];
            let maximum = limit["maximum"].as_u64();
            let minimum = limit["minimum"].as_u64();
            assert_eq!(maximum, Some(u64::from(MAX_PAGE_LIMIT)), "{}", op.name());
            assert_eq!(minimum, Some(1), "{}", op.name());
        }
    }

    #[test]
    fn a_listing_is_cut_into_the_page_asked_for() {
        let all: Vec<u32> = (0..10).collect();
        let (rows, total) = cut(
            all.clone(),
            Page {
                limit: 3,
                offset: 4,
            },
        )
        .unwrap();
        assert_eq!((rows, total), (vec![4, 5, 6], 10));
        let (rows, total) = cut(
            all.clone(),
            Page {
                limit: 3,
                offset: 9,
            },
        )
        .unwrap();
        assert_eq!((rows, total), (vec![9], 10));
        let (rows, total) = cut(
            all.clone(),
            Page {
                limit: 3,
                offset: 99,
            },
        )
        .unwrap();
        assert_eq!((rows, total), (Vec::new(), 10));
        for limit in [0, MAX_PAGE_LIMIT + 1] {
            let refused = cut(all.clone(), Page { limit, offset: 0 }).unwrap_err();
            assert_eq!(refused.json()["kind"], "validation", "{limit}");
        }
    }
}

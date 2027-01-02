//! The export: a workspace, or one project, as the JSON `docs/export-format.md` documents, for
//! other tools to read.
//!
//! [`Core::export_json`] is built from the answers of [`Core::query`], so what it holds is what
//! the queries show: an item's shown status, a live item under its nearest live ancestor, the
//! dependencies as they are listed. It writes nothing, so it works on a read-only workspace. The
//! types here are the format: a change to what they serialize to is a change of the format.
//!
//! [`Core::canonical_export`] is something else: the stored containers as they are, in the shape
//! of the storage layout, for tests and diagnostics.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use keel_domain::{
    AttachmentRef, Audit, ColumnKey, Dependency, DependencyKind, FieldDef, FieldId, FieldRead,
    FieldType, Filter, GroupKey, LocalDate, Node, NodeId, NodeKind, Person, PersonId, PersonKind,
    Priority, SortSpec, StatusCategory, StatusId, Tombstone, ViewId, ViewKind, ViewScope, Workflow,
    WorkflowId, Workspace, WorkspaceId, read_value,
};
use serde::Serialize;
use serde_json::Value;

use crate::core::Core;
use crate::error::{KeelError, ValidationError};
use crate::query::{ItemRow, Query, QueryResult};

/// The `format` every export names.
const FORMAT: &str = "keel-export";

/// The version of the format. A change that a reader of this version could misread raises it.
const VERSION: u32 = 1;

/// What [`Core::export_json`] exports. The default is the whole workspace without what is
/// deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportScope {
    /// Only this project, with the people, the workflow and the fields it uses; `None` is the
    /// whole workspace.
    pub project: Option<NodeId>,
    /// Also what is deleted, each entity saying who deleted it and when.
    pub include_deleted: bool,
}

/// An export, to be serialized: equal documents give equal values, with their keys in one order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Export {
    format: &'static str,
    version: u32,
    workspace: Option<ExportWorkspace>,
    people: Vec<ExportPerson>,
    workflows: Vec<ExportWorkflow>,
    fields: Vec<ExportField>,
    projects: Vec<ExportProject>,
    dependencies: Vec<ExportDependency>,
    views: Vec<ExportView>,
    unreadable: Vec<ExportUnreadable>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportWorkspace {
    id: WorkspaceId,
    name: String,
    #[serde(flatten)]
    audit: Audit,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportPerson {
    id: PersonId,
    kind: PersonKind,
    display_name: String,
    email: Option<String>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportWorkflow {
    id: WorkflowId,
    name: String,
    statuses: Vec<ExportStatus>,
    transitions: Option<Vec<ExportTransition>>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportStatus {
    id: StatusId,
    name: String,
    category: StatusCategory,
    color: String,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportTransition {
    from: StatusId,
    to: StatusId,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportField {
    id: FieldId,
    name: String,
    #[serde(rename = "type")]
    field_type: FieldType,
    required: bool,
    options: Vec<ExportOption>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportOption {
    id: keel_domain::OptionId,
    name: String,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportProject {
    id: NodeId,
    key: String,
    name: String,
    workflow: Option<WorkflowId>,
    enabled_fields: Vec<FieldId>,
    attachments: Vec<AttachmentRef>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
    items: Vec<ExportItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportItem {
    id: NodeId,
    key: String,
    title: String,
    #[serde(rename = "type")]
    kind: NodeKind,
    status: Option<StatusId>,
    priority: Option<Priority>,
    assignees: BTreeSet<PersonId>,
    start_date: Option<LocalDate>,
    due_date: Option<LocalDate>,
    field_values: BTreeMap<FieldId, Value>,
    description: String,
    attachments: Vec<AttachmentRef>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
    items: Vec<ExportItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportDependency {
    id: keel_domain::DependencyId,
    from: NodeId,
    to: NodeId,
    kind: DependencyKind,
    created_at: keel_domain::Timestamp,
    created_by: PersonId,
    deleted: Option<Tombstone>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportView {
    id: ViewId,
    name: String,
    kind: ViewKind,
    scope: ViewScope,
    filter: Filter,
    sort: Vec<SortSpec>,
    group_by: Option<GroupKey>,
    columns: Vec<ColumnKey>,
    #[serde(flatten)]
    audit: Audit,
    deleted: Option<Tombstone>,
}

/// An entity the document holds that this build cannot read: a saved view or a dependency, or
/// any other entity left out of the reads (`Core::unreadable_rows`).
#[derive(Debug, Clone, PartialEq, Serialize)]
struct ExportUnreadable {
    entity: &'static str,
    id: String,
    reason: String,
}

impl Core {
    /// The workspace, or one project of it, as an [`Export`]. A read: nothing is written.
    ///
    /// # Errors
    ///
    /// [`KeelError::NotFound`] when `scope` names a project the workspace does not have,
    /// [`ValidationError::EntityDeleted`] when it names a deleted one without `include_deleted`,
    /// and [`KeelError::Storage`] when the core is closed or the document cannot be read.
    pub fn export_json(&self, scope: ExportScope) -> Result<Export, KeelError> {
        let include_deleted = scope.include_deleted;
        let answer = self.query(&Query::Workspace)?;
        let QueryResult::Workspace(workspace) = answer else {
            return Err(unexpected(&answer));
        };
        let workspace = workspace.map(workspace_of);

        let answer = self.query(&Query::ListFields {
            project: None,
            include_deleted,
        })?;
        let QueryResult::Fields(definitions) = answer else {
            return Err(unexpected(&answer));
        };
        let by_id: BTreeMap<FieldId, FieldDef> = definitions
            .iter()
            .map(|field| (field.id, field.clone()))
            .collect();

        let projects = projects_in(self, scope)?
            .into_iter()
            .map(|project| project_of(self, project, include_deleted, &by_id))
            .collect::<Result<Vec<_>, _>>()?;

        let mut unreadable = Vec::new();
        let views = views_in(self, scope, &projects, &mut unreadable)?;
        let dependencies = dependencies_in(self, include_deleted, &projects, &mut unreadable)?;
        for row in self.unreadable_rows()? {
            if !unreadable
                .iter()
                .any(|listed| listed.entity == row.entity && listed.id == row.id)
            {
                unreadable.push(ExportUnreadable {
                    entity: row.entity,
                    id: row.id,
                    reason: row.reason,
                });
            }
        }

        let mut fields: Vec<ExportField> = definitions
            .into_iter()
            .map(|field| field_of(field, include_deleted))
            .collect();
        let answer = self.query(&Query::ListWorkflows { include_deleted })?;
        let QueryResult::Workflows(workflows) = answer else {
            return Err(unexpected(&answer));
        };
        let mut workflows: Vec<ExportWorkflow> = workflows
            .into_iter()
            .map(|workflow| workflow_of(workflow, include_deleted))
            .collect();
        let answer = self.query(&Query::ListPeople { include_deleted })?;
        let QueryResult::People(people) = answer else {
            return Err(unexpected(&answer));
        };
        let mut people: Vec<ExportPerson> = people.into_iter().map(person_of).collect();

        if scope.project.is_some() {
            let used = mentioned(&(&projects, &views))?;
            fields.retain(|field| used.contains(&field.id.to_string()));
            workflows.retain(|workflow| {
                projects
                    .iter()
                    .any(|project| project.workflow == Some(workflow.id))
            });
            let mut used = mentioned(&(
                &workspace,
                &projects,
                &workflows,
                &fields,
                &dependencies,
                &views,
            ))?;
            // A person taken names people too, who are taken with them.
            loop {
                let taken: Vec<&ExportPerson> = people
                    .iter()
                    .filter(|person| used.contains(&person.id.to_string()))
                    .collect();
                let named = mentioned(&taken)?;
                let before = used.len();
                used.extend(named);
                if used.len() == before {
                    break;
                }
            }
            people.retain(|person| used.contains(&person.id.to_string()));
        }

        Ok(Export {
            format: FORMAT,
            version: VERSION,
            workspace,
            people,
            workflows,
            fields,
            projects,
            dependencies,
            views,
            unreadable,
        })
    }
}

fn unexpected(answer: &QueryResult) -> KeelError {
    KeelError::Storage(format!("unexpected answer to a query: {answer:?}"))
}

/// The projects of the export, in list order.
fn projects_in(core: &Core, scope: ExportScope) -> Result<Vec<Node>, KeelError> {
    let answer = core.query(&Query::ListProjects {
        include_deleted: true,
    })?;
    let QueryResult::Projects(mut projects) = answer else {
        return Err(unexpected(&answer));
    };
    if let Some(id) = scope.project {
        projects.retain(|project| project.id == id);
        let Some(project) = projects.first() else {
            return Err(KeelError::NotFound {
                entity: "project",
                id: id.to_string(),
            });
        };
        if !scope.include_deleted && !project.is_live() {
            return Err(ValidationError::EntityDeleted {
                entity: "project",
                id: id.to_string(),
            }
            .into());
        }
    }
    projects.retain(|project| scope.include_deleted || project.is_live());
    Ok(projects)
}

fn project_of(
    core: &Core,
    project: Node,
    include_deleted: bool,
    fields: &BTreeMap<FieldId, FieldDef>,
) -> Result<ExportProject, KeelError> {
    let mut enabled_fields = project.enabled_fields;
    // `fields` holds the deleted definitions only when the export does.
    enabled_fields.retain(|field| fields.contains_key(field));
    Ok(ExportProject {
        id: project.id,
        key: project.key.to_string(),
        name: project.title,
        workflow: project.workflow,
        enabled_fields,
        attachments: project.attachments,
        audit: project.audit,
        deleted: project.tombstone,
        items: items_under(core, project.id, include_deleted, fields, 0)?,
    })
}

/// How many levels of items nest inside one another in an export. The hierarchy rules allow
/// three; another client can write a chain far deeper than the call stack takes, so what lies
/// below this level is listed beside its parent, in outline order.
const MAX_ITEM_NESTING: usize = 32;

/// What [`Query::ListChildren`] lists under `parent`, which is `depth` levels below its project,
/// each with what is under it.
fn items_under(
    core: &Core,
    parent: NodeId,
    include_deleted: bool,
    fields: &BTreeMap<FieldId, FieldDef>,
    depth: usize,
) -> Result<Vec<ExportItem>, KeelError> {
    let rows = rows_under(core, parent, include_deleted)?;
    if depth < MAX_ITEM_NESTING {
        return rows
            .into_iter()
            .map(|row| {
                let id = row.node.id;
                let mut item = item_of(core, row, include_deleted, fields)?;
                item.items = items_under(core, id, include_deleted, fields, depth + 1)?;
                Ok(item)
            })
            .collect();
    }
    // The rest of the subtree as one list, with an explicit stack.
    let mut stack = rows;
    stack.reverse();
    let mut found = Vec::new();
    while let Some(row) = stack.pop() {
        let mut below = rows_under(core, row.node.id, include_deleted)?;
        below.reverse();
        stack.extend(below);
        found.push(item_of(core, row, include_deleted, fields)?);
    }
    Ok(found)
}

fn rows_under(
    core: &Core,
    parent: NodeId,
    include_deleted: bool,
) -> Result<Vec<ItemRow>, KeelError> {
    let answer = core.query(&Query::ListChildren {
        parent,
        include_deleted,
    })?;
    let QueryResult::Items(page) = answer else {
        return Err(unexpected(&answer));
    };
    Ok(page.rows)
}

/// The listed item as the export has it, without what is under it.
fn item_of(
    core: &Core,
    row: ItemRow,
    include_deleted: bool,
    fields: &BTreeMap<FieldId, FieldDef>,
) -> Result<ExportItem, KeelError> {
    let id = row.node.id;
    let answer = core.query(&Query::GetItem {
        id,
        include_deleted,
    })?;
    let QueryResult::Item(Some(detail)) = answer else {
        return Err(KeelError::Storage(format!(
            "item {id} is listed and cannot be read"
        )));
    };
    let node = row.node;
    Ok(ExportItem {
        id,
        key: node.key.to_string(),
        title: node.title,
        kind: node.kind,
        status: row.shown_status,
        priority: node.priority,
        assignees: node.assignees,
        start_date: node.start_date,
        due_date: node.due_date,
        field_values: values_of(&node.field_values, fields),
        description: detail.description,
        attachments: node.attachments,
        audit: node.audit,
        deleted: node.tombstone,
        items: Vec::new(),
    })
}

/// The stored values that read as a value of their field as it is now, for the fields the export
/// holds.
fn values_of(
    stored: &BTreeMap<FieldId, Value>,
    fields: &BTreeMap<FieldId, FieldDef>,
) -> BTreeMap<FieldId, Value> {
    stored
        .iter()
        .filter_map(|(id, raw)| match read_value(fields.get(id)?, raw) {
            FieldRead::Value(value) => Some((*id, value.to_json())),
            FieldRead::Empty | FieldRead::Invalid => None,
        })
        .collect()
}

/// The views of the workspace and then of each project, or of the one project of `scope`.
fn views_in(
    core: &Core,
    scope: ExportScope,
    projects: &[ExportProject],
    unreadable: &mut Vec<ExportUnreadable>,
) -> Result<Vec<ExportView>, KeelError> {
    let workspace_wide = scope.project.is_none().then_some(None);
    let mut views = Vec::new();
    let mut broken = Vec::new();
    for owner in workspace_wide
        .into_iter()
        .chain(projects.iter().map(|project| Some(project.id)))
    {
        let answer = core.query(&Query::ListViews {
            scope: owner,
            include_deleted: scope.include_deleted,
        })?;
        let QueryResult::Views(list) = answer else {
            return Err(unexpected(&answer));
        };
        views.extend(list.views.into_iter().map(|view| ExportView {
            id: view.id,
            name: view.name,
            kind: view.kind,
            scope: view.scope,
            filter: view.filter,
            sort: view.sort,
            group_by: view.group_by,
            columns: view.columns,
            audit: view.audit,
            deleted: view.tombstone,
        }));
        // Every answer lists all of them, whatever its scope.
        broken = list.unreadable;
    }
    unreadable.extend(broken.into_iter().map(|view| ExportUnreadable {
        entity: "view",
        id: view.id.to_string(),
        reason: view.reason,
    }));
    Ok(views)
}

/// The dependencies of the projects, by creation time and then ID.
fn dependencies_in(
    core: &Core,
    include_deleted: bool,
    projects: &[ExportProject],
    unreadable: &mut Vec<ExportUnreadable>,
) -> Result<Vec<ExportDependency>, KeelError> {
    let mut dependencies: Vec<Dependency> = Vec::new();
    let mut broken = Vec::new();
    for project in projects {
        let answer = core.query(&Query::ListDependencies {
            project: project.id,
            include_deleted,
        })?;
        let QueryResult::Dependencies(list) = answer else {
            return Err(unexpected(&answer));
        };
        dependencies.extend(list.dependencies.into_iter().map(|row| row.dependency));
        // Every answer lists all of them, whatever its project.
        broken = list.unreadable;
    }
    unreadable.extend(broken.into_iter().map(|dependency| ExportUnreadable {
        entity: "dependency",
        id: dependency.id.to_string(),
        reason: dependency.reason,
    }));
    dependencies.sort_by_key(|dependency| (dependency.created_at, dependency.id));
    Ok(dependencies
        .into_iter()
        .map(|dependency| ExportDependency {
            id: dependency.id,
            from: dependency.from,
            to: dependency.to,
            kind: dependency.kind,
            created_at: dependency.created_at,
            created_by: dependency.created_by,
            deleted: dependency.tombstone,
        })
        .collect())
}

fn workspace_of(workspace: Workspace) -> ExportWorkspace {
    ExportWorkspace {
        id: workspace.id,
        name: workspace.name,
        audit: workspace.audit,
    }
}

fn person_of(person: Person) -> ExportPerson {
    ExportPerson {
        id: person.id,
        kind: person.kind,
        display_name: person.display_name,
        email: person.email,
        audit: person.audit,
        deleted: person.tombstone,
    }
}

/// The workflow with its statuses in display order; a transition of a status the export leaves
/// out is left out with it.
fn workflow_of(workflow: Workflow, include_deleted: bool) -> ExportWorkflow {
    let mut statuses = workflow.statuses;
    statuses.retain(|status| include_deleted || status.is_live());
    statuses.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let kept: HashSet<StatusId> = statuses.iter().map(|status| status.id).collect();
    let transitions = workflow.transitions.map(|pairs| {
        pairs
            .into_iter()
            .filter(|(from, to)| kept.contains(from) && kept.contains(to))
            .map(|(from, to)| ExportTransition { from, to })
            .collect()
    });
    ExportWorkflow {
        id: workflow.id,
        name: workflow.name,
        statuses: statuses
            .into_iter()
            .map(|status| ExportStatus {
                id: status.id,
                name: status.name,
                category: status.category,
                color: status.color,
                deleted: status.tombstone,
            })
            .collect(),
        transitions,
        audit: workflow.audit,
        deleted: workflow.tombstone,
    }
}

/// The field with its options in display order.
fn field_of(field: FieldDef, include_deleted: bool) -> ExportField {
    let mut options = field.options;
    options.retain(|option| include_deleted || option.is_live());
    options.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    ExportField {
        id: field.id,
        name: field.name,
        field_type: field.field_type,
        required: field.required,
        options: options
            .into_iter()
            .map(|option| ExportOption {
                id: option.id,
                name: option.name,
                deleted: option.tombstone,
            })
            .collect(),
        audit: field.audit,
        deleted: field.tombstone,
    }
}

/// Every string and object key of `part`, which is where the ID of another entity can stand.
fn mentioned(part: &impl Serialize) -> Result<HashSet<String>, KeelError> {
    let value = serde_json::to_value(part).map_err(|err| KeelError::Storage(err.to_string()))?;
    let mut found = HashSet::new();
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(text) => {
                found.insert(text);
            }
            Value::Array(entries) => pending.extend(entries),
            Value::Object(entries) => {
                for (key, entry) in entries {
                    found.insert(key);
                    pending.push(entry);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    Ok(found)
}

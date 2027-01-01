//! Answers an agent can read without a second lookup: items, projects and history entries with
//! the names of their status, people, fields and parents next to the IDs. They are built here
//! once, from what the queries answer, so that the CLI and the MCP server hold no rule of their
//! own (ADR-0004, rule 3).
//!
//! The `view_*` functions take what a query answered ([`Query::Items`], [`Query::Search`] and
//! [`Query::ListChildren`] answer an [`ItemPage`]; [`Query::GetItem`] and [`Query::ItemByKey`] an
//! [`ItemDetail`]; [`Query::ListProjects`] and [`Query::GetProject`] nodes; [`Query::History`]
//! and [`Query::Activity`] a [`HistoryPage`]) and read the names they need through
//! [`Core::query`]. Nothing is written.
//!
//! # What a view shows
//!
//! * The status of an item is the one the query layer shows it with (`shown_status`, the rules of
//!   ARCHITECTURE.md section 4.1), never the stored one: an item whose status was deleted shows
//!   the fallback status, and one that has none to fall back to shows no status.
//! * A person, status, workflow, field, option, project or parent that was deleted is shown by
//!   its name with `deleted` set. Nothing is dropped and nothing fails because of it.
//! * A reference that resolves to nothing (an ID no row of the workspace holds) shows its ID, no
//!   name and `deleted: false`, and the other facts it would have carried are `null`.
//! * A custom value shows the stored JSON as it is, the field it belongs to, and the names of the
//!   options and the person it points at when it was written as the field's current type.
//!   `readable` says whether it reads as a value (or as empty) for the field as it is now.
//! * In a history entry, the changes of an entity's rows that point at another entity carry its
//!   name: `status_id` and `workflow_id` of a node (`old_refs` and `new_refs`),
//!   `assignee_ids.<person>`, `field_ids.<field>` and `fields.<field>` of a node,
//!   `statuses.<status>.*` of a workflow and `options.<option>.*` of a field (`subject`), and the
//!   options or person a custom value
//!   chose (`old_refs` and `new_refs`), by the type the value was written as, whatever type the
//!   field has now. The `title` of an entity is the title of a node and the
//!   name of a person, workflow or field; a view or the workspace has none.
//!
//! # Reads
//!
//! Every read is its own [`Query`]: a command that runs between two of them is seen by the
//! second only. A view is built by one `Lookups`, which reads each list at most once whatever the
//! number of rows or entries, and only when a row needs it:
//!
//! * the workflows (with their statuses, deleted ones included), the people (deleted ones
//!   included), the fields (deleted ones included) and the projects (deleted ones included) are
//!   one query each;
//! * a node that is neither a project nor a row of the page itself (the parent an item is shown
//!   under, or the node a history entry is about) costs one [`Query::GetItem`] per distinct
//!   node, since no query answers several nodes by ID. A page of items therefore costs at most
//!   four list reads plus one read per distinct parent that is not a row of the page: none when
//!   the parents are projects or on the page, one for the children of one epic or task (the
//!   parent they are all shown under), and one per distinct epic or task for a page of tasks
//!   from several of them. A history page costs one per distinct item it is about. The unit tests
//!   count the reads.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;

use keel_domain::{
    Audit, AuthorKind, Client, FieldDef, FieldId, FieldRead, FieldType, FieldValue, HistoryEntity,
    HistoryEntry, HistoryPage, LocalDate, Node, NodeId, NodeKind, OptionId, Person, PersonId,
    PersonKind, Priority, SizeDelta, StatusCategory, StatusId, Timestamp, Tombstone, Workflow,
    WorkflowId, read_value,
};
use serde::Serialize;
use serde_json::Value;

use crate::core::Core;
use crate::error::KeelError;
use crate::query::{ItemDetail, ItemPage, ItemRow, Query, QueryResult, SearchMatch};

type Result<T> = std::result::Result<T, KeelError>;

/// A person as an answer names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonRef {
    pub id: PersonId,
    /// The display name; `None` for an ID the workspace has no person for (the system person
    /// among them).
    pub name: Option<String>,
    pub kind: Option<PersonKind>,
    pub deleted: bool,
}

/// The author of a history entry: a [`PersonRef`] with the kind history resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorRef {
    pub id: PersonId,
    pub name: Option<String>,
    pub kind: AuthorKind,
    pub deleted: bool,
}

/// A status as an answer names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusRef {
    pub id: StatusId,
    pub name: Option<String>,
    pub category: Option<StatusCategory>,
    pub deleted: bool,
}

/// A workflow as an answer names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkflowRef {
    pub id: WorkflowId,
    pub name: Option<String>,
    pub deleted: bool,
}

/// A custom field as an answer names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldRef {
    pub id: FieldId,
    pub name: Option<String>,
    /// The type the field has now.
    pub field_type: Option<FieldType>,
    pub deleted: bool,
}

/// An option of a select field as an answer names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OptionRef {
    pub id: OptionId,
    pub name: Option<String>,
    pub deleted: bool,
}

/// The project an item is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectRef {
    pub id: NodeId,
    /// The project's key prefix.
    pub key: Option<String>,
    pub name: Option<String>,
    pub deleted: bool,
}

/// The node an item is shown under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParentRef {
    pub id: NodeId,
    pub kind: Option<NodeKind>,
    /// A project's key prefix or an item's key.
    pub key: Option<String>,
    pub title: Option<String>,
    pub deleted: bool,
}

/// The entity a name in a change of a history entry belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NamedRef {
    Status(StatusRef),
    Workflow(WorkflowRef),
    Person(PersonRef),
    Field(FieldRef),
    Option(OptionRef),
}

/// One custom value of an item.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldValueView {
    pub field: FieldRef,
    /// The value as stored: `{"type": .., "value": ..}`.
    pub value: Value,
    /// Whether the value reads as a value or as empty for the field as it is now; `false` for a
    /// value written as another type, one that is not well formed, one that names an option the
    /// field never had, and one of a field the workspace has no definition for.
    pub readable: bool,
    /// The options the value chose, when it was written as the field's current type and the
    /// field has options.
    pub options: Vec<OptionRef>,
    /// The person a person field names.
    pub person: Option<PersonRef>,
}

/// A node of a listing with the names of what it refers to.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemView {
    pub id: NodeId,
    /// The item's key, or a project's key prefix.
    pub key: String,
    pub kind: NodeKind,
    pub title: String,
    pub project: ProjectRef,
    /// `None` for a project.
    pub parent: Option<ParentRef>,
    /// The status the item is shown with (see the module docs); `None` for a project, and for
    /// an item whose workflow has no live `todo` status to fall back to.
    pub status: Option<StatusRef>,
    pub priority: Option<Priority>,
    pub start_date: Option<LocalDate>,
    pub due_date: Option<LocalDate>,
    /// In person ID order.
    pub assignees: Vec<PersonRef>,
    /// In field ID order.
    pub fields: Vec<FieldValueView>,
    pub deleted: bool,
    /// Where a search matched the node; absent on the rows of every other query.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchMatch>,
}

/// The deletion of an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletionView {
    pub at: Timestamp,
    pub by: PersonRef,
    /// The node whose deletion deleted this one with it.
    pub cascaded_from: Option<NodeId>,
}

/// When and by whom an entity was created, changed and deleted, with the people's names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditView {
    pub created_at: Timestamp,
    pub created_by: PersonRef,
    pub updated_at: Timestamp,
    pub updated_by: PersonRef,
    pub deleted: Option<DeletionView>,
}

/// An item with the parts that are not on its row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemDetailView {
    #[serde(flatten)]
    pub item: ItemView,
    pub description: String,
    pub audit: AuditView,
    /// The fields the item holds a stored value for that the core does not read for the field's
    /// current type ([`ItemDetail::unreadable_fields`]).
    pub unreadable_fields: Vec<FieldRef>,
}

/// One page of a listing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemPageView {
    pub rows: Vec<ItemView>,
    /// How many nodes the query matches, the other pages included.
    pub total: u64,
}

/// A project with the names of what it refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectView {
    pub id: NodeId,
    pub key: String,
    pub name: String,
    pub workflow: Option<WorkflowRef>,
    /// In the project's display order.
    pub enabled_fields: Vec<FieldRef>,
    pub next_item_number: Option<u32>,
    pub audit: AuditView,
    pub deleted: bool,
}

/// The entity a history entry is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntityView {
    /// `workspace`, `person`, `workflow`, `field`, `view`, `node` or `unplaced`.
    pub kind: &'static str,
    /// `None` for the changes history cannot place.
    pub id: Option<String>,
    /// A project's key prefix or an item's key.
    pub key: Option<String>,
    pub title: Option<String>,
}

/// One field a history entry changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeView {
    pub field: String,
    pub old: Value,
    pub new: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<SizeDelta>,
    /// What a field with an entity in its name (`assignee_ids.<person>`, `field_ids.<field>`,
    /// `fields.<field>`, `statuses.<status>.name`, `options.<option>.name`) is about.
    pub subject: Option<NamedRef>,
    /// What the old value points at, when it points at entities.
    pub old_refs: Vec<NamedRef>,
    /// What the new value points at.
    pub new_refs: Vec<NamedRef>,
}

/// What one command did to one entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntryView {
    pub time: Timestamp,
    pub author: AuthorRef,
    pub client: Client,
    pub command: String,
    pub entity: EntityView,
    pub changes: Vec<ChangeView>,
}

/// One page of history, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryPageView {
    pub entries: Vec<HistoryEntryView>,
    pub total: u64,
}

/// Views a page of [`Query::Items`], [`Query::Search`] or [`Query::ListChildren`].
///
/// # Errors
///
/// The error of a read, which fails the whole view.
pub fn view_item_page(core: &Core, page: &ItemPage) -> Result<ItemPageView> {
    let lookups = Lookups::new(core);
    lookups.page(page)
}

/// Views the detail [`Query::GetItem`] or [`Query::ItemByKey`] answers.
///
/// # Errors
///
/// The error of a read.
pub fn view_item(core: &Core, detail: &ItemDetail) -> Result<ItemDetailView> {
    let lookups = Lookups::new(core);
    lookups.detail(detail)
}

/// Views the projects [`Query::ListProjects`] answers.
///
/// # Errors
///
/// The error of a read.
pub fn view_projects(core: &Core, projects: &[Node]) -> Result<Vec<ProjectView>> {
    let lookups = Lookups::new(core);
    projects
        .iter()
        .map(|project| lookups.project(project))
        .collect()
}

/// Views the project [`Query::GetProject`] answers.
///
/// # Errors
///
/// The error of a read.
pub fn view_project(core: &Core, project: &Node) -> Result<ProjectView> {
    Lookups::new(core).project(project)
}

/// Views a page of [`Query::History`] or [`Query::Activity`].
///
/// # Errors
///
/// The error of a read.
pub fn view_history(core: &Core, page: &HistoryPage) -> Result<HistoryPageView> {
    let lookups = Lookups::new(core);
    lookups.history(page)
}

/// A list read at most once, and how often it was read.
struct Once<T> {
    value: OnceCell<T>,
    reads: Cell<u32>,
}

impl<T> Once<T> {
    fn new() -> Self {
        Self {
            value: OnceCell::new(),
            reads: Cell::new(0),
        }
    }

    fn get(&self, read: impl FnOnce() -> Result<T>) -> Result<&T> {
        if let Some(value) = self.value.get() {
            return Ok(value);
        }
        self.reads.set(self.reads.get() + 1);
        let value = read()?;
        Ok(self.value.get_or_init(|| value))
    }
}

/// The workflows of the workspace, by the IDs of their own and of their statuses.
struct Catalog {
    workflows: BTreeMap<WorkflowId, WorkflowRef>,
    statuses: BTreeMap<StatusId, StatusRef>,
}

/// What a node's name needs of it.
#[derive(Clone)]
struct NodeInfo {
    kind: NodeKind,
    key: String,
    title: String,
    deleted: bool,
}

impl NodeInfo {
    fn of(node: &Node) -> Self {
        Self {
            kind: node.kind,
            key: node.key.to_string(),
            title: node.title.clone(),
            deleted: !node.is_live(),
        }
    }
}

struct Lookups<'a> {
    core: &'a Core,
    catalog: Once<Catalog>,
    people: Once<BTreeMap<PersonId, Person>>,
    fields: Once<BTreeMap<FieldId, FieldDef>>,
    projects: Once<BTreeMap<NodeId, Node>>,
    /// The nodes that are not projects, by ID: the rows of the page, then the ones read by ID
    /// (`None` for one the workspace has no node for).
    nodes: RefCell<BTreeMap<NodeId, Option<NodeInfo>>>,
    node_reads: Cell<u32>,
}

fn unexpected(answer: &QueryResult) -> KeelError {
    KeelError::Storage(format!("unexpected answer to a query: {answer:?}"))
}

impl<'a> Lookups<'a> {
    fn new(core: &'a Core) -> Self {
        Self {
            core,
            catalog: Once::new(),
            people: Once::new(),
            fields: Once::new(),
            projects: Once::new(),
            nodes: RefCell::new(BTreeMap::new()),
            node_reads: Cell::new(0),
        }
    }

    // ---- reads -----------------------------------------------------------------------------

    fn catalog(&self) -> Result<&Catalog> {
        self.catalog.get(|| {
            match self.core.query(&Query::ListWorkflows {
                include_deleted: true,
            })? {
                QueryResult::Workflows(mut workflows) => {
                    // A status ID two workflows hold belongs to the one with the lowest
                    // workflow ID.
                    workflows.sort_by_key(|workflow| workflow.id);
                    Ok(catalog_of(&workflows))
                }
                other => Err(unexpected(&other)),
            }
        })
    }

    fn people(&self) -> Result<&BTreeMap<PersonId, Person>> {
        self.people.get(|| {
            match self.core.query(&Query::ListPeople {
                include_deleted: true,
            })? {
                QueryResult::People(people) => Ok(people
                    .into_iter()
                    .map(|person| (person.id, person))
                    .collect()),
                other => Err(unexpected(&other)),
            }
        })
    }

    fn fields(&self) -> Result<&BTreeMap<FieldId, FieldDef>> {
        self.fields.get(|| {
            match self.core.query(&Query::ListFields {
                project: None,
                include_deleted: true,
            })? {
                QueryResult::Fields(fields) => {
                    Ok(fields.into_iter().map(|field| (field.id, field)).collect())
                }
                other => Err(unexpected(&other)),
            }
        })
    }

    fn projects(&self) -> Result<&BTreeMap<NodeId, Node>> {
        self.projects.get(|| {
            match self.core.query(&Query::ListProjects {
                include_deleted: true,
            })? {
                QueryResult::Projects(projects) => Ok(projects
                    .into_iter()
                    .map(|project| (project.id, project))
                    .collect()),
                other => Err(unexpected(&other)),
            }
        })
    }

    /// The project or item with this ID, `None` when the workspace has none.
    fn node(&self, id: NodeId) -> Result<Option<NodeInfo>> {
        if let Some(project) = self.projects()?.get(&id) {
            return Ok(Some(NodeInfo::of(project)));
        }
        if let Some(known) = self.nodes.borrow().get(&id) {
            return Ok(known.clone());
        }
        self.node_reads.set(self.node_reads.get() + 1);
        let found = match self.core.query(&Query::GetItem {
            id,
            include_deleted: true,
        })? {
            QueryResult::Item(found) => found.map(|detail| NodeInfo::of(&detail.node)),
            other => return Err(unexpected(&other)),
        };
        self.nodes.borrow_mut().insert(id, found.clone());
        Ok(found)
    }

    // ---- references ------------------------------------------------------------------------

    fn person(&self, id: PersonId) -> Result<PersonRef> {
        Ok(match self.people()?.get(&id) {
            Some(person) => PersonRef {
                id,
                name: Some(person.display_name.clone()),
                kind: Some(person.kind),
                deleted: !person.is_live(),
            },
            None => PersonRef {
                id,
                name: None,
                kind: None,
                deleted: false,
            },
        })
    }

    fn author(&self, id: PersonId, kind: AuthorKind) -> Result<AuthorRef> {
        let person = self.person(id)?;
        Ok(AuthorRef {
            id,
            name: person.name,
            kind,
            deleted: person.deleted,
        })
    }

    fn status(&self, id: StatusId) -> Result<StatusRef> {
        Ok(self
            .catalog()?
            .statuses
            .get(&id)
            .cloned()
            .unwrap_or(StatusRef {
                id,
                name: None,
                category: None,
                deleted: false,
            }))
    }

    fn workflow(&self, id: WorkflowId) -> Result<WorkflowRef> {
        Ok(self
            .catalog()?
            .workflows
            .get(&id)
            .cloned()
            .unwrap_or(WorkflowRef {
                id,
                name: None,
                deleted: false,
            }))
    }

    fn field(&self, id: FieldId) -> Result<FieldRef> {
        Ok(match self.fields()?.get(&id) {
            Some(def) => FieldRef {
                id,
                name: Some(def.name.clone()),
                field_type: Some(def.field_type),
                deleted: !def.is_live(),
            },
            None => FieldRef {
                id,
                name: None,
                field_type: None,
                deleted: false,
            },
        })
    }

    fn project_ref(&self, id: NodeId) -> Result<ProjectRef> {
        Ok(match self.projects()?.get(&id) {
            Some(project) => ProjectRef {
                id,
                key: Some(project.key.to_string()),
                name: Some(project.title.clone()),
                deleted: !project.is_live(),
            },
            None => ProjectRef {
                id,
                key: None,
                name: None,
                deleted: false,
            },
        })
    }

    fn parent(&self, id: NodeId) -> Result<ParentRef> {
        Ok(match self.node(id)? {
            Some(info) => ParentRef {
                id,
                kind: Some(info.kind),
                key: Some(info.key),
                title: Some(info.title),
                deleted: info.deleted,
            },
            None => ParentRef {
                id,
                kind: None,
                key: None,
                title: None,
                deleted: false,
            },
        })
    }

    fn audit(&self, audit: &Audit, tombstone: Option<&Tombstone>) -> Result<AuditView> {
        Ok(AuditView {
            created_at: audit.created_at,
            created_by: self.person(audit.created_by)?,
            updated_at: audit.updated_at,
            updated_by: self.person(audit.updated_by)?,
            deleted: tombstone
                .map(|tombstone| {
                    Ok::<_, KeelError>(DeletionView {
                        at: tombstone.deleted_at,
                        by: self.person(tombstone.deleted_by)?,
                        cascaded_from: tombstone.cascaded_from,
                    })
                })
                .transpose()?,
        })
    }

    // ---- items and projects ----------------------------------------------------------------

    fn page(&self, page: &ItemPage) -> Result<ItemPageView> {
        {
            let mut nodes = self.nodes.borrow_mut();
            for row in &page.rows {
                if !row.node.kind.is_root() {
                    nodes.insert(row.node.id, Some(NodeInfo::of(&row.node)));
                }
            }
        }
        Ok(ItemPageView {
            rows: page
                .rows
                .iter()
                .map(|row| self.row(row))
                .collect::<Result<_>>()?,
            total: page.total,
        })
    }

    fn row(&self, row: &ItemRow) -> Result<ItemView> {
        self.item(
            &row.node,
            row.shown_status,
            row.shown_parent,
            row.project,
            row.search.as_ref(),
        )
    }

    fn item(
        &self,
        node: &Node,
        status: Option<StatusId>,
        parent: Option<NodeId>,
        project: NodeId,
        search: Option<&SearchMatch>,
    ) -> Result<ItemView> {
        Ok(ItemView {
            id: node.id,
            key: node.key.to_string(),
            kind: node.kind,
            title: node.title.clone(),
            project: self.project_ref(project)?,
            parent: parent.map(|id| self.parent(id)).transpose()?,
            status: status.map(|id| self.status(id)).transpose()?,
            priority: node.priority,
            start_date: node.start_date,
            due_date: node.due_date,
            assignees: node
                .assignees
                .iter()
                .map(|person| self.person(*person))
                .collect::<Result<_>>()?,
            fields: node
                .field_values
                .iter()
                .map(|(field, raw)| self.field_value(*field, raw))
                .collect::<Result<_>>()?,
            deleted: !node.is_live(),
            search: search.cloned(),
        })
    }

    fn detail(&self, detail: &ItemDetail) -> Result<ItemDetailView> {
        self.nodes
            .borrow_mut()
            .insert(detail.node.id, Some(NodeInfo::of(&detail.node)));
        Ok(ItemDetailView {
            item: self.item(
                &detail.node,
                detail.shown_status,
                Some(detail.parent),
                detail.project,
                None,
            )?,
            description: detail.description.clone(),
            audit: self.audit(&detail.node.audit, detail.node.tombstone.as_ref())?,
            unreadable_fields: detail
                .unreadable_fields
                .iter()
                .map(|field| self.field(*field))
                .collect::<Result<_>>()?,
        })
    }

    fn project(&self, node: &Node) -> Result<ProjectView> {
        Ok(ProjectView {
            id: node.id,
            key: node.key.to_string(),
            name: node.title.clone(),
            workflow: node.workflow.map(|id| self.workflow(id)).transpose()?,
            enabled_fields: node
                .enabled_fields
                .iter()
                .map(|field| self.field(*field))
                .collect::<Result<_>>()?,
            next_item_number: node.next_item_number,
            audit: self.audit(&node.audit, node.tombstone.as_ref())?,
            deleted: !node.is_live(),
        })
    }

    fn field_value(&self, id: FieldId, raw: &Value) -> Result<FieldValueView> {
        let field = self.field(id)?;
        let Some(def) = self.fields()?.get(&id) else {
            return Ok(FieldValueView {
                field,
                value: raw.clone(),
                readable: false,
                options: Vec::new(),
                person: None,
            });
        };
        let (options, person) = self.chosen(def, raw, true)?;
        Ok(FieldValueView {
            field,
            value: raw.clone(),
            readable: !matches!(read_value(def, raw), FieldRead::Invalid),
            options,
            person,
        })
    }

    /// The options and the person a stored value points at: those of the type it was written as
    /// when `current_type_only` is false, and only when that is the type `def` has now when it
    /// is true.
    fn chosen(
        &self,
        def: &FieldDef,
        raw: &Value,
        current_type_only: bool,
    ) -> Result<(Vec<OptionRef>, Option<PersonRef>)> {
        let Some(value) = FieldValue::from_stored(raw)
            .filter(|v| !current_type_only || v.field_type() == def.field_type)
        else {
            return Ok((Vec::new(), None));
        };
        let options = value
            .option_ids()
            .iter()
            .map(|id| option_ref(def, *id))
            .collect();
        let person = match value {
            FieldValue::Person(person) => Some(self.person(person)?),
            _ => None,
        };
        Ok((options, person))
    }

    // ---- history ---------------------------------------------------------------------------

    fn history(&self, page: &HistoryPage) -> Result<HistoryPageView> {
        Ok(HistoryPageView {
            entries: page
                .entries
                .iter()
                .map(|entry| self.entry(entry))
                .collect::<Result<_>>()?,
            total: page.total,
        })
    }

    fn entry(&self, entry: &HistoryEntry) -> Result<HistoryEntryView> {
        Ok(HistoryEntryView {
            time: entry.ts,
            author: self.author(entry.author, entry.author_kind)?,
            client: entry.client,
            command: entry.command.clone(),
            entity: self.entity(entry.entity)?,
            changes: entry
                .changes
                .iter()
                .map(|change| self.change(entry.entity, change))
                .collect::<Result<_>>()?,
        })
    }

    fn entity(&self, entity: HistoryEntity) -> Result<EntityView> {
        let (key, title) = match entity {
            HistoryEntity::Node(id) => self
                .node(id)?
                .map_or((None, None), |info| (Some(info.key), Some(info.title))),
            HistoryEntity::Person(id) => (None, self.person(id)?.name),
            HistoryEntity::Workflow(id) => (None, self.workflow(id)?.name),
            HistoryEntity::Field(id) => (None, self.field(id)?.name),
            _ => (None, None),
        };
        Ok(EntityView {
            kind: entity.kind_tag(),
            id: (entity != HistoryEntity::Unplaced).then(|| entity.id_text()),
            key,
            title,
        })
    }

    fn change(
        &self,
        entity: HistoryEntity,
        change: &keel_domain::FieldChange,
    ) -> Result<ChangeView> {
        let path: Vec<&str> = change.field.split('.').collect();
        let mut subject = None;
        let mut old_refs = Vec::new();
        let mut new_refs = Vec::new();
        match (entity, path.as_slice()) {
            (HistoryEntity::Node(_), ["status_id"]) => {
                old_refs = ids_in(&change.old, |id| Ok(NamedRef::Status(self.status(id)?)))?;
                new_refs = ids_in(&change.new, |id| Ok(NamedRef::Status(self.status(id)?)))?;
            }
            (HistoryEntity::Node(_), ["workflow_id"]) => {
                old_refs = ids_in(&change.old, |id| Ok(NamedRef::Workflow(self.workflow(id)?)))?;
                new_refs = ids_in(&change.new, |id| Ok(NamedRef::Workflow(self.workflow(id)?)))?;
            }
            (HistoryEntity::Node(_), ["assignee_ids", person]) => {
                if let Ok(person) = person.parse() {
                    subject = Some(NamedRef::Person(self.person(person)?));
                }
            }
            (HistoryEntity::Node(_), ["field_ids", field]) => {
                if let Ok(field) = field.parse() {
                    subject = Some(NamedRef::Field(self.field(field)?));
                }
            }
            (HistoryEntity::Node(_), ["fields", field]) => {
                if let Ok(field) = field.parse::<FieldId>() {
                    subject = Some(NamedRef::Field(self.field(field)?));
                    if let Some(def) = self.fields()?.get(&field) {
                        old_refs = self.value_refs(def, &change.old)?;
                        new_refs = self.value_refs(def, &change.new)?;
                    }
                }
            }
            (HistoryEntity::Workflow(_), ["statuses", status, _, ..]) => {
                if let Ok(status) = status.parse() {
                    subject = Some(NamedRef::Status(self.status(status)?));
                }
            }
            (HistoryEntity::Field(field), ["options", option, _, ..]) => {
                if let Ok(option) = option.parse::<OptionId>() {
                    subject = Some(NamedRef::Option(match self.fields()?.get(&field) {
                        Some(def) => option_ref(def, option),
                        None => unnamed_option(option),
                    }));
                }
            }
            _ => {}
        }
        Ok(ChangeView {
            field: change.field.clone(),
            old: change.old.clone(),
            new: change.new.clone(),
            delta: change.delta,
            subject,
            old_refs,
            new_refs,
        })
    }

    fn value_refs(&self, def: &FieldDef, raw: &Value) -> Result<Vec<NamedRef>> {
        let (options, person) = self.chosen(def, raw, false)?;
        Ok(options
            .into_iter()
            .map(NamedRef::Option)
            .chain(person.map(NamedRef::Person))
            .collect())
    }
}

/// The reference `make` builds for the ID a JSON string holds; none for anything else (no
/// value, or a value history cut).
fn ids_in<T: std::str::FromStr>(
    value: &Value,
    make: impl FnOnce(T) -> Result<NamedRef>,
) -> Result<Vec<NamedRef>> {
    value
        .as_str()
        .and_then(|text| text.parse().ok())
        .map(make)
        .transpose()
        .map(|found| found.into_iter().collect())
}

fn catalog_of(workflows: &[Workflow]) -> Catalog {
    let mut catalog = Catalog {
        workflows: BTreeMap::new(),
        statuses: BTreeMap::new(),
    };
    for workflow in workflows {
        catalog.workflows.insert(
            workflow.id,
            WorkflowRef {
                id: workflow.id,
                name: Some(workflow.name.clone()),
                deleted: !workflow.is_live(),
            },
        );
        for status in &workflow.statuses {
            catalog
                .statuses
                .entry(status.id)
                .or_insert_with(|| StatusRef {
                    id: status.id,
                    name: Some(status.name.clone()),
                    category: Some(status.category),
                    deleted: !status.is_live(),
                });
        }
    }
    catalog
}

fn option_ref(def: &FieldDef, id: OptionId) -> OptionRef {
    def.option(id).map_or_else(
        || unnamed_option(id),
        |option| OptionRef {
            id,
            name: Some(option.name.clone()),
            deleted: !option.is_live(),
        },
    )
}

const fn unnamed_option(id: OptionId) -> OptionRef {
    OptionRef {
        id,
        name: None,
        deleted: false,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;

    use keel_domain::{
        AuthorContext, Client, Filter, IdSourceExt, ItemQuery, MAX_PAGE_LIMIT, NodeKind, Page,
        Predicate, SeededIdSource,
    };

    use super::*;
    use crate::commands::{Command, NewPerson, Place};
    use crate::config::CoreConfig;

    /// A folder of this test's own under the system's temporary directory; nothing exists
    /// there yet.
    fn scratch(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("keel-core-readable-{}-{tag}", std::process::id()))
    }

    /// The reads a `Lookups` made: workflows, people, fields, projects and nodes by ID.
    fn reads(lookups: &Lookups<'_>) -> [u32; 5] {
        [
            lookups.catalog.reads.get(),
            lookups.people.reads.get(),
            lookups.fields.reads.get(),
            lookups.projects.reads.get(),
            lookups.node_reads.get(),
        ]
    }

    /// Removes a folder of this test's own when it is dropped.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct World {
        core: Core,
        project: NodeId,
        epics: Vec<NodeId>,
        /// Declared last: the fields drop in order, so the workspace is closed before its
        /// folder is removed.
        _dir: Scratch,
    }

    /// A project with three epics of three tasks each, every task assigned to one of two people
    /// and holding a text value.
    fn world(tag: &str) -> World {
        let dir = Scratch(scratch(tag));
        let me: PersonId = SeededIdSource::new(1).next_id();
        let author = AuthorContext::new(me, Client::Cli);
        let config = CoreConfig::new(author).with_ids(SeededIdSource::new(2));
        let first = NewPerson {
            display_name: "Ada".to_owned(),
            email: None,
        };
        let mut core = Core::create(&dir.0.join("ws"), "Home", &first, config).unwrap();
        let mut run = |command: Command| core.execute(&author, command).unwrap();
        let created = |done: &crate::core::Executed| match done.created.first() {
            Some(
                crate::event::ChangedEntity::Item(id) | crate::event::ChangedEntity::Project(id),
            ) => *id,
            other => panic!("not created: {other:?}"),
        };
        let project = created(&run(Command::CreateProject {
            name: "Keel".to_owned(),
            key_prefix: "KEEL".to_owned(),
            workflow: None,
        }));
        let field = match run(Command::CreateField {
            name: "Note".to_owned(),
            field_type: FieldType::Text,
            options: Vec::new(),
        })
        .created
        .first()
        {
            Some(crate::event::ChangedEntity::Field(id)) => *id,
            other => panic!("no field: {other:?}"),
        };
        run(Command::EnableFieldForProject { field, project });
        let item = |kind, parent, title: &str, assignees: BTreeSet<PersonId>, fields| {
            Command::CreateItem {
                kind,
                parent,
                title: title.to_owned(),
                place: Place::Last,
                status: None,
                assignees,
                start_date: None,
                due_date: None,
                priority: None,
                fields,
            }
        };
        let mut epics = Vec::new();
        for epic in 0..3 {
            let epic = created(&run(item(
                NodeKind::Epic,
                project,
                &format!("Epic {epic}"),
                BTreeSet::new(),
                BTreeMap::new(),
            )));
            for task in 0..3 {
                run(item(
                    NodeKind::Task,
                    epic,
                    &format!("Task {task}"),
                    BTreeSet::from([me]),
                    BTreeMap::from([(field, serde_json::json!("note"))]),
                ));
            }
            epics.push(epic);
        }
        World {
            core,
            project,
            epics,
            _dir: dir,
        }
    }

    fn page(core: &Core, query: &Query) -> ItemPage {
        match core.query(query).unwrap() {
            QueryResult::Items(page) => page,
            other => panic!("not items: {other:?}"),
        }
    }

    fn items(filter: Filter) -> Query {
        Query::Items(ItemQuery {
            filter,
            page: Page {
                limit: MAX_PAGE_LIMIT,
                offset: 0,
            },
            ..ItemQuery::default()
        })
    }

    #[test]
    fn a_page_reads_each_list_once_whatever_the_number_of_rows() {
        let w = world("page");
        // Every node of the project, parents included: no node is read by ID.
        let everything = page(
            &w.core,
            &items(Filter::Predicate(Predicate::Project {
                projects: vec![w.project],
            })),
        );
        assert_eq!(everything.rows.len(), 13);
        let lookups = Lookups::new(&w.core);
        assert_eq!(lookups.page(&everything).unwrap().rows.len(), 13);
        assert_eq!(reads(&lookups), [1, 1, 1, 1, 0]);

        // Nine tasks under three epics that are not on the page: the lists are read once each
        // and each epic once, not once per row.
        let tasks = page(
            &w.core,
            &items(Filter::Predicate(Predicate::Kind {
                kinds: vec![NodeKind::Task],
            })),
        );
        assert_eq!(tasks.rows.len(), 9);
        let lookups = Lookups::new(&w.core);
        let view = lookups.page(&tasks).unwrap();
        assert!(view.rows.iter().all(|row| {
            row.parent.as_ref().is_some_and(|p| p.title.is_some())
                && row.assignees[0].name.as_deref() == Some("Ada")
                && row.fields[0].field.name.as_deref() == Some("Note")
        }));
        assert_eq!(reads(&lookups), [1, 1, 1, 1, 3]);

        // Viewing the same rows again with the same lookups reads nothing more.
        lookups.page(&tasks).unwrap();
        assert_eq!(reads(&lookups), [1, 1, 1, 1, 3]);
    }

    #[test]
    fn a_page_reads_only_the_lists_its_rows_need() {
        let w = world("needs");
        let epics = page(
            &w.core,
            &items(Filter::Predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic],
            })),
        );
        let lookups = Lookups::new(&w.core);
        lookups.page(&epics).unwrap();
        // The epics have a status, a project and the project as parent; no assignee or value.
        assert_eq!(reads(&lookups), [1, 0, 0, 1, 0]);
    }

    #[test]
    fn the_children_of_an_epic_read_the_epic_once() {
        let w = world("children");
        let children = page(
            &w.core,
            &Query::ListChildren {
                parent: w.epics[0],
                include_deleted: false,
            },
        );
        assert_eq!(children.rows.len(), 3);
        let lookups = Lookups::new(&w.core);
        lookups.page(&children).unwrap();
        assert_eq!(reads(&lookups), [1, 1, 1, 1, 1]);
    }

    #[test]
    fn a_history_page_reads_each_list_once_and_each_item_it_is_about_once() {
        let w = world("history");
        let QueryResult::History(activity) = w
            .core
            .query(&Query::Activity {
                since: None,
                page: Page {
                    limit: MAX_PAGE_LIMIT,
                    offset: 0,
                },
            })
            .unwrap()
        else {
            panic!("not history");
        };
        let items: BTreeSet<NodeId> = activity
            .entries
            .iter()
            .filter_map(|entry| match entry.entity {
                HistoryEntity::Node(id) => Some(id),
                _ => None,
            })
            .filter(|id| *id != w.project)
            .collect();
        assert_eq!(items.len(), 12, "three epics and nine tasks");
        assert!(activity.entries.len() > 30);
        let lookups = Lookups::new(&w.core);
        let view = lookups.history(&activity).unwrap();
        assert_eq!(view.entries.len(), activity.entries.len());
        let [workflows, people, fields, projects, nodes] = reads(&lookups);
        assert_eq!(
            (workflows, people, fields, projects, u64::from(nodes)),
            (1, 1, 1, 1, items.len() as u64)
        );
    }
}

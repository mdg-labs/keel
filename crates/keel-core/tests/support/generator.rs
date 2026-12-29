//! Generators of random workspaces: the world a random command is aimed at, a command built from
//! four selector bytes, and the seed every sequence starts from. Shared by the index and query
//! tests, so that both reach the same states (deleted nodes, deleted statuses, changed field
//! types, stale and cleared values, ...).
#![allow(dead_code, clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};

use keel_core::{
    ChangedEntity, ColumnKey, Command, Core, DependencyRow, FieldDef, FieldType, Filter, GroupKey,
    LocalDate, Node, NodeId, NodeKind, Patch, Person, PersonKind, Place, Predicate, Priority,
    Query, QueryResult, SavedView, Sha256Hex, SortKey, SortSpec, StatusCategory, ViewKind,
    ViewScope, Workflow,
};
use serde_json::{Value, json};

use crate::common::{
    TempDir, author, children, create_person, create_project, make, people, project_id, projects,
};

fn run(core: &mut Core, command: Command) -> keel_core::Executed {
    core.execute(&author(1), command).unwrap()
}

/// What the generator picks its targets from, read from the document.
pub struct World {
    pub people: Vec<Person>,
    pub projects: Vec<Node>,
    /// Every item, deleted and hidden ones included, with its parent.
    pub nodes: Vec<(Node, NodeId)>,
    pub workflows: Vec<Workflow>,
    pub fields: Vec<FieldDef>,
    /// Every saved view, deleted ones included: the workspace's first, then those of each
    /// project in turn.
    pub views: Vec<SavedView>,
    /// Every dependency the document lists, deleted ones included, project by project.
    pub dependencies: Vec<DependencyRow>,
}

pub fn world(core: &Core) -> World {
    let projects = projects(core, true);
    let mut nodes = Vec::new();
    let mut stack: Vec<NodeId> = projects.iter().map(|project| project.id).collect();
    while let Some(parent) = stack.pop() {
        for child in children(core, parent, true) {
            stack.push(child.id);
            nodes.push((child, parent));
        }
    }
    let workflows = match core
        .query(&Query::ListWorkflows {
            include_deleted: true,
        })
        .unwrap()
    {
        QueryResult::Workflows(found) => found,
        other => panic!("not workflows: {other:?}"),
    };
    let fields = match core
        .query(&Query::ListFields {
            project: None,
            include_deleted: true,
        })
        .unwrap()
    {
        QueryResult::Fields(found) => found,
        other => panic!("not fields: {other:?}"),
    };
    let mut views = Vec::new();
    for scope in std::iter::once(None).chain(projects.iter().map(|project| Some(project.id))) {
        match core
            .query(&Query::ListViews {
                scope,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Views(found) => views.extend(found.views),
            other => panic!("not views: {other:?}"),
        }
    }
    let mut dependencies = Vec::new();
    for project in &projects {
        match core
            .query(&Query::ListDependencies {
                project: project.id,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Dependencies(found) => dependencies.extend(found.dependencies),
            other => panic!("not dependencies: {other:?}"),
        }
    }
    World {
        people: people(core, true),
        projects,
        nodes,
        workflows,
        fields,
        views,
        dependencies,
    }
}

pub fn pick<T>(items: &[T], selector: u8) -> Option<&T> {
    if items.is_empty() {
        None
    } else {
        items.get(usize::from(selector) % items.len())
    }
}

impl World {
    /// Every node a command can be aimed at: projects and items.
    pub fn everything(&self) -> Vec<&Node> {
        self.projects
            .iter()
            .chain(self.nodes.iter().map(|(node, _)| node))
            .collect()
    }

    /// Whether the node or one of its ancestors is deleted.
    pub fn hidden(&self, id: NodeId) -> bool {
        let everything = self.everything();
        let mut at = Some(id);
        while let Some(current) = at {
            if everything
                .iter()
                .any(|node| node.id == current && !node.is_live())
            {
                return true;
            }
            at = self.parent_of(current);
        }
        false
    }

    pub fn parent_of(&self, id: NodeId) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|(node, _)| node.id == id)
            .map(|(_, parent)| *parent)
    }

    pub fn project_of(&self, id: NodeId) -> Option<&Node> {
        let mut current = id;
        while let Some(parent) = self.parent_of(current) {
            current = parent;
        }
        self.projects.iter().find(|project| project.id == current)
    }

    pub fn workflow(&self, project: Option<&Node>) -> Option<&Workflow> {
        let flow = project?.workflow?;
        self.workflows.iter().find(|workflow| workflow.id == flow)
    }

    pub fn live_workflows(&self) -> Vec<&Workflow> {
        self.workflows
            .iter()
            .filter(|workflow| workflow.is_live())
            .collect()
    }

    pub fn live_people(&self) -> Vec<&Person> {
        self.people
            .iter()
            .filter(|person| person.is_live())
            .collect()
    }

    pub fn live_fields(&self) -> Vec<&FieldDef> {
        self.fields.iter().filter(|field| field.is_live()).collect()
    }

    pub fn live_views(&self) -> Vec<&SavedView> {
        self.views.iter().filter(|view| view.is_live()).collect()
    }

    pub fn live_dependencies(&self) -> Vec<&DependencyRow> {
        self.dependencies
            .iter()
            .filter(|row| row.dependency.is_live())
            .collect()
    }

    /// The items a dependency can be aimed at: live, shown somewhere, in the project of `of`.
    pub fn dependency_ends(&self, of: NodeId) -> Vec<&Node> {
        let Some(project) = self.project_of(of).map(|project| project.id) else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .map(|(node, _)| node)
            .filter(|node| {
                node.is_live()
                    && !self.hidden(node.id)
                    && self.project_of(node.id).map(|other| other.id) == Some(project)
            })
            .collect()
    }
}

pub const VIEW_KINDS: [ViewKind; 4] = [
    ViewKind::List,
    ViewKind::Board,
    ViewKind::Gantt,
    ViewKind::Calendar,
];

fn view_filter(b: u8) -> Filter {
    match b % 3 {
        0 => Filter::default(),
        1 => Filter::Predicate(Predicate::Priority {
            priorities: vec![Priority::High],
        }),
        _ => Filter::Not(Box::new(Filter::Predicate(Predicate::Deleted {
            deleted: true,
        }))),
    }
}

fn view_sort(b: u8) -> Vec<SortSpec> {
    match b % 3 {
        0 => Vec::new(),
        1 => vec![SortSpec {
            key: SortKey::Title,
            direction: keel_core::Direction::Ascending,
        }],
        _ => vec![SortSpec {
            key: SortKey::DueDate,
            direction: keel_core::Direction::Descending,
        }],
    }
}

fn view_columns(b: u8) -> Vec<ColumnKey> {
    match b % 3 {
        0 => Vec::new(),
        1 => vec![ColumnKey::Title, ColumnKey::Status],
        _ => vec![ColumnKey::Key, ColumnKey::DueDate, ColumnKey::Assignees],
    }
}

fn view_grouping(b: u8) -> Option<GroupKey> {
    match b % 3 {
        0 => None,
        1 => Some(GroupKey::Status),
        _ => Some(GroupKey::Priority),
    }
}

/// A project key prefix that has not been used: letters only, derived from `n`.
pub fn key(n: u32) -> String {
    let mut letters = String::from("K");
    let mut rest = n;
    loop {
        letters.push(char::from(b'A' + u8::try_from(rest % 26).unwrap()));
        rest /= 26;
        if rest == 0 {
            return letters;
        }
    }
}

pub fn date(b: u8, c: u8) -> LocalDate {
    LocalDate::new(2026, 1 + b % 12, 1 + c % 28).unwrap()
}

pub fn value_for(world: &World, field: &FieldDef, b: u8, c: u8, n: u32) -> Value {
    match field.field_type {
        FieldType::Text => json!(format!("v{n}")),
        FieldType::Number => json!(f64::from(c)),
        FieldType::Date => json!(date(b, c).to_string()),
        FieldType::SingleSelect => match pick(&field.live_options(), c) {
            Some(option) => json!(option.id.to_string()),
            None => Value::Null,
        },
        FieldType::MultiSelect => {
            let options = field.live_options();
            let first = pick(&options, c).map(|option| option.id.to_string());
            let second = pick(&options, c.wrapping_add(1)).map(|option| option.id.to_string());
            let mut chosen: Vec<String> = first.into_iter().chain(second).collect();
            chosen.dedup();
            json!(chosen)
        }
        FieldType::Person => match pick(&world.live_people(), c) {
            Some(person) => json!(person.id.to_string()),
            None => Value::Null,
        },
        FieldType::Checkbox => json!(c.is_multiple_of(2)),
        FieldType::Url => json!(format!("https://example.com/{n}")),
    }
}

pub const FIELD_TYPES: [FieldType; 8] = [
    FieldType::Text,
    FieldType::Number,
    FieldType::Date,
    FieldType::SingleSelect,
    FieldType::MultiSelect,
    FieldType::Person,
    FieldType::Checkbox,
    FieldType::Url,
];

pub const CATEGORIES: [StatusCategory; 3] = [
    StatusCategory::Todo,
    StatusCategory::InProgress,
    StatusCategory::Done,
];

/// The kind of command a selector byte stands for: the dependency commands have the bytes 48 and
/// 49, the attachment commands 50 and 51, and every other byte stands for what it always has (its
/// remainder of 48), so that the inputs the tests pin keep building the commands they were found
/// with.
fn kind_of(byte: u8) -> u8 {
    if matches!(byte, 48..=51) {
        byte
    } else {
        byte % 48
    }
}

/// A command built from four selector bytes and the document as it is; `None` when there is
/// nothing for it to be aimed at. Many commands are refused (a move into the item's own
/// subtree, a rename of a deleted item): the property holds for those too, since they must
/// leave the index as it was.
#[allow(clippy::cognitive_complexity)]
pub fn command(world: &World, counter: &mut u32, op: [u8; 4]) -> Option<Command> {
    *counter += 1;
    let n = *counter;
    let [kind, b, c, d] = op;
    let everything = world.everything();
    let items: Vec<&Node> = world.nodes.iter().map(|(node, _)| node).collect();
    let live_workflows = world.live_workflows();
    Some(match kind_of(kind) {
        0 => Command::CreatePerson {
            kind: if b % 2 == 0 {
                PersonKind::Human
            } else {
                PersonKind::Agent
            },
            display_name: format!("Person {n}"),
            email: (c % 2 == 0).then(|| format!("p{n}@example.com")),
        },
        1 => Command::UpdatePerson {
            id: pick(&world.people, b)?.id,
            display_name: format!("Renamed {n}"),
            email: (c % 2 == 0).then(|| format!("r{n}@example.com")),
        },
        2 => Command::DeletePerson {
            id: pick(&world.live_people(), b)?.id,
        },
        3 => Command::RestorePerson {
            id: pick(
                &world
                    .people
                    .iter()
                    .filter(|person| !person.is_live())
                    .collect::<Vec<_>>(),
                b,
            )?
            .id,
        },
        4 => Command::CreateProject {
            name: format!("Project {n}"),
            key_prefix: key(n),
            workflow: if c % 2 == 0 {
                pick(&live_workflows, b).map(|workflow| workflow.id)
            } else {
                None
            },
        },
        5 => Command::RenameProject {
            id: pick(&world.projects, b)?.id,
            name: format!("Project renamed {n}"),
        },
        6 => Command::DeleteProject {
            id: pick(&world.projects, b)?.id,
        },
        7 => Command::RestoreProject {
            id: pick(&world.projects, b)?.id,
        },
        8 => {
            let parent = pick(&everything, b)?;
            let siblings: Vec<&Node> = world
                .nodes
                .iter()
                .filter(|(_, up)| *up == parent.id)
                .map(|(node, _)| node)
                .collect();
            let kind = match parent.kind {
                NodeKind::Project if c % 2 == 0 => NodeKind::Epic,
                NodeKind::Project | NodeKind::Epic => NodeKind::Task,
                NodeKind::Task | NodeKind::Subtask => NodeKind::Subtask,
            };
            let flow = world.workflow(world.project_of(parent.id));
            Command::CreateItem {
                kind,
                parent: parent.id,
                title: format!("Item {n}"),
                place: if d % 3 == 0 {
                    pick(&siblings, d).map_or(Place::Last, |node| Place::After(node.id))
                } else if d % 6 == 1 {
                    Place::First
                } else {
                    Place::Last
                },
                status: if d % 4 == 1 {
                    flow.and_then(|flow| pick(&flow.live_statuses(), c).map(|s| s.id))
                } else {
                    None
                },
                assignees: if c % 3 == 0 {
                    pick(&world.live_people(), d)
                        .map(|person| person.id)
                        .into_iter()
                        .collect()
                } else {
                    BTreeSet::new()
                },
                start_date: (d % 5 == 0).then(|| date(b, c)),
                due_date: None,
                priority: (c % 2 == 1).then_some(Priority::High),
                fields: BTreeMap::new(),
            }
        }
        9 => Command::UpdateItem {
            id: pick(&items, b)?.id,
            title: (c % 3 != 0).then(|| format!("Retitled {n}")),
            start_date: match c % 3 {
                0 => Patch::Set(date(b, d)),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
            due_date: if d % 2 == 0 {
                Patch::Set(LocalDate::new(2027, 1 + b % 12, 1 + c % 28).unwrap())
            } else {
                Patch::Keep
            },
            priority: match d % 3 {
                0 => Patch::Set(Priority::Urgent),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
        },
        10 => Command::SetDescription {
            id: pick(&items, b)?.id,
            // Now and then a text long enough for the library to store the commit as several
            // changes.
            text: if d % 16 == 0 {
                format!("description {n} {}", "long words ".repeat(600))
            } else {
                format!("description {n} with words{c}")
            },
        },
        11 => {
            let item = pick(&items, b)?;
            let flow = world.workflow(world.project_of(item.id));
            let status = match flow {
                Some(flow) if c % 5 != 0 => pick(&flow.live_statuses(), c)?.id,
                _ => pick(&pick(&live_workflows, c)?.live_statuses(), d)?.id,
            };
            Command::SetStatus {
                id: item.id,
                status,
            }
        }
        12 => Command::SetAssignees {
            id: pick(&items, b)?.id,
            persons: world
                .live_people()
                .into_iter()
                .enumerate()
                .filter(|(at, _)| (usize::from(c) + at) % 2 == 0)
                .map(|(_, person)| person.id)
                .collect(),
        },
        13 => {
            let item = pick(&items, b)?;
            // Mostly within the item's own project, which is where a move can succeed.
            let project = world.project_of(item.id).map(|project| project.id);
            let candidates: Vec<&Node> = everything
                .iter()
                .copied()
                .filter(|node| d % 5 == 4 || world.project_of(node.id).map(|p| p.id) == project)
                .collect();
            let target = *pick(&candidates, c)?;
            let siblings: Vec<&Node> = world
                .nodes
                .iter()
                .filter(|(_, up)| *up == target.id)
                .map(|(node, _)| node)
                .collect();
            Command::MoveItem {
                id: item.id,
                new_parent: target.id,
                place: if d % 2 == 0 {
                    pick(&siblings, d).map_or(Place::Last, |node| Place::After(node.id))
                } else if d % 4 == 1 {
                    Place::First
                } else {
                    Place::Last
                },
            }
        }
        14 => {
            let item = pick(&items, b)?;
            let mates: Vec<&Node> = items
                .iter()
                .copied()
                .filter(|other| other.id != item.id)
                .collect();
            Command::ReorderItem {
                id: item.id,
                between: match c % 3 {
                    0 => (None, None),
                    1 => (pick(&mates, d).map(|node| node.id), None),
                    _ => (None, pick(&mates, d).map(|node| node.id)),
                },
            }
        }
        15 => Command::DeleteItem {
            id: pick(&items, b)?.id,
        },
        16 => Command::RestoreItem {
            id: pick(&items, b)?.id,
        },
        17 => Command::CreateWorkflow {
            name: format!("Workflow {n}"),
            statuses: (0..3 + usize::from(b % 3))
                .map(|at| keel_core::NewStatus {
                    name: format!("Status {n}.{at}"),
                    category: match (at, c % 2) {
                        (0, _) | (1, 1) => StatusCategory::Todo,
                        (1, _) => StatusCategory::InProgress,
                        (2, _) => StatusCategory::Done,
                        _ => CATEGORIES[usize::from(d) % 3],
                    },
                    color: "gray".to_owned(),
                })
                .collect(),
        },
        18 => Command::RenameWorkflow {
            id: pick(&live_workflows, b)?.id,
            name: format!("Workflow renamed {n}"),
        },
        19 => Command::AddStatus {
            workflow: pick(&live_workflows, b)?.id,
            name: format!("Added {n}"),
            category: CATEGORIES[usize::from(c) % 3],
            color: "blue".to_owned(),
            after: None,
        },
        20 => {
            let flow = pick(&live_workflows, b)?;
            Command::RenameStatus {
                status: pick(&flow.live_statuses(), c)?.id,
                name: format!("Status renamed {n}"),
            }
        }
        21 => {
            let flow = pick(&live_workflows, b)?;
            let statuses = flow.live_statuses();
            Command::ReorderStatus {
                status: pick(&statuses, c)?.id,
                between: (None, pick(&statuses, d).map(|status| status.id)),
            }
        }
        22 => {
            let flow = pick(&live_workflows, b)?;
            Command::SetStatusCategory {
                status: pick(&flow.live_statuses(), c)?.id,
                category: CATEGORIES[usize::from(d) % 3],
            }
        }
        23 => {
            let flow = pick(&live_workflows, b)?;
            let statuses = flow.live_statuses();
            Command::SetTransitions {
                workflow: flow.id,
                transitions: (c % 2 == 0).then(|| {
                    statuses
                        .iter()
                        .zip(statuses.iter().skip(1))
                        .map(|(from, to)| (from.id, to.id))
                        .collect()
                }),
            }
        }
        24 => {
            let flow = pick(&live_workflows, b)?;
            let statuses = flow.live_statuses();
            let status = pick(&statuses, c)?;
            let to = statuses
                .iter()
                .filter(|other| other.id != status.id)
                .nth(usize::from(d) % statuses.len().max(1))
                .or_else(|| statuses.iter().find(|other| other.id != status.id))?;
            Command::DeleteStatus {
                status: status.id,
                move_items_to: to.id,
            }
        }
        25 => {
            let project = pick(&world.projects, b)?;
            let old = world.workflow(Some(project))?;
            let others: Vec<&Workflow> = live_workflows
                .iter()
                .copied()
                .filter(|flow| flow.id != old.id)
                .collect();
            let new = *pick(&others, c)?;
            let targets = new.live_statuses();
            Command::SetProjectWorkflow {
                project: project.id,
                workflow: new.id,
                mapping: old
                    .statuses
                    .iter()
                    .enumerate()
                    .map(|(at, status)| {
                        (status.id, targets[(usize::from(d) + at) % targets.len()].id)
                    })
                    .collect(),
            }
        }
        26 => {
            let field_type = FIELD_TYPES[usize::from(b) % 8];
            Command::CreateField {
                name: format!("Field {n}"),
                field_type,
                options: if field_type.has_options() {
                    vec!["Red".to_owned(), "Green".to_owned()]
                } else {
                    Vec::new()
                },
            }
        }
        27 => Command::RenameField {
            field: pick(&world.live_fields(), b)?.id,
            name: format!("Field renamed {n}"),
        },
        28 => Command::SetFieldRequired {
            field: pick(&world.live_fields(), b)?.id,
            required: c % 2 == 0,
        },
        29 => Command::AddFieldOption {
            field: pick(&world.live_fields(), b)?.id,
            name: format!("Option {n}"),
            after: None,
        },
        30 => {
            let field = *pick(&world.live_fields(), b)?;
            Command::RenameFieldOption {
                field: field.id,
                option: pick(&field.live_options(), c)?.id,
                name: format!("Option renamed {n}"),
            }
        }
        31 => {
            let field = *pick(&world.live_fields(), b)?;
            let options = field.live_options();
            Command::ReorderFieldOption {
                field: field.id,
                option: pick(&options, c)?.id,
                between: (None, pick(&options, d).map(|option| option.id)),
            }
        }
        32 => {
            let field = *pick(&world.live_fields(), b)?;
            Command::DeleteFieldOption {
                field: field.id,
                option: pick(&field.live_options(), c)?.id,
            }
        }
        33 => Command::ChangeFieldType {
            field: pick(&world.live_fields(), b)?.id,
            new_type: FIELD_TYPES[usize::from(c) % 8],
        },
        34 => Command::DeleteField {
            field: pick(&world.live_fields(), b)?.id,
        },
        35 => Command::RestoreField {
            field: pick(
                &world
                    .fields
                    .iter()
                    .filter(|field| !field.is_live())
                    .collect::<Vec<_>>(),
                b,
            )?
            .id,
        },
        36 => Command::EnableFieldForProject {
            field: pick(&world.live_fields(), b)?.id,
            project: pick(&world.projects, c)?.id,
        },
        37 => Command::DisableFieldForProject {
            field: pick(&world.live_fields(), b)?.id,
            project: pick(&world.projects, c)?.id,
        },
        38 => {
            let item = pick(&items, b)?;
            let field = *pick(&world.live_fields(), c)?;
            Command::SetFieldValue {
                item: item.id,
                field: field.id,
                value: (d % 5 != 0).then(|| value_for(world, field, c, d, n)),
            }
        }
        39 if d % 2 == 1 => {
            // Items created under one item, then that item deleted, and then restored or
            // another item restored: what the batch makes of nodes it created itself. The
            // parent is an item (the other branches create under projects), so that the delete
            // is of the node the items were created under.
            let at = world.projects.len() + usize::from(b) % items.len().max(1);
            let first = command(world, counter, [8, u8::try_from(at).ok()?, c, d])?;
            let Command::CreateItem { parent, .. } = &first else {
                return None;
            };
            let target = *parent;
            if world.projects.iter().any(|project| project.id == target) {
                return None;
            }
            let mut second = first.clone();
            if let Command::CreateItem { title, .. } = &mut second {
                title.push_str(" (second)");
            }
            let mut inner = vec![first, second, Command::DeleteItem { id: target }];
            match c % 3 {
                0 => {}
                1 => inner.push(Command::RestoreItem { id: target }),
                _ => inner.push(Command::RestoreItem {
                    id: pick(&items, b)?.id,
                }),
            }
            Command::Batch { commands: inner }
        }
        39 => {
            let mut inner = Vec::new();
            if d % 16 == 0 {
                // Now and then a batch large enough for the library to store the commit as
                // several changes.
                for at in 0..80 {
                    inner.extend(command(world, counter, [8, b, c, d.wrapping_add(at)]));
                }
            }
            for sub in [[b, c, d, kind], [d, kind, b, c]] {
                let sub = [
                    if kind_of(sub[0]) == 39 { 40 } else { sub[0] },
                    sub[1],
                    sub[2],
                    sub[3],
                ];
                inner.extend(command(world, counter, sub));
            }
            if inner.is_empty() {
                return None;
            }
            Command::Batch { commands: inner }
        }
        41 => Command::CreateView {
            name: format!("View {n}"),
            kind: VIEW_KINDS[usize::from(b) % 4],
            scope: match pick(&world.projects, d) {
                Some(project) if c % 3 == 0 => ViewScope::Project {
                    project: project.id,
                },
                _ => ViewScope::Workspace,
            },
            filter: view_filter(c),
            sort: view_sort(d),
            group_by: view_grouping(b),
            columns: view_columns(c),
        },
        42 => Command::RenameView {
            id: pick(&world.views, b)?.id,
            name: format!("View renamed {n}"),
        },
        43 => Command::UpdateView {
            id: pick(&world.views, b)?.id,
            filter: match c % 3 {
                0 => Patch::Set(view_filter(d)),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
            sort: match d % 3 {
                0 => Patch::Set(view_sort(c)),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
            group_by: match c.wrapping_add(d) % 3 {
                0 => Patch::Set(view_grouping(d.wrapping_add(1)).unwrap_or(GroupKey::Kind)),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
            columns: match b.wrapping_add(d) % 3 {
                0 => Patch::Set(view_columns(c.wrapping_add(1))),
                1 => Patch::Clear,
                _ => Patch::Keep,
            },
        },
        44 => {
            let view = pick(&world.live_views(), b).copied()?;
            // The other live views of the view's scope, in list order.
            let mates: Vec<&SavedView> = world
                .live_views()
                .into_iter()
                .filter(|other| other.id != view.id && other.scope == view.scope)
                .collect();
            Command::ReorderView {
                id: view.id,
                between: match c % 3 {
                    0 => (None, pick(&mates, d).map(|other| other.id)),
                    1 => (pick(&mates, d).map(|other| other.id), None),
                    _ => (
                        pick(&mates, c).map(|other| other.id),
                        pick(&mates, d).map(|other| other.id),
                    ),
                },
            }
        }
        45 => Command::DeleteView {
            id: pick(&world.views, b)?.id,
        },
        46 => {
            // The view `b` picks among all of them when that one is deleted (the one a
            // `DeleteView` with the same selector just deleted), else one of the deleted ones.
            let deleted: Vec<&SavedView> =
                world.views.iter().filter(|view| !view.is_live()).collect();
            Command::RestoreView {
                id: pick(&world.views, b)
                    .filter(|view| !view.is_live())
                    .or_else(|| pick(&deleted, b).copied())?
                    .id,
            }
        }
        47 => Command::SetProjectKeyPrefix {
            project: pick(&world.projects, b)?.id,
            key_prefix: key(n),
        },
        48 => {
            // Two items of one project: the first is picked among all the live items shown
            // somewhere, the second among those of its project (it may be the first, which the
            // core refuses). Selectors that name the same places again give the same pair, so
            // that replicas that draw small selectors add one pair twice. The pair that closes a
            // cycle is aimed by `collide::command_for`, which takes both ends from one list.
            let live: Vec<&Node> = items
                .iter()
                .copied()
                .filter(|node| node.is_live() && !world.hidden(node.id))
                .collect();
            let from = pick(&live, b)?;
            let mates = world.dependency_ends(from.id);
            Command::AddDependency {
                from: from.id,
                to: pick(&mates, c)?.id,
            }
        }
        49 => {
            // A live dependency of the document, and now and then a pair that has none.
            let live = world.live_dependencies();
            match pick(&live, b) {
                Some(row) if d % 4 != 0 => Command::RemoveDependency {
                    from: row.dependency.from,
                    to: row.dependency.to,
                },
                _ => Command::RemoveDependency {
                    from: pick(&items, b)?.id,
                    to: pick(&items, c)?.id,
                },
            }
        }
        50 => {
            // A shown project or item and a content of the pool, so that replicas that draw the
            // same selectors attach one content to one node.
            let shown: Vec<&Node> = everything
                .iter()
                .copied()
                .filter(|node| node.is_live() && !world.hidden(node.id))
                .collect();
            Command::AddAttachment {
                node: pick(&shown, b)?.id,
                sha256: pooled(c),
                file_name: format!("file {n}.txt"),
                media_type: "text/plain".to_owned(),
            }
        }
        51 => {
            // An attachment a shown node holds, and now and then content some node may not.
            let holding: Vec<&Node> = everything
                .iter()
                .copied()
                .filter(|node| {
                    node.is_live() && !world.hidden(node.id) && !node.attachments.is_empty()
                })
                .collect();
            match pick(&holding, b) {
                Some(node) if d % 4 != 0 => Command::RemoveAttachment {
                    node: node.id,
                    sha256: pick(&node.attachments, c)?.sha256.clone(),
                },
                _ => Command::RemoveAttachment {
                    node: pick(&everything, b)?.id,
                    sha256: pooled(c),
                },
            }
        }
        _ => Command::RenameWorkspace {
            name: format!("Workspace {n}"),
        },
    })
}

/// The SHA-256 of the contents `seed` puts in the attachment store: `pool 0` to `pool 2`.
pub const POOL: [&str; 3] = [
    "dcc81bf5a244afe01a19e7fc63df3dd1d33a6176e7cbc7f224f948ae139f87cb",
    "9203b76bcab0fb7e2a22111dc1da8a2aab70625b0d29a3b8f088b397c674e252",
    "ec048f7f7c6946c28d35ac420ddab0993239dbc06df3489c17f790c53881bee0",
];

/// The content of the pool a selector byte stands for.
pub fn pooled(selector: u8) -> Sha256Hex {
    pick(&POOL, selector)
        .expect("the pool is not empty")
        .parse()
        .expect("a digest")
}

fn store_pool(core: &mut Core) {
    let files = TempDir::new();
    for (at, digest) in POOL.iter().enumerate() {
        let path = files.path(&format!("pool-{at}.txt"));
        std::fs::write(&path, format!("pool {at}")).unwrap();
        assert_eq!(core.store_blob(&path).unwrap().sha256.as_str(), *digest);
    }
}

/// The setup every sequence starts from: a project with an epic, tasks and a subtask, a
/// second person, a select field enabled for the project with a value set, and the contents of
/// [`POOL`] in the attachment store.
pub fn seed(core: &mut Core) -> NodeId {
    store_pool(core);
    run(core, create_project("Alpha", "ALPHA"));
    let alpha = project_id(core, "ALPHA");
    run(core, create_person(PersonKind::Human, "Bob"));
    let epic = make(core, NodeKind::Epic, alpha, "Epic");
    let task = make(core, NodeKind::Task, epic, "Task");
    make(core, NodeKind::Subtask, task, "Subtask");
    make(core, NodeKind::Task, alpha, "Loose task");
    let done = run(
        core,
        Command::CreateField {
            name: "Pick".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["A".to_owned(), "B".to_owned()],
        },
    );
    let Some(ChangedEntity::Field(field)) = done.created.first().copied() else {
        panic!("no field created");
    };
    run(
        core,
        Command::EnableFieldForProject {
            field,
            project: alpha,
        },
    );
    let held = world(core);
    let option = held
        .fields
        .iter()
        .find(|def| def.id == field)
        .and_then(|def| def.live_options().first().map(|option| option.id))
        .expect("the field has live options");
    run(
        core,
        Command::SetFieldValue {
            item: task,
            field,
            value: Some(json!(option.to_string())),
        },
    );
    alpha
}

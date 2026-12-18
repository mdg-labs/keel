//! Turning the texts people and agents use into the entities and IDs that commands and queries
//! take: a project by its key prefix or name, an item by its key, a status by its name, and so on.
//! One place, so that the CLI and the MCP server hold no rule of their own.
//!
//! Every function only reads, through [`Core::query`], so each works on a read-only workspace.
//! Each read is its own query: a command that runs between two of them is seen by the second
//! only.
//!
//! The rules are the same for every kind:
//!
//! * A text that is the ID of a candidate resolves to it. Otherwise the forms the kind is known
//!   by (a project's key prefix and name, a person's display name and email) are compared with
//!   the text, both trimmed and ignoring case (Unicode lower-casing), and every candidate one of
//!   whose forms matches counts once.
//! * Only live entities are candidates, unless the caller passes `include_deleted`, which makes
//!   the deleted ones candidates next to the live ones.
//! * A blank text and a text no candidate matches are [`ValidationError::NoMatch`]. A text more
//!   than one candidate matches is [`ValidationError::Ambiguous`]: none is picked. Both list
//!   the candidates (at most [`MAX_CANDIDATES`](crate::MAX_CANDIDATES), with their number); an
//!   item has no list to give.
//!
//! An item is read as [`Query::ItemByKey`] reads a key, so the rule of that query for an alias
//! two items hold applies.

use std::collections::BTreeMap;

use keel_domain::{
    FieldDef, FieldId, FieldOption, FieldType, Node, NodeId, Person, SavedView, Status, Workflow,
};
use serde_json::{Map, Value};

use crate::core::Core;
use crate::error::{
    Candidate, Candidates, KeelError, MAX_CANDIDATES, ResolveKind, ValidationError,
};
use crate::query::{ItemDetail, Query, QueryResult};

/// One entity a text can name: what is returned for it, its ID, how it is listed among
/// candidates, and the forms (already folded) a text can match.
struct Entry<T> {
    value: T,
    id: String,
    label: String,
    forms: Vec<String>,
}

impl<T> Entry<T> {
    fn new<'a>(
        value: T,
        id: &impl ToString,
        label: String,
        forms: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        Self {
            value,
            id: id.to_string(),
            label,
            forms: forms.into_iter().map(fold).collect(),
        }
    }
}

fn fold(text: &str) -> String {
    text.trim().to_lowercase()
}

fn candidates<T>(entries: &[&Entry<T>]) -> Candidates {
    Candidates {
        shown: entries
            .iter()
            .take(MAX_CANDIDATES)
            .map(|entry| Candidate {
                id: entry.id.clone(),
                name: entry.label.clone(),
            })
            .collect(),
        total: entries.len(),
    }
}

fn no_match<T>(kind: ResolveKind, text: &str, pool: &[Entry<T>]) -> KeelError {
    ValidationError::NoMatch {
        kind,
        text: text.trim().to_owned(),
        candidates: candidates(&pool.iter().collect::<Vec<_>>()),
    }
    .into()
}

/// The entity `text` names among `pool`: the one whose ID it is, else the only one a form of
/// which it matches.
fn pick<T>(kind: ResolveKind, text: &str, mut pool: Vec<Entry<T>>) -> Result<T, KeelError> {
    let wanted = fold(text);
    if wanted.is_empty() {
        return Err(no_match(kind, text, &pool));
    }
    if let Some(at) = pool.iter().position(|entry| entry.id == wanted) {
        return Ok(pool.swap_remove(at).value);
    }
    let matching: Vec<usize> = pool
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.forms.contains(&wanted))
        .map(|(at, _)| at)
        .collect();
    match matching[..] {
        [] => Err(no_match(kind, text, &pool)),
        [at] => Ok(pool.swap_remove(at).value),
        _ => Err(ValidationError::Ambiguous {
            kind,
            text: text.trim().to_owned(),
            candidates: candidates(&matching.iter().map(|at| &pool[*at]).collect::<Vec<_>>()),
        }
        .into()),
    }
}

fn unexpected(answer: &QueryResult) -> KeelError {
    KeelError::Storage(format!("unexpected answer to a query: {answer:?}"))
}

fn projects(core: &Core, include_deleted: bool) -> Result<Vec<Node>, KeelError> {
    match core.query(&Query::ListProjects { include_deleted })? {
        QueryResult::Projects(projects) => Ok(projects),
        other => Err(unexpected(&other)),
    }
}

fn workflows(core: &Core) -> Result<Vec<Workflow>, KeelError> {
    match core.query(&Query::ListWorkflows {
        include_deleted: true,
    })? {
        QueryResult::Workflows(workflows) => Ok(workflows),
        other => Err(unexpected(&other)),
    }
}

fn people(core: &Core, include_deleted: bool) -> Result<Vec<Person>, KeelError> {
    match core.query(&Query::ListPeople { include_deleted })? {
        QueryResult::People(people) => Ok(people),
        other => Err(unexpected(&other)),
    }
}

fn fields(core: &Core, project: NodeId, include_deleted: bool) -> Result<Vec<FieldDef>, KeelError> {
    match core.query(&Query::ListFields {
        project: Some(project),
        include_deleted,
    })? {
        QueryResult::Fields(fields) => Ok(fields),
        other => Err(unexpected(&other)),
    }
}

/// Resolves a project by its ID, key prefix or name.
///
/// # Errors
///
/// [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`] (a prefix two live projects
/// hold after a merge, or a project whose name is another's prefix), or the error of the read.
pub fn resolve_project(core: &Core, text: &str, include_deleted: bool) -> Result<Node, KeelError> {
    let pool = projects(core, include_deleted)?
        .into_iter()
        .map(|project| {
            let key = project.key.to_string();
            let title = project.title.clone();
            Entry::new(
                project.clone(),
                &project.id,
                format!("{} ({key})", project.title),
                [key.as_str(), title.as_str()],
            )
        })
        .collect();
    pick(ResolveKind::Project, text, pool)
}

/// Resolves an item by its ID or its key, an earlier key included, as [`Query::ItemByKey`]
/// reads a key. A project is never an item. The text is trimmed.
///
/// # Errors
///
/// [`ValidationError::NoMatch`] (with no candidates) when no item has the ID or the key, or the
/// error of the read.
pub fn resolve_item(
    core: &Core,
    text: &str,
    include_deleted: bool,
) -> Result<ItemDetail, KeelError> {
    let wanted = text.trim();
    if let Ok(id) = wanted.to_ascii_lowercase().parse::<NodeId>()
        && let QueryResult::Item(Some(detail)) = core.query(&Query::GetItem {
            id,
            include_deleted,
        })?
    {
        return Ok(*detail);
    }
    match core.query(&Query::ItemByKey {
        key: wanted.to_owned(),
        include_deleted,
    })? {
        QueryResult::Item(Some(detail)) => Ok(*detail),
        QueryResult::Item(None) => Err(ValidationError::NoMatch {
            kind: ResolveKind::Item,
            text: wanted.to_owned(),
            candidates: Candidates {
                shown: Vec::new(),
                total: 0,
            },
        }
        .into()),
        other => Err(unexpected(&other)),
    }
}

/// Resolves a status by its ID or name among the statuses of the workflow `project` follows.
/// The statuses of another workflow are not candidates, so a name that only another project's
/// workflow has is [`ValidationError::NoMatch`] listing this project's statuses.
///
/// # Errors
///
/// [`KeelError::NotFound`] for a project that does not exist, [`ValidationError::
/// ProjectWithoutWorkflow`] or [`ValidationError::UnknownWorkflow`] when its workflow is not
/// there, [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`] (two statuses with one
/// name, after a merge), or the error of the read.
pub fn resolve_status(
    core: &Core,
    project: NodeId,
    text: &str,
    include_deleted: bool,
) -> Result<Status, KeelError> {
    let QueryResult::Project(found) = core.query(&Query::GetProject { id: project })? else {
        return Err(KeelError::Storage(
            "unexpected answer to a query".to_owned(),
        ));
    };
    let node = found.ok_or_else(|| KeelError::NotFound {
        entity: "project",
        id: project.to_string(),
    })?;
    let workflow_id = node
        .workflow
        .ok_or(ValidationError::ProjectWithoutWorkflow(project))?;
    let workflow = workflows(core)?
        .into_iter()
        .find(|workflow| workflow.id == workflow_id)
        .ok_or(ValidationError::UnknownWorkflow(workflow_id))?;
    let mut statuses: Vec<Status> = workflow
        .statuses
        .into_iter()
        .filter(|status| include_deleted || status.is_live())
        .collect();
    statuses.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let pool = statuses
        .into_iter()
        .map(|status| {
            let name = status.name.clone();
            Entry::new(status.clone(), &status.id, name.clone(), [name.as_str()])
        })
        .collect();
    pick(ResolveKind::Status, text, pool)
}

/// Resolves a workflow by its ID or name.
///
/// # Errors
///
/// [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`], or the error of the read.
pub fn resolve_workflow(
    core: &Core,
    text: &str,
    include_deleted: bool,
) -> Result<Workflow, KeelError> {
    let pool = workflows(core)?
        .into_iter()
        .filter(|workflow| include_deleted || workflow.is_live())
        .map(|workflow| {
            let name = workflow.name.clone();
            Entry::new(
                workflow.clone(),
                &workflow.id,
                name.clone(),
                [name.as_str()],
            )
        })
        .collect();
    pick(ResolveKind::Workflow, text, pool)
}

/// Resolves a person by their ID, display name or email.
///
/// # Errors
///
/// [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`] (two people can share a
/// name), or the error of the read.
pub fn resolve_person(core: &Core, text: &str, include_deleted: bool) -> Result<Person, KeelError> {
    pick(
        ResolveKind::Person,
        text,
        person_pool(people(core, include_deleted)?),
    )
}

fn person_pool(people: Vec<Person>) -> Vec<Entry<Person>> {
    people
        .into_iter()
        .map(|person| {
            let label = person.email.as_ref().map_or_else(
                || person.display_name.clone(),
                |email| format!("{} <{email}>", person.display_name),
            );
            let name = person.display_name.clone();
            let email = person.email.clone();
            Entry::new(
                person.clone(),
                &person.id,
                label,
                std::iter::once(name.as_str()).chain(email.as_deref()),
            )
        })
        .collect()
}

/// Resolves a custom field by its ID or name among the fields enabled for `project`.
///
/// # Errors
///
/// [`KeelError::NotFound`] for a project that does not exist, [`ValidationError::NoMatch`]
/// (a field that exists but is not enabled for the project is not a candidate) or
/// [`ValidationError::Ambiguous`], or the error of the read.
pub fn resolve_field(
    core: &Core,
    project: NodeId,
    text: &str,
    include_deleted: bool,
) -> Result<FieldDef, KeelError> {
    pick(
        ResolveKind::Field,
        text,
        field_pool(fields(core, project, include_deleted)?),
    )
}

fn field_pool(fields: Vec<FieldDef>) -> Vec<Entry<FieldDef>> {
    fields
        .into_iter()
        .map(|field| {
            let name = field.name.clone();
            Entry::new(field.clone(), &field.id, name.clone(), [name.as_str()])
        })
        .collect()
}

/// Resolves an option of a select field by its ID or name among the options of `field`, the
/// definition the caller holds (from [`resolve_field`]); nothing is read from the workspace.
///
/// # Errors
///
/// [`ValidationError::FieldHasNoOptions`] for a field of a type without options,
/// [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`].
pub fn resolve_option(
    field: &FieldDef,
    text: &str,
    include_deleted: bool,
) -> Result<FieldOption, KeelError> {
    if !field.field_type.has_options() {
        return Err(ValidationError::FieldHasNoOptions(field.field_type).into());
    }
    let mut options: Vec<&FieldOption> = field
        .options
        .iter()
        .filter(|option| include_deleted || option.is_live())
        .collect();
    options.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let pool = options.into_iter().map(option_entry).collect();
    pick(ResolveKind::Option, text, pool)
}

fn option_entry(option: &FieldOption) -> Entry<FieldOption> {
    Entry::new(
        option.clone(),
        &option.id,
        option.name.clone(),
        [option.name.as_str()],
    )
}

/// Like [`pick`] among the live entries, except that a text which is the ID of an entry that is
/// not live resolves to it too. Names and other forms are matched against the live entries only.
///
/// A value an item holds already can name a person or an option that was deleted since, and a
/// command takes that unchanged value as no change; it is for the command to refuse a deleted
/// one that would be new.
fn pick_live_or_id<T>(
    kind: ResolveKind,
    text: &str,
    mut pool: Vec<(bool, Entry<T>)>,
) -> Result<T, KeelError> {
    let wanted = fold(text);
    if let Some(at) = pool
        .iter()
        .position(|(live, entry)| !live && entry.id == wanted)
    {
        return Ok(pool.swap_remove(at).1.value);
    }
    pick(
        kind,
        text,
        pool.into_iter()
            .filter(|(live, _)| *live)
            .map(|(_, entry)| entry)
            .collect(),
    )
}

/// Resolves a saved view by its ID or name among the views of one scope: the workspace's with
/// `scope` `None`, a project's with `Some(project)`, as [`Query::ListViews`] reads them.
///
/// # Errors
///
/// [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`] (two views can share a name),
/// or the error of the read.
pub fn resolve_view(
    core: &Core,
    scope: Option<NodeId>,
    text: &str,
    include_deleted: bool,
) -> Result<SavedView, KeelError> {
    let QueryResult::Views(list) = core.query(&Query::ListViews {
        scope,
        include_deleted,
    })?
    else {
        return Err(KeelError::Storage(
            "unexpected answer to a query".to_owned(),
        ));
    };
    let pool = list
        .views
        .into_iter()
        .map(|view| {
            let name = view.name.clone();
            Entry::new(view.clone(), &view.id, name.clone(), [name.as_str()])
        })
        .collect();
    pick(ResolveKind::View, text, pool)
}

/// Reads the custom values a client gives by name: a map from a field's name or ID to a JSON
/// value becomes the map [`Command::CreateItem`](crate::Command::CreateItem) takes as `fields`
/// and [`Command::SetFieldValue`](crate::Command::SetFieldValue) takes a value of. The fields are
/// those enabled for `project`, live ones only.
///
/// For a single select the option's name (or ID) becomes its ID, for a multi select every
/// element of the array does, and for a person field the person's name, email or ID becomes
/// their ID; a value of another shape, and every value of another type, is passed on as it is.
/// A name is looked up among live people and options only, but an ID is passed on whether the
/// person or option is deleted or not, so that an agent can write back a value it read, which
/// the command takes as no change when the item holds it already, and refuses when it is new.
/// Whether a value is valid stays the command's decision: this only turns names into IDs, so
/// two names of one option stay two entries for the command to refuse.
///
/// # Errors
///
/// [`KeelError::NotFound`] for a project that does not exist, [`ValidationError::NoMatch`] or
/// [`ValidationError::Ambiguous`] for a key or a name that is not one field, option or person,
/// [`ValidationError::RepeatedField`] when two keys name one field, or the error of the read.
pub fn resolve_field_values(
    core: &Core,
    project: NodeId,
    values: &Map<String, Value>,
) -> Result<BTreeMap<FieldId, Value>, KeelError> {
    let defs = fields(core, project, false)?;
    let mut resolved = BTreeMap::new();
    let mut named_by: BTreeMap<FieldId, &str> = BTreeMap::new();
    let mut people_pool: Option<Vec<Person>> = None;
    for (key, value) in values {
        let def = pick(ResolveKind::Field, key, field_pool(defs.clone()))?;
        if let Some(first) = named_by.insert(def.id, key) {
            return Err(ValidationError::RepeatedField {
                field: def.id,
                first: first.to_owned(),
                second: key.clone(),
            }
            .into());
        }
        let value = match def.field_type {
            FieldType::SingleSelect => match value {
                Value::String(name) => Value::String(option_id(&def, name)?),
                other => other.clone(),
            },
            FieldType::MultiSelect => match value {
                Value::Array(names) => Value::Array(
                    names
                        .iter()
                        .map(|name| match name {
                            Value::String(name) => option_id(&def, name).map(Value::String),
                            other => Ok(other.clone()),
                        })
                        .collect::<Result<_, _>>()?,
                ),
                other => other.clone(),
            },
            FieldType::Person => match value {
                Value::String(name) => {
                    let list = match people_pool.as_ref() {
                        Some(list) => list,
                        None => people_pool.insert(people(core, true)?),
                    };
                    let person = pick_live_or_id(
                        ResolveKind::Person,
                        name,
                        person_pool(list.clone())
                            .into_iter()
                            .zip(list.iter().map(Person::is_live))
                            .map(|(entry, live)| (live, entry))
                            .collect(),
                    )?;
                    Value::String(person.id.to_string())
                }
                other => other.clone(),
            },
            FieldType::Text
            | FieldType::Number
            | FieldType::Date
            | FieldType::Checkbox
            | FieldType::Url => value.clone(),
        };
        resolved.insert(def.id, value);
    }
    Ok(resolved)
}

/// The ID of the option `text` names among the live options of `field` by name, or among all of
/// them by ID.
fn option_id(field: &FieldDef, text: &str) -> Result<String, KeelError> {
    if !field.field_type.has_options() {
        return Err(ValidationError::FieldHasNoOptions(field.field_type).into());
    }
    let mut options: Vec<&FieldOption> = field.options.iter().collect();
    options.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let pool = options
        .into_iter()
        .map(|option| (option.is_live(), option_entry(option)))
        .collect();
    pick_live_or_id(ResolveKind::Option, text, pool).map(|option| option.id.to_string())
}

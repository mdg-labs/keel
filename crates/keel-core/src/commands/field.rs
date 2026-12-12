//! The field commands: custom field definitions, their options, which projects enable them, the
//! type of a field and the value an item holds for it (ARCHITECTURE.md section 4). The domain
//! rules of `keel-domain::fields` decide what is valid; every edit here builds the definition it
//! would leave and checks the rules before it plans a write, so a refused edit writes nothing.
//!
//! # What changes nothing, and what is refused
//!
//! Setting what the document holds writes nothing and leaves the audit fields alone: the same
//! name, required flag, option name or rank gap, the same type, enabling a field the project
//! already has, disabling one it does not have, setting the value an item holds and clearing a
//! value it does not hold. An edit that changes something touches the audit fields of the field
//! (an option edit touches its field's) or of the project or item it rewrites.
//!
//! A field or option that is deleted cannot be edited, renamed, reordered, enabled or disabled
//! ([`ValidationError::EntityDeleted`]); deleting what is deleted is
//! [`ValidationError::AlreadyDeleted`] and restoring what is not deleted
//! [`ValidationError::NotDeleted`]. Field names are stored trimmed and unique among live fields,
//! ignoring case; restoring a field is refused while another live field has its name.
//!
//! # Deleting a field
//!
//! `DeleteField` writes the tombstone and nothing else. The projects keep the field in their
//! enabled fields and the items keep their values, so `RestoreField` brings back exactly what
//! was there. `GetProject` and `GetItem` return those stored rows, so `GetProject.enabled_fields`
//! still lists a deleted field and an item's stored values still carry its value. What leaves a
//! deleted field out is `Query::ListFields` (with a project, only the live enabled fields unless
//! `include_deleted`), which is how a client lists the fields of a project; on the write side the
//! value of a deleted field cannot be set or cleared, and `CreateItem` does not require it.
//!
//! # Options
//!
//! Options belong to the definition and are never removed: deleting one is a tombstone, and the
//! options of a field stay on it when its type changes to one without options, which is what
//! lets the conversions between text and select use their names and a later change back to a
//! select show them again. Adding an option to a field whose type has none is refused.
//!
//! # Changing a field's type
//!
//! `ChangeFieldType` rewrites, in the one plan, every item that holds a value written as the old
//! type for the field: live ones, deleted ones, ones hidden under a deleted ancestor and ones of
//! deleted projects, whether or not the field is still enabled for the project, so restoring an
//! item or a project does not bring back a value written as the old type. A well-formed value is
//! converted by
//! [`convert_value`] and a value the table has no counterpart for is cleared, reported as a
//! [`DroppedValue`]. A value tagged as the old type that is not well-formed is cleared as
//! `NotOfSourceType`. A value tagged as any other type (a leftover of a concurrent type change)
//! is not of the old type and is left as it is. It is never converted, but what it reads as
//! follows the field: invalid while the field's type differs from its tag, and a valid value
//! again if the field later takes that type (ARCHITECTURE.md section 4.1). Every
//! rewritten item has its audit fields touched. The options and the required flag of the field
//! stay as they are. The command reads the node list once, however many items it rewrites, and
//! every rewritten item is one step of the one commit.
//!
//! # Clearing a value
//!
//! The store does not remove a value an item lists no longer, so a cleared value is written as
//! JSON `null`, which reads as no value.

use std::collections::BTreeMap;

use keel_domain::{
    Audit, Conversion, FieldDef, FieldError, FieldId, FieldLookup, FieldOption, FieldRead,
    FieldType, FieldValue, IdSourceExt, Node, NodeId, NodeLookup, OptionId, PersonId, Rank,
    Tombstone, Write, check_name, check_required, convert_value, read_value, validate,
};

use super::item::{changed, editable, project_of};
use super::workflow::items_by_project;
use super::{Command, Draft, Env, Inverse, Step};
use crate::error::{KeelError, ValidationError};
use crate::event::DroppedValue;

fn invalid(err: impl Into<ValidationError>) -> KeelError {
    KeelError::Validation(err.into())
}

fn not_found(entity: &'static str, id: &impl ToString) -> KeelError {
    KeelError::NotFound {
        entity,
        id: id.to_string(),
    }
}

/// `field` with its options in display order, the order the document reads them in.
fn sorted(mut field: FieldDef) -> FieldDef {
    field
        .options
        .sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    field
}

fn put(draft: &mut Draft, field: FieldDef, steps: &mut Vec<Step>) {
    let field = sorted(field);
    draft.set_field(field.clone());
    steps.push(Step::PutField(field));
}

/// The field with this ID, live or deleted.
fn existing(draft: &Draft, id: FieldId) -> Result<FieldDef, KeelError> {
    draft.field(id)?.ok_or_else(|| not_found("field", &id))
}

/// The live field with this ID.
fn editable_field(draft: &Draft, id: FieldId) -> Result<FieldDef, KeelError> {
    let field = existing(draft, id)?;
    if field.is_live() {
        Ok(field)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "field",
            id: id.to_string(),
        }))
    }
}

/// The live option of `field`.
fn live_option(field: &FieldDef, id: OptionId) -> Result<&FieldOption, KeelError> {
    let option = field.option(id).ok_or_else(|| not_found("option", &id))?;
    if option.is_live() {
        Ok(option)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "option",
            id: id.to_string(),
        }))
    }
}

/// Plans the write of `updated`, an edit of `current`: nothing when it changes nothing, and
/// otherwise the field stamped.
fn edited(
    draft: &mut Draft,
    env: &Env,
    current: &FieldDef,
    updated: FieldDef,
    steps: &mut Vec<Step>,
) {
    let updated = sorted(updated);
    if updated == sorted(current.clone()) {
        return;
    }
    put(
        draft,
        FieldDef {
            audit: current.audit.touched(env.at, env.by),
            ..updated
        },
        steps,
    );
}

fn option_name(name: &str) -> Result<String, KeelError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid(ValidationError::EmptyOptionName));
    }
    Ok(name.to_owned())
}

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    name: &str,
    field_type: FieldType,
    options: &[String],
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    check_name(&draft.fields()?, name, None).map_err(invalid)?;
    if !field_type.has_options() && !options.is_empty() {
        return Err(invalid(ValidationError::FieldHasNoOptions(field_type)));
    }
    let id: FieldId = env.ids.next_id();
    let mut previous: Option<Rank> = None;
    let mut made = Vec::with_capacity(options.len());
    for name in options {
        let rank = previous.as_ref().map_or_else(Rank::first, Rank::after);
        previous = Some(rank.clone());
        made.push(FieldOption {
            id: env.ids.next_id(),
            name: option_name(name)?,
            rank,
            tombstone: None,
        });
    }
    put(
        draft,
        FieldDef {
            id,
            name: name.trim().to_owned(),
            field_type,
            options: made,
            required: false,
            audit: Audit::created(env.at, env.by),
            tombstone: None,
        },
        steps,
    );
    Ok(())
}

pub(super) fn rename(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    name: &str,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    check_name(&draft.fields()?, name, Some(id)).map_err(invalid)?;
    let updated = FieldDef {
        name: name.trim().to_owned(),
        ..current.clone()
    };
    edited(draft, env, &current, updated, steps);
    Ok(())
}

pub(super) fn set_required(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    required: bool,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    let updated = FieldDef {
        required,
        ..current.clone()
    };
    edited(draft, env, &current, updated, steps);
    Ok(())
}

/// The live select field with this ID, whose options a command edits.
fn select_field(draft: &Draft, id: FieldId) -> Result<FieldDef, KeelError> {
    let field = editable_field(draft, id)?;
    if field.field_type.has_options() {
        Ok(field)
    } else {
        Err(invalid(ValidationError::FieldHasNoOptions(
            field.field_type,
        )))
    }
}

pub(super) fn add_option(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    name: &str,
    after: Option<OptionId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = select_field(draft, id)?;
    let name = option_name(name)?;
    let rank = match after {
        // After every option, deleted ones included: a rank is never shared.
        None => current
            .options
            .iter()
            .map(|option| &option.rank)
            .max()
            .map_or_else(Rank::first, Rank::after),
        Some(anchor) => {
            let anchor = live_option(&current, anchor)?;
            let live = current.live_options();
            let at = live.iter().position(|option| option.id == anchor.id);
            let upper = at.and_then(|at| live.get(at + 1)).map(|next| &next.rank);
            Rank::place(Some(&anchor.rank), upper).map_err(invalid)?
        }
    };
    let mut updated = current.clone();
    updated.options.push(FieldOption {
        id: env.ids.next_id(),
        name,
        rank,
        tombstone: None,
    });
    edited(draft, env, &current, updated, steps);
    Ok(())
}

/// `current` with `change` applied to the option `id`.
fn with_option(
    current: &FieldDef,
    id: OptionId,
    change: impl FnOnce(&mut FieldOption),
) -> FieldDef {
    let mut updated = current.clone();
    if let Some(option) = updated.options.iter_mut().find(|option| option.id == id) {
        change(option);
    }
    updated
}

pub(super) fn rename_option(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    option: OptionId,
    name: &str,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    live_option(&current, option)?;
    let name = option_name(name)?;
    let updated = with_option(&current, option, |found| found.name = name);
    edited(draft, env, &current, updated, steps);
    Ok(())
}

pub(super) fn reorder_option(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    option: OptionId,
    between: (Option<OptionId>, Option<OptionId>),
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    let held = live_option(&current, option)?.rank.clone();
    let lower = neighbour(&current, option, between.0)?;
    let upper = neighbour(&current, option, between.1)?;
    if lower.as_ref().is_none_or(|lower| *lower < held)
        && upper.as_ref().is_none_or(|upper| held < *upper)
    {
        return Ok(());
    }
    let rank = Rank::place(lower.as_ref(), upper.as_ref()).map_err(invalid)?;
    let updated = with_option(&current, option, |found| found.rank = rank);
    edited(draft, env, &current, updated, steps);
    Ok(())
}

/// The rank of the live option a reorder is relative to: another option of the same field.
fn neighbour(
    field: &FieldDef,
    option: OptionId,
    neighbour: Option<OptionId>,
) -> Result<Option<Rank>, KeelError> {
    let Some(other) = neighbour else {
        return Ok(None);
    };
    if other == option {
        return Err(invalid(ValidationError::OptionNotANeighbour(other)));
    }
    Ok(Some(live_option(field, other)?.rank.clone()))
}

pub(super) fn delete_option(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    option: OptionId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    let held = current
        .option(option)
        .ok_or_else(|| not_found("option", &option))?;
    if !held.is_live() {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "option",
            id: option.to_string(),
        }));
    }
    let tombstone = Tombstone::new(env.at, env.by);
    let updated = with_option(&current, option, |found| found.tombstone = Some(tombstone));
    edited(draft, env, &current, updated, steps);
    Ok(())
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "field",
            id: id.to_string(),
        }));
    }
    put(
        draft,
        FieldDef {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    Ok(())
}

pub(super) fn restore(
    draft: &mut Draft,
    id: FieldId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(invalid(ValidationError::NotDeleted {
            entity: "field",
            id: id.to_string(),
        }));
    }
    check_name(&draft.fields()?, &current.name, Some(id)).map_err(invalid)?;
    put(
        draft,
        FieldDef {
            tombstone: None,
            ..current
        },
        steps,
    );
    Ok(())
}

/// The live project with this ID.
fn editable_project(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    let project = draft
        .project(id)?
        .ok_or_else(|| not_found("project", &id))?;
    if project.is_live() {
        Ok(project)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "project",
            id: id.to_string(),
        }))
    }
}

pub(super) fn enable_for_project(
    draft: &mut Draft,
    env: &Env,
    field: FieldId,
    project: NodeId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    editable_field(draft, field)?;
    let current = editable_project(draft, project)?;
    if current.enabled_fields.contains(&field) {
        return Ok(());
    }
    let mut enabled_fields = current.enabled_fields.clone();
    enabled_fields.push(field);
    put_project(draft, env, current, enabled_fields, steps)
}

pub(super) fn disable_for_project(
    draft: &mut Draft,
    env: &Env,
    field: FieldId,
    project: NodeId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    editable_field(draft, field)?;
    let current = editable_project(draft, project)?;
    if !current.enabled_fields.contains(&field) {
        return Ok(());
    }
    let enabled_fields = current
        .enabled_fields
        .iter()
        .copied()
        .filter(|held| *held != field)
        .collect();
    put_project(draft, env, current, enabled_fields, steps)
}

/// Plans `project` holding `enabled_fields`, with its audit fields touched.
fn put_project(
    draft: &mut Draft,
    env: &Env,
    project: Node,
    enabled_fields: Vec<FieldId>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let updated = Node {
        enabled_fields,
        audit: project.audit.touched(env.at, env.by),
        ..project
    };
    updated.validate(&*draft).map_err(invalid)?;
    draft.set_project(updated.clone());
    steps.push(Step::PutProject(updated));
    Ok(())
}

pub(super) fn change_type(
    draft: &mut Draft,
    env: &Env,
    id: FieldId,
    new_type: FieldType,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable_field(draft, id)?;
    if current.field_type == new_type {
        return Ok(());
    }
    let mut rewritten = Vec::new();
    for item in items_by_project(draft)?.into_values().flatten() {
        if let Some(converted) = convert_item(&current, new_type, item, env) {
            rewritten.push(converted);
        }
    }
    put(
        draft,
        FieldDef {
            field_type: new_type,
            audit: current.audit.touched(env.at, env.by),
            ..current
        },
        steps,
    );
    for (item, dropped) in rewritten {
        draft.set_item(item.clone());
        steps.push(Step::PutItemDropping { item, dropped });
    }
    Ok(())
}

/// The type a stored value says it was written as.
fn stored_type(raw: &serde_json::Value) -> Option<FieldType> {
    let tag = raw.as_object()?.get("type")?;
    serde_json::from_value(tag.clone()).ok()
}

/// `item` with its value of `field` converted to `new_type`, and the value that had to be
/// cleared, when it holds a value written as the field's current type.
fn convert_item(
    field: &FieldDef,
    new_type: FieldType,
    item: Node,
    env: &Env,
) -> Option<(Node, Option<DroppedValue>)> {
    let raw = item.field_values.get(&field.id)?;
    if stored_type(raw) != Some(field.field_type) {
        return None;
    }
    let conversion = FieldValue::from_stored(raw).map_or(
        Conversion::Dropped(keel_domain::DropReason::NotOfSourceType),
        |value| convert_value(field.field_type, new_type, &value, &field.options),
    );
    let (stored, dropped) = match conversion {
        Conversion::Kept(value) | Conversion::Converted(value) => (value.to_json(), None),
        Conversion::Dropped(reason) => (
            serde_json::Value::Null,
            Some(DroppedValue {
                item: item.id,
                field: field.id,
                reason: reason.into(),
            }),
        ),
    };
    let mut field_values = item.field_values.clone();
    field_values.insert(field.id, stored);
    let converted = Node {
        field_values,
        audit: item.audit.touched(env.at, env.by),
        ..item
    };
    Some((converted, dropped))
}

/// Accepts a person the item already holds as the value, deleted since or not.
struct Held<'a, 'd> {
    draft: &'a Draft<'d>,
    person: Option<PersonId>,
}

impl FieldLookup for Held<'_, '_> {
    fn is_live_person(&self, person: PersonId) -> bool {
        self.person == Some(person) || NodeLookup::is_live_person(self.draft, person)
    }
}

pub(super) fn set_value(
    draft: &mut Draft,
    env: &Env,
    id: NodeId,
    field: FieldId,
    value: Option<serde_json::Value>,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    let project = draft
        .project(project_of(draft, id)?)?
        .ok_or_else(|| KeelError::Conflict(format!("{id} is not in a project")))?;
    if !project.enabled_fields.contains(&field) {
        return Err(invalid(ValidationError::FieldNotEnabled(field)));
    }
    let definition = existing(draft, field)?;
    if !definition.is_live() {
        return Err(invalid(FieldError::FieldDeleted(field)));
    }
    let held = current.field_values.get(&field);
    let had_value = held.is_some_and(
        |raw| matches!(read_value(&definition, raw), FieldRead::Value(value) if !value.is_empty()),
    );
    let stored = if let Some(raw) = value.filter(|raw| !raw.is_null()) {
        let parsed = FieldValue::parse(definition.field_type, &raw).map_err(invalid)?;
        let stored = parsed.to_json();
        if held == Some(&stored) {
            return Ok(Inverse::Nothing);
        }
        let lookup = Held {
            draft,
            person: held
                .and_then(FieldValue::from_stored)
                .and_then(|value| match value {
                    FieldValue::Person(person) => Some(person),
                    _ => None,
                }),
        };
        validate(&definition, Some(&parsed), &lookup).map_err(invalid)?;
        check_required(&definition, Some(&parsed), Write::Update { had_value }).map_err(invalid)?;
        stored
    } else {
        check_required(&definition, None, Write::Update { had_value }).map_err(invalid)?;
        if held.is_none_or(serde_json::Value::is_null) {
            return Ok(Inverse::Nothing);
        }
        serde_json::Value::Null
    };
    let inverse = value_inverse(&definition, current.id, field, held);
    let mut field_values: BTreeMap<FieldId, serde_json::Value> = current.field_values.clone();
    field_values.insert(field, stored);
    let updated = Node {
        field_values,
        ..current.clone()
    };
    changed(draft, env, &current, updated, steps)?;
    Ok(inverse)
}

/// What puts back the value an item held for `field`: setting it again, or clearing the field
/// when the item held none. A value that was written as another type (a leftover of a type
/// change) reads as empty and cannot be written again, so a write over it has no inverse.
fn value_inverse(
    definition: &FieldDef,
    item: NodeId,
    field: FieldId,
    held: Option<&serde_json::Value>,
) -> Inverse {
    let value = match held {
        None | Some(serde_json::Value::Null) => None,
        Some(raw) => match (read_value(definition, raw), raw.get("value")) {
            (FieldRead::Value(_), Some(plain)) => Some(plain.clone()),
            _ => return Inverse::Unavailable,
        },
    };
    Inverse::Command(Command::SetFieldValue { item, field, value })
}

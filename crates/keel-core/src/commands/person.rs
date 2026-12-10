//! The person commands. A person is an entity even in single-user mode: an assignee, an author
//! and an agent identity ("Claude via MCP") are all people.
//!
//! `SYSTEM_PERSON` owns the changes migrations and merge normalization make; it has no row, and
//! no command edits, deletes or restores it. Deleting a person sets a tombstone and nothing
//! else: the items it is assigned to keep the assignment, and a client that resolves the ID
//! reads a deleted person (`ListPeople` with `include_deleted`).

use keel_domain::{Audit, IdSourceExt, Person, PersonId, PersonKind, SYSTEM_PERSON, Tombstone};

use super::{Draft, Env, Step};
use crate::error::{KeelError, ValidationError};

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    kind: PersonKind,
    display_name: String,
    email: Option<String>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let person = Person {
        id: env.ids.next_id(),
        kind,
        display_name,
        email,
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    valid(&person)?;
    put(draft, person, steps);
    Ok(())
}

pub(super) fn update(
    draft: &mut Draft,
    env: &Env,
    id: PersonId,
    display_name: String,
    email: Option<String>,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::EntityDeleted {
            entity: "person",
            id: id.to_string(),
        }
        .into());
    }
    let changes = current.display_name != display_name || current.email != email;
    let audit = if changes {
        current.audit.touched(env.at, env.by)
    } else {
        current.audit
    };
    let updated = Person {
        display_name,
        email,
        audit,
        ..current
    };
    valid(&updated)?;
    put(draft, updated, steps);
    Ok(())
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: PersonId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::AlreadyDeleted {
            entity: "person",
            id: id.to_string(),
        }
        .into());
    }
    put(
        draft,
        Person {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    Ok(())
}

pub(super) fn restore(
    draft: &mut Draft,
    id: PersonId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(ValidationError::NotDeleted {
            entity: "person",
            id: id.to_string(),
        }
        .into());
    }
    put(
        draft,
        Person {
            tombstone: None,
            ..current
        },
        steps,
    );
    Ok(())
}

/// The person the command is about: not the system person, and in the document or the draft.
fn existing(draft: &Draft, id: PersonId) -> Result<Person, KeelError> {
    if id == SYSTEM_PERSON {
        return Err(ValidationError::SystemPerson.into());
    }
    draft.person(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "person",
        id: id.to_string(),
    })
}

fn valid(person: &Person) -> Result<(), KeelError> {
    person.validate().map_err(ValidationError::from)?;
    Ok(())
}

fn put(draft: &mut Draft, person: Person, steps: &mut Vec<Step>) {
    draft.set_person(person.clone());
    steps.push(Step::PutPerson(person));
}

//! The person commands. A person is an entity even in single-user mode: an assignee, an author
//! and an agent identity ("Claude via MCP") are all people.
//!
//! `SYSTEM_PERSON` owns the changes migrations and merge normalization make; it has no row, and
//! no command edits, deletes or restores it. Deleting a person sets a tombstone and nothing
//! else: the items it is assigned to keep the assignment, and a client that resolves the ID
//! reads a deleted person (`ListPeople` with `include_deleted`). Restoring clears the tombstone and
//! nothing else, so deleting and restoring undo each other exactly.
//!
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `CreatePerson` | `DeletePerson` of the new person (its redo is `RestorePerson`) |
//! | `UpdatePerson` | `UpdatePerson` with the old display name and email |
//! | `DeletePerson` | `RestorePerson` |
//! | `RestorePerson` | `DeletePerson` |
//!
//! A person's email is checked by `Person::validate_email` when a command writes it: `CreatePerson`
//! with an email, and `UpdatePerson` when it changes the email. A stored email that breaks the rule
//! stays readable and an update that keeps it unchanged is accepted. An update that replaces or
//! clears such an email has no inverse, since the undo would write back a value an update refuses.
//!
//! An update that changes nothing has none. The core has no rule that keeps a person live (only
//! `SYSTEM_PERSON`, which has no row, is refused), so no inverse is refused for deleting the last
//! one. The deletion that undoes a restore is a new one, so its tombstone names the time and
//! person of the undo.

use keel_domain::{Audit, IdSourceExt, Person, PersonId, PersonKind, SYSTEM_PERSON, Tombstone};

use super::{Command, Draft, Env, Inverse, Step};
use crate::error::{KeelError, ValidationError};

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    kind: PersonKind,
    display_name: String,
    email: Option<String>,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let person = Person {
        id: env.ids.next_id(),
        kind,
        display_name,
        email,
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    valid(&person)?;
    if let Some(email) = &person.email {
        Person::validate_email(email).map_err(ValidationError::from)?;
    }
    let id = person.id;
    put(draft, person, steps);
    Ok(Inverse::Command(Command::DeletePerson { id }))
}

pub(super) fn update(
    draft: &mut Draft,
    env: &Env,
    id: PersonId,
    display_name: String,
    email: Option<String>,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(ValidationError::EntityDeleted {
            entity: "person",
            id: id.to_string(),
        }
        .into());
    }
    let email_changes = current.email != email;
    let changes = current.display_name != display_name || email_changes;
    let audit = if changes {
        current.audit.touched(env.at, env.by)
    } else {
        current.audit
    };
    // A stored email that breaks the rule is kept as it is, and only a new value is checked. The
    // undo of a change that replaces such an email would write the old one back, which an update
    // refuses, so that change has no undo.
    let restorable = !email_changes
        || current
            .email
            .as_deref()
            .is_none_or(|old| Person::validate_email(old).is_ok());
    let inverse = if !changes {
        Inverse::Nothing
    } else if restorable {
        Inverse::Command(Command::UpdatePerson {
            id,
            display_name: current.display_name.clone(),
            email: current.email.clone(),
        })
    } else {
        Inverse::Unavailable
    };
    let updated = Person {
        display_name,
        email,
        audit,
        ..current
    };
    valid(&updated)?;
    if email_changes && let Some(email) = &updated.email {
        Person::validate_email(email).map_err(ValidationError::from)?;
    }
    put(draft, updated, steps);
    Ok(inverse)
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: PersonId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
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
    Ok(Inverse::Command(Command::RestorePerson { id }))
}

pub(super) fn restore(
    draft: &mut Draft,
    id: PersonId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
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
    Ok(Inverse::Command(Command::DeletePerson { id }))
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

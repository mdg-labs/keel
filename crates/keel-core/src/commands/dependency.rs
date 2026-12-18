//! The dependency commands: `AddDependency` and `RemoveDependency`, finish-to-start dependencies
//! between two items of one project (`keel_domain::dependency`, ARCHITECTURE.md section 4).
//!
//! # What a command writes
//!
//! A dependency is one row of the `dependencies` map. `AddDependency` writes a whole new row, with
//! a new ID, the author and the time of the command. `RemoveDependency` writes the tombstone of
//! every live row of the pair, in one commit: that is one row, or two when two replicas added the
//! pair concurrently (they read as one, `Query::ListDependencies`). A removed row stays in the
//! document, and no command brings it back: adding the pair again writes a new row.
//!
//! # What is refused, and what changes nothing
//!
//! `AddDependency` is refused, and writes nothing, when:
//!
//! * an end is not a node the document holds ([`KeelError::NotFound`]), is a project, is deleted
//!   ([`ValidationError::EntityDeleted`]) or is shown nowhere, below a deleted ancestor
//!   ([`ValidationError::AncestorDeleted`]); a project is refused before its deletion is looked
//!   at, as [`DependencyError::EndIsProject`];
//! * the ends are one item, or are in two projects (the other rules of
//!   `keel_domain::check_ends`, [`ValidationError::Dependency`]);
//! * a live dependency of the same pair is there already ([`ValidationError::DependencyExists`]);
//! * the new dependency would close a cycle ([`ValidationError::DependencyCycle`]): the
//!   successor already leads to the predecessor through live dependencies whose ends are items
//!   that are shown. A dependency that is hidden because an end is deleted does not count, so
//!   restoring the end can close a cycle, which normalization tolerates and marks
//!   (`Marker::DependencyCycle`).
//!
//! `RemoveDependency` of a pair with no live row changes nothing and makes no commit, whatever the
//! two IDs are. A row whose ends are deleted, hidden or in two projects (which the ends of a
//! command never are) is removed like any other.
//!
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `AddDependency` | `RemoveDependency` of the pair |
//! | `RemoveDependency` | `AddDependency` of the pair |
//!
//! The inverse of a removal is the command that adds the pair, so it writes a new row, and one
//! row stands for the two a concurrent add can leave. The removal has no inverse when the
//! addition would be refused in the state the removal leaves: an end that was deleted, hidden or
//! moved to another project since the dependency was added, or a cycle (removing a dependency of
//! a cycle is the fix for it, and adding it back would close it again). A batch is planned
//! command by command, so the inverse of a removal in a batch is read from the state the commands
//! before it left, and the inverses run in the opposite order, each on that same state.
//!
//! # Merging
//!
//! Every property of a dependency is a key of its row and the row has its own ID, so two replicas
//! that add one pair write two rows, and two that add opposite pairs write a cycle. The core
//! reads and tolerates both (ARCHITECTURE.md section 4.1): the earlier of two rows of a pair is
//! listed and the other is not, and every dependency of a cycle gets a marker. A removal that one
//! replica makes of a row another replica removes too writes the same tombstone fields, and one
//! that meets a concurrent add of the same pair leaves the new row live, which a later
//! `RemoveDependency` removes.

use std::collections::{BTreeSet, HashMap, HashSet};

use keel_domain::{
    Dependency, DependencyEnd, DependencyKind, IdSourceExt, NodeId, NodeKind, Placement, Tombstone,
    check_ends, placement,
};

use super::{Command, Draft, Env, Inverse, Step, item};
use crate::error::{KeelError, ValidationError};

fn invalid(err: impl Into<ValidationError>) -> KeelError {
    KeelError::Validation(err.into())
}

fn put(draft: &mut Draft, dependency: Dependency, steps: &mut Vec<Step>) {
    draft.set_dependency(dependency.clone());
    steps.push(Step::PutDependency(dependency));
}

/// One end of a dependency to add: an item that is live and shown, or a project, which
/// `check_ends` refuses.
fn end_of(draft: &Draft, id: NodeId) -> Result<DependencyEnd, KeelError> {
    let node = draft.node(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "item",
        id: id.to_string(),
    })?;
    if node.kind == NodeKind::Project {
        return Ok(DependencyEnd {
            id,
            kind: node.kind,
            project: id,
        });
    }
    if !node.is_live() {
        return Err(invalid(ValidationError::EntityDeleted {
            entity: "item",
            id: id.to_string(),
        }));
    }
    item::hidden_check(draft, &node)?;
    Ok(DependencyEnd {
        id,
        kind: node.kind,
        project: item::project_of(draft, id)?,
    })
}

/// Whether `id` is a live item that is shown somewhere: what makes a dependency count for the
/// cycle rule.
fn shown_item(draft: &Draft, id: NodeId) -> Result<bool, KeelError> {
    Ok(draft.node(id)?.is_some_and(|node| {
        node.kind != NodeKind::Project
            && node.is_live()
            && placement(draft, id) != Placement::Hidden
    }))
}

/// Whether the live dependencies between shown items lead from `start` to `goal`.
fn leads_to(draft: &Draft, start: NodeId, goal: NodeId) -> Result<bool, KeelError> {
    let mut successors: HashMap<NodeId, BTreeSet<NodeId>> = HashMap::new();
    for row in draft.dependencies()? {
        if row.is_live() {
            successors.entry(row.from).or_default().insert(row.to);
        }
    }
    let mut shown: HashMap<NodeId, bool> = HashMap::new();
    let mut seen = HashSet::from([start]);
    let mut pending = vec![start];
    while let Some(at) = pending.pop() {
        for next in successors.get(&at).into_iter().flatten().copied() {
            if next == goal {
                return Ok(true);
            }
            if !seen.insert(next) {
                continue;
            }
            let visible = if let Some(known) = shown.get(&next) {
                *known
            } else {
                let known = shown_item(draft, next)?;
                shown.insert(next, known);
                known
            };
            if visible {
                pending.push(next);
            }
        }
    }
    Ok(false)
}

/// The rules of adding the dependency from `from` to `to` to the document as `draft` leaves it.
fn check_add(draft: &Draft, from: NodeId, to: NodeId) -> Result<(), KeelError> {
    let predecessor = end_of(draft, from)?;
    let successor = end_of(draft, to)?;
    check_ends(&predecessor, &successor).map_err(invalid)?;
    let existing = draft
        .dependencies()?
        .into_iter()
        .any(|row| row.is_live() && row.from == from && row.to == to);
    if existing {
        return Err(invalid(ValidationError::DependencyExists { from, to }));
    }
    if leads_to(draft, to, from)? {
        return Err(invalid(ValidationError::DependencyCycle { from, to }));
    }
    Ok(())
}

pub(super) fn add(
    draft: &mut Draft,
    env: &Env,
    from: NodeId,
    to: NodeId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    check_add(draft, from, to)?;
    let dependency = Dependency {
        id: env.ids.next_id(),
        from,
        to,
        kind: DependencyKind::FinishToStart,
        created_at: env.at,
        created_by: env.by,
        tombstone: None,
    };
    put(draft, dependency, steps);
    Ok(Inverse::Command(Command::RemoveDependency { from, to }))
}

pub(super) fn remove(
    draft: &mut Draft,
    env: &Env,
    from: NodeId,
    to: NodeId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let mut rows: Vec<Dependency> = draft
        .dependencies()?
        .into_iter()
        .filter(|row| row.is_live() && row.from == from && row.to == to)
        .collect();
    if rows.is_empty() {
        return Ok(Inverse::Nothing);
    }
    rows.sort_by_key(|row| (row.created_at, row.id));
    for row in rows {
        put(
            draft,
            Dependency {
                tombstone: Some(Tombstone::new(env.at, env.by)),
                ..row
            },
            steps,
        );
    }
    // The inverse adds the pair in the state this command leaves, which is where it runs.
    match check_add(draft, from, to) {
        Ok(()) => Ok(Inverse::Command(Command::AddDependency { from, to })),
        Err(KeelError::Validation(_) | KeelError::NotFound { .. }) => Ok(Inverse::Unavailable),
        Err(other) => Err(other),
    }
}

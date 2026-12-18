//! Dependencies: one item that has to finish before another one starts.
//!
//! A dependency is a document entity like a saved view (ADR-0005): it has an ID, the author and
//! time of its creation and a tombstone. `from` is the predecessor and `to` the successor. The
//! only kind is finish-to-start, stored with the row so that another kind is an addition and not
//! a migration.
//!
//! # Write rules
//!
//! [`check_ends`] is what a command checks before it writes a dependency: both ends are items
//! (epics, tasks or subtasks, never projects), they are in one project, and they are two
//! different items. A row read from the document is returned as stored even when it breaks one
//! (an item moved to another project after the dependency was written, or a merge produced it).
//!
//! # State
//!
//! [`DependencyState`] says whether the dates of the two ends keep the dependency. It is computed
//! from the dates and never stored, so every client reads the same answer.

use serde::{Deserialize, Serialize};

use crate::audit::Tombstone;
use crate::ids::{DependencyId, NodeId, PersonId};
use crate::node::NodeKind;
use crate::time::{LocalDate, Timestamp};

/// How the successor of a dependency waits for its predecessor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    /// The successor starts after the predecessor is due.
    FinishToStart,
}

/// An entry of the document's `dependencies` map. A tombstoned dependency stays in the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Dependency {
    pub id: DependencyId,
    /// The predecessor: the item that has to finish first.
    pub from: NodeId,
    /// The successor: the item that waits.
    pub to: NodeId,
    pub kind: DependencyKind,
    pub created_at: Timestamp,
    pub created_by: PersonId,
    pub tombstone: Option<Tombstone>,
}

impl Dependency {
    /// Whether the dependency has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }
}

/// What the write rules need to know of one end of a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DependencyEnd {
    pub id: NodeId,
    pub kind: NodeKind,
    /// The project at the root of the end's tree.
    pub project: NodeId,
}

/// Why two nodes cannot be the ends of a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DependencyError {
    #[error("an item cannot depend on itself")]
    SameItem,
    #[error("{0} is a project; only an epic, a task or a subtask can be an end of a dependency")]
    EndIsProject(NodeId),
    #[error("the ends are in different projects ({from} and {to})")]
    DifferentProjects { from: NodeId, to: NodeId },
}

/// Checks the two ends of a dependency to write, `from` the predecessor and `to` the successor,
/// and returns the first rule they break.
///
/// # Errors
///
/// [`DependencyError::SameItem`] when the ends are one item, [`DependencyError::EndIsProject`]
/// naming the first end that is a project, and [`DependencyError::DifferentProjects`] when the
/// two are in different projects.
pub fn check_ends(from: &DependencyEnd, to: &DependencyEnd) -> Result<(), DependencyError> {
    if from.id == to.id {
        return Err(DependencyError::SameItem);
    }
    for end in [from, to] {
        if end.kind == NodeKind::Project {
            return Err(DependencyError::EndIsProject(end.id));
        }
    }
    if from.project != to.project {
        return Err(DependencyError::DifferentProjects {
            from: from.project,
            to: to.project,
        });
    }
    Ok(())
}

/// Whether the dates of a dependency's ends keep it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DependencyState {
    /// The successor starts on a day after the predecessor is due.
    Kept,
    /// The successor starts on the predecessor's due day or before it.
    Violated,
    /// The predecessor has no due date, or the successor has no start date (or an end is not
    /// there to read): the dates say nothing either way.
    Unscheduled,
}

impl DependencyState {
    /// The state of a finish-to-start dependency whose predecessor is due on `predecessor_due`
    /// and whose successor starts on `successor_start`. Dates are whole days, so a successor
    /// that starts on the day the predecessor is due is [`Violated`](Self::Violated): the
    /// predecessor finishes within that day.
    #[must_use]
    pub fn finish_to_start(
        predecessor_due: Option<LocalDate>,
        successor_start: Option<LocalDate>,
    ) -> Self {
        match (predecessor_due, successor_start) {
            (Some(due), Some(start)) if start > due => Self::Kept,
            (Some(_), Some(_)) => Self::Violated,
            _ => Self::Unscheduled,
        }
    }

    /// The state of a dependency of `kind`.
    #[must_use]
    pub fn of(
        kind: DependencyKind,
        predecessor_due: Option<LocalDate>,
        successor_start: Option<LocalDate>,
    ) -> Self {
        match kind {
            DependencyKind::FinishToStart => {
                Self::finish_to_start(predecessor_due, successor_start)
            }
        }
    }
}

/// A dependency the document holds that could not be read, and why. Its ID is the key of its
/// row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct UnreadableDependency {
    pub id: DependencyId,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    #[allow(clippy::unnecessary_wraps)] // The cases read as the options the state takes.
    fn day(d: u8) -> Option<LocalDate> {
        Some(LocalDate::new(2026, 3, d).unwrap())
    }

    fn end(kind: NodeKind, id: u32, project: u32) -> DependencyEnd {
        let ids = SeededIdSource::new(u64::from(id));
        let project_ids = SeededIdSource::new(1_000 + u64::from(project));
        DependencyEnd {
            id: ids.next_id(),
            kind,
            project: project_ids.next_id(),
        }
    }

    #[test]
    fn two_items_of_one_project_are_a_valid_pair() {
        let from = end(NodeKind::Epic, 1, 1);
        let to = end(NodeKind::Task, 2, 1);
        assert_eq!(check_ends(&from, &to), Ok(()));
        let subtask = end(NodeKind::Subtask, 3, 1);
        assert_eq!(check_ends(&subtask, &from), Ok(()));
    }

    #[test]
    fn an_item_cannot_depend_on_itself() {
        let item = end(NodeKind::Task, 1, 1);
        assert_eq!(check_ends(&item, &item), Err(DependencyError::SameItem));
    }

    #[test]
    fn a_project_is_not_an_end_on_either_side() {
        let project = end(NodeKind::Project, 1, 1);
        let item = end(NodeKind::Task, 2, 1);
        assert_eq!(
            check_ends(&project, &item),
            Err(DependencyError::EndIsProject(project.id))
        );
        assert_eq!(
            check_ends(&item, &project),
            Err(DependencyError::EndIsProject(project.id))
        );
    }

    #[test]
    fn the_ends_must_be_in_one_project() {
        let from = end(NodeKind::Task, 1, 1);
        let to = end(NodeKind::Task, 2, 2);
        assert_eq!(
            check_ends(&from, &to),
            Err(DependencyError::DifferentProjects {
                from: from.project,
                to: to.project
            })
        );
    }

    #[test]
    fn a_successor_that_starts_after_the_due_day_is_kept() {
        assert_eq!(
            DependencyState::finish_to_start(day(6), day(7)),
            DependencyState::Kept
        );
        assert_eq!(
            DependencyState::finish_to_start(day(6), day(20)),
            DependencyState::Kept
        );
    }

    #[test]
    fn a_successor_that_starts_on_the_due_day_is_violated() {
        assert_eq!(
            DependencyState::finish_to_start(day(6), day(6)),
            DependencyState::Violated
        );
    }

    #[test]
    fn a_successor_that_starts_before_the_due_day_is_violated() {
        assert_eq!(
            DependencyState::finish_to_start(day(6), day(2)),
            DependencyState::Violated
        );
    }

    #[test]
    fn a_missing_date_leaves_the_dependency_unscheduled() {
        for (due, start) in [(None, None), (day(6), None), (None, day(7))] {
            assert_eq!(
                DependencyState::finish_to_start(due, start),
                DependencyState::Unscheduled,
                "{due:?} {start:?}"
            );
        }
    }

    #[test]
    fn the_state_of_a_kind_is_the_state_of_its_rule() {
        assert_eq!(
            DependencyState::of(DependencyKind::FinishToStart, day(6), day(6)),
            DependencyState::Violated
        );
    }

    #[test]
    fn a_dependency_is_stored_with_snake_case_names() {
        assert_eq!(
            serde_json::to_string(&DependencyKind::FinishToStart).unwrap(),
            "\"finish_to_start\""
        );
        assert_eq!(
            serde_json::to_string(&DependencyState::Unscheduled).unwrap(),
            "\"unscheduled\""
        );
    }
}

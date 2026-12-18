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
//! # Cycles
//!
//! A command refuses a dependency that would close a cycle among the live dependencies; two
//! replicas that each add one direction produce one anyway. [`cycle_members`] finds the
//! dependencies that lie on a cycle, which normalization tolerates and marks.
//!
//! # State
//!
//! [`DependencyState`] says whether the dates of the two ends keep the dependency. It is computed
//! from the dates and never stored, so every client reads the same answer.

use std::collections::{BTreeSet, HashMap};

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

/// The dependencies among `edges`, each `(dependency, from, to)`, that lie on a cycle: those
/// whose two ends are in one strongly connected component, which is also a dependency of an item
/// on itself. The caller passes the dependencies that count (live, with ends that are shown, one
/// per pair of ends), and the result does not depend on their order.
///
/// The work is linear in the number of items and dependencies, and it does not recurse.
#[must_use]
pub fn cycle_members(edges: &[(DependencyId, NodeId, NodeId)]) -> BTreeSet<DependencyId> {
    let mut slot: HashMap<NodeId, usize> = HashMap::new();
    for (_, from, to) in edges {
        let next = slot.len();
        slot.entry(*from).or_insert(next);
        let next = slot.len();
        slot.entry(*to).or_insert(next);
    }
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); slot.len()];
    for (_, from, to) in edges {
        successors[slot[from]].push(slot[to]);
    }
    let component = components(&successors);
    edges
        .iter()
        .filter(|(_, from, to)| component[slot[from]] == component[slot[to]])
        .map(|(id, _, _)| *id)
        .collect()
}

/// The strongly connected component of each node of a graph given by the successors of each
/// node (Tarjan's algorithm, with an explicit stack).
fn components(successors: &[Vec<usize>]) -> Vec<usize> {
    const UNVISITED: usize = usize::MAX;
    let count = successors.len();
    let mut order = vec![UNVISITED; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut component = vec![UNVISITED; count];
    let mut stack = Vec::new();
    let (mut visited, mut found) = (0, 0);
    for root in 0..count {
        if order[root] != UNVISITED {
            continue;
        }
        order[root] = visited;
        low[root] = visited;
        visited += 1;
        stack.push(root);
        on_stack[root] = true;
        // Each call is a node and the position of the next successor to look at.
        let mut calls = vec![(root, 0)];
        while let Some(&(node, at)) = calls.last() {
            if let Some(&next) = successors[node].get(at) {
                if let Some(call) = calls.last_mut() {
                    call.1 += 1;
                }
                if order[next] == UNVISITED {
                    order[next] = visited;
                    low[next] = visited;
                    visited += 1;
                    stack.push(next);
                    on_stack[next] = true;
                    calls.push((next, 0));
                } else if on_stack[next] {
                    low[node] = low[node].min(order[next]);
                }
                continue;
            }
            calls.pop();
            if low[node] == order[node] {
                while let Some(member) = stack.pop() {
                    on_stack[member] = false;
                    component[member] = found;
                    if member == node {
                        break;
                    }
                }
                found += 1;
            }
            if let Some(&(parent, _)) = calls.last() {
                low[parent] = low[parent].min(low[node]);
            }
        }
    }
    component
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

    fn edge(n: u16, from: u16, to: u16) -> (DependencyId, NodeId, NodeId) {
        let node = |at: u16| -> NodeId {
            format!("01900000-0000-7000-8000-{at:012x}")
                .parse()
                .unwrap()
        };
        let dependency: DependencyId = format!("01900000-0000-7000-8000-{:012x}", 0x100 + n)
            .parse()
            .unwrap();
        (dependency, node(from), node(to))
    }

    #[test]
    fn a_chain_has_no_cycle() {
        assert_eq!(
            cycle_members(&[edge(1, 1, 2), edge(2, 2, 3), edge(3, 1, 3)]),
            BTreeSet::new()
        );
        assert_eq!(cycle_members(&[]), BTreeSet::new());
    }

    #[test]
    fn every_dependency_of_a_cycle_is_a_member_and_a_branch_off_it_is_not() {
        let edges = [
            edge(1, 1, 2),
            edge(2, 2, 3),
            edge(3, 3, 1),
            // Leaves the cycle and enters it: on no cycle itself.
            edge(4, 3, 4),
            edge(5, 0, 1),
        ];
        let members = cycle_members(&edges);
        assert_eq!(
            members,
            BTreeSet::from([edges[0].0, edges[1].0, edges[2].0])
        );
    }

    #[test]
    fn two_opposite_dependencies_are_a_cycle_and_an_item_on_itself_is_one_too() {
        let two = [edge(1, 1, 2), edge(2, 2, 1)];
        assert_eq!(cycle_members(&two), BTreeSet::from([two[0].0, two[1].0]));
        let itself = [edge(1, 7, 7), edge(2, 7, 8)];
        assert_eq!(cycle_members(&itself), BTreeSet::from([itself[0].0]));
    }

    #[test]
    fn two_cycles_that_share_no_item_are_both_found_whatever_the_order() {
        let mut edges = vec![
            edge(1, 1, 2),
            edge(2, 2, 1),
            edge(3, 5, 6),
            edge(4, 6, 7),
            edge(5, 7, 5),
            edge(6, 2, 5),
        ];
        let expected: BTreeSet<DependencyId> = edges[..5].iter().map(|edge| edge.0).collect();
        assert_eq!(cycle_members(&edges), expected);
        edges.reverse();
        assert_eq!(cycle_members(&edges), expected);
    }

    #[test]
    fn a_long_chain_closed_into_a_cycle_does_not_overflow_the_stack() {
        let length = 20_000;
        let mut edges: Vec<_> = (1..length).map(|at| edge(1, at, at + 1)).collect();
        let last = edges.len();
        for (at, edge) in edges.iter_mut().enumerate() {
            // Give every edge its own ID (the helper's ID is `0x100 + n`, which is 16 bits wide).
            edge.0 = format!("01900000-0000-7000-8000-{:012x}", 0x1_0000 + at)
                .parse()
                .unwrap();
        }
        edges.push(edge(2, length, 1));
        assert_eq!(cycle_members(&edges).len(), last + 1);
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

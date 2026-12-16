//! Status workflows: the ordered statuses a project's items move through, each in a category,
//! with an optional allow-list of transitions.
//!
//! A workflow keeps a live `todo` status (where new items start) and a live `done` status: every
//! command leaves it so, and [`Workflow::validate_edit`] refuses only an edit that takes the last
//! one of a category away. Two replicas that each take a different one away leave a merged
//! workflow without one ([`Workflow::missing_categories`]), which merge normalization tolerates.
//! Statuses are soft-deleted, so an item can still point at a status that no longer exists in
//! its workflow, or at one that belongs to the project's previous workflow; [`fallback_status`]
//! gives such an item the status it is shown with.
//!
//! Statuses are ordered by [`Rank`], with ties (two peers inserting into the same gap) broken by
//! status ID so every replica picks the same "first" status.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::audit::{Audit, Tombstone};
use crate::ids::{IdSource, IdSourceExt, StatusId, WorkflowId};
use crate::rank::Rank;

/// What a status means, independent of its name. Boards and reports group by category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum StatusCategory {
    Todo,
    InProgress,
    Done,
}

/// The categories every workflow keeps a live status in: where new items start and where they
/// end.
pub const REQUIRED_CATEGORIES: [StatusCategory; 2] = [StatusCategory::Todo, StatusCategory::Done];

/// Why a workflow, a status change or a workflow switch is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkflowError {
    #[error("the workflow name is empty")]
    EmptyName,
    #[error("status {0} has an empty name")]
    EmptyStatusName(StatusId),
    #[error("status {0} appears more than once")]
    DuplicateStatusId(StatusId),
    #[error("more than one live status is named {0:?} (names compare case-insensitively)")]
    DuplicateStatusName(String),
    #[error("the workflow has no live status in the todo category")]
    NoLiveTodoStatus,
    #[error("the workflow has no live status in the done category")]
    NoLiveDoneStatus,
    #[error("a transition names status {0}, which is not in the workflow")]
    TransitionOnUnknownStatus(StatusId),
    #[error("status {0} is not in the workflow")]
    UnknownStatus(StatusId),
    #[error("status {0} is deleted")]
    StatusNotLive(StatusId),
    #[error("the workflow does not allow moving from {from} to {to}")]
    TransitionNotAllowed { from: StatusId, to: StatusId },
    #[error("status {status} is the last live {category:?} status")]
    LastStatusOfCategory {
        status: StatusId,
        category: StatusCategory,
    },
    #[error("the project already follows this workflow")]
    SameWorkflow,
    #[error("workflow {0} is deleted")]
    NewWorkflowDeleted(WorkflowId),
    #[error("status {0} is in use and has no mapping")]
    UnmappedStatus(StatusId),
    #[error("status {from} maps to {to}, which is not a live status of the new workflow")]
    MappedToUnavailableStatus { from: StatusId, to: StatusId },
}

/// One step of a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Status {
    pub id: StatusId,
    pub name: String,
    pub category: StatusCategory,
    /// A display color token; the domain does not interpret it.
    pub color: String,
    pub rank: Rank,
    pub tombstone: Option<Tombstone>,
}

impl Status {
    /// Whether the status has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }
}

/// A named, ordered set of statuses and, optionally, the moves between them that are allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Workflow {
    pub id: WorkflowId,
    pub name: String,
    /// Every status the workflow has ever had, deleted ones included; the display order is by
    /// `rank` (see [`Workflow::live_statuses`]), not by position in this list.
    pub statuses: Vec<Status>,
    /// `None` allows any move between live statuses; `Some` allows exactly the listed
    /// `(from, to)` pairs.
    pub transitions: Option<Vec<(StatusId, StatusId)>>,
    pub audit: Audit,
    pub tombstone: Option<Tombstone>,
}

fn by_rank(a: &Status, b: &Status) -> std::cmp::Ordering {
    a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id))
}

impl Workflow {
    /// Whether the workflow has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }

    #[must_use]
    pub fn status(&self, id: StatusId) -> Option<&Status> {
        self.statuses.iter().find(|status| status.id == id)
    }

    /// The live statuses in display order: by rank, ties by status ID.
    #[must_use]
    pub fn live_statuses(&self) -> Vec<&Status> {
        let mut live: Vec<&Status> = self.statuses.iter().filter(|s| s.is_live()).collect();
        live.sort_by(|a, b| by_rank(a, b));
        live
    }

    fn first_live_in(&self, category: StatusCategory) -> Option<&Status> {
        self.statuses
            .iter()
            .filter(|s| s.is_live() && s.category == category)
            .min_by(|a, b| by_rank(a, b))
    }

    fn live_count_in(&self, category: StatusCategory) -> usize {
        self.statuses
            .iter()
            .filter(|s| s.is_live() && s.category == category)
            .count()
    }

    fn live_status(&self, id: StatusId) -> Result<&Status, WorkflowError> {
        match self.status(id) {
            None => Err(WorkflowError::UnknownStatus(id)),
            Some(status) if !status.is_live() => Err(WorkflowError::StatusNotLive(id)),
            Some(status) => Ok(status),
        }
    }

    /// Checks the workflow against the domain rules and returns the first one it breaks.
    ///
    /// # Errors
    ///
    /// A [`WorkflowError`] naming the first rule the workflow breaks.
    pub fn validate(&self) -> Result<(), WorkflowError> {
        self.check(None)
    }

    /// Checks the workflow an edit of `before` leaves: [`validate`](Self::validate), except that
    /// a required category (see [`REQUIRED_CATEGORIES`]) that `before` already had no live
    /// status in is not held against it. A merge can leave a workflow in that state (see
    /// [`missing_categories`](Self::missing_categories)); an edit of it is refused for what the
    /// edit itself takes away, not for what it found.
    ///
    /// # Errors
    ///
    /// A [`WorkflowError`] naming the first rule the edit breaks.
    pub fn validate_edit(&self, before: &Self) -> Result<(), WorkflowError> {
        self.check(Some(before))
    }

    /// The required categories (see [`REQUIRED_CATEGORIES`]) that have no live status, `todo`
    /// first. Empty for a workflow that [`validate`](Self::validate) accepts for them. Commands
    /// keep it empty; only a merge of two replicas that each took a different status away can
    /// leave one here.
    #[must_use]
    pub fn missing_categories(&self) -> Vec<StatusCategory> {
        REQUIRED_CATEGORIES
            .into_iter()
            .filter(|&category| self.live_count_in(category) == 0)
            .collect()
    }

    fn check(&self, before: Option<&Self>) -> Result<(), WorkflowError> {
        if self.name.trim().is_empty() {
            return Err(WorkflowError::EmptyName);
        }
        let mut ids = HashSet::new();
        let mut live_names = HashSet::new();
        for status in &self.statuses {
            if !ids.insert(status.id) {
                return Err(WorkflowError::DuplicateStatusId(status.id));
            }
            let name = status.name.trim();
            if name.is_empty() {
                return Err(WorkflowError::EmptyStatusName(status.id));
            }
            if status.is_live() && !live_names.insert(name.to_lowercase()) {
                return Err(WorkflowError::DuplicateStatusName(name.to_owned()));
            }
        }
        // A category `before` had no live status in is not this edit's doing.
        let took_away = |category| {
            self.live_count_in(category) == 0
                && before.is_none_or(|before| before.live_count_in(category) > 0)
        };
        if took_away(StatusCategory::Todo) {
            return Err(WorkflowError::NoLiveTodoStatus);
        }
        if took_away(StatusCategory::Done) {
            return Err(WorkflowError::NoLiveDoneStatus);
        }
        for &(from, to) in self.transitions.iter().flatten() {
            for end in [from, to] {
                if !ids.contains(&end) {
                    return Err(WorkflowError::TransitionOnUnknownStatus(end));
                }
            }
        }
        Ok(())
    }

    /// Checks that `status` may be deleted: it is a live status of this workflow and not the
    /// last live one of its `todo` or `done` category.
    ///
    /// # Errors
    ///
    /// [`WorkflowError::UnknownStatus`], [`WorkflowError::StatusNotLive`] or
    /// [`WorkflowError::LastStatusOfCategory`].
    pub fn check_delete_status(&self, status: StatusId) -> Result<(), WorkflowError> {
        let found = self.live_status(status)?;
        let required = matches!(found.category, StatusCategory::Todo | StatusCategory::Done);
        if required && self.live_count_in(found.category) == 1 {
            return Err(WorkflowError::LastStatusOfCategory {
                status,
                category: found.category,
            });
        }
        Ok(())
    }

    /// Soft-deletes `status` after [`check_delete_status`](Self::check_delete_status) allows it,
    /// and records the change in the workflow's audit. The workflow is unchanged on error.
    ///
    /// # Errors
    ///
    /// The error of [`check_delete_status`](Self::check_delete_status).
    pub fn delete_status(
        &mut self,
        status: StatusId,
        tombstone: Tombstone,
    ) -> Result<(), WorkflowError> {
        self.check_delete_status(status)?;
        if let Some(found) = self.statuses.iter_mut().find(|s| s.id == status) {
            found.tombstone = Some(tombstone);
            self.audit = self
                .audit
                .touched(tombstone.deleted_at, tombstone.deleted_by);
        }
        Ok(())
    }
}

/// The status a new item starts in: the first live `todo` status by rank. `None` only for a
/// workflow without a live `todo` status, which [`Workflow::validate`] refuses and a merge can
/// leave.
#[must_use]
pub fn initial_status(workflow: &Workflow) -> Option<StatusId> {
    workflow
        .first_live_in(StatusCategory::Todo)
        .map(|status| status.id)
}

/// Whether an item may move from `from` to `to`. Both must be live statuses of the workflow; a
/// caller holding an item whose status is deleted resolves it with [`fallback_status`] first.
/// Without an allow-list every such move is allowed; with one only the listed pairs are.
///
/// # Errors
///
/// [`WorkflowError::UnknownStatus`] or [`WorkflowError::StatusNotLive`] for an end that is not a
/// live status of the workflow, and [`WorkflowError::TransitionNotAllowed`] for a pair the
/// allow-list leaves out.
pub fn check_transition(
    workflow: &Workflow,
    from: StatusId,
    to: StatusId,
) -> Result<(), WorkflowError> {
    workflow.live_status(from)?;
    workflow.live_status(to)?;
    match &workflow.transitions {
        Some(allowed) if !allowed.contains(&(from, to)) => {
            Err(WorkflowError::TransitionNotAllowed { from, to })
        }
        _ => Ok(()),
    }
}

/// The status an item with `status` is shown with in `workflow`.
///
/// A live status of the workflow resolves to itself. Otherwise the item's status was deleted or
/// belongs to another workflow (the project's `previous` one), and it resolves to the first live
/// status of the same category; when that category has no live status left, or the category is
/// unknown because neither workflow holds the status, to [`initial_status`]. `None` only when the
/// workflow has no live `todo` status to fall back to, which [`Workflow::validate`] refuses and
/// a merge can leave.
#[must_use]
pub fn fallback_status(
    workflow: &Workflow,
    status: StatusId,
    previous: Option<&Workflow>,
) -> Option<StatusId> {
    if workflow.live_status(status).is_ok() {
        return Some(status);
    }
    workflow
        .status(status)
        .or_else(|| previous.and_then(|old| old.status(status)))
        .and_then(|known| workflow.first_live_in(known.category))
        .map(|found| found.id)
        .or_else(|| initial_status(workflow))
}

/// [`fallback_status`] for a caller that holds every workflow of the document instead of one
/// the project followed before: the workflow that owns a status the current one does not know
/// is found by the status, since status IDs are unique across workflows. Should two workflows
/// both hold the ID (a document no command writes), the one with the lowest workflow ID owns it.
///
/// This is the one rule for the status an item is shown with, in full:
///
/// 1. a live status of the project's workflow is shown as itself;
/// 2. otherwise the status was deleted from that workflow or belongs to another one, and the
///    item is shown with the workflow's first live status, by rank and then ID, of the
///    category the status has where it lives;
/// 3. when that category has no live status in the workflow, or no workflow holds the status,
///    the workflow's first live `todo` status ([`initial_status`]).
#[must_use]
pub fn fallback_status_among<'a>(
    workflow: &Workflow,
    status: StatusId,
    workflows: impl IntoIterator<Item = &'a Workflow>,
) -> Option<StatusId> {
    if workflow.status(status).is_some() {
        return fallback_status(workflow, status, None);
    }
    let owner = workflows
        .into_iter()
        .filter(|other| other.id != workflow.id && other.status(status).is_some())
        .min_by_key(|other| other.id);
    fallback_status(workflow, status, owner)
}

/// Checks the mapping a project switching from `old` to `new` supplies for the statuses its
/// items use: every used status needs an entry, and every entry must point at a live status of
/// `new`.
///
/// # Errors
///
/// [`WorkflowError::SameWorkflow`], [`WorkflowError::NewWorkflowDeleted`],
/// [`WorkflowError::UnmappedStatus`] or [`WorkflowError::MappedToUnavailableStatus`].
pub fn validate_status_mapping(
    old: &Workflow,
    new: &Workflow,
    mapping: &BTreeMap<StatusId, StatusId>,
    used_statuses: &BTreeSet<StatusId>,
) -> Result<(), WorkflowError> {
    if old.id == new.id {
        return Err(WorkflowError::SameWorkflow);
    }
    if !new.is_live() {
        return Err(WorkflowError::NewWorkflowDeleted(new.id));
    }
    if let Some(&unmapped) = used_statuses.iter().find(|s| !mapping.contains_key(*s)) {
        return Err(WorkflowError::UnmappedStatus(unmapped));
    }
    for (&from, &to) in mapping {
        if new.live_status(to).is_err() {
            return Err(WorkflowError::MappedToUnavailableStatus { from, to });
        }
    }
    Ok(())
}

/// The workflow a new project gets: "To do", "In progress" and "Done", with no allow-list.
#[must_use]
pub fn default_workflow_template(id: WorkflowId, ids: &impl IdSource, audit: Audit) -> Workflow {
    let todo = Rank::first();
    let in_progress = Rank::after(&todo);
    let done = Rank::after(&in_progress);
    let status = |name: &str, category, color: &str, rank| Status {
        id: ids.next_id(),
        name: name.to_owned(),
        category,
        color: color.to_owned(),
        rank,
        tombstone: None,
    };
    Workflow {
        id,
        name: "Default".to_owned(),
        statuses: vec![
            status("To do", StatusCategory::Todo, "#6b7280", todo),
            status(
                "In progress",
                StatusCategory::InProgress,
                "#3b82f6",
                in_progress,
            ),
            status("Done", StatusCategory::Done, "#22c55e", done),
        ],
        transitions: None,
        audit,
        tombstone: None,
    }
}

#[cfg(test)]
mod fixtures {
    use std::str::FromStr;

    use super::*;
    use crate::ids::PersonId;
    use crate::time::Timestamp;

    /// A well-formed `UUIDv7` whose last byte is `n`.
    pub fn id<T: FromStr>(n: u8) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("01900000-0000-7000-8000-0000000000{n:02x}")
            .parse()
            .unwrap()
    }

    pub fn audit() -> Audit {
        Audit::created(Timestamp::from_millis(1_000), id::<PersonId>(0x10))
    }

    pub fn tombstone() -> Tombstone {
        Tombstone::new(Timestamp::from_millis(2_000), id::<PersonId>(0x11))
    }

    /// The rank `slot` steps after the first rank.
    pub fn rank(slot: u8) -> Rank {
        let mut rank = Rank::first();
        for _ in 0..slot {
            rank = Rank::after(&rank);
        }
        rank
    }

    /// The status with ID `n`, ranked by `n`.
    pub fn status(n: u8, name: &str, category: StatusCategory, deleted: bool) -> Status {
        Status {
            id: id(n),
            name: name.to_owned(),
            category,
            color: "#000000".to_owned(),
            rank: rank(n),
            tombstone: deleted.then(tombstone),
        }
    }

    pub fn workflow(workflow_id: u8, statuses: Vec<Status>) -> Workflow {
        Workflow {
            id: id(workflow_id),
            name: "Flow".to_owned(),
            statuses,
            transitions: None,
            audit: audit(),
            tombstone: None,
        }
    }

    /// Statuses 1 "To do", 2 "In progress", 3 "Done".
    pub fn standard() -> Workflow {
        workflow(
            0x20,
            vec![
                status(1, "To do", StatusCategory::Todo, false),
                status(2, "In progress", StatusCategory::InProgress, false),
                status(3, "Done", StatusCategory::Done, false),
            ],
        )
    }
}

#[cfg(test)]
mod invariants {
    use super::fixtures::*;
    use super::*;
    use StatusCategory::{Done, InProgress, Todo};

    #[test]
    fn the_default_template_validates() {
        let ids = crate::ids::SeededIdSource::new(5);
        let template = default_workflow_template(id(0x20), &ids, audit());
        assert_eq!(template.validate(), Ok(()));
        let live = template.live_statuses();
        let names: Vec<&str> = live.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["To do", "In progress", "Done"]);
        let categories: Vec<_> = live.iter().map(|s| s.category).collect();
        assert_eq!(categories, [Todo, InProgress, Done]);
        assert_eq!(template.transitions, None);
    }

    #[test]
    fn the_standard_fixture_validates() {
        assert_eq!(standard().validate(), Ok(()));
    }

    #[test]
    fn a_workflow_without_a_live_todo_status_is_refused() {
        let none = workflow(1, vec![status(1, "Done", Done, false)]);
        assert_eq!(none.validate(), Err(WorkflowError::NoLiveTodoStatus));

        let deleted = workflow(
            1,
            vec![
                status(1, "To do", Todo, true),
                status(2, "Done", Done, false),
            ],
        );
        assert_eq!(deleted.validate(), Err(WorkflowError::NoLiveTodoStatus));
    }

    #[test]
    fn a_workflow_without_a_live_done_status_is_refused() {
        let none = workflow(1, vec![status(1, "To do", Todo, false)]);
        assert_eq!(none.validate(), Err(WorkflowError::NoLiveDoneStatus));

        let deleted = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, true),
                status(3, "Doing", InProgress, false),
            ],
        );
        assert_eq!(deleted.validate(), Err(WorkflowError::NoLiveDoneStatus));
    }

    #[test]
    fn missing_categories_lists_the_required_categories_without_a_live_status() {
        assert_eq!(standard().missing_categories(), []);
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, true),
                status(2, "Doing", InProgress, false),
                status(3, "Done", Done, true),
            ],
        );
        assert_eq!(flow.missing_categories(), [Todo, Done]);
    }

    #[test]
    fn an_edit_is_refused_for_a_required_category_it_takes_the_last_status_of_away() {
        let before = standard();
        let mut after = before.clone();
        after.statuses[0].tombstone = Some(tombstone());
        assert_eq!(
            after.validate_edit(&before),
            Err(WorkflowError::NoLiveTodoStatus)
        );
        let mut after = before.clone();
        after.statuses[2].category = InProgress;
        assert_eq!(
            after.validate_edit(&before),
            Err(WorkflowError::NoLiveDoneStatus)
        );
    }

    #[test]
    fn an_edit_of_a_workflow_that_lacks_a_category_is_judged_by_the_other_rules() {
        let before = workflow(
            1,
            vec![
                status(1, "To do", Todo, true),
                status(2, "Doing", InProgress, false),
                status(3, "Done", Done, false),
            ],
        );
        assert_eq!(before.validate(), Err(WorkflowError::NoLiveTodoStatus));
        let mut renamed = before.clone();
        renamed.name = "Renamed".to_owned();
        assert_eq!(renamed.validate_edit(&before), Ok(()));
        // The category it lacks is not held against it, but the one it has still is.
        let mut without_done = before.clone();
        without_done.statuses[2].category = InProgress;
        assert_eq!(
            without_done.validate_edit(&before),
            Err(WorkflowError::NoLiveDoneStatus)
        );
        // The other rules still apply.
        let mut empty = before.clone();
        empty.name = " ".to_owned();
        assert_eq!(empty.validate_edit(&before), Err(WorkflowError::EmptyName));
        let mut duplicate = before.clone();
        duplicate.statuses[1].name = "done".to_owned();
        assert_eq!(
            duplicate.validate_edit(&before),
            Err(WorkflowError::DuplicateStatusName("Done".to_owned()))
        );
    }
    #[test]
    fn duplicate_names_are_refused_case_insensitively() {
        for second in ["done", "DONE", " Done ", "Done"] {
            let flow = workflow(
                1,
                vec![
                    status(1, "To do", Todo, false),
                    status(2, "Done", Done, false),
                    status(3, second, InProgress, false),
                ],
            );
            assert!(
                matches!(flow.validate(), Err(WorkflowError::DuplicateStatusName(_))),
                "{second:?}"
            );
        }
    }

    #[test]
    fn a_deleted_status_does_not_reserve_its_name() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, true),
                status(3, "done", Done, false),
            ],
        );
        assert_eq!(flow.validate(), Ok(()));
    }

    #[test]
    fn blank_names_and_repeated_ids_are_refused() {
        let mut flow = standard();
        flow.name = "  ".to_owned();
        assert_eq!(flow.validate(), Err(WorkflowError::EmptyName));

        let mut flow = standard();
        flow.statuses[1].name = String::new();
        assert_eq!(flow.validate(), Err(WorkflowError::EmptyStatusName(id(2))));

        let mut flow = standard();
        flow.statuses[2].id = id(1);
        assert_eq!(
            flow.validate(),
            Err(WorkflowError::DuplicateStatusId(id(1)))
        );
    }

    #[test]
    fn a_transition_on_a_status_outside_the_workflow_is_refused() {
        let mut flow = standard();
        flow.transitions = Some(vec![(id(1), id(9))]);
        assert_eq!(
            flow.validate(),
            Err(WorkflowError::TransitionOnUnknownStatus(id(9)))
        );
        flow.transitions = Some(vec![(id(1), id(2))]);
        assert_eq!(flow.validate(), Ok(()));
    }

    #[test]
    fn serializes_its_field_names_and_category_spelling() {
        let flow = standard();
        let value = serde_json::to_value(&flow).unwrap();
        let mut names: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "audit",
                "id",
                "name",
                "statuses",
                "tombstone",
                "transitions"
            ]
        );
        assert_eq!(value["statuses"][1]["category"], "in_progress");
        assert_eq!(serde_json::from_value::<Workflow>(value).unwrap(), flow);
    }
}

#[cfg(test)]
mod transitions {
    use super::fixtures::*;
    use super::*;
    use StatusCategory::{Done, Todo};

    #[test]
    fn without_an_allow_list_every_move_between_live_statuses_is_allowed() {
        let flow = standard();
        for from in [1, 2, 3] {
            for to in [1, 2, 3] {
                assert_eq!(
                    check_transition(&flow, id(from), id(to)),
                    Ok(()),
                    "{from} to {to}"
                );
            }
        }
    }

    #[test]
    fn with_an_allow_list_only_the_listed_pairs_are_allowed() {
        let mut flow = standard();
        flow.transitions = Some(vec![(id(1), id(2))]);
        assert_eq!(check_transition(&flow, id(1), id(2)), Ok(()));
        assert_eq!(
            check_transition(&flow, id(1), id(3)),
            Err(WorkflowError::TransitionNotAllowed {
                from: id(1),
                to: id(3)
            })
        );
        assert_eq!(
            check_transition(&flow, id(2), id(1)),
            Err(WorkflowError::TransitionNotAllowed {
                from: id(2),
                to: id(1)
            })
        );
    }

    #[test]
    fn an_empty_allow_list_allows_nothing() {
        let mut flow = standard();
        flow.transitions = Some(Vec::new());
        assert!(check_transition(&flow, id(1), id(2)).is_err());
    }

    #[test]
    fn moving_to_a_deleted_status_is_always_refused() {
        let mut flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, false),
                status(3, "Old", Done, true),
            ],
        );
        assert_eq!(
            check_transition(&flow, id(1), id(3)),
            Err(WorkflowError::StatusNotLive(id(3)))
        );
        flow.transitions = Some(vec![(id(1), id(3))]);
        assert_eq!(
            check_transition(&flow, id(1), id(3)),
            Err(WorkflowError::StatusNotLive(id(3)))
        );
    }

    #[test]
    fn moving_from_a_deleted_or_foreign_status_is_refused() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, false),
                status(3, "Old", Done, true),
            ],
        );
        assert_eq!(
            check_transition(&flow, id(3), id(1)),
            Err(WorkflowError::StatusNotLive(id(3)))
        );
        assert_eq!(
            check_transition(&flow, id(9), id(1)),
            Err(WorkflowError::UnknownStatus(id(9)))
        );
        assert_eq!(
            check_transition(&flow, id(1), id(9)),
            Err(WorkflowError::UnknownStatus(id(9)))
        );
    }
}

#[cfg(test)]
mod delete_status {
    use super::fixtures::*;
    use super::*;
    use StatusCategory::{Done, Todo};

    fn two_done() -> Workflow {
        workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, false),
                status(3, "Released", Done, false),
            ],
        )
    }

    #[test]
    fn the_last_live_todo_or_done_status_cannot_be_deleted() {
        let mut flow = standard();
        for (n, category) in [(1, Todo), (3, Done)] {
            let before = flow.clone();
            assert_eq!(
                flow.delete_status(id(n), tombstone()),
                Err(WorkflowError::LastStatusOfCategory {
                    status: id(n),
                    category
                })
            );
            assert_eq!(flow, before, "a refused delete changes nothing");
        }
    }

    #[test]
    fn one_of_two_done_statuses_can_be_deleted_and_then_the_other_cannot() {
        let mut flow = two_done();
        assert_eq!(flow.delete_status(id(2), tombstone()), Ok(()));
        assert!(!flow.status(id(2)).unwrap().is_live());
        assert_eq!(flow.validate(), Ok(()));
        assert_eq!(
            flow.delete_status(id(3), tombstone()),
            Err(WorkflowError::LastStatusOfCategory {
                status: id(3),
                category: Done
            })
        );
    }

    #[test]
    fn a_deleted_status_does_not_count_when_the_last_one_is_checked() {
        let mut flow = two_done();
        flow.statuses[1].tombstone = Some(tombstone());
        assert!(flow.check_delete_status(id(3)).is_err());
    }

    #[test]
    fn the_only_in_progress_status_can_be_deleted() {
        let mut flow = standard();
        assert_eq!(flow.delete_status(id(2), tombstone()), Ok(()));
        assert_eq!(flow.validate(), Ok(()));
        assert_eq!(flow.live_statuses().len(), 2);
    }

    #[test]
    fn deleting_records_the_audit_and_the_tombstone() {
        let mut flow = two_done();
        let stone = tombstone();
        flow.delete_status(id(2), stone).unwrap();
        assert_eq!(flow.status(id(2)).unwrap().tombstone, Some(stone));
        assert_eq!(flow.audit.updated_at, stone.deleted_at);
        assert_eq!(flow.audit.updated_by, stone.deleted_by);
        assert_eq!(flow.audit.created_at, audit().created_at);
    }

    #[test]
    fn an_unknown_or_already_deleted_status_cannot_be_deleted() {
        let mut flow = two_done();
        assert_eq!(
            flow.delete_status(id(9), tombstone()),
            Err(WorkflowError::UnknownStatus(id(9)))
        );
        flow.delete_status(id(2), tombstone()).unwrap();
        assert_eq!(
            flow.delete_status(id(2), tombstone()),
            Err(WorkflowError::StatusNotLive(id(2)))
        );
    }
}

#[cfg(test)]
mod fallback_for_deleted_status {
    use proptest::prelude::*;

    use super::fixtures::*;
    use super::*;
    use StatusCategory::{Done, InProgress, Todo};

    #[test]
    fn a_live_status_resolves_to_itself() {
        assert_eq!(fallback_status(&standard(), id(2), None), Some(id(2)));
    }

    #[test]
    fn a_deleted_status_resolves_to_the_first_live_status_of_its_category() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Doing", InProgress, true),
                status(3, "Review", InProgress, false),
                status(4, "Testing", InProgress, false),
                status(5, "Done", Done, false),
            ],
        );
        assert_eq!(fallback_status(&flow, id(2), None), Some(id(3)));
    }

    #[test]
    fn a_category_with_no_live_status_resolves_to_the_initial_status() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Doing", InProgress, true),
                status(3, "Done", Done, false),
            ],
        );
        assert_eq!(fallback_status(&flow, id(2), None), Some(id(1)));
    }

    #[test]
    fn a_status_of_another_workflow_resolves_by_its_category() {
        let flow = standard();
        let previous = workflow(
            0x21,
            vec![
                status(0x41, "Open", Todo, false),
                status(0x42, "Shipped", Done, false),
                status(0x43, "Blocked", InProgress, false),
            ],
        );
        assert_eq!(
            fallback_status(&flow, id(0x42), Some(&previous)),
            Some(id(3))
        );
        assert_eq!(
            fallback_status(&flow, id(0x43), Some(&previous)),
            Some(id(2))
        );
        assert_eq!(
            fallback_status(&flow, id(0x41), Some(&previous)),
            Some(id(1))
        );
    }

    #[test]
    fn a_status_found_among_all_workflows_resolves_by_the_category_of_its_owner() {
        let flow = standard();
        let previous = workflow(
            0x21,
            vec![
                status(0x41, "Open", Todo, false),
                status(0x42, "Shipped", Done, false),
                status(0x43, "Blocked", InProgress, false),
            ],
        );
        let unrelated = workflow(0x22, vec![status(0x51, "Other", Done, false)]);
        let all = [unrelated, previous, flow.clone()];
        let shown = |held| fallback_status_among(&flow, id(held), &all);
        assert_eq!(shown(0x42), Some(id(3)), "done stays done");
        assert_eq!(shown(0x43), Some(id(2)), "in progress stays in progress");
        assert_eq!(shown(0x41), Some(id(1)));
        assert_eq!(shown(2), Some(id(2)), "a live status is itself");
        assert_eq!(shown(0x77), Some(id(1)), "unknown: the initial status");
    }

    #[test]
    fn a_status_deleted_from_the_workflow_resolves_by_its_own_category_among_all() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Doing", InProgress, true),
                status(3, "Review", InProgress, false),
                status(4, "Done", Done, false),
            ],
        );
        assert_eq!(
            fallback_status_among(&flow, id(2), std::iter::empty()),
            Some(id(3))
        );
    }

    #[test]
    fn two_workflows_holding_one_status_id_resolve_to_the_lowest_workflow_id() {
        let flow = standard();
        let low = workflow(0x21, vec![status(0x42, "Shipped", Done, false)]);
        let high = workflow(0x22, vec![status(0x42, "Holding", InProgress, false)]);
        let forward = [low.clone(), high.clone()];
        let backward = [high, low];
        assert_eq!(
            fallback_status_among(&flow, id(0x42), &forward),
            Some(id(3))
        );
        assert_eq!(
            fallback_status_among(&flow, id(0x42), &backward),
            Some(id(3))
        );
    }

    #[test]
    fn another_workflows_status_without_a_matching_category_resolves_to_the_initial_status() {
        let flow = workflow(
            1,
            vec![
                status(1, "To do", Todo, false),
                status(2, "Done", Done, false),
            ],
        );
        let previous = workflow(0x21, vec![status(0x43, "Blocked", InProgress, false)]);
        assert_eq!(
            fallback_status(&flow, id(0x43), Some(&previous)),
            Some(id(1))
        );
    }

    #[test]
    fn a_status_nobody_knows_resolves_to_the_initial_status() {
        assert_eq!(fallback_status(&standard(), id(0x77), None), Some(id(1)));
    }

    #[test]
    fn statuses_with_equal_ranks_are_ordered_by_id_whatever_their_list_order() {
        let mut flow = standard();
        flow.statuses.push(Status {
            id: id(0x05),
            name: "Backlog".to_owned(),
            category: Todo,
            color: String::new(),
            rank: flow.statuses[0].rank.clone(),
            tombstone: None,
        });
        assert_eq!(initial_status(&flow), Some(id(1)));
        flow.statuses.reverse();
        assert_eq!(initial_status(&flow), Some(id(1)));
        let order: Vec<StatusId> = flow.live_statuses().iter().map(|s| s.id).collect();
        assert_eq!(order, [id(1), id(5), id(2), id(3)]);
    }

    #[test]
    fn a_workflow_without_a_live_todo_status_has_no_initial_status() {
        let flow = workflow(1, vec![status(1, "Done", Done, false)]);
        assert_eq!(initial_status(&flow), None);
        assert_eq!(fallback_status(&flow, id(9), None), None);
    }

    #[test]
    fn the_initial_status_is_the_first_live_todo_by_rank() {
        let flow = workflow(
            1,
            vec![
                status(1, "Triage", Todo, true),
                status(2, "Backlog", Todo, false),
                status(3, "Ready", Todo, false),
                status(4, "Done", Done, false),
            ],
        );
        assert_eq!(initial_status(&flow), Some(id(2)));
    }

    fn category() -> impl Strategy<Value = StatusCategory> {
        prop_oneof![Just(Todo), Just(InProgress), Just(Done)]
    }

    /// `(category, deleted, rank slot)` per status; few slots, so ranks tie often.
    fn spec() -> impl Strategy<Value = Vec<(StatusCategory, bool, u8)>> {
        prop::collection::vec((category(), any::<bool>(), 0u8..4), 0..10)
    }

    fn build(workflow_id: u8, first_id: u8, spec: &[(StatusCategory, bool, u8)]) -> Workflow {
        let statuses = spec
            .iter()
            .enumerate()
            .map(|(i, &(category, deleted, slot))| {
                let n = first_id + u8::try_from(i).unwrap();
                let mut s = status(n, &format!("S{i}"), category, deleted);
                s.rank = rank(slot);
                s
            })
            .collect();
        workflow(workflow_id, statuses)
    }

    proptest! {
        #[test]
        fn any_combination_of_deleted_statuses_resolves_without_panicking(
            current in spec(),
            previous in spec(),
            probe in 0u8..40,
        ) {
            let flow = build(0x20, 0x01, &current);
            let old = build(0x21, 0x20, &previous);
            let probe: StatusId = id(probe);

            let resolved = fallback_status(&flow, probe, Some(&old));

            let ordered = flow.live_statuses();
            let reference_initial = ordered.iter().find(|s| s.category == Todo).map(|s| s.id);
            prop_assert_eq!(initial_status(&flow), reference_initial);

            let live_probe = ordered.iter().find(|s| s.id == probe).map(|s| s.id);
            let known_category = flow
                .status(probe)
                .or_else(|| old.status(probe))
                .map(|s| s.category);
            let expected = live_probe.or_else(|| {
                known_category
                    .and_then(|c| ordered.iter().find(|s| s.category == c).map(|s| s.id))
                    .or(reference_initial)
            });
            prop_assert_eq!(resolved, expected);

            if let Some(found) = resolved {
                prop_assert!(flow.live_status(found).is_ok());
            }
            if flow.validate().is_ok() {
                prop_assert!(resolved.is_some());
            }

            let mut reversed = flow.clone();
            reversed.statuses.reverse();
            prop_assert_eq!(fallback_status(&reversed, probe, Some(&old)), resolved);
        }
    }
}

#[cfg(test)]
mod status_mapping {
    use super::fixtures::*;
    use super::*;
    use StatusCategory::{Done, InProgress, Todo};

    fn old() -> Workflow {
        standard()
    }

    fn new() -> Workflow {
        workflow(
            0x21,
            vec![
                status(0x41, "Open", Todo, false),
                status(0x42, "Closed", Done, false),
                status(0x43, "Gone", InProgress, true),
            ],
        )
    }

    fn set(ids: &[u8]) -> BTreeSet<StatusId> {
        ids.iter().map(|&n| id(n)).collect()
    }

    fn map(pairs: &[(u8, u8)]) -> BTreeMap<StatusId, StatusId> {
        pairs.iter().map(|&(a, b)| (id(a), id(b))).collect()
    }

    #[test]
    fn a_complete_mapping_is_accepted() {
        let mapping = map(&[(1, 0x41), (2, 0x41), (3, 0x42)]);
        assert_eq!(
            validate_status_mapping(&old(), &new(), &mapping, &set(&[1, 2, 3])),
            Ok(())
        );
    }

    #[test]
    fn only_the_statuses_in_use_need_a_mapping() {
        let mapping = map(&[(1, 0x41)]);
        assert_eq!(
            validate_status_mapping(&old(), &new(), &mapping, &set(&[1])),
            Ok(())
        );
        assert_eq!(
            validate_status_mapping(&old(), &new(), &BTreeMap::new(), &BTreeSet::new()),
            Ok(())
        );
    }

    #[test]
    fn a_used_status_left_unmapped_is_refused() {
        let mapping = map(&[(1, 0x41), (3, 0x42)]);
        assert_eq!(
            validate_status_mapping(&old(), &new(), &mapping, &set(&[1, 2, 3])),
            Err(WorkflowError::UnmappedStatus(id(2)))
        );
    }

    #[test]
    fn a_mapping_to_a_deleted_or_unknown_status_is_refused() {
        for target in [0x43, 0x99] {
            let mapping = map(&[(1, 0x41), (2, target), (3, 0x42)]);
            assert_eq!(
                validate_status_mapping(&old(), &new(), &mapping, &set(&[1, 2, 3])),
                Err(WorkflowError::MappedToUnavailableStatus {
                    from: id(2),
                    to: id(target)
                })
            );
        }
    }

    #[test]
    fn a_mapping_into_the_old_workflow_is_refused() {
        let mapping = map(&[(1, 2)]);
        assert_eq!(
            validate_status_mapping(&old(), &new(), &mapping, &set(&[1])),
            Err(WorkflowError::MappedToUnavailableStatus {
                from: id(1),
                to: id(2)
            })
        );
    }

    #[test]
    fn switching_to_the_same_or_a_deleted_workflow_is_refused() {
        let mapping = map(&[(1, 1)]);
        assert_eq!(
            validate_status_mapping(&old(), &old(), &mapping, &set(&[1])),
            Err(WorkflowError::SameWorkflow)
        );
        let mut gone = new();
        gone.tombstone = Some(tombstone());
        assert_eq!(
            validate_status_mapping(&old(), &gone, &map(&[(1, 0x41)]), &set(&[1])),
            Err(WorkflowError::NewWorkflowDeleted(gone.id))
        );
    }
}

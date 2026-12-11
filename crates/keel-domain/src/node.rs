//! The node: one entry of the movable tree. Projects, epics, tasks and subtasks share one stored
//! shape; the fields that belong to only one side are checked by [`Node::validate`], not by
//! separate types, so a node can move between kinds of container without a conversion.
//!
//! The description is a Markdown text container in the document, not a field of this struct.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::attachment::AttachmentRef;
use crate::audit::{Audit, Tombstone};
use crate::ids::{FieldId, NodeId, PersonId, StatusId, WorkflowId};
use crate::keys::{ItemKey, NodeKey};
use crate::rank::Rank;
use crate::time::LocalDate;

/// The longest title, in characters.
pub const TITLE_MAX_CHARS: usize = 500;

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Project,
    Epic,
    Task,
    Subtask,
}

impl NodeKind {
    /// Whether nodes of this kind are roots of the tree. Only projects are.
    #[must_use]
    pub const fn is_root(self) -> bool {
        matches!(self, Self::Project)
    }
}

/// How urgent an item is. A node without one has no priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    Medium,
    High,
    Urgent,
}

/// Why a node is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodeError {
    #[error("the title is empty")]
    EmptyTitle,
    #[error("the title has {chars} characters, more than {TITLE_MAX_CHARS}")]
    TitleTooLong { chars: usize },
    #[error("the due date {due} is before the start date {start}")]
    DueBeforeStart { start: LocalDate, due: LocalDate },
    #[error("a project has no status")]
    StatusOnProject,
    #[error("a project has no key aliases")]
    AliasesOnProject,
    #[error("status {0} is not a live status")]
    UnknownStatus(StatusId),
    #[error("assignee {0} is not a live person")]
    UnknownAssignee(PersonId),
    #[error("the key {key} does not fit a node of kind {kind:?}")]
    KeyDoesNotFitKind { key: NodeKey, kind: NodeKind },
    #[error("an item has no {field}; only a project does")]
    ProjectOnlyField { field: &'static str },
    #[error("a project needs an item counter of 1 or more")]
    InvalidItemCounter,
}

/// What validation needs to know about the rest of the document. It is a trait so the domain
/// stays free of storage; the command layer implements it over the document, scoping the status
/// check to the workflow of the node's project.
pub trait NodeLookup {
    fn is_live_person(&self, person: PersonId) -> bool;
    fn is_live_status(&self, status: StatusId) -> bool;
}

/// A node of the tree.
///
/// `field_values` holds each custom field's value as the raw JSON the document stores; the typed
/// value model arrives with the custom field definitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    pub title: String,
    /// A project's prefix, or an item's numbered key.
    pub key: NodeKey,
    /// Earlier keys of an item that was renumbered after a merge; they still resolve to it.
    pub key_aliases: Vec<ItemKey>,
    /// Items only: the item's status in its project's workflow.
    pub status: Option<StatusId>,
    /// Projects only: the workflow the project's items follow.
    pub workflow: Option<WorkflowId>,
    /// Projects only: the custom fields enabled for the project's items, in display order.
    pub enabled_fields: Vec<FieldId>,
    /// Projects only: the number the next item of the project gets.
    pub next_item_number: Option<u32>,
    pub assignees: BTreeSet<PersonId>,
    pub start_date: Option<LocalDate>,
    pub due_date: Option<LocalDate>,
    pub priority: Option<Priority>,
    pub rank: Rank,
    // Left out of the TypeScript type: `serde_json::Value` holds 64-bit integers, which ADR-0008
    // forbids on the wire type. Serialization is unchanged; the typed value model that replaces
    // the raw JSON brings the field back.
    #[cfg_attr(feature = "specta", specta(skip))]
    pub field_values: BTreeMap<FieldId, serde_json::Value>,
    pub attachments: Vec<AttachmentRef>,
    pub audit: Audit,
    pub tombstone: Option<Tombstone>,
}

impl Node {
    /// Whether the node has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }

    /// Checks the node against the domain rules and returns the first one it breaks.
    ///
    /// Rules that need the tree (the parent's kind, the key's prefix matching the project, the
    /// status belonging to the project's workflow) belong to the commands; `lookup` answers only
    /// whether a person or status is live.
    ///
    /// # Errors
    ///
    /// A [`NodeError`] naming the first rule the node breaks.
    pub fn validate(&self, lookup: &impl NodeLookup) -> Result<(), NodeError> {
        self.validate_title()?;
        self.validate_kind_fields()?;
        if let (Some(start), Some(due)) = (self.start_date, self.due_date)
            && due < start
        {
            return Err(NodeError::DueBeforeStart { start, due });
        }
        if let Some(status) = self.status
            && !lookup.is_live_status(status)
        {
            return Err(NodeError::UnknownStatus(status));
        }
        if let Some(missing) = self
            .assignees
            .iter()
            .find(|person| !lookup.is_live_person(**person))
        {
            return Err(NodeError::UnknownAssignee(*missing));
        }
        Ok(())
    }

    fn validate_title(&self) -> Result<(), NodeError> {
        if self.title.trim().is_empty() {
            return Err(NodeError::EmptyTitle);
        }
        let chars = self.title.chars().count();
        if chars > TITLE_MAX_CHARS {
            return Err(NodeError::TitleTooLong { chars });
        }
        Ok(())
    }

    fn validate_kind_fields(&self) -> Result<(), NodeError> {
        let key_fits = matches!(
            (&self.key, self.kind.is_root()),
            (NodeKey::Project(_), true) | (NodeKey::Item(_), false)
        );
        if !key_fits {
            return Err(NodeError::KeyDoesNotFitKind {
                key: self.key.clone(),
                kind: self.kind,
            });
        }
        if self.kind.is_root() {
            if self.status.is_some() {
                return Err(NodeError::StatusOnProject);
            }
            if !self.key_aliases.is_empty() {
                return Err(NodeError::AliasesOnProject);
            }
            if self.next_item_number.is_none_or(|next| next == 0) {
                return Err(NodeError::InvalidItemCounter);
            }
        } else {
            let project_only = [
                ("workflow", self.workflow.is_some()),
                ("enabled_fields", !self.enabled_fields.is_empty()),
                ("next_item_number", self.next_item_number.is_some()),
            ];
            if let Some((field, _)) = project_only.into_iter().find(|(_, set)| *set) {
                return Err(NodeError::ProjectOnlyField { field });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod fixtures {
    use std::str::FromStr;

    use super::*;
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

    pub fn date(year: u16, month: u8, day: u8) -> LocalDate {
        LocalDate::new(year, month, day).unwrap()
    }

    pub fn audit() -> Audit {
        Audit::created(Timestamp::from_millis(1_000), id(0x10))
    }

    pub fn project() -> Node {
        Node {
            id: id(1),
            kind: NodeKind::Project,
            title: "Keel".to_owned(),
            key: "KEEL".parse().unwrap(),
            key_aliases: Vec::new(),
            status: None,
            workflow: Some(id(0x20)),
            enabled_fields: vec![id(0x30)],
            next_item_number: Some(4),
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: audit(),
            tombstone: None,
        }
    }

    pub fn item(kind: NodeKind, n: u8, number: u32) -> Node {
        Node {
            id: id(n),
            kind,
            title: format!("Item {number}"),
            key: format!("KEEL-{number}").parse().unwrap(),
            key_aliases: Vec::new(),
            status: Some(id(0x40)),
            workflow: None,
            enabled_fields: Vec::new(),
            next_item_number: None,
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: audit(),
            tombstone: None,
        }
    }

    pub fn epic() -> Node {
        let mut epic = item(NodeKind::Epic, 2, 1);
        epic.title = "Core model".to_owned();
        epic.assignees = BTreeSet::from([id(0x11)]);
        epic.start_date = Some(date(2026, 3, 1));
        epic.due_date = Some(date(2026, 3, 31));
        epic.priority = Some(Priority::High);
        epic
    }

    pub fn task() -> Node {
        let mut task = item(NodeKind::Task, 3, 2);
        task.key_aliases = vec!["KEEL-9".parse().unwrap()];
        task.field_values = BTreeMap::from([(id(0x30), serde_json::json!("v1"))]);
        task.attachments = vec![
            AttachmentRef::new(
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "spec.pdf",
                12,
                "application/pdf",
                id(0x10),
                Timestamp::from_millis(2_000),
            )
            .unwrap(),
        ];
        task
    }

    pub fn subtask() -> Node {
        let mut subtask = item(NodeKind::Subtask, 4, 3);
        subtask.priority = Some(Priority::Low);
        subtask.tombstone = Some(Tombstone::new(Timestamp::from_millis(3_000), id(0x10)));
        subtask
    }
}

#[cfg(test)]
mod validation {
    use super::fixtures::{date, id, item, project};
    use super::*;

    struct Known {
        persons: Vec<PersonId>,
        statuses: Vec<StatusId>,
    }

    impl NodeLookup for Known {
        fn is_live_person(&self, person: PersonId) -> bool {
            self.persons.contains(&person)
        }

        fn is_live_status(&self, status: StatusId) -> bool {
            self.statuses.contains(&status)
        }
    }

    fn known() -> Known {
        Known {
            persons: vec![id(0x11), id(0x12)],
            statuses: vec![id(0x40)],
        }
    }

    fn task() -> Node {
        item(NodeKind::Task, 3, 2)
    }

    #[test]
    fn every_kind_of_well_formed_node_validates() {
        let known = known();
        assert_eq!(project().validate(&known), Ok(()));
        for kind in [NodeKind::Epic, NodeKind::Task, NodeKind::Subtask] {
            assert_eq!(item(kind, 5, 7).validate(&known), Ok(()), "{kind:?}");
        }
    }

    #[test]
    fn an_item_with_no_dates_and_no_assignees_validates() {
        let node = task();
        assert!(node.start_date.is_none() && node.due_date.is_none());
        assert!(node.assignees.is_empty());
        assert_eq!(node.validate(&known()), Ok(()));
    }

    #[test]
    fn an_empty_or_whitespace_title_is_refused() {
        for title in ["", " ", "\t\n  "] {
            let mut node = task();
            node.title = title.to_owned();
            assert_eq!(node.validate(&known()), Err(NodeError::EmptyTitle));
        }
    }

    #[test]
    fn a_title_over_500_characters_is_refused() {
        let mut node = task();
        node.title = "x".repeat(TITLE_MAX_CHARS);
        assert_eq!(node.validate(&known()), Ok(()));
        node.title = "x".repeat(TITLE_MAX_CHARS + 1);
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::TitleTooLong { chars: 501 })
        );
    }

    #[test]
    fn the_title_limit_counts_characters_not_bytes() {
        let mut node = task();
        node.title = "é".repeat(TITLE_MAX_CHARS);
        assert!(node.title.len() > TITLE_MAX_CHARS);
        assert_eq!(node.validate(&known()), Ok(()));
    }

    #[test]
    fn a_due_date_before_the_start_date_is_refused() {
        let mut node = task();
        node.start_date = Some(date(2026, 3, 10));
        node.due_date = Some(date(2026, 3, 9));
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::DueBeforeStart {
                start: date(2026, 3, 10),
                due: date(2026, 3, 9),
            })
        );
    }

    #[test]
    fn equal_dates_and_a_single_date_are_accepted() {
        let mut node = task();
        node.start_date = Some(date(2026, 3, 10));
        node.due_date = Some(date(2026, 3, 10));
        assert_eq!(node.validate(&known()), Ok(()));
        node.start_date = None;
        assert_eq!(node.validate(&known()), Ok(()));
        node.start_date = Some(date(2026, 3, 10));
        node.due_date = None;
        assert_eq!(node.validate(&known()), Ok(()));
    }

    #[test]
    fn a_status_on_a_project_is_refused() {
        let mut node = project();
        node.status = Some(id(0x40));
        assert_eq!(node.validate(&known()), Err(NodeError::StatusOnProject));
    }

    #[test]
    fn an_item_status_that_is_not_live_is_refused() {
        let mut node = task();
        node.status = Some(id(0x41));
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::UnknownStatus(id(0x41)))
        );
    }

    #[test]
    fn an_assignee_that_is_not_a_live_person_is_refused() {
        let mut node = task();
        node.assignees = BTreeSet::from([id(0x11), id(0x13)]);
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::UnknownAssignee(id(0x13)))
        );
        node.assignees = BTreeSet::from([id(0x11), id(0x12)]);
        assert_eq!(node.validate(&known()), Ok(()));
    }

    #[test]
    fn a_key_of_the_wrong_shape_for_the_kind_is_refused() {
        let mut node = project();
        node.key = "KEEL-1".parse().unwrap();
        assert!(matches!(
            node.validate(&known()),
            Err(NodeError::KeyDoesNotFitKind {
                kind: NodeKind::Project,
                ..
            })
        ));
        let mut node = task();
        node.key = "KEEL".parse().unwrap();
        assert!(matches!(
            node.validate(&known()),
            Err(NodeError::KeyDoesNotFitKind {
                kind: NodeKind::Task,
                ..
            })
        ));
    }

    #[test]
    fn project_only_fields_on_an_item_are_refused() {
        let mut node = task();
        node.workflow = Some(id(0x20));
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::ProjectOnlyField { field: "workflow" })
        );
        let mut node = task();
        node.enabled_fields = vec![id(0x30)];
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::ProjectOnlyField {
                field: "enabled_fields"
            })
        );
        let mut node = task();
        node.next_item_number = Some(1);
        assert_eq!(
            node.validate(&known()),
            Err(NodeError::ProjectOnlyField {
                field: "next_item_number"
            })
        );
    }

    #[test]
    fn key_aliases_on_a_project_are_refused() {
        let mut node = project();
        node.key_aliases = vec!["KEEL-3".parse().unwrap()];
        assert_eq!(node.validate(&known()), Err(NodeError::AliasesOnProject));
    }

    #[test]
    fn a_project_needs_an_item_counter_of_one_or_more() {
        for counter in [None, Some(0)] {
            let mut node = project();
            node.next_item_number = counter;
            assert_eq!(node.validate(&known()), Err(NodeError::InvalidItemCounter));
        }
    }
}

#[cfg(test)]
mod serde_shape {
    use super::fixtures::{epic, project, subtask, task};
    use super::*;

    const SNAPSHOT: &str = include_str!("snapshots/nodes.json");

    fn one_of_each_kind() -> Vec<Node> {
        vec![project(), epic(), task(), subtask()]
    }

    #[test]
    fn the_json_shape_of_one_node_of_each_kind_is_fixed() {
        let expected: serde_json::Value = serde_json::from_str(SNAPSHOT).unwrap();
        assert_eq!(serde_json::to_value(one_of_each_kind()).unwrap(), expected);
    }

    #[test]
    fn the_snapshot_reads_back_into_the_same_nodes() {
        let nodes: Vec<Node> = serde_json::from_str(SNAPSHOT).unwrap();
        assert_eq!(nodes, one_of_each_kind());
    }
}

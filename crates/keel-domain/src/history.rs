//! History: who changed which entity, when, through which client and command, field by field.
//!
//! History is not stored apart from the document: `keel-store` derives it from the CRDT change
//! log and the [`CommitMeta`](crate::CommitMeta) each command's commit carries, and the index
//! materializes it for the activity views. This module holds the types both sides share.
//!
//! # What an entry is
//!
//! A [`HistoryRecord`] is what one commit did to one entity: a command that changes a task and
//! its project makes two. A commit is the unit one command writes; the CRDT library may store a
//! large commit as several consecutive changes of one peer, which carry the same metadata, and
//! the record covers all of them (the module docs of `keel-store` say how they are found). The
//! record is a function of the commit and of the commit's own causal parents only, so it is equal
//! on every replica and after a rebuild, however the commits were merged. [`HistoryEntry`] is a
//! record with the kind of its author resolved at read time.
//!
//! What history cannot describe is not left out and is not an error; it is listed under
//! [`HistoryEntity::Unplaced`], attributed like any other record, in one of two forms:
//!
//! * A container or value it cannot place (a container it does not know, a value of an
//!   unexpected shape or size): one change per such container, saying why, and whatever else
//!   the commit did is listed under its own entities as usual.
//! * A commit that acts on a container nested deeper than history reads, or that the library
//!   cannot diff: one `Unplaced` record with one change, named `commit`, for the whole commit,
//!   and nothing else of that commit is described.
//!
//! A record keeps at most [`MAX_FIELD_CHANGES_PER_RECORD`] changes, ending in a change named `…`
//! that counts the ones left out.
//!
//! # Who made the change
//!
//! The author is the one the commit's metadata names, never the one the writing peer belongs to:
//! a migration runs under the peer slot of whoever opened the workspace and is authored by
//! [`SYSTEM_PERSON`](crate::SYSTEM_PERSON). Only a commit without readable metadata is
//! attributed through the document's `peers` map ([`Attribution::Peer`]); one the `peers` map
//! does not know either is attributed to the system person with [`Attribution::Unknown`], so it
//! still appears. A person's ID is the fact stored: an entry's author kind is resolved when
//! history is read, and names are not part of an entry (a client resolves the ID, deleted people
//! included), so a renamed or deleted person shows under the same ID.
//!
//! # Old and new values
//!
//! `old` is the value the field held in the state the commit's own causal parents describe (not
//! in the state of the replica that happens to read it), `new` the value the commit left; `null`
//! stands for no value, so a created entity has no `old` and a cleared field no `new`. Values are
//! the stored JSON, so a custom field value keeps its type tag (`{"type": "text", "value": ..}`),
//! whether or not the field has that type now. A deletion is the field `deleted` going from
//! `false` to `true`; a move is the fields `parent` and `position`. A text or list that changed
//! has no values: its [`FieldChange::delta`] counts the characters or entries added and removed,
//! so a description is never copied into history. The audit fields (`created_*`, `updated_*`,
//! `deleted_*`) are not listed: they restate the entry's own author and time.
//!
//! Every value is bounded by [`MAX_HISTORY_VALUE_CHARS`].

use serde::{Deserialize, Serialize};

use crate::author::Client;
use crate::filter::{FilterError, MAX_PAGE_LIMIT, Page};
use crate::ids::{
    CommandId, DependencyId, FieldId, NodeId, PeerId, PersonId, ViewId, WorkflowId, WorkspaceId,
};
use crate::person::PersonKind;
use crate::time::Timestamp;

/// The longest value, as JSON text in characters, a [`FieldChange`] keeps whole.
pub const MAX_HISTORY_VALUE_CHARS: usize = 256;

/// The most field changes one record keeps; a record with more ends in a change named `…` that
/// says how many were left out (see [`cap_changes`]).
pub const MAX_FIELD_CHANGES_PER_RECORD: usize = 1_000;

/// The deepest nesting of lists and maps in a stored value history reads (the value itself is one
/// level). Stored values are a type tag and a value, or a list of IDs: a value nested deeper than
/// this is not data Keel wrote.
pub const MAX_HISTORY_VALUE_DEPTH: usize = 16;

/// The largest value history reads, counted as its nodes plus the UTF-8 bytes of its strings and
/// map keys (a text of [`MAX_TEXT_CHARS`](crate::MAX_TEXT_CHARS) characters is at most four times
/// that).
pub const MAX_HISTORY_VALUE_SIZE: usize = 65_536;

/// An entity that has history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
#[non_exhaustive]
pub enum HistoryEntity {
    Workspace(WorkspaceId),
    Person(PersonId),
    /// A workflow; the changes of its statuses are listed under it as `statuses.<id>.<field>`.
    Workflow(WorkflowId),
    /// A custom field; the changes of its options are listed under it as `options.<id>.<field>`.
    Field(FieldId),
    /// A saved view; every property of its row is listed under it by its key (`name`, `filter`,
    /// `rank`, ...).
    View(ViewId),
    /// A dependency; every property of its row is listed under it by its key (`from`, `to`,
    /// `kind`, and `deleted` when it is removed or brought back).
    Dependency(DependencyId),
    /// A project, epic, task or subtask.
    Node(NodeId),
    /// What a commit wrote that history cannot place under an entity. Its changes name the
    /// container (`field`) and say why in `new`. A commit that acts on a container nested deeper
    /// than history reads is one change named `commit` and is described by nothing else. There is
    /// at most one such record per commit.
    Unplaced,
}

impl HistoryEntity {
    /// The tag the index stores the kind under.
    #[must_use]
    pub const fn kind_tag(&self) -> &'static str {
        match self {
            Self::Workspace(_) => "workspace",
            Self::Person(_) => "person",
            Self::Workflow(_) => "workflow",
            Self::Field(_) => "field",
            Self::View(_) => "view",
            Self::Dependency(_) => "dependency",
            Self::Node(_) => "node",
            Self::Unplaced => "unplaced",
        }
    }

    /// The entity's ID as text.
    #[must_use]
    pub fn id_text(&self) -> String {
        match self {
            Self::Workspace(id) => id.to_string(),
            Self::Person(id) => id.to_string(),
            Self::Workflow(id) => id.to_string(),
            Self::Field(id) => id.to_string(),
            Self::View(id) => id.to_string(),
            Self::Dependency(id) => id.to_string(),
            Self::Node(id) => id.to_string(),
            Self::Unplaced => "-".to_owned(),
        }
    }

    /// The entity a stored kind tag and ID name; `None` for a tag this version does not know
    /// or an ID that is not one.
    #[must_use]
    pub fn from_parts(kind_tag: &str, id: &str) -> Option<Self> {
        Some(match kind_tag {
            "workspace" => Self::Workspace(id.parse().ok()?),
            "person" => Self::Person(id.parse().ok()?),
            "workflow" => Self::Workflow(id.parse().ok()?),
            "field" => Self::Field(id.parse().ok()?),
            "view" => Self::View(id.parse().ok()?),
            "dependency" => Self::Dependency(id.parse().ok()?),
            "node" => Self::Node(id.parse().ok()?),
            "unplaced" if id == "-" => Self::Unplaced,
            _ => return None,
        })
    }
}

/// How the author of an entry was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    /// The commit's own metadata names the author. Every commit a Keel command makes.
    Commit,
    /// The commit has no readable metadata; the author is the person the `peers` map credits
    /// the writing peer to.
    Peer,
    /// Neither the commit nor the `peers` map says who wrote it: the author shown is the system
    /// person, as a placeholder.
    Unknown,
}

impl Attribution {
    /// The tag the index stores.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Peer => "peer",
            Self::Unknown => "unknown",
        }
    }

    /// The attribution a stored tag names.
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "commit" => Some(Self::Commit),
            "peer" => Some(Self::Peer),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// What kind of identity an author is, as the workspace's people say now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum AuthorKind {
    Human,
    Agent,
    /// The system person: migrations and normalization.
    System,
    /// A person the workspace has no row for, or an author that was never established
    /// ([`Attribution::Unknown`]).
    Unknown,
}

impl AuthorKind {
    /// The kind of `person`, given the kind its row says (`None` without a row) and how the
    /// author was found.
    #[must_use]
    pub fn resolve(person: PersonId, row: Option<PersonKind>, attribution: Attribution) -> Self {
        if attribution == Attribution::Unknown {
            return Self::Unknown;
        }
        if person == crate::ids::SYSTEM_PERSON {
            return Self::System;
        }
        match row {
            Some(PersonKind::Human) => Self::Human,
            Some(PersonKind::Agent) => Self::Agent,
            None => Self::Unknown,
        }
    }
}

/// The commit a record comes from, named by its first change (the library may store a large
/// commit as several consecutive changes of one peer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HistoryChange {
    /// The peer that wrote the commit.
    pub peer: PeerId,
    /// The counter of the commit's first operation: with `peer`, it names the commit on every
    /// replica.
    pub counter: i32,
    /// The Lamport time of the commit's first operation: later than that of every change it
    /// builds on, the same on every replica. It orders entries that carry the same `ts`.
    pub lamport: u32,
}

/// The characters or entries a text or a list gained and lost in one commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SizeDelta {
    pub added: u32,
    pub removed: u32,
}

/// One field an entity's commit changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FieldChange {
    /// The field. Fields of an entity's sub-rows are prefixed by their place (`fields.<id>` for
    /// the custom values of a node, `statuses.<id>.name` for the name of a workflow's status).
    pub field: String,
    /// The value before the commit; `null` when the field held none.
    #[cfg_attr(feature = "specta", specta(type = crate::wire::JsonValue))]
    pub old: serde_json::Value,
    /// The value after the commit; `null` when the commit cleared the field.
    #[cfg_attr(feature = "specta", specta(type = crate::wire::JsonValue))]
    pub new: serde_json::Value,
    /// For a text (a description) or a list (attachments): how much it changed. `old` and `new`
    /// are `null` then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<SizeDelta>,
}

impl FieldChange {
    /// A change of a value, `old` and `new` bounded to [`MAX_HISTORY_VALUE_CHARS`].
    #[must_use]
    pub fn values(
        field: impl Into<String>,
        old: serde_json::Value,
        new: serde_json::Value,
    ) -> Self {
        Self {
            field: field.into(),
            old: bound_value(old),
            new: bound_value(new),
            delta: None,
        }
    }

    /// A change of a text or a list, known only by its size.
    #[must_use]
    pub fn sized(field: impl Into<String>, delta: SizeDelta) -> Self {
        Self {
            field: field.into(),
            old: serde_json::Value::Null,
            new: serde_json::Value::Null,
            delta: Some(delta),
        }
    }
}

/// `value` unchanged when its JSON text fits [`MAX_HISTORY_VALUE_CHARS`] characters; otherwise
/// the first of those characters, ending in an ellipsis, as a JSON string.
#[must_use]
pub fn bound_value(value: serde_json::Value) -> serde_json::Value {
    let text = value.to_string();
    if text.chars().count() <= MAX_HISTORY_VALUE_CHARS {
        return value;
    }
    let mut cut: String = text.chars().take(MAX_HISTORY_VALUE_CHARS - 1).collect();
    cut.push('\u{2026}');
    serde_json::Value::String(cut)
}

/// Leaves at most `limit` changes in `changes` (which are in field order) and, when there were more,
/// ends them with a change named `…` whose `new` says how many were left out, so that a record
/// never grows with what a commit wrote and never loses silently what it does not show.
pub fn cap_changes(changes: &mut Vec<FieldChange>, limit: usize) {
    if changes.len() <= limit {
        return;
    }
    let left_out = changes.len() - limit;
    changes.truncate(limit);
    changes.push(FieldChange::values(
        "\u{2026}",
        serde_json::Value::Null,
        format!("and {left_out} more changes").into(),
    ));
}

/// What one commit did to one entity, as the document says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub change: HistoryChange,
    /// Names the command that made the commit. It is the command ID the commit's metadata
    /// carries; for a commit without readable metadata it is derived from the workspace and the
    /// commit's first operation (`derived_id`), so it is the same on every replica.
    pub command_id: CommandId,
    /// The writer's clock, as the commit's metadata recorded it (milliseconds); for a commit
    /// without readable metadata, the commit's own timestamp (seconds, scaled).
    pub ts: Timestamp,
    pub author: PersonId,
    pub client: Client,
    pub attribution: Attribution,
    /// The command's name; `unknown` for a commit without readable metadata.
    pub command: String,
    pub entity: HistoryEntity,
    /// The fields that changed, in field order.
    pub changes: Vec<FieldChange>,
}

/// A [`HistoryRecord`] with its author's kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HistoryEntry {
    pub change: HistoryChange,
    pub command_id: CommandId,
    pub ts: Timestamp,
    pub author: PersonId,
    pub author_kind: AuthorKind,
    pub client: Client,
    pub attribution: Attribution,
    pub command: String,
    pub entity: HistoryEntity,
    pub changes: Vec<FieldChange>,
}

impl HistoryEntry {
    /// The entry of `record` for an author of kind `author_kind`.
    #[must_use]
    pub fn new(record: HistoryRecord, author_kind: AuthorKind) -> Self {
        Self {
            change: record.change,
            command_id: record.command_id,
            ts: record.ts,
            author: record.author,
            author_kind,
            client: record.client,
            attribution: record.attribution,
            command: record.command,
            entity: record.entity,
            changes: record.changes,
        }
    }
}

/// One page of history, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HistoryPage {
    /// The entries of the page: newest `ts` first, then latest `change.lamport`, then by
    /// `change.peer` (compared as text) and `change.counter`, highest first, then by entity; the
    /// order is total and the same on every replica.
    pub entries: Vec<HistoryEntry>,
    /// How many entries the whole query matches, the other pages included. Exact in a JavaScript
    /// number up to 2^53 - 1 (ADR-0008).
    #[cfg_attr(feature = "specta", specta(type = crate::wire::FiniteNumber))]
    pub total: u64,
}

/// Checks a history page against [`MAX_PAGE_LIMIT`].
///
/// # Errors
///
/// [`FilterError::PageLimit`] when the page size is 0 or above [`MAX_PAGE_LIMIT`].
pub const fn check_page(page: &Page) -> Result<(), FilterError> {
    if page.limit == 0 || page.limit > MAX_PAGE_LIMIT {
        return Err(FilterError::PageLimit);
    }
    Ok(())
}

/// A source of the records of a document, oldest commit first within what the document holds.
pub type HistoryRecords<'a> =
    Box<dyn Iterator<Item = Result<HistoryRecord, crate::read::ReadError>> + 'a>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SYSTEM_PERSON, SeededIdSource};

    #[test]
    fn a_short_value_is_kept_and_a_long_one_is_cut() {
        let short = serde_json::json!({ "type": "text", "value": "x" });
        assert_eq!(bound_value(short.clone()), short);
        let long = serde_json::Value::String("a".repeat(MAX_HISTORY_VALUE_CHARS * 4));
        let bounded = bound_value(long);
        let text = bounded.as_str().unwrap();
        assert_eq!(text.chars().count(), MAX_HISTORY_VALUE_CHARS);
        assert!(text.ends_with('\u{2026}'));
    }

    #[test]
    fn a_value_exactly_at_the_bound_is_kept() {
        // The JSON text of a string adds two quotes.
        let at = serde_json::Value::String("b".repeat(MAX_HISTORY_VALUE_CHARS - 2));
        assert_eq!(bound_value(at.clone()), at);
        let over = serde_json::Value::String("b".repeat(MAX_HISTORY_VALUE_CHARS - 1));
        assert_ne!(bound_value(over.clone()), over);
    }

    #[test]
    fn an_entity_round_trips_through_its_stored_parts() {
        let ids = SeededIdSource::new(3);
        let node: NodeId = ids.next_id();
        let entity = HistoryEntity::Node(node);
        assert_eq!(
            HistoryEntity::from_parts(entity.kind_tag(), &entity.id_text()),
            Some(entity)
        );
        assert_eq!(HistoryEntity::from_parts("node", "not an id"), None);
        let unplaced = HistoryEntity::Unplaced;
        assert_eq!(
            HistoryEntity::from_parts(unplaced.kind_tag(), &unplaced.id_text()),
            Some(unplaced)
        );
        assert_eq!(HistoryEntity::from_parts("unplaced", "x"), None);
        assert_eq!(
            HistoryEntity::from_parts("mystery", &node.to_string()),
            None
        );
        let view = HistoryEntity::View(ids.next_id());
        assert_eq!(view.kind_tag(), "view");
        assert_eq!(
            HistoryEntity::from_parts(view.kind_tag(), &view.id_text()),
            Some(view)
        );
        assert_eq!(HistoryEntity::from_parts("view", "not an id"), None);
        let dependency = HistoryEntity::Dependency(ids.next_id());
        assert_eq!(dependency.kind_tag(), "dependency");
        assert_eq!(
            HistoryEntity::from_parts(dependency.kind_tag(), &dependency.id_text()),
            Some(dependency)
        );
        assert_eq!(HistoryEntity::from_parts("dependency", "not an id"), None);
    }

    #[test]
    fn the_entity_serializes_with_its_type_and_id() {
        let person: PersonId = SeededIdSource::new(4).next_id();
        assert_eq!(
            serde_json::to_value(HistoryEntity::Person(person)).unwrap(),
            serde_json::json!({ "type": "person", "id": person.to_string() })
        );
        let view: crate::ids::ViewId = SeededIdSource::new(4).next_id();
        assert_eq!(
            serde_json::to_value(HistoryEntity::View(view)).unwrap(),
            serde_json::json!({ "type": "view", "id": view.to_string() })
        );
        let dependency: crate::ids::DependencyId = SeededIdSource::new(4).next_id();
        assert_eq!(
            serde_json::to_value(HistoryEntity::Dependency(dependency)).unwrap(),
            serde_json::json!({ "type": "dependency", "id": dependency.to_string() })
        );
    }

    #[test]
    fn the_author_kind_follows_the_person_row_except_for_system_and_unknown() {
        let person: PersonId = SeededIdSource::new(5).next_id();
        let kind = |person, row, how| AuthorKind::resolve(person, row, how);
        assert_eq!(
            kind(person, Some(PersonKind::Human), Attribution::Commit),
            AuthorKind::Human
        );
        assert_eq!(
            kind(person, Some(PersonKind::Agent), Attribution::Peer),
            AuthorKind::Agent
        );
        assert_eq!(kind(person, None, Attribution::Commit), AuthorKind::Unknown);
        assert_eq!(
            kind(SYSTEM_PERSON, None, Attribution::Commit),
            AuthorKind::System
        );
        assert_eq!(
            kind(SYSTEM_PERSON, None, Attribution::Unknown),
            AuthorKind::Unknown
        );
    }

    #[test]
    fn changes_beyond_the_cap_end_in_a_count_of_what_was_left_out() {
        let change = |n: usize| FieldChange::values(format!("f{n:03}"), 1.into(), 2.into());
        let mut few: Vec<_> = (0..3).map(change).collect();
        cap_changes(&mut few, 3);
        assert_eq!(few.len(), 3);
        let mut many: Vec<_> = (0..10).map(change).collect();
        cap_changes(&mut many, 3);
        assert_eq!(many.len(), 4);
        assert_eq!(many[2].field, "f002");
        assert_eq!(many[3].field, "\u{2026}");
        assert_eq!(many[3].new, serde_json::json!("and 7 more changes"));
    }

    #[test]
    fn a_page_beyond_the_limits_is_refused() {
        assert_eq!(check_page(&Page::default()), Ok(()));
        assert_eq!(
            check_page(&Page {
                limit: 0,
                offset: 0
            }),
            Err(FilterError::PageLimit)
        );
        assert_eq!(
            check_page(&Page {
                limit: MAX_PAGE_LIMIT + 1,
                offset: 0
            }),
            Err(FilterError::PageLimit)
        );
    }

    #[test]
    fn the_delta_is_left_out_of_a_value_change() {
        let change = FieldChange::values("title", "a".into(), "b".into());
        let json = serde_json::to_value(&change).unwrap();
        assert!(json.get("delta").is_none());
        assert_eq!(serde_json::from_value::<FieldChange>(json).unwrap(), change);
    }
}

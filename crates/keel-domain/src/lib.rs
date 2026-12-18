//! Entities, IDs, validation, and workflow and field rules. Pure logic with no I/O, and the
//! only keel crate with no keel dependencies.
//!
//! The primitives every entity and command uses are typed `UUIDv7` IDs with injectable ID and
//! time sources, the author context, timestamps and date-only values, fractional rank keys, and
//! the audit, tombstone and attachment-reference fields. On top of them sit the workspace,
//! person, peer and node entities, their display keys, the hierarchy rules for the tree, and the
//! status workflows with their transition, fallback and switching rules, and the custom field
//! definitions with their typed values, validation and type-change conversions. The filter AST
//! with the sort and page of an item query sits next to them, and the saved views that store
//! one. The dependencies between two items, with the rules for their ends and the state their
//! dates give them, follow. The commit
//! metadata every command records and the read trait the document implements close the layer the
//! store and the index share.

pub mod attachment;
pub mod audit;
pub mod author;
pub mod commit;
pub mod dependency;
pub mod fields;
pub mod filter;
pub mod hierarchy;
pub mod history;
pub mod ids;
pub mod keys;
pub mod node;
pub mod normalize;
pub mod person;
pub mod rank;
pub mod read;
pub mod time;
pub mod view;
#[cfg(feature = "specta")]
pub mod wire;
pub mod workflow;
pub mod workspace;

pub use attachment::{AttachmentRef, Sha256Error, Sha256Hex};
pub use audit::{Audit, Tombstone};
pub use author::{AuthorContext, Client};
pub use commit::{CommitMeta, CommitMetaError};
pub use dependency::{
    Dependency, DependencyEnd, DependencyError, DependencyKind, DependencyState,
    UnreadableDependency, check_ends, cycle_members,
};
pub use fields::{
    Completeness, Conversion, DropReason, FieldDef, FieldError, FieldLookup, FieldOption,
    FieldRead, FieldType, FieldValue, MAX_TEXT_CHARS, Write, check_name, check_required,
    completeness, convert_value, read_value, validate, validate_raw,
};
pub use filter::{
    Compare, CustomOp, DEFAULT_PAGE_LIMIT, DateFilter, Direction, Filter, FilterError, ItemQuery,
    MAX_FILTER_DEPTH, MAX_FILTER_NODES, MAX_LIST_VALUES, MAX_PAGE_LIMIT, MAX_SEARCH_TERMS,
    MAX_SEARCH_TEXT_CHARS, MAX_SORT_KEYS, Page, Predicate, SearchQuery, SortKey, SortSpec, TextOp,
    search_terms,
};
pub use hierarchy::{
    PlaceView, Placement, TreeView, allowed_parent, placement, would_create_cycle,
};
pub use history::{
    Attribution, AuthorKind, FieldChange, HistoryChange, HistoryEntity, HistoryEntry, HistoryPage,
    HistoryRecord, HistoryRecords, MAX_FIELD_CHANGES_PER_RECORD, MAX_HISTORY_VALUE_CHARS,
    MAX_HISTORY_VALUE_DEPTH, MAX_HISTORY_VALUE_SIZE, SizeDelta, bound_value, cap_changes,
    check_page,
};
pub use ids::{
    CommandId, DependencyId, EntityId, FieldId, IdError, IdSource, IdSourceExt, NodeId, OptionId,
    PeerId, PersonId, SYSTEM_PERSON, SeededIdSource, StatusId, SystemIdSource, ViewId, WorkflowId,
    WorkspaceId, derived_id,
};
pub use keys::{ItemKey, KeyError, NodeKey, ProjectKey};
pub use node::{Node, NodeError, NodeKind, NodeLookup, Priority};
pub use normalize::{
    Analysis, Handling, Marker, NamedEntity, Renumber, Repairs, Respace, SetCounter, Snapshot,
    Ties, Violation, analyze, has_earlier_prefix, incomplete_fields, markers, respace_ties,
};
pub use person::{PeerInfo, Person, PersonError, PersonKind};
pub use rank::{Rank, RankError};
pub use read::{NodeEntry, ReadError, WorkspaceRead};
pub use time::{Clock, DateError, FixedClock, LocalDate, SteppingClock, SystemClock, Timestamp};
pub use view::{ColumnKey, GroupKey, SavedView, UnreadableView, ViewError, ViewKind, ViewScope};
pub use workflow::{
    Status, StatusCategory, Workflow, WorkflowError, check_transition, default_workflow_template,
    fallback_status, fallback_status_among, initial_status, validate_status_mapping,
};
pub use workspace::{Workspace, WorkspaceError};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-domain");
    }
}

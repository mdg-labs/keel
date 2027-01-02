//! The command and query layer: the only public API for data. Every client (desktop app, CLI,
//! MCP server) goes through this crate.
//!
//! [`Core`] is one open workspace. [`Core::execute`] runs a typed [`Command`] as an
//! [`AuthorContext`]: it checks the command, makes exactly one CRDT commit that records the
//! command's ID, author, client, name and time, flushes it, and sends a [`ChangeEvent`] to the
//! subscribers. [`Core::query`] answers a typed [`Query`]. [`Core::export_updates_since`] and
//! [`Core::import_updates`] exchange changes with other replicas, and
//! [`Core::take_in_local_changes`] takes in what other local processes have written since the
//! caller last looked. An import refuses an update that could make a container of the document
//! hold itself, and a workspace whose logs hold such a change is not opened (ARCHITECTURE.md
//! section 4.1). Nothing that can write
//! around the commands is exported: the storage crates' types do not appear in this API.
//!
//! [`choose_workspace`] picks one workspace of a data folder by the text a person gives (its ID or
//! its name), and [`Core::open_as_agent`] opens it as an [`AgentIdentity`] ("Claude via MCP"), the
//! way the CLI and the MCP server do: the identity's person is written by the first command that
//! changes the document, see [`AgentIdentity`] and the `core` module's rules.
//!
//! The `resolve_*` functions read the names clients use (a project's key prefix, an item's key, a
//! status or person by name) into the entities and IDs the commands and queries take; see the
//! `resolve` module's rules, which are the same for every kind.
//!
//! The `view_*` functions build, from what a query answered, the views an agent reads without a
//! second lookup: items, projects and history entries with the names of their status, people,
//! fields and parents next to the IDs; see the `readable` module's rules and the reads it makes.
//!
//! [`Core::store_blob`] puts a file's content in the workspace's attachment store, which
//! [`Command::AddAttachment`] then refers to, and [`Core::open_attachment`] reads it back.
//!
//! [`Core::backup`] writes a whole workspace, history and attachments included, to one file, and
//! [`restore`] makes a workspace of a data folder from such a file. A restore writes the data
//! folder, not a document: it is no [`Command`], makes no commit and records no author.
//! [`lies_in_workspace`] says whether a path a client is to write a file to is in a workspace
//! folder, by the rule a backup refuses its destination by.
//!
//! [`Core::export_json`] reads a workspace, or one project, as the documented, versioned JSON
//! other tools read (`docs/export-format.md`), and [`Core::export_csv`] a project's items as a
//! CSV table for spreadsheets.
//!
//! [`Core::plan_csv_import`] reads such a table, or another one with the columns mapped, into a
//! plan of the items it would create in a project, with every problem of the file, and
//! [`Core::apply_csv_import`] runs a plan without problems as one batch. It adds no command:
//! what it writes are `CreateItem` and `SetDescription`.
//!
//! ```compile_fail,E0432
//! use keel_core::Store;
//! ```
//!
//! ```compile_fail,E0432
//! use keel_core::WorkspaceDoc;
//! ```
//!
//! The domain primitives every command takes or returns are re-exported here, so clients never
//! name `keel-domain` themselves:
//!
//! ```
//! use keel_core::{AuthorContext, Client, IdSourceExt, PersonId, SystemIdSource};
//!
//! let ids = SystemIdSource::new();
//! let person: PersonId = ids.next_id();
//! let author = AuthorContext::new(person, Client::Mcp);
//! assert_eq!(author.client, Client::Mcp);
//! assert_ne!(author.person, keel_core::SYSTEM_PERSON);
//! ```
//!
//! So are the workspace, person, peer and node types and the hierarchy rules the commands
//! enforce:
//!
//! ```
//! use keel_core::{
//!     IdSourceExt, ItemKey, NodeKind, ProjectKey, TreeView, allowed_parent, would_create_cycle,
//! };
//!
//! assert!(allowed_parent(NodeKind::Task, NodeKind::Epic));
//! assert!(!allowed_parent(NodeKind::Project, NodeKind::Project));
//!
//! struct Flat;
//! impl TreeView for Flat {
//!     fn parent(&self, _: keel_core::NodeId) -> Option<keel_core::NodeId> {
//!         None
//!     }
//! }
//! let node: keel_core::NodeId = keel_core::SystemIdSource::new().next_id();
//! assert!(would_create_cycle(&Flat, node, node));
//!
//! let key: ItemKey = "KEEL-42".parse().unwrap();
//! assert_eq!(key.project(), &"KEEL".parse::<ProjectKey>().unwrap());
//! ```
//!
//! And the status workflows, with the transition check commands run before they move an item:
//!
//! ```
//! use keel_core::{
//!     Audit, IdSourceExt, PersonId, SeededIdSource, StatusCategory, Timestamp,
//!     check_transition, default_workflow_template, initial_status,
//! };
//!
//! let ids = SeededIdSource::new(7);
//! let audit = Audit::created(Timestamp::from_millis(0), ids.next_id::<PersonId>());
//! let workflow = default_workflow_template(ids.next_id(), &ids, audit);
//! assert_eq!(workflow.validate(), Ok(()));
//!
//! let start = initial_status(&workflow).unwrap();
//! let done = workflow
//!     .statuses
//!     .iter()
//!     .find(|status| status.category == StatusCategory::Done)
//!     .unwrap();
//! assert_eq!(check_transition(&workflow, start, done.id), Ok(()));
//! ```
//!
//! And the custom field definitions, with the validation commands run before they store a value
//! and the read that treats a value of an outdated type as invalid:
//!
//! ```
//! use keel_core::{
//!     Audit, FieldDef, FieldError, FieldLookup, FieldRead, FieldType, FieldValue, IdSourceExt,
//!     PersonId, SeededIdSource, Timestamp, read_value, validate,
//! };
//!
//! struct NoPersons;
//! impl FieldLookup for NoPersons {
//!     fn is_live_person(&self, _: PersonId) -> bool {
//!         false
//!     }
//! }
//!
//! let ids = SeededIdSource::new(9);
//! let audit = Audit::created(Timestamp::from_millis(0), ids.next_id::<PersonId>());
//! let estimate = FieldDef {
//!     id: ids.next_id(),
//!     name: "Estimate".to_owned(),
//!     field_type: FieldType::Number,
//!     options: Vec::new(),
//!     required: false,
//!     audit,
//!     tombstone: None,
//! };
//! assert_eq!(validate(&estimate, Some(&FieldValue::Number(3.0)), &NoPersons), Ok(()));
//! assert_eq!(
//!     validate(&estimate, Some(&FieldValue::Number(f64::NAN)), &NoPersons),
//!     Err(FieldError::NonFiniteNumber)
//! );
//! let stored_as_text = FieldValue::Text("3".to_owned()).to_json();
//! assert_eq!(read_value(&estimate, &stored_as_text), FieldRead::Invalid);
//! ```

mod agent;
mod commands;
mod config;
mod core;
mod csv;
mod error;
mod event;
mod export;
mod hazard;
mod import;
pub mod normalize;
mod pipeline;
mod query;
mod readable;
mod resolve;
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;

pub use agent::AgentIdentity;
pub use commands::{
    Command, MAX_ATTACHMENT_BYTES, NewPerson, NewStatus, Patch, Place, RestoreOptions,
    RestoreReport, StoredBlob, WorkspaceSummary, choose_workspace, default_data_dir,
    default_data_dir_with, list_workspaces, resolve_attachment, restore, restore_hooked,
};
pub use config::{CompactionPolicy, CoreConfig, PeerIdSource, PeerPolicy, SeededPeerIds};
pub use core::{
    AttachmentContent, BackupEntry, BackupOptions, BackupReport, Core, Executed, Imported,
    LocalChanges, LogDamage, UnreadableRow,
};
pub use error::{Candidate, Candidates, KeelError, MAX_CANDIDATES, ResolveKind, ValidationError};
pub use event::{
    ChangeEvent, ChangeRef, ChangedEntity, DroppedValue, Subscription, ValueDropReason, Version,
};
pub use export::{Export, ExportScope};
pub use hazard::{SyncProvider, SyncedFolder, synced_folder_hazard, synced_folder_hazard_with};
pub use import::{
    CsvColumnKind, CsvColumnMapping, CsvDelimiter, CsvFault, CsvImportColumn, CsvImportField,
    CsvImportOptions, CsvImportParent, CsvImportPlan, CsvImportRow, CsvImported, CsvImportedItem,
    CsvPositionMapping, CsvProblem, MAX_IMPORT_BYTES, MAX_IMPORT_COLUMNS, MAX_IMPORT_ROWS,
};
pub use normalize::Normalized;
pub use query::{
    DependencyList, DependencyRow, ItemDetail, ItemPage, ItemRow, Query, QueryResult,
    SearchExcerpt, SearchMatch, TextRange, ViewList,
};
pub use readable::{
    AuditView, AuthorRef, ChangeView, DeletionView, EntityView, FieldRef, FieldValueView,
    HistoryEntryView, HistoryPageView, ItemDetailView, ItemPageView, ItemView, NamedRef, OptionRef,
    ParentRef, PersonRef, ProjectRef, ProjectView, StatusRef, WorkflowRef, view_history, view_item,
    view_item_page, view_project, view_projects,
};
pub use resolve::{
    resolve_field, resolve_field_values, resolve_item, resolve_option, resolve_person,
    resolve_project, resolve_status, resolve_view, resolve_workflow,
};

pub use keel_domain::{AttachmentRef, Sha256Error, Sha256Hex};
pub use keel_domain::{
    Attribution, Audit, AuthorContext, AuthorKind, Client, Clock, CommandId, Compare, Completeness,
    Conversion, CustomOp, DEFAULT_PAGE_LIMIT, DateError, DateFilter, Direction, DropReason,
    EntityId, FieldChange, FieldDef, FieldError, FieldId, FieldLookup, FieldOption, FieldRead,
    FieldType, FieldValue, Filter, FilterError, FixedClock, HistoryChange, HistoryEntity,
    HistoryEntry, HistoryPage, IdError, IdSource, IdSourceExt, ItemKey, ItemQuery, KeyError,
    LocalDate, MAX_FIELD_CHANGES_PER_RECORD, MAX_FILTER_DEPTH, MAX_FILTER_NODES,
    MAX_HISTORY_VALUE_CHARS, MAX_HISTORY_VALUE_DEPTH, MAX_HISTORY_VALUE_SIZE, MAX_LIST_VALUES,
    MAX_PAGE_LIMIT, MAX_SEARCH_TERMS, MAX_SEARCH_TEXT_CHARS, MAX_SORT_KEYS, MAX_TEXT_CHARS, Node,
    NodeError, NodeId, NodeKey, NodeKind, NodeLookup, OptionId, Page, PeerId, PeerInfo, Person,
    PersonError, PersonId, PersonKind, Predicate, Priority, ProjectKey, Rank, RankError,
    SYSTEM_PERSON, SearchQuery, SeededIdSource, SizeDelta, SortKey, SortSpec, Status,
    StatusCategory, StatusId, SteppingClock, SystemClock, SystemIdSource, TextOp, Timestamp,
    Tombstone, TreeView, ViewId, Workflow, WorkflowError, WorkflowId, Workspace, WorkspaceError,
    WorkspaceId, Write, allowed_parent, check_name, check_required, check_transition, completeness,
    convert_value, default_workflow_template, fallback_status, initial_status, read_value,
    search_terms, validate, validate_raw, validate_status_mapping, would_create_cycle,
};
pub use keel_domain::{
    ColumnKey, GroupKey, SavedView, UnreadableView, ViewError, ViewKind, ViewScope,
};
pub use keel_domain::{
    Dependency, DependencyEnd, DependencyError, DependencyId, DependencyKind, DependencyState,
    UnreadableDependency, check_ends,
};
pub use keel_domain::{Handling, Marker, NamedEntity, Violation, fallback_status_among};

/// Whether the file `dest` is in the workspace folder `workspace`, where a client writes no
/// file: it could replace one of the workspace's own. [`Core::backup`] refuses its destination by
/// this rule. The folder is told by what it is on disk and not by how the path is spelled, so
/// `..`, a relative path, another case on Windows, a folder that does not exist yet and a link or
/// junction that leads into the folder are all recognised, as is a network share or mapped drive
/// whose server reports the disk's own volume and file numbers, as Windows does for a share of a
/// local drive. A share or mount that reports numbers of its own is not recognised, nor is one
/// that starts at a folder below the workspace folder and so has no way up to it.
///
/// # Errors
///
/// When the workspace folder, `dest` or a folder above it cannot be looked at: the caller then
/// writes nothing.
pub fn lies_in_workspace(
    workspace: &std::path::Path,
    dest: &std::path::Path,
) -> std::io::Result<bool> {
    keel_store::Store::lies_in_workspace(workspace, dest)
}

/// The name of this build's index file in a workspace folder.
#[must_use]
pub fn index_file_name() -> String {
    keel_index::index_file_name()
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-core");
    }
}

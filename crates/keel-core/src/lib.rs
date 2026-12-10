//! The command and query layer: the only public API for data. Every client (desktop app, CLI,
//! MCP server) goes through this crate.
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

pub use keel_domain::{
    Audit, AuthorContext, Client, Clock, CommandId, DateError, EntityId, FieldId, FixedClock,
    IdError, IdSource, IdSourceExt, ItemKey, KeyError, LocalDate, Node, NodeError, NodeId, NodeKey,
    NodeKind, NodeLookup, OptionId, PeerId, PeerInfo, Person, PersonError, PersonId, PersonKind,
    Priority, ProjectKey, Rank, RankError, SYSTEM_PERSON, SeededIdSource, Status, StatusCategory,
    StatusId, SteppingClock, SystemClock, SystemIdSource, Timestamp, Tombstone, TreeView, ViewId,
    Workflow, WorkflowError, WorkflowId, Workspace, WorkspaceError, WorkspaceId, allowed_parent,
    check_transition, default_workflow_template, fallback_status, initial_status,
    validate_status_mapping, would_create_cycle,
};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-core");
    }
}

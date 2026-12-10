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

pub use keel_domain::{
    Audit, AuthorContext, Client, Clock, CommandId, DateError, EntityId, FieldId, FixedClock,
    IdError, IdSource, IdSourceExt, LocalDate, NodeId, OptionId, PeerId, PersonId, Rank, RankError,
    SYSTEM_PERSON, SeededIdSource, StatusId, SteppingClock, SystemClock, SystemIdSource, Timestamp,
    Tombstone, ViewId, WorkflowId, WorkspaceId,
};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-core");
    }
}

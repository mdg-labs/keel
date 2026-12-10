//! Entities, IDs, validation, and workflow and field rules. Pure logic with no I/O, and the
//! only keel crate with no keel dependencies.
//!
//! This part of the crate holds the primitives every entity and command uses: typed `UUIDv7` IDs
//! with injectable ID and time sources, the author context, timestamps and date-only values,
//! fractional rank keys, and the audit, tombstone and attachment-reference fields.

pub mod attachment;
pub mod audit;
pub mod author;
pub mod ids;
pub mod rank;
pub mod time;

pub use attachment::{AttachmentRef, Sha256Error, Sha256Hex};
pub use audit::{Audit, Tombstone};
pub use author::{AuthorContext, Client};
pub use ids::{
    CommandId, EntityId, FieldId, IdError, IdSource, IdSourceExt, NodeId, OptionId, PeerId,
    PersonId, SYSTEM_PERSON, SeededIdSource, StatusId, SystemIdSource, ViewId, WorkflowId,
    WorkspaceId,
};
pub use rank::{Rank, RankError};
pub use time::{Clock, DateError, FixedClock, LocalDate, SteppingClock, SystemClock, Timestamp};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-domain");
    }
}

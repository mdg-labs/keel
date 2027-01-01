//! Schema version 5 to 6: a project's enabled fields are decided field by field, in the node's
//! `field_states` map (see the module docs of [`tree`](crate::tree)).
//!
//! Until version 5 the enabled fields were one value, the list `field_ids`, which the library
//! resolves by last writer: of two replicas that each enabled a field, one lost its change. From
//! version 6 each field has an entry of its own in `field_states`, and `field_ids` counts for the
//! fields that map says nothing about. So the step writes nothing of its own, and the runner's
//! commit holds only the new schema version: the enabled fields read the same before and after,
//! and two replicas that migrate the same document write nothing that could override what
//! either of them decides afterwards.
//!
//! The version still has to rise: a client of version 5 would go on writing `field_ids`, which
//! for a field with an entry is no longer read, so it opens a document of version 6 read-only
//! (see the module docs of [`migrate`](super)).

use super::MigrationContext;
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

#[allow(clippy::unnecessary_wraps)] // The signature is the registry's.
pub(super) fn apply(
    _doc: &mut WorkspaceDoc,
    _context: &MigrationContext,
) -> Result<(), StoreError> {
    Ok(())
}

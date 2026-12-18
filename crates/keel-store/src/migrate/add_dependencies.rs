//! Schema version 4 to 5: the document gains the `dependencies` root map for the
//! finish-to-start dependencies between items.
//!
//! A root container of the CRDT library has no creation operation: it is named by its key and
//! reads as an empty map until something is written to it, so a document of version 4 has an
//! empty `dependencies` map already and there is nothing to create. The step therefore writes
//! nothing of its own, and the runner's commit holds only the new schema version. That is what
//! makes concurrent migrations safe: two replicas that migrate the same document write the same
//! version to the same keys, and dependencies that either of them writes afterwards go into the
//! one `dependencies` map both share, never into two.
//!
//! The version still has to rise: a client of version 4 opens a document of version 5 read-only
//! (see the module docs of [`migrate`](super)) and so never writes into a document whose
//! `dependencies` it does not know.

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

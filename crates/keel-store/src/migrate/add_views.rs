//! Schema version 2 to 3: the document gains the `views` root map for saved views.
//!
//! A root container of the CRDT library has no creation operation: it is named by its key and
//! reads as an empty map until something is written to it, so a document of version 2 has an
//! empty `views` map already and there is nothing to create. The step therefore writes nothing
//! of its own, and the runner's commit holds only the new `schema_version`. That is what makes
//! concurrent migrations safe: two replicas that migrate the same document write the same value
//! to the same key, and views that either of them writes afterwards go into the one `views` map
//! both share, never into two.
//!
//! The version still has to rise: a client of version 2 opens a document of version 3
//! read-only (see the module docs of [`migrate`](super)) and so never writes into a document
//! whose `views` it does not know.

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

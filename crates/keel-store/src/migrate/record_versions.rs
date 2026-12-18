//! Schema version 3 to 4: the document gains the `meta.schema_versions` set, and the step
//! records version 3 in it.
//!
//! Until version 3 the schema version was one value, the `meta.schema_version` register, which
//! the library resolves by last writer. When two replicas migrate the same document to
//! different versions and exchange their commits, the register can end up at the lower one while
//! the commits of the higher migration are in the document. From version 4 each creation and each
//! migration step also records the version it reached as a member of the set, which merges as a
//! union, and the version of a document is the highest of the register and the set (see
//! [`WorkspaceDoc::schema_version`](crate::WorkspaceDoc::schema_version)).
//!
//! A document of version 3 has no set, so the version it has reached is known from the register
//! alone: the step writes version 3 into the set, and the runner writes version 4 (the register
//! and its member) in the same commit. Two replicas that run the step concurrently write the same
//! members to the same set, and the set they both create is one container, so their commits
//! merge to one.

use super::MigrationContext;
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

/// The version this step starts from, and the one it records.
const FROM: u32 = 3;

pub(super) fn apply(doc: &mut WorkspaceDoc, _context: &MigrationContext) -> Result<(), StoreError> {
    doc.record_schema_version(FROM)
}

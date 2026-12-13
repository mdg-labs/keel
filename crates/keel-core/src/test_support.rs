//! Helpers for the tests of crates that cannot reach the storage crates. Never enabled in a build
//! that ships: only a dev-dependency turns on the `test-support` feature.

use std::path::Path;

use keel_domain::{AuthorContext, SystemClock};
use keel_store::test_support::{Migration, Registry};
use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};

use crate::error::KeelError;

/// A migration from this build's schema version to the next one that changes nothing else.
const TO_NEXT_SCHEMA: &[Migration] = &[Migration {
    from: CURRENT_SCHEMA_VERSION,
    to: CURRENT_SCHEMA_VERSION + 1,
    name: "test-next-schema",
    apply: |_, _| Ok(()),
}];

/// Opens the workspace folder `dir` as a client one schema version ahead of this build, which
/// migrates it, and closes it again: the folder is then newer than this build understands, so
/// [`Core::open`](crate::Core::open) opens it read-only.
///
/// # Errors
///
/// The store's error when the folder cannot be opened or migrated.
pub fn make_newer_than_this_build(dir: &Path, author: AuthorContext) -> Result<(), KeelError> {
    let mut steps = Registry::shipped().migrations().to_vec();
    steps.extend_from_slice(TO_NEXT_SCHEMA);
    // A registry lives as long as the process, which is the lifetime of a test.
    let registry = Registry::new(
        Box::leak(steps.into_boxed_slice()),
        CURRENT_SCHEMA_VERSION + 1,
    );
    Store::open_with_registry(dir, &PeerPolicy::new(author), &registry, &SystemClock)?;
    Ok(())
}

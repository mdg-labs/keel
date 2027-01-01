//! The ordered list of migrations and the check that it has no gap.

use std::collections::BTreeSet;

use super::Migration;
use crate::doc::CURRENT_SCHEMA_VERSION;
use crate::error::StoreError;

/// The migrations this build ships: one entry per step from schema version 1 up to
/// [`CURRENT_SCHEMA_VERSION`]. A schema change
/// raises the constant and adds its step here together with a fixture of the previous version
/// (`tests/fixtures/schema-v<N>.bin`); `migrate::registry_is_contiguous` and
/// `migrate::fixtures_cover_every_version_below_current` fail when either is missing.
pub(super) const SHIPPED: &[Migration] = &[
    Migration {
        from: 1,
        to: 2,
        name: "mark-descendants-of-deleted-nodes",
        apply: super::mark_descendants::apply,
    },
    Migration {
        from: 2,
        to: 3,
        name: "add-views",
        apply: super::add_views::apply,
    },
    Migration {
        from: 3,
        to: 4,
        name: "record-schema-versions",
        apply: super::record_versions::apply,
    },
    Migration {
        from: 4,
        to: 5,
        name: "add-dependencies",
        apply: super::add_dependencies::apply,
    },
    Migration {
        from: 5,
        to: 6,
        name: "add-field-states",
        apply: super::add_field_states::apply,
    },
];

/// The first schema version any document has had; the oldest a migration can start from.
const FIRST_VERSION: u32 = 1;

/// A list of migrations and the schema version it ends at.
#[derive(Debug, Clone, Copy)]
pub struct Registry {
    migrations: &'static [Migration],
    current: u32,
    waits_for_older_writers: bool,
}

impl Registry {
    /// The registry of this build: its shipped migrations up to [`CURRENT_SCHEMA_VERSION`].
    #[must_use]
    pub const fn shipped() -> Self {
        Self {
            migrations: SHIPPED,
            current: CURRENT_SCHEMA_VERSION,
            waits_for_older_writers: true,
        }
    }

    /// A registry of `migrations` that ends at schema version `current`. Only a test needs
    /// another registry than [`shipped`](Self::shipped); [`check`](Self::check) refuses one that
    /// is not contiguous.
    ///
    /// An open with such a registry does not look for older writers: it stands for a build that
    /// migrates under an open process all the same, so that a test can see what that process
    /// does with a document that became newer than it understands.
    #[must_use]
    pub const fn new(migrations: &'static [Migration], current: u32) -> Self {
        Self {
            migrations,
            current,
            waits_for_older_writers: false,
        }
    }

    /// The schema version a document has once every migration has run.
    #[must_use]
    pub const fn current(&self) -> u32 {
        self.current
    }

    /// Whether an open with this registry migrates nothing while an older build has the
    /// workspace open for writing.
    pub(crate) const fn waits_for_older_writers(&self) -> bool {
        self.waits_for_older_writers
    }

    #[must_use]
    pub const fn migrations(&self) -> &'static [Migration] {
        self.migrations
    }

    /// The migration that starts at schema version `from`.
    pub(super) fn step_from(&self, from: u32) -> Option<&'static Migration> {
        self.migrations.iter().find(|step| step.from == from)
    }

    /// Checks that the migrations cover every step from version 1 to the current version, in
    /// order, each raising the version by exactly one, and that no name is used twice (the name
    /// ends up in the commit's command).
    ///
    /// # Errors
    ///
    /// [`StoreError::BadRegistry`] naming the first fault.
    pub fn check(&self) -> Result<(), StoreError> {
        let bad = |reason: String| Err(StoreError::BadRegistry(reason));
        if self.current < FIRST_VERSION {
            return bad(format!("the current version {} is below 1", self.current));
        }
        let mut names = BTreeSet::new();
        let mut expected = FIRST_VERSION;
        for step in self.migrations {
            if step.from != expected || step.from.checked_add(1) != Some(step.to) {
                return bad(format!(
                    "{} goes from {} to {}, the next step is {expected} to {}",
                    step.name,
                    step.from,
                    step.to,
                    expected.saturating_add(1)
                ));
            }
            if step.name.is_empty() || !names.insert(step.name) {
                return bad(format!("the name {:?} is empty or used twice", step.name));
            }
            expected = step.to;
        }
        if expected == self.current {
            Ok(())
        } else {
            bad(format!(
                "the migrations end at version {expected}, the current version is {}",
                self.current
            ))
        }
    }
}

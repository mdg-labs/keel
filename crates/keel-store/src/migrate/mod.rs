//! Document schema migrations: explicit, versioned steps that run when a workspace is opened.
//!
//! The schema version lives in the document (ADR-0005 rule 5): the `meta.schema_version`
//! register and, from version 4, the `meta.schema_versions` set, and the version is the highest
//! of the two ([`WorkspaceDoc::schema_version`]). A register alone cannot be the version,
//! because the library resolves concurrent writes to one key by last writer, so two replicas
//! that migrate concurrently to different versions can leave it at the lower one; a set merges
//! as a union. A document of version 3 or below has no set, and its version is its register.
//! A [`Migration`] takes a document from version `from` to `from + 1`; the [`Registry`] lists
//! them in order and [`Registry::check`] proves the list has no gap. [`Store::open`] compares
//! the document's version with the registry's:
//!
//! * **Equal:** no step runs. A register that reads below the version (a merge left it there)
//!   is rewritten, see "The register" below; otherwise nothing is written.
//! * **Below:** each pending migration runs as its own command through [`Store::command`], so
//!   each is one commit, appended to the log and flushed before the next one starts, and
//!   `open` returns only when the document is current, with one exception: while an older build
//!   has the workspace open for writing, no step runs, and `open` succeeds with the document
//!   still at its older version and the store read-only, every write API returning
//!   [`StoreError::OlderWriter`] (see [`Store::older_writer`] and the `persist` module docs).
//!   The commit of a step carries the system identity
//!   ([`AuthorContext::system`]: `SYSTEM_PERSON`, client `system`) and the command
//!   `migrate:<name>`, so history shows it like any other change (ADR-0004 rule 5). The
//!   runner, not the migration, writes the new version into the same commit, to the register
//!   and as a member of the set, so a migration cannot leave the version behind.
//! * **Above:** this client does not understand the document. The store opens read-only: the
//!   document is loaded and can be read, nothing is written (no peer slot, no log, no
//!   compaction) and every write API returns [`StoreError::ReadOnly`].
//!
//! # Where in `open` they run
//!
//! After the snapshot and every log are loaded and this process has its peer slot, before
//! `open` returns, so no command can run on an old document: a store that is held back runs no
//! step and no command. The commits are written under the process's own peer ID like any other.
//!
//! # The backup that comes first
//!
//! Before the first step a writing open runs, it writes a backup of the document as it is on
//! disk, records other processes wrote included, into the data folder's `backups/` (see "Before
//! a migration" in the `persist/backup.rs` docs for the file's place and name), and runs the step
//! only once that file is flushed. A migrated document is read-only for every older build, so
//! the backup is what lets a person go back to one with a writable workspace. When it cannot be
//! written (a full disk, a folder that cannot be made, a damaged newer snapshot), no step runs,
//! the document on disk is as it was and `open` returns [`StoreError::MigrationBackup`]; the next
//! open tries again. An open with no pending migration, and a read-only one, write no backup. An
//! open that was tried again after a step failed writes another one, and nothing in Keel removes
//! any.
//!
//! # A migration that fails
//!
//! The library has no rollback, so a migration that fails after its first write leaves pending
//! writes in the document in memory. [`Store::command`] never commits them and `open` returns
//! [`StoreError::Migration`], dropping the store: a step whose own code fails reached no log.
//! A step that was committed but whose append or flush then failed is different: its record
//! may have been written whole before the flush returned an error, and then it is durable
//! although the open failed. The next `open` replays it and finds the document at that step's
//! version, which is consistent, because each step is complete on its own. Steps that finished
//! before it stay, and the next `open` resumes from the version the log holds. A failed open
//! leaves no half-migrated document on disk: the log holds whole steps or none of a step.
//!
//! # The register
//!
//! The version is read as the highest of register and set, so it never goes down. The register
//! is also what a client that does not know the set reads, so a **writing** open (after its
//! migrations), an import ([`Store::import_updates`]), a compaction ([`Store::compact`]) and a
//! call that takes in other processes' records ([`Store::take_in_local_changes`]) that find the
//! register below the version rewrite it, as one command of the system identity
//! named `repair:schema-register` whose ID is derived from the workspace and the version. Two
//! replicas, or two processes on one folder, that both find it low write the same value, which
//! merges to one, and a document whose register is right is not written. A read-only open
//! writes nothing, so it never repairs. A crash before the rewrite, or a rewrite that fails, loses
//! nothing: the version is right without it, and the next writing open repairs it. After an
//! import, a compaction or a call that took in other processes' records a failed rewrite does not
//! fail the call, whose work is durable already;
//! one that fails after its commit leaves the store unusable ([`Store::is_usable`]), and the
//! caller opens the workspace again.
//!
//! # Determinism
//!
//! Two replicas, or two processes on one folder, may migrate the same document concurrently
//! and exchange their commits. A migration therefore never uses a random ID source: it gets
//! [`MigrationContext::derived_id`], an ID computed from the workspace and a purpose string, so
//! both write the same entity under the same key. This holds for entities kept in keyed
//! containers (people, peers, workflows, fields, rows of `meta`): the same key written twice
//! with equal values converges. The tree is different: creating a node adds a tree node with a
//! fresh operation ID on each replica, so concurrent migrations would create two nodes carrying
//! one ID. A migration must not create nodes unless the step is made safe against that first.

mod add_dependencies;
mod add_field_states;
mod add_views;
mod mark_descendants;
mod record_versions;
mod registry;

pub use registry::Registry;

use keel_domain::{AuthorContext, Clock, CommandId, CommitMeta, EntityId, WorkspaceId, derived_id};

use crate::doc::{ChangeId, WorkspaceDoc};
use crate::error::StoreError;
use crate::persist::Store;

type Result<T> = std::result::Result<T, StoreError>;

/// What a migration may use besides the document.
#[derive(Debug, Clone, Copy)]
pub struct MigrationContext {
    workspace: WorkspaceId,
}

impl MigrationContext {
    /// The workspace being migrated.
    #[must_use]
    pub const fn workspace_id(&self) -> WorkspaceId {
        self.workspace
    }

    /// The ID of an entity this migration creates: the same on every replica for the same
    /// `purpose`, a valid `UUIDv7` (see [`keel_domain::derived_id`]). A purpose is unique within
    /// the workspace across all migrations; start it with the migration's name.
    #[must_use]
    pub fn derived_id<I: EntityId>(&self, purpose: &str) -> I {
        derived_id(self.workspace, purpose)
    }
}

/// One step of the schema: takes a document from version `from` to `to` (`from + 1`).
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub to: u32,
    /// Names the step in the commit's command, `migrate:<name>`.
    pub name: &'static str,
    /// Changes the document. It does not commit and does not write the schema version (the
    /// register and the set member of the version the step reaches): the runner does both, so
    /// the step is one commit.
    pub apply: fn(&mut WorkspaceDoc, &MigrationContext) -> Result<()>,
}

/// A migration [`Store::open`] ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedMigration {
    pub name: &'static str,
    pub from: u32,
    pub to: u32,
    /// The commit that holds the step; [`WorkspaceDoc::read_commit_meta`] reads its metadata.
    pub change: ChangeId,
}

/// Runs every migration `registry` holds for the store's document, one commit each, and returns
/// them in order; then brings the register up to the version if a merge left it below. The
/// document must not be newer than `registry` ends at.
pub(crate) fn run_pending(
    store: &mut Store,
    registry: &Registry,
    clock: &impl Clock,
) -> Result<Vec<AppliedMigration>> {
    let context = MigrationContext {
        workspace: store.workspace_id(),
    };
    let mut applied = Vec::new();
    loop {
        let version = store.doc().schema_version()?;
        if version == registry.current() {
            repair_register(store, clock)?;
            return Ok(applied);
        }
        let step = registry
            .step_from(version)
            .ok_or(StoreError::NoMigration { from: version })?;
        let failed = |reason: String| StoreError::Migration {
            name: step.name,
            from: step.from,
            to: step.to,
            reason,
        };
        if applied.is_empty() {
            // Before the first step changes anything: the way back to the previous build.
            store
                .write_pre_migration_backup(clock.now())
                .map_err(|err| StoreError::MigrationBackup {
                    from: version,
                    reason: err.to_string(),
                })?;
        }
        let meta = CommitMeta::new(
            context.derived_id::<CommandId>(&format!("command:migrate:{}", step.name)),
            AuthorContext::system(),
            format!("migrate:{}", step.name),
            clock.now(),
        );
        let change = store
            .command(&meta, |doc| {
                (step.apply)(doc, &context)?;
                doc.set_schema_version(step.to)
            })
            .map_err(|err| failed(err.to_string()))?
            .ok_or_else(|| failed("the step wrote nothing".to_owned()))?;
        let now = store.doc().schema_version()?;
        if now != step.to {
            return Err(failed(format!(
                "the document is at version {now} afterwards"
            )));
        }
        applied.push(AppliedMigration {
            name: step.name,
            from: step.from,
            to: step.to,
            change,
        });
    }
}

/// Rewrites the `schema_version` register when it reads below the document's version (the
/// highest of register and set), in one commit of the system identity, so that a client that
/// reads only the register sees the version. Returns the commit, or `None` when the register is
/// right and nothing is written. The store must be writing.
pub(crate) fn repair_register(store: &mut Store, clock: &impl Clock) -> Result<Option<ChangeId>> {
    let version = store.doc().schema_version()?;
    if store.doc().schema_register()? >= version {
        return Ok(None);
    }
    let meta = CommitMeta::new(
        derived_id::<CommandId>(
            store.workspace_id(),
            &format!("command:repair-schema-register:{version}"),
        ),
        AuthorContext::system(),
        "repair:schema-register",
        clock.now(),
    );
    store.command(&meta, |doc| doc.set_schema_register(version))
}

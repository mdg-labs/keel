//! Keeping the SQLite index of a workspace current: what the core does with it after a command,
//! an import, a compaction and an open.
//!
//! # The index is derived data
//!
//! The document is the source of truth and a command is acknowledged once its commit is on
//! disk. The index is updated after that, in one SQLite transaction together with the document
//! version it then reflects, and before the subscribers are told, so a query issued on an
//! event sees the change. The core remembers the version the index holds; an update names the
//! version it starts from, and the index refuses to patch rows it does not hold that version of
//! (see `keel_index::Index::apply_changes`).
//!
//! # What an index failure does
//!
//! An index update that fails after a durable commit never fails the command (it happened, and
//! a caller that retried it would do it twice) and never leaves the index quietly stale. The
//! core brings it current at once (a catch-up from the version it records, a rebuild when that
//! cannot be done); if that fails too, the index is *unavailable*: queries
//! are answered from the document (`Query::Items`, `Query::Search`, `Query::History` and
//! `Query::Activity` through a temporary index built from it, the others by reading it), so they
//! are right, only without the index (what the history of a change log that other clients wrote
//! cannot describe is a record of its own, see `keel_domain::history`; the derivation returns an
//! error only for a document that is corrupt locally, and what a very deeply nested structure in
//! such a log costs is stated in the history docs of `keel_store`), and the next command that
//! reaches the commit stage (also one that changes nothing), the next import (also one that
//! brings nothing new) and the next open try to bring the index current again by opening the
//! file (a damaged one is replaced) and rebuilding it, as does a compaction that took in
//! changes. A command that is refused before the commit stage, and a query, never retry.
//!
//! A crash between the commit and the index update leaves the index at the version before it.
//! The next open finds the recorded version is one the document holds and has gone past, and
//! catches the index up (see below).
//!
//! # Catching the index up
//!
//! An import, a compaction that took in changes, a call of `Core::take_in_local_changes` that
//! took in changes, a reopen and an open call `IndexPipeline::sync`,
//! which asks the file which document version it records (through the handle the process holds,
//! or by opening it) and decides by that alone:
//!
//! * the file records the document's version: it is used as it is and nothing is written, also
//!   when this process brought it to an older version itself (another process has brought it
//!   current since);
//! * the file records a version the document holds and has gone past: the history records of the
//!   commits the file lacks (`keel_store::WorkspaceDoc::history_since`) name the entities they
//!   changed, and so do the entities whose state differs between the recorded version and the
//!   document's as the merged document reads it (a commit that sets and clears a key has no
//!   effect of its own on the entity, but its writes can win against a concurrent deletion, so
//!   the entity reads differently now and no record names it); the index writes those entities
//!   again and the records themselves in one transaction that records the document's version
//!   last, so the work grows with the commits taken in and not with the workspace;
//! * the file records a version the document is *behind* (a process that is ahead of this one
//!   wrote it): the file is left alone, never set back to this process's older version, and
//!   queries are answered from the document until it has taken in what the file holds;
//! * anything else is a rebuild in full: a file with no completed rebuild or of another schema, a
//!   version the document does not hold and is not behind (another history, or a document and a
//!   file that each hold what the other lacks), a version that is not one, a history that cannot
//!   place a change (a commit under `HistoryEntity::Unplaced`, which says too little to name the
//!   rows), a commit that began before the recorded version and goes on after it, a commit that
//!   wrote the `peers` map while the index holds history rows of commits without metadata (their
//!   author is read from that map, so rows already written can read differently now), a
//!   container the recorded version held that the commits took out of the document (a row that
//!   another client wrote, replaced by a later write to the same key), a tree node the recorded
//!   version held whose `id` the commits set again or that they bring back into the tree (a
//!   record is placed by the `id` its node holds now): in both the records of the commits that
//!   wrote to them are placed by what the document holds now, so rows already written belong
//!   elsewhere, and a catch-up that fails in any step.
//!
//! No decision is taken on trust. Every write, a catch-up and a rebuild alike, starts by checking
//! in its own write transaction that the file still records what the decision was made on (the
//! version a catch-up starts from; a rebuild's expected record, which may be none). A file that
//! records something else is not written: the sync reads what it records now and decides again,
//! so a process that brought the file forward in between is used as it is, one that is ahead
//! leaves the file alone, and none sets it back. That happens at most `MAX_PLANS` times for one
//! sync, after which the file stays unwritten and the index is not used (the document answers).
//! A rebuild that is refused this way is not counted as one. The index never claims to be
//! current when it is not; `current` and the read transaction of a query check the file's own
//! record against the version of the document.
//!
//! # Which workspaces have an index
//!
//! A workspace written by a newer Keel opens read-only and has no index: creating or updating
//! the file would write into a folder that open promises not to change, and its document may
//! not be readable by this client's index code. Its queries are answered from the document. Nor
//! has a workspace an index that opens read-only because an older build holds it back from being
//! migrated: that open writes nothing. A
//! workspace that becomes read-only while it is open, whichever way (a compaction, including the
//! one a command or an import triggers, `Core::take_in_local_changes`, or a reopen after a failed
//! write; an import of a blob of a newer schema is refused and does not make it read-only), stops
//! using the file the same way: it writes nothing new to it from then on (neither rows, nor a
//! rebuild, nor a replacement of the file), lets go of its handle, so that the newer Keel can
//! replace the file (as the last connection, SQLite then checkpoints the frames this process had
//! already committed into the file and removes `-wal` and `-shm`, so the bytes of the main file
//! may change, not its content or its recorded version), and answers from the document. Every write of the core to
//! the index goes through one gate (`Core::with_index`) that checks this, and a call that may have
//! made the workspace read-only checks it before it goes on. A workspace being created has no
//! index until the creation is finished.
//!
//! # Several processes on one workspace
//!
//! Every process of a workspace (the app, the CLI, the MCP server) has its own document and its
//! own handle on one file that the processes of one index schema version share,
//! `index-v<N>.sqlite` (ADR-0012, note of 2026-12-16). The file records
//! one document version, written in the same SQLite transaction as the rows it describes, and
//! that record is the rule: a process uses the file only when it records the version of its own
//! document, brings it forward when it records an older version of that document, and does not
//! write to it when it records a version its document has not reached; each write checks that
//! in its own transaction. SQLite's locking serialises the writes, and a query reads the recorded version and the rows in one read
//! transaction, so it uses the index only if the file, as that transaction sees it, records the
//! version of this process's document; otherwise the document answers (as above).
//!
//! So a process that brings the file to its own version between another process's commit and that
//! one's index update leaves the second nothing to write, and two processes that take in each
//! other's changes do not rebuild the file after one another. Two processes that write without
//! having taken in each other's changes hold documents that each lack what the other has: the
//! file cannot be patched from either, and each rebuilds it from its own document at its next
//! update until they have exchanged what they wrote. A locked or busy file is an unavailable
//! index, never a damaged one.

use std::cmp::Ordering;
use std::path::Path;
use std::time::{Duration, Instant};

use keel_domain::{
    FieldDef, FieldId, HistoryRecords, Node, NodeEntry, NodeId, Person, PersonId, ReadError,
    TreeView, Workflow, WorkflowId, Workspace, WorkspaceRead,
};
use keel_index::{Applied, Index, IndexChange, IndexSource, IndexState};
use keel_store::{ChangeId, StoreError, Version, WorkspaceDoc};

use crate::event::ChangedEntity;

/// The document as the index reads it.
pub(crate) struct DocSource<'a>(pub &'a WorkspaceDoc);

/// A row that cannot be read is absent from every read, and so from the index.
fn row<T>(read: Result<Option<T>, StoreError>) -> Result<Option<T>, ReadError> {
    match read {
        Err(StoreError::Malformed { .. }) => Ok(None),
        read => read.map_err(|err| unreadable(&err)),
    }
}

fn unreadable(err: &StoreError) -> ReadError {
    ReadError::new(err.to_string())
}

impl WorkspaceRead for DocSource<'_> {
    fn workspace(&self) -> Result<Option<Workspace>, ReadError> {
        self.0.workspace()
    }

    fn people(&self) -> Result<Vec<Person>, ReadError> {
        self.0.people()
    }

    fn peers(&self) -> Result<Vec<keel_domain::PeerInfo>, ReadError> {
        self.0.peers()
    }

    fn workflows(&self) -> Result<Vec<Workflow>, ReadError> {
        self.0.workflows()
    }

    fn fields(&self) -> Result<Vec<FieldDef>, ReadError> {
        self.0.fields()
    }

    fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError> {
        self.0.nodes()
    }

    fn description(&self, node: NodeId) -> Result<Option<String>, ReadError> {
        self.0.description(node)
    }

    fn history(&self) -> Result<HistoryRecords<'_>, ReadError> {
        self.0.history()
    }
}

impl IndexSource for DocSource<'_> {
    fn person(&self, id: PersonId) -> Result<Option<Person>, ReadError> {
        row(self.0.get_person(id))
    }

    fn workflow(&self, id: WorkflowId) -> Result<Option<Workflow>, ReadError> {
        row(self.0.get_workflow(id))
    }

    fn field(&self, id: FieldId) -> Result<Option<FieldDef>, ReadError> {
        row(self.0.get_field(id))
    }

    fn node(&self, id: NodeId) -> Result<Option<(Node, Option<NodeId>)>, ReadError> {
        Ok(self
            .0
            .get_node(id)
            .map_err(|err| unreadable(&err))?
            .map(|node| (node, self.0.parent(id))))
    }

    fn children(&self, parent: Option<NodeId>) -> Result<Vec<NodeId>, ReadError> {
        match self.0.children(parent) {
            Ok(children) => Ok(children),
            Err(StoreError::UnknownNode(_)) => Ok(Vec::new()),
            Err(err) => Err(unreadable(&err)),
        }
    }
}

/// The index entities a command's changed entities stand for.
///
/// A `Status` is reported only next to the `Workflow` that holds it, and a `FieldOption` next
/// to its `Field`, and those rewrite the statuses and options; they add nothing here. A
/// `DroppedValue` is a value cleared from an item, reported next to the `Item` the same command
/// rewrote, so it stands for that item. The workspace row, the saved views and the dependencies
/// have no table in the index: they are read from the document, and only their history is
/// materialized.
pub(crate) fn index_changes(changed: &[ChangedEntity]) -> Vec<IndexChange> {
    changed
        .iter()
        .filter_map(|entity| match entity {
            ChangedEntity::Workspace(_)
            | ChangedEntity::View(_)
            | ChangedEntity::Dependency(_)
            | ChangedEntity::Status(_)
            | ChangedEntity::FieldOption(_) => None,
            ChangedEntity::Person(id) => Some(IndexChange::Person(*id)),
            ChangedEntity::Workflow(id) => Some(IndexChange::Workflow(*id)),
            ChangedEntity::Field(id) => Some(IndexChange::Field(*id)),
            ChangedEntity::Project(id) | ChangedEntity::Item(id) => Some(IndexChange::Node(*id)),
            ChangedEntity::DroppedValue(dropped) => Some(IndexChange::Node(dropped.item)),
        })
        .collect()
}

enum Slot {
    /// No index: a read-only workspace, or one whose creation is not finished.
    Off,
    /// An index is wanted and is not usable; the next sync opens it again and rebuilds it.
    Unavailable,
    /// A handle on a file that this process does not write to now: it records a document
    /// version this process's document has not reached (a process that is ahead of this one
    /// wrote it), or it moved under every attempt to write to it. Queries are answered from the
    /// document, and the next sync reads the file's record again.
    Held(Index),
    /// The index holds the document as of `version`, as far as this process knows: another
    /// process may have written to the file since, which every use of the index checks.
    Current { index: Index, version: Vec<u8> },
}

/// What the file records, as far as a sync can tell.
enum Found {
    /// The document version the last completed rebuild or update recorded.
    Recorded(Vec<u8>),
    /// The file holds no completed rebuild: it was just created, or never finished one.
    Empty,
}

/// How an index that records another version than the document's is brought current.
enum Plan {
    /// The document is behind the file: leave the file alone.
    Behind,
    /// The records of the commits the document holds that the file's version does not, and
    /// whether those commits wrote the `peers` map.
    CatchUp {
        records: Vec<keel_domain::HistoryRecord>,
        changed: Vec<keel_domain::HistoryEntity>,
        peers_written: bool,
    },
    Rebuild,
}

/// How a decision made on what the file recorded ended.
enum Settled {
    /// The file now records the document's version.
    Current,
    /// The file records a version the document has not reached and was left alone.
    Held,
    /// The file records something else than the decision was made on, and nothing was written.
    Moved,
    /// A write failed; the file is as it was.
    Failed,
}

/// How many times a sync reads the file's record and decides again when another process changes
/// it between the decision and the write. Past it the file stays unwritten and the index is not
/// used, so the document answers.
const MAX_PLANS: u32 = 4;

/// The index of one open workspace.
pub(crate) struct IndexPipeline {
    slot: Slot,
    /// A test hook: the next update fails and leaves the index unavailable.
    fail_next_update: bool,
    /// How many times the whole index was rebuilt from the document, for tests.
    rebuilds: u64,
    /// How long the last sync took, for the benchmark.
    last_sync: Duration,
    /// A test hook: runs after a write to the index is decided and before it is made.
    before_write: Option<Box<dyn FnMut() + Send>>,
}

impl IndexPipeline {
    pub(crate) const fn off() -> Self {
        Self {
            slot: Slot::Off,
            fail_next_update: false,
            rebuilds: 0,
            last_sync: Duration::ZERO,
            before_write: None,
        }
    }

    /// Sets the hook that runs between the decision to write to the index and the write.
    pub(crate) fn set_before_write(&mut self, hook: Box<dyn FnMut() + Send>) {
        self.before_write = Some(hook);
    }

    /// Turns the index on, for a workspace that is open for writing, and brings it current.
    pub(crate) fn start(&mut self, path: &Path, doc: &WorkspaceDoc) {
        self.slot = Slot::Unavailable;
        self.sync(path, doc);
    }

    /// Lets go of the index and its file: nothing is read from it or written to it until
    /// [`start`](Self::start). For a workspace that became read-only while it was open.
    pub(crate) fn turn_off(&mut self) {
        self.slot = Slot::Off;
    }

    pub(crate) const fn is_on(&self) -> bool {
        !matches!(self.slot, Slot::Off)
    }

    /// The index when it reflects the document, `None` when queries have to use the document.
    /// The file is asked which version it records, so an index file another process wrote to
    /// since is not answered from.
    pub(crate) fn current(&self) -> Option<&Index> {
        match &self.slot {
            Slot::Current { index, version }
                if index.doc_version().ok().flatten().as_deref() == Some(version.as_slice()) =>
            {
                Some(index)
            }
            _ => None,
        }
    }

    /// The index and the document version it was last brought to, for a read that checks the
    /// file's recorded version itself (inside the read transaction that reads the rows).
    pub(crate) fn reader(&self) -> Option<(&Index, &[u8])> {
        match &self.slot {
            Slot::Current { index, version } => Some((index, version.as_slice())),
            Slot::Off | Slot::Unavailable | Slot::Held(_) => None,
        }
    }

    pub(crate) fn fail_next_update(&mut self) {
        self.fail_next_update = true;
    }

    /// How many times the whole index was rebuilt from the document since this pipeline was made.
    pub(crate) const fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// How long the last [`sync`](Self::sync) took.
    pub(crate) const fn last_sync(&self) -> Duration {
        self.last_sync
    }

    /// Updates the index after a command made the commit `change` that changed `changed`: the
    /// rows of the entities, and the history records of the commit, in one update. Never fails:
    /// an update that does not work (the history of the commit cannot be derived, say) leaves the
    /// index to be rebuilt (see the module docs). When the file does not record the version this
    /// process last brought it to (another process wrote to it), the file is brought current from
    /// what it records instead (see [`sync`](Self::sync)), which also covers this commit.
    pub(crate) fn after_command(
        &mut self,
        path: &Path,
        doc: &WorkspaceDoc,
        changed: &[ChangedEntity],
        change: ChangeId,
    ) {
        if self.fail_next_update {
            self.fail_next_update = false;
            if self.is_on() {
                self.slot = Slot::Unavailable;
            }
            return;
        }
        let (mut index, version) = match std::mem::replace(&mut self.slot, Slot::Unavailable) {
            Slot::Off => {
                self.slot = Slot::Off;
                return;
            }
            // An index that is unavailable is tried again.
            Slot::Unavailable => {
                self.sync(path, doc);
                return;
            }
            Slot::Held(index) => {
                self.slot = Slot::Held(index);
                self.sync(path, doc);
                return;
            }
            Slot::Current { index, version } => {
                if index.doc_version().ok().flatten().as_deref() != Some(version.as_slice()) {
                    self.slot = Slot::Current { index, version };
                    self.sync(path, doc);
                    return;
                }
                (index, version)
            }
        };
        let Ok(now) = doc.version().map(|now| now.to_bytes()) else {
            return;
        };
        let source = DocSource(doc);
        self.before_write();
        let applied = doc.history_of(change).ok().and_then(|history| {
            index
                .apply_changes(&source, &index_changes(changed), &history, &version, &now)
                .ok()
        });
        match applied {
            Some(Applied::Incremental) => {
                self.slot = Slot::Current {
                    index,
                    version: now,
                };
            }
            Some(Applied::Rebuilt) => {
                self.rebuilds += 1;
                self.slot = Slot::Current {
                    index,
                    version: now,
                };
            }
            // The file does not record the version this update was to start from (another
            // process wrote to it since it was read), or the update failed: what the file
            // records now decides, as for any sync.
            Some(Applied::Stale) | None => {
                self.slot = Slot::Held(index);
                self.sync(path, doc);
            }
        }
    }

    /// Makes the index reflect the document when something other than a command may have
    /// changed it (an import, a compaction, a reopen, an open, a command another process's write
    /// to the file overtook).
    ///
    /// The file's own record decides, whether or not this process holds a handle from before
    /// (a process whose document is where it left it with the file does not ask):
    ///
    /// * it records the document's version: used as it is, nothing is written;
    /// * it records a version the document holds and has gone past: caught up from the history
    ///   records of the commits since, in one update (see `keel_index::Index::apply_changes`);
    /// * it records a version the document is behind (another process took in changes this one
    ///   has not): left alone, and answered from the document until this one has taken them in;
    /// * anything else (no completed rebuild, another schema, a version the document does not
    ///   hold and does not lie behind, a commit of the history that cannot be placed, a catch-up
    ///   that fails): rebuilt in full.
    pub(crate) fn sync(&mut self, path: &Path, doc: &WorkspaceDoc) {
        let started = Instant::now();
        self.sync_inner(path, doc);
        self.last_sync = started.elapsed();
    }

    fn sync_inner(&mut self, path: &Path, doc: &WorkspaceDoc) {
        let mut held = match std::mem::replace(&mut self.slot, Slot::Unavailable) {
            Slot::Off => {
                self.slot = Slot::Off;
                return;
            }
            Slot::Unavailable => None,
            Slot::Held(index) => Some(index),
            Slot::Current { index, version } => {
                // The document is where this process left it with the file: nothing to ask. A
                // file that another process has written to since is told apart when the index
                // is used, and by the next command's update.
                if doc.version().is_ok_and(|now| now.to_bytes() == version) {
                    self.slot = Slot::Current { index, version };
                    return;
                }
                Some(index)
            }
        };
        let Ok(now) = doc.version().map(|now| now.to_bytes()) else {
            return;
        };
        for _ in 0..MAX_PLANS {
            let Some((mut index, found)) = Self::find(path, held.take(), &now) else {
                return;
            };
            match self.settle(&mut index, doc, found, &now) {
                Settled::Current => {
                    self.slot = Slot::Current {
                        index,
                        version: now,
                    };
                    return;
                }
                Settled::Held => {
                    self.slot = Slot::Held(index);
                    return;
                }
                Settled::Failed => return,
                // Another process wrote to the file between the read and the write: read it
                // again and decide again.
                Settled::Moved => held = Some(index),
            }
        }
        // The file kept moving: leave it unwritten and unclaimed; the next sync starts again.
        if let Some(index) = held {
            self.slot = Slot::Held(index);
        }
    }

    /// Decides by what the file records and writes accordingly; every write checks, in its own
    /// transaction, that the file still records what the decision was made on.
    fn settle(
        &mut self,
        index: &mut Index,
        doc: &WorkspaceDoc,
        found: Found,
        now: &[u8],
    ) -> Settled {
        let recorded = match found {
            Found::Empty => return self.rebuild(index, doc, now, None),
            Found::Recorded(recorded) if recorded == now => return Settled::Current,
            Found::Recorded(recorded) => recorded,
        };
        match Self::plan(doc, &recorded) {
            Plan::Behind => Settled::Held,
            Plan::Rebuild => self.rebuild(index, doc, now, Some(&recorded)),
            Plan::CatchUp {
                records,
                changed,
                peers_written,
            } => {
                // Which person and client a commit without metadata is attributed to is read
                // from the `peers` map, so rows the index already holds for such commits can
                // read differently now.
                if peers_written && index.has_unattributed_history().unwrap_or(true) {
                    self.rebuild(index, doc, now, Some(&recorded))
                } else {
                    self.catch_up(index, doc, &records, &changed, &recorded, now)
                }
            }
        }
    }

    /// The index file and what it records: through the handle this process holds, or by opening
    /// the file (which replaces one that is missing, damaged or of another schema).
    fn find(path: &Path, held: Option<Index>, now: &[u8]) -> Option<(Index, Found)> {
        if let Some(index) = held {
            match index.doc_version() {
                Ok(Some(recorded)) => return Some((index, Found::Recorded(recorded))),
                Ok(None) => return Some((index, Found::Empty)),
                // The handle is let go before the file is opened again.
                Err(_) => drop(index),
            }
        }
        match Index::open(path, now) {
            Ok((index, IndexState::Fresh)) => Some((index, Found::Recorded(now.to_vec()))),
            Ok((index, IndexState::Behind(recorded))) => Some((index, Found::Recorded(recorded))),
            Ok((index, IndexState::NeedsRebuild(_))) => Some((index, Found::Empty)),
            Err(_) => None,
        }
    }

    /// How a file that records `recorded`, which is not the document's version, is brought
    /// current.
    fn plan(doc: &WorkspaceDoc, recorded: &[u8]) -> Plan {
        let (Some(then), Ok(now)) = (Version::from_bytes(recorded), doc.version()) else {
            return Plan::Rebuild;
        };
        match now.compare(&then) {
            Some(Ordering::Less) => Plan::Behind,
            Some(Ordering::Greater) => match doc.history_since(&then) {
                Ok(Some(since)) => Plan::CatchUp {
                    records: since.records,
                    changed: since.changed,
                    peers_written: since.peers_written,
                },
                _ => Plan::Rebuild,
            },
            _ => Plan::Rebuild,
        }
    }

    /// Brings the file from the version it records to the document's with the entities the
    /// records of the commits in between name and the records themselves, in one update. A
    /// catch-up that fails is a rebuild.
    fn catch_up(
        &mut self,
        index: &mut Index,
        doc: &WorkspaceDoc,
        records: &[keel_domain::HistoryRecord],
        merged: &[keel_domain::HistoryEntity],
        recorded: &[u8],
        now: &[u8],
    ) -> Settled {
        let Some(changes) = IndexChange::from_history_since(records, merged) else {
            return self.rebuild(index, doc, now, Some(recorded));
        };
        self.before_write();
        match index.apply_changes(&DocSource(doc), &changes, records, recorded, now) {
            Ok(Applied::Incremental) => Settled::Current,
            Ok(Applied::Rebuilt) => {
                self.rebuilds += 1;
                Settled::Current
            }
            Ok(Applied::Stale) => Settled::Moved,
            Err(_) => self.rebuild(index, doc, now, Some(recorded)),
        }
    }

    /// Rebuilds the index from the document through the handle on its file, provided the file
    /// still records `expected` (`None`: no completed rebuild) when the write happens. A file
    /// that records something else is left as it is: it is not counted as a rebuild.
    fn rebuild(
        &mut self,
        index: &mut Index,
        doc: &WorkspaceDoc,
        now: &[u8],
        expected: Option<&[u8]>,
    ) -> Settled {
        self.before_write();
        match index.rebuild_from_if_recorded(&DocSource(doc), now, expected) {
            Ok(true) => {
                self.rebuilds += 1;
                Settled::Current
            }
            Ok(false) => Settled::Moved,
            Err(_) => Settled::Failed,
        }
    }

    /// The test hook that runs between a decision and its write.
    fn before_write(&mut self) {
        if let Some(hook) = self.before_write.as_mut() {
            hook();
        }
    }
}

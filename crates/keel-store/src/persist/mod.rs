//! A workspace on disk: `workspace.json`, snapshots, one append-only update log per writing
//! peer, and the locks that keep processes from writing as one peer.
//!
//! ```text
//! <workspace>/
//!   workspace.json            format version, workspace ID, creation time; no business data
//!   workspace.lock            held shared by every open process, exclusively by a compactor
//!   doc/
//!     snapshot-<n>.bin        the whole document; the newest that loads is the base of a load
//!     updates/<peer>/
//!       peer.lock             OS lock held by the one process writing as <peer>
//!       owner                 client kind and person the peer belongs to
//!       <n>.seg               segments of update records (see the `log` module)
//!   attachments/              empty until the attachment store exists
//! ```
//!
//! # Durability
//!
//! [`Store::command`] returns only after the command's update is written to the peer's log
//! and `sync_all` has returned for it. Snapshots are written to a temporary file, flushed and
//! renamed. On Unix the directory is flushed after a file is created or renamed; Windows has no
//! directory flush through the standard library, so there the file system's own journal orders
//! the directory entries, and nothing relies on more than that.
//!
//! A write that fails after the document was changed leaves the document in memory ahead of
//! the log. The [`Store`] then refuses everything with [`StoreError::Unusable`]; opening the
//! workspace again rebuilds the document from what is on disk.
//!
//! # Loading
//!
//! A load starts from the newest snapshot that loads and belongs to this workspace (a snapshot
//! that exists but cannot be read fails the open, see `snapshot`) and imports
//! every record of every peer's log on top of it. Importing is idempotent and order-independent,
//! so records a snapshot already holds do no harm, and a crash between writing a snapshot and
//! deleting the records it holds only leaves work for the next compaction. What a load does not
//! accept is reported in [`OpenReport`] and never stops the open:
//!
//! * A log is read up to its first record that does not check out. Nothing after it is read,
//!   because no trusted length says where the next record starts. If the file merely ends
//!   inside a record, that is [`SkipKind::IncompleteTail`] (a writer that died or is still
//!   appending); anything else is [`SkipKind::Damaged`], with the peer, segment and offset.
//! * A segment or snapshot that belongs to another workspace is never merged into the document
//!   (the library cannot undo an import, and `meta.workspace_id` would resolve to either
//!   workspace's value); it is [`SkipKind::WrongWorkspace`].
//!
//! # When a record of another peer may be imported
//!
//! A record is imported when it is complete and its checksum matches. That does **not** prove
//! it is durable: the writer's flush may not have returned, and a power loss then can remove it
//! while a record of the importer that depends on it survives. So a store that imported
//! another peer's records from a segment flushes that segment itself before it appends any
//! record of its own ([`Store::command`]), and a command whose flush fails is refused before it
//! writes anything. This holds for the records imported when the workspace is opened (and for
//! those a compaction imports). Importing another process's new records while the workspace is
//! open is not part of this item; whatever does it has to keep the same order: the segments it
//! imported from are flushed before the next append of its own.
//!
//! # A record whose dependencies are in no log
//!
//! Damage, a deleted file or a lost record can leave a record whose predecessors are in no log
//! and no snapshot. The library keeps such a change pending, so it is not part of the
//! document. A load compares every record's end version with the document's and reports each
//! record that did not apply as an orphan ([`OpenReport::orphaned`]); the workspace opens
//! without them, the segment holding one is never removed by compaction, and nothing panics.
//!
//! # Which peer a process writes as
//!
//! A peer ID is held by one process at a time (see `peer_lock`). A process takes the first free
//! slot of its own person and client kind whose log is clean, and a fresh random peer ID
//! otherwise. A slot is also retired once the logs are read if a record that waits for missing
//! predecessors holds operations of its peer ID or depends on operations of it beyond what the
//! document holds: the owner of such a slot would otherwise reuse operation IDs of the record
//! and could never write again. A retired slot is marked and never taken again. **A log is never
//! cut.** A log that does not end cleanly is retired: the bytes
//! after its last record are either an append that never finished or damage to records another
//! process may already have imported, and the log cannot tell which. Writing on after cutting
//! them would reuse operation IDs those other processes hold, and the library rejects the new
//! changes as `UsedOpID`. The cost is one retired slot per writer that died mid-append.
//! Before its first write a process imports its own log, so its operation counters continue
//! after everything it wrote before.
//!
//! # Compaction
//!
//! [`Store::compact`] takes `workspace.lock` exclusively, so no other process has the workspace
//! open and none can open it. It imports every log (a process that ran and exited since this
//! one loaded left records this one has not seen), writes the whole document, history
//! included, as the next snapshot, reads it back and compares its version with the document's,
//! and only then deletes the segments whose records the snapshot holds and the older
//! snapshots, except any newer than the snapshot this store is based on that it did not take
//! in. Compaction takes in every valid snapshot of this workspace that another process wrote
//! since (and removes it after the new snapshot is verified); a newer one that is damaged or
//! belongs to another workspace is neither merged nor removed, and one that cannot be read
//! fails the compaction. A segment is kept when it has an orphaned or unimportable record, or
//! when it ends in anything but a clean end or an interrupted append with no record inside. A
//! crash at any point leaves either the previous snapshot with every segment or the new snapshot with some
//! segments that the next compaction removes. Dropping history is not done here.

mod layout;
mod log;
mod peer_lock;
mod snapshot;

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use keel_domain::{AuthorContext, Clock, CommitMeta, IdSource, PeerId, WorkspaceId};
use loro::{EncodedBlobMode, Frontiers, LoroDoc, VersionVector};

use crate::doc::{ChangeId, Version, WorkspaceDoc};
use crate::error::StoreError;
use layout::{FORMAT_VERSION, Layout, WorkspaceFile, io_err, sync_dir, write_atomic};
use log::{LogWriter, Tail};

type Result<T> = std::result::Result<T, StoreError>;

/// How long [`Store::compact`] waits to take the shared workspace lock back.
const RELOCK_ATTEMPTS: u32 = 100;
const RELOCK_WAIT: Duration = Duration::from_millis(50);

/// Which peer ID a process writes as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PeerPolicy {
    /// The person and client the process writes for. A peer ID belongs to one such pair for
    /// its whole life.
    pub author: AuthorContext,
}

impl PeerPolicy {
    #[must_use]
    pub const fn new(author: AuthorContext) -> Self {
        Self { author }
    }
}

/// Where in a peer's log something was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogPosition {
    pub peer: PeerId,
    pub segment: u64,
    /// Byte offset in the segment file.
    pub offset: u64,
}

/// What a load did not accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Snapshot { number: u64 },
    Log(LogPosition),
}

/// Why something was not loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipKind {
    /// A log ends inside a record: an append that did not finish.
    IncompleteTail,
    /// Bytes that do not check out: a bad checksum or header, or a length that was damaged.
    Damaged,
    /// A file that belongs to another workspace.
    WrongWorkspace,
    /// A record or snapshot that checks out as bytes but the library refused.
    Unimportable,
    /// A file that could not be read.
    Unreadable,
}

/// One thing a load left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub source: Source,
    pub kind: SkipKind,
    pub detail: String,
}

/// What [`Store::open`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenReport {
    /// The peer ID this process writes as.
    pub peer: PeerId,
    /// The number of the snapshot the load started from.
    pub snapshot: u64,
    /// How many log records were imported.
    pub records_loaded: usize,
    /// Everything a load did not accept; empty for a clean open.
    pub skipped: Vec<Skipped>,
    /// Records whose predecessors are in no log: they are not part of the document.
    pub orphaned: Vec<LogPosition>,
    /// Temporary files an interrupted write left, removed by this open.
    pub removed_temp_files: usize,
}

impl OpenReport {
    /// Whether the load accepted everything it found.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.skipped.is_empty() && self.orphaned.is_empty()
    }
}

/// What [`Store::compact`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactReport {
    /// The number of the new snapshot.
    pub snapshot: u64,
    pub segments_removed: usize,
    /// Segments left in place because they hold something the snapshot does not.
    pub segments_kept: usize,
    pub snapshots_removed: usize,
}

/// One workspace folder, open for one process as one peer.
pub struct Store {
    layout: Layout,
    workspace: WorkspaceId,
    peer: PeerId,
    doc: WorkspaceDoc,
    /// The snapshot the document is based on: the one loaded, then the last one compacted.
    snapshot: u64,
    /// What the document held when it was last known to be on disk.
    logged: Version,
    writer: LogWriter,
    /// Segments of other peers that records were imported from and that this process has not
    /// flushed yet; flushed before the next append.
    unflushed_foreign: Vec<PathBuf>,
    /// The shared workspace lock; `None` only inside [`compact`](Self::compact).
    shared: Option<File>,
    _peer_lock: File,
    usable: bool,
}

impl Store {
    /// Creates the workspace folder `dir` for `workspace_id`: `workspace.json`, the first
    /// snapshot of a new document, and the empty `doc/updates` and `attachments` folders. The
    /// workspace row is written by the first command. `workspace.json` is written last, so a
    /// folder without it is not a workspace and creating again replaces what the failed attempt
    /// left.
    ///
    /// # Errors
    ///
    /// [`StoreError::AlreadyExists`] when `dir` holds a workspace, [`StoreError::Io`] for a
    /// file operation, [`StoreError::Crdt`] when the library refuses a write.
    pub fn create(
        dir: &Path,
        workspace_id: WorkspaceId,
        ids: &impl IdSource,
        clock: &impl Clock,
    ) -> Result<()> {
        let layout = Layout::new(dir);
        match fs::metadata(layout.workspace_file()) {
            Ok(_) => return Err(StoreError::AlreadyExists(dir.display().to_string())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(io_err(&layout.workspace_file(), &err)),
        }
        for folder in [layout.updates_dir(), layout.attachments_dir()] {
            fs::create_dir_all(&folder).map_err(|err| io_err(&folder, &err))?;
        }
        let mut doc = WorkspaceDoc::new(workspace_id, ids, clock)?;
        snapshot::write(&layout, 1, &doc.export_snapshot()?)?;
        let file = WorkspaceFile {
            format_version: FORMAT_VERSION,
            workspace_id,
            created_at: clock.now(),
        };
        let json =
            serde_json::to_vec_pretty(&file).map_err(|err| StoreError::Crdt(err.to_string()))?;
        write_atomic(&layout.workspace_file(), &json)
    }

    /// Opens the workspace folder `dir` and loads it: the newest snapshot that loads, then
    /// every record of every peer's log. Nothing in the folder is touched when the format is
    /// newer than this Keel reads.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotAWorkspace`], [`StoreError::BadWorkspaceFile`] and
    /// [`StoreError::NewerFormat`] for a folder that is not one this Keel can read,
    /// [`StoreError::WorkspaceLocked`] while another process compacts,
    /// [`StoreError::NoSnapshot`] when no snapshot loads, [`StoreError::Io`] for a file
    /// operation. Damage in logs is not an error: it is in the [`OpenReport`].
    pub fn open(dir: &Path, policy: &PeerPolicy) -> Result<(Self, OpenReport)> {
        let layout = Layout::new(dir);
        let file = layout::read_workspace_file(&layout)?;
        let workspace = file.workspace_id;
        let shared = peer_lock::lock_shared(&layout.workspace_lock())?;
        let removed_temp_files = layout.remove_temp_files()?;

        let mut skipped = Vec::new();
        let (snapshot, mut doc) = snapshot::load_newest(&layout, workspace, &mut skipped)?;
        let mut slot = peer_lock::allocate(&layout, workspace, policy.author)?;
        let baseline = doc.doc.oplog_vv();
        let mut loaded = load_logs(
            &layout,
            workspace,
            &mut doc,
            slot.peer,
            &baseline,
            &mut skipped,
        )?;
        // The slot was chosen before the logs were read. If records that wait for missing
        // predecessors hold or depend on operations of its peer ID, the document does not
        // continue after them and a write would reuse their IDs: the slot is retired.
        if loaded.blocked.contains(&slot.peer) {
            let retired = slot.peer;
            slot = peer_lock::replace(&layout, slot, policy.author)?;
            // Records of the retired peer were read as its own; they are another peer's now.
            let held: Vec<PathBuf> = loaded
                .segments
                .iter()
                .filter(|segment| segment.peer == retired)
                .map(|segment| segment.path.clone())
                .collect();
            loaded.foreign_to_flush.extend(held);
        }
        // The own log is imported like every other one: the next operation of this peer ID
        // must continue after every operation it ever wrote.
        doc.set_peer_id(slot.peer)?;
        let writer = match layout.segments(slot.peer)?.last() {
            Some(number) => LogWriter::resume(&layout.segment(slot.peer, *number))?,
            None => LogWriter::create(&layout.segment(slot.peer, 0), workspace, slot.peer)?,
        };
        let logged = doc.version()?;
        let report = OpenReport {
            peer: slot.peer,
            snapshot,
            records_loaded: loaded.records,
            skipped,
            orphaned: loaded.orphaned,
            removed_temp_files,
        };
        let store = Self {
            layout,
            workspace,
            peer: slot.peer,
            doc,
            snapshot,
            logged,
            writer,
            unflushed_foreign: loaded.foreign_to_flush,
            shared: Some(shared),
            _peer_lock: slot.lock,
            usable: true,
        };
        Ok((store, report))
    }

    /// The workspace this folder holds.
    #[must_use]
    pub const fn workspace_id(&self) -> WorkspaceId {
        self.workspace
    }

    /// The peer ID this process writes as.
    #[must_use]
    pub const fn peer_id(&self) -> PeerId {
        self.peer
    }

    /// The document, for reading.
    #[must_use]
    pub const fn doc(&self) -> &WorkspaceDoc {
        &self.doc
    }

    /// Runs one command: `write` changes the document, which is then committed with `meta` as
    /// one change and appended to this peer's log. Returns the change, or `None` when `write`
    /// changed nothing, and returns only after the update is on disk: only then is the command
    /// acknowledged.
    ///
    /// When `write` fails before its first write to the document, the document is as it was
    /// and the store stays usable. When it fails after, or the commit or the append fails, the
    /// document in memory holds a change the log does not, and the store is
    /// [`Unusable`](StoreError::Unusable) from then on.
    ///
    /// # Errors
    ///
    /// What `write` returns, [`StoreError::Unusable`], [`StoreError::Io`] when a flush or the
    /// append fails, [`StoreError::Crdt`] when the library refuses the commit or the export.
    pub fn command(
        &mut self,
        meta: &CommitMeta,
        write: impl FnOnce(&mut WorkspaceDoc) -> Result<()>,
    ) -> Result<Option<ChangeId>> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.doc.require_committed("starting a command")?;
        // Before the document changes: a failure here leaves nothing to undo.
        self.flush_foreign()?;
        if let Err(err) = write(&mut self.doc) {
            if self
                .doc
                .require_committed("checking the failed command")
                .is_err()
            {
                self.usable = false;
            }
            return Err(err);
        }
        self.log_committed(meta)
            .inspect_err(|_| self.usable = false)
    }

    fn log_committed(&mut self, meta: &CommitMeta) -> Result<Option<ChangeId>> {
        let change = self.doc.commit(meta)?;
        let version = self.doc.version()?;
        if version == self.logged {
            return Ok(change);
        }
        let update = self.doc.export_updates_since(&self.logged)?;
        self.writer.append(&update)?;
        self.logged = version;
        Ok(change)
    }

    fn flush_foreign(&mut self) -> Result<()> {
        while let Some(path) = self.unflushed_foreign.last().cloned() {
            // A segment compaction removed has nothing left to flush: its records are in a
            // flushed snapshot.
            match OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|file| file.sync_all())
            {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(io_err(&path, &err)),
            }
            self.unflushed_foreign.pop();
        }
        Ok(())
    }

    /// Writes the whole document as the next snapshot and removes the log segments and older
    /// snapshots it makes redundant. Needs the workspace to itself: it releases this process's
    /// share of `workspace.lock` and takes it exclusively, and the other processes' shares
    /// make it fail with [`StoreError::CompactionBusy`]. The store is usable after a failure
    /// of any kind except a lost lock, which makes it [`Unusable`](StoreError::Unusable).
    ///
    /// # Errors
    ///
    /// [`StoreError::CompactionBusy`] when another process has the workspace open,
    /// [`StoreError::SnapshotVerify`] when the new snapshot does not load back to the document
    /// (it is removed and nothing else is), [`StoreError::UncommittedWrites`],
    /// [`StoreError::Unusable`], [`StoreError::Io`].
    pub fn compact(&mut self) -> Result<CompactReport> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.doc.require_committed("compacting")?;
        // Locking exclusively on a second handle while this one holds a share would never
        // succeed, so the share is let go first. In that gap another process may open the
        // workspace (compaction then waits for a later try) or compact it itself.
        self.shared = None;
        let outcome = match peer_lock::try_lock_exclusive(&self.layout.workspace_lock()) {
            Ok(Some(exclusive)) => {
                let outcome = self.compact_exclusive();
                drop(exclusive);
                outcome
            }
            Ok(None) => Err(StoreError::CompactionBusy),
            Err(err) => Err(err),
        };
        let restored = self.retake_shared().and_then(|()| self.ensure_writer());
        if let Err(err) = restored {
            self.usable = false;
            return Err(err);
        }
        outcome
    }

    fn retake_shared(&mut self) -> Result<()> {
        let mut attempt = 0;
        loop {
            match peer_lock::lock_shared(&self.layout.workspace_lock()) {
                Ok(file) => {
                    self.shared = Some(file);
                    return Ok(());
                }
                Err(StoreError::WorkspaceLocked) if attempt < RELOCK_ATTEMPTS => {
                    attempt += 1;
                    std::thread::sleep(RELOCK_WAIT);
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Another process that compacted while this one let go of the lock removed this peer's
    /// segments (their records were in its snapshot); the writer then points at a deleted
    /// file, and appending to it would acknowledge records nobody can read.
    fn ensure_writer(&mut self) -> Result<()> {
        if self.writer.path().is_file() {
            return Ok(());
        }
        self.roll_writer()
    }

    fn roll_writer(&mut self) -> Result<()> {
        let next = self
            .layout
            .segments(self.peer)?
            .last()
            .map_or(0, |number| number + 1);
        self.writer = LogWriter::create(
            &self.layout.segment(self.peer, next),
            self.workspace,
            self.peer,
        )?;
        Ok(())
    }

    fn compact_exclusive(&mut self) -> Result<CompactReport> {
        // A process that compacted while this one had let go of the lock wrote a newer snapshot
        // and removed the segments it holds; this document may lack its changes, and a snapshot
        // written from it would shadow that one. Their changes are taken in first. The workspace
        // of each was checked when it was loaded, so the import cannot merge another document.
        let mut merged = Vec::new();
        for (number, mut newer) in
            snapshot::load_newer(&self.layout, self.workspace, self.snapshot)?
        {
            self.doc.import(&newer.export_snapshot()?)?;
            merged.push(number);
        }
        let known = self.doc.doc.oplog_vv();
        let mut skipped = Vec::new();
        let loaded = load_logs(
            &self.layout,
            self.workspace,
            &mut self.doc,
            self.peer,
            &known,
            &mut skipped,
        )?;
        // What was imported is on disk in the logs it came from, so it is not this peer's to
        // log again; those segments must still be flushed before this peer appends.
        self.logged = self.doc.version()?;
        self.unflushed_foreign.extend(loaded.foreign_to_flush);

        let number = self.layout.snapshots()?.last().map_or(1, |last| last + 1);
        snapshot::write(&self.layout, number, &self.doc.export_snapshot()?)?;
        if let Err(err) = self.verify_snapshot(number) {
            // The file is this call's own and is not trusted; the previous snapshot and every
            // segment are untouched.
            let _ = fs::remove_file(self.layout.snapshot(number));
            return Err(err);
        }
        let loaded_from = std::mem::replace(&mut self.snapshot, number);

        // The own writer moves to a new segment first, so that a failure while deleting leaves
        // the store writing to a segment that stays.
        self.roll_writer()?;
        let mut removed = 0;
        let mut kept = 0;
        let mut touched = BTreeSet::new();
        for segment in &loaded.segments {
            if segment.removable {
                fs::remove_file(&segment.path).map_err(|err| io_err(&segment.path, &err))?;
                touched.insert(self.layout.peer_dir(segment.peer));
                removed += 1;
            } else {
                kept += 1;
            }
        }
        for dir in touched {
            sync_dir(&dir)?;
        }
        let snapshots_removed = snapshot::remove_older(&self.layout, number, loaded_from, &merged)?;
        self.unflushed_foreign.clear();
        Ok(CompactReport {
            snapshot: number,
            segments_removed: removed,
            segments_kept: kept,
            snapshots_removed,
        })
    }

    fn verify_snapshot(&self, number: u64) -> Result<()> {
        let reloaded = snapshot::load(&self.layout, number, self.workspace)
            .map_err(|(_, why)| StoreError::SnapshotVerify(why))?;
        if reloaded.version()? == self.doc.version()? {
            Ok(())
        } else {
            Err(StoreError::SnapshotVerify(
                "it holds other changes than the document".to_owned(),
            ))
        }
    }
}

struct SegmentInfo {
    peer: PeerId,
    path: PathBuf,
    /// Every record is in the document and nothing but an interrupted append follows them.
    removable: bool,
}

struct LoadedLogs {
    records: usize,
    segments: Vec<SegmentInfo>,
    orphaned: Vec<LogPosition>,
    /// Segments of other peers with records the document did not hold before.
    foreign_to_flush: Vec<PathBuf>,
    /// Peer IDs that records waiting on missing predecessors write as or depend on beyond what
    /// the document holds. Writing as one of them would reuse operation IDs that are taken.
    blocked: BTreeSet<PeerId>,
}

/// What an update record covers: the version it ends at and the changes it depends on.
struct RecordSpan {
    end: VersionVector,
    deps: Frontiers,
}

/// Imports every record of every peer's log into `doc`, naming in `skipped` what it cannot.
/// `baseline` is what the document held before: a foreign segment is worth flushing only if it
/// has a record beyond it.
fn load_logs(
    layout: &Layout,
    workspace: WorkspaceId,
    doc: &mut WorkspaceDoc,
    own: PeerId,
    baseline: &VersionVector,
    skipped: &mut Vec<Skipped>,
) -> Result<LoadedLogs> {
    let mut segments = Vec::new();
    let mut foreign_to_flush = Vec::new();
    // Each record that imported, with its segment and the version it ends at.
    let mut imported: Vec<(usize, LogPosition, RecordSpan)> = Vec::new();
    for peer in layout.peers()? {
        for number in layout.segments(peer)? {
            let path = layout.segment(peer, number);
            let bytes = fs::read(&path).map_err(|err| io_err(&path, &err))?;
            let parsed = log::parse(&bytes, workspace, peer);
            let at = |offset: u64| LogPosition {
                peer,
                segment: number,
                offset,
            };
            let index = segments.len();
            let mut intact = true;
            let mut brings_new = false;
            for record in &parsed.records {
                match import_record(doc, record.blob) {
                    Ok(span) => {
                        brings_new |= !baseline.includes_vv(&span.end);
                        imported.push((index, at(record.offset), span));
                    }
                    Err(detail) => {
                        intact = false;
                        skipped.push(Skipped {
                            source: Source::Log(at(record.offset)),
                            kind: SkipKind::Unimportable,
                            detail,
                        });
                    }
                }
            }
            if let Some(entry) = skip_for_tail(&parsed.tail, bytes.len(), &at) {
                skipped.push(entry);
            }
            if peer != own && brings_new {
                foreign_to_flush.push(path.clone());
            }
            segments.push(SegmentInfo {
                peer,
                path,
                removable: intact && (parsed.tail == Tail::Clean || parsed.tail.is_torn_only()),
            });
        }
    }
    doc.rescan();
    // A record that imported but whose predecessors are in no log and no snapshot waits in the
    // library and is not in the document: its end is beyond what the document holds.
    let held = doc.doc.oplog_vv();
    let mut orphaned = Vec::new();
    let mut blocked = BTreeSet::new();
    for (index, position, span) in &imported {
        if !held.includes_vv(&span.end) {
            orphaned.push(*position);
            segments[*index].removable = false;
            let held_up_to = |peer: u64| held.get(&peer).copied().unwrap_or(0);
            blocked.extend(
                span.end
                    .iter()
                    .filter(|(peer, end)| **end > held_up_to(**peer))
                    .map(|(peer, _)| PeerId::new(*peer)),
            );
            blocked.extend(
                span.deps
                    .iter()
                    .filter(|id| id.counter >= held_up_to(id.peer))
                    .map(|id| PeerId::new(id.peer)),
            );
        }
    }
    Ok(LoadedLogs {
        records: imported.len(),
        segments,
        orphaned,
        foreign_to_flush,
        blocked,
    })
}

/// Imports one update record. The library's own checks cover the blob; the record's checksum
/// already vouched that these are the bytes that were written, header bytes included. Only an
/// update is accepted: a snapshot in a log would merge a whole other document.
fn import_record(doc: &mut WorkspaceDoc, blob: &[u8]) -> std::result::Result<RecordSpan, String> {
    let meta = LoroDoc::decode_import_blob_meta(blob, false).map_err(|err| err.to_string())?;
    if !matches!(meta.mode, EncodedBlobMode::Updates) {
        return Err(format!("a {} blob is not an update", meta.mode));
    }
    doc.doc.import(blob).map_err(|err| err.to_string())?;
    Ok(RecordSpan {
        end: meta.partial_end_vv,
        deps: meta.start_frontiers,
    })
}

fn skip_for_tail(
    tail: &Tail,
    file_len: usize,
    at: &impl Fn(u64) -> LogPosition,
) -> Option<Skipped> {
    let unread = |offset: u64| (file_len as u64).saturating_sub(offset);
    let (kind, position, detail) = match tail {
        Tail::Clean => return None,
        Tail::Incomplete {
            offset,
            record_inside: false,
        } => (
            SkipKind::IncompleteTail,
            *offset,
            format!(
                "the log ends inside a record; {} bytes not read",
                unread(*offset)
            ),
        ),
        Tail::Incomplete {
            offset,
            record_inside: true,
        } => (
            SkipKind::Damaged,
            *offset,
            format!(
                "a record's length reaches past the end of the log but a complete record starts \
                 inside it; {} bytes not read",
                unread(*offset)
            ),
        ),
        Tail::Invalid { offset, reason } => (
            SkipKind::Damaged,
            *offset,
            format!("{reason}; {} bytes not read", unread(*offset)),
        ),
        Tail::WrongWorkspace { found } => (
            SkipKind::WrongWorkspace,
            0,
            format!("the segment belongs to workspace {found}"),
        ),
    };
    Some(Skipped {
        source: Source::Log(at(position)),
        kind,
        detail,
    })
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("folder", &self.layout.root())
            .field("workspace", &self.workspace)
            .field("peer", &self.peer)
            .field("usable", &self.usable)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::layout::ScratchDir;
    use keel_domain::{
        Audit, Client, CommitMeta, FixedClock, IdSourceExt, Person, PersonId, PersonKind,
        SeededIdSource, Timestamp,
    };

    use super::*;

    fn person(ids: &SeededIdSource) -> Person {
        let id: PersonId = ids.next_id();
        Person {
            id,
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: None,
            audit: Audit::created(Timestamp::from_millis(1), id),
            tombstone: None,
        }
    }

    #[test]
    fn a_failed_append_makes_the_store_refuse_everything_after_it() {
        let scratch = ScratchDir::new("unusable");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(5);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let meta = || {
            CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };

        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        let first = person(&ids);
        store
            .command(&meta(), |doc| doc.put_person(&first))
            .unwrap();

        // A log that cannot be written to: its handle was opened read-only.
        let segment = store.writer.path().to_path_buf();
        store.writer = LogWriter::from_file(File::open(&segment).unwrap(), &segment);
        let lost = person(&ids);
        let failed = store.command(&meta(), |doc| doc.put_person(&lost));
        assert!(matches!(failed, Err(StoreError::Io { .. })), "{failed:?}");
        let after = person(&ids);
        assert_eq!(
            store.command(&meta(), |doc| doc.put_person(&after)),
            Err(StoreError::Unusable)
        );
        assert_eq!(store.compact().unwrap_err(), StoreError::Unusable);
        drop(store);

        // What was acknowledged is there; what was not, is not.
        let (store, again) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert_eq!(again.peer, report.peer);
        assert!(store.doc().get_person(first.id).unwrap().is_some());
        assert!(store.doc().get_person(lost.id).unwrap().is_none());
        assert!(store.doc().get_person(after.id).unwrap().is_none());
        drop(store);
    }

    #[test]
    fn a_command_that_fails_before_writing_leaves_the_store_usable() {
        let scratch = ScratchDir::new("validation");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(6);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let meta = || {
            CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };
        let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();

        let refused = store.command(&meta(), |_| Err(StoreError::UnknownNode(ids.next_id())));
        assert!(matches!(refused, Err(StoreError::UnknownNode(_))));
        let fine = person(&ids);
        assert!(
            store
                .command(&meta(), |doc| doc.put_person(&fine))
                .unwrap()
                .is_some()
        );
        drop(store);
    }
}

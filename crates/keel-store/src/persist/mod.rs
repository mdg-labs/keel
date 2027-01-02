//! A workspace on disk: `workspace.json`, snapshots, one append-only update log per writing
//! peer, and the locks that keep processes from writing as one peer.
//!
//! ```text
//! <workspace>/
//!   workspace.json            format version, workspace ID, creation time; no business data
//!   workspace.creating        instead of workspace.json while a creation is unfinished
//!   workspace.restoring       beside it while a restore fills the folder
//!   workspace.lock            held shared by every open process (one that stands aside: only
//!                             while it reads the folder), exclusively by a compactor, an open
//!                             that migrates, a creation and a restore
//!   migration.lock            held by the one open that is about to migrate
//!   held-back.lock            held shared by every process that stands aside
//!   doc/
//!     snapshot-<n>.bin        the whole document; the newest that loads is the base of a load
//!     updates/<peer>/
//!       peer.lock             OS lock held by the one process writing as <peer>
//!       writes-v<N>.lock      OS lock the same process holds; <N> is the schema its build writes
//!       owner                 client kind and person the peer belongs to
//!       <n>.seg               segments of update records (see the `log` module)
//!   attachments/sha256/       the attached files, once each (see the `blobs` module)
//!   blob-<pid>-<n>.tmp        a file being copied into attachments/; a killed process leaves it
//! ```
//!
//! # Durability
//!
//! [`Store::command`] returns only after the command's update is written to the peer's log
//! and `sync_all` has returned for it. Snapshots are written to a temporary file, flushed and
//! renamed. On Unix the directory is flushed after a file is created or renamed; Windows has no
//! directory flush through the standard library, so there the file system's own journal orders
//! the directory entries, and nothing relies on more than that, with one exception: the rename
//! that finishes a creation is acknowledged right after it, with no later flush to carry it,
//! so the renamed `workspace.json` is itself flushed (`sync_all` on a handle opened for
//! writing, which on NTFS commits the metadata log through the rename) before the creation
//! returns. That relies on the file system honouring `FlushFileBuffers`; a power loss cannot
//! be simulated here, so no test shows the durability itself. A test shows that a flush that
//! fails after the rename is returned as an error, with the workspace whole on disk.
//!
//! A write that fails after the document was changed leaves the document in memory ahead of
//! the log. The [`Store`] then refuses everything with [`StoreError::Unusable`]; opening the
//! workspace again rebuilds the document from what is on disk.
//!
//! # Creating a workspace
//!
//! A folder is a workspace once it has `workspace.json`, and a creation brings that file into
//! being last, by renaming `workspace.creating` (which has the same content) after everything
//! the creation wrote is flushed. [`Store::begin_create`] makes the folder under that marker and
//! returns the open store; the caller runs the creation command; [`Store::finish_create`] does the
//! rename. A process killed before the rename leaves a folder that [`Store::open`] refuses as
//! [`StoreError::NotAWorkspace`] and that creating again at the same place makes whole: it
//! removes the leftovers it recognises as its own and starts over. A folder with
//! `workspace.json` is never created over ([`StoreError::AlreadyExists`]), nothing that is not
//! recognised as an unfinished creation is removed, and a second process creating, opening or
//! compacting the folder meanwhile is refused, because the creation holds `workspace.lock`
//! exclusively. The `create` module docs have the sequence and the rules for what is removed.
//! [`Store::create`] is the same without a command: an empty document under `workspace.json`.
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
//! * A newer snapshot that is **damaged**, or that belongs to another workspace, is passed over
//!   for an older one, and the store is then read-only ([`Store::damaged_snapshot_notice`]): the
//!   newest state on disk is not the one loaded. The compaction that wrote a damaged file removed
//!   the segments it holds, and a file of another workspace can lie where such a snapshot was, so
//!   changes made after the older snapshot may be missing. Such an open writes what an open of a
//!   newer document writes, which is nothing: no migration runs, no peer slot is taken and no
//!   file is removed, so the file that was passed over stays as it is. The way back is to restore
//!   a backup ([`restore_workspace`]).
//!
//! * A log is read up to its first record that does not check out. Nothing after it is read,
//!   because no trusted length says where the next record starts. If the file merely ends
//!   inside a record, that is [`SkipKind::IncompleteTail`] (a writer that died or is still
//!   appending); anything else is [`SkipKind::Damaged`], with the peer, segment and offset.
//!   Damaged is not always final: a record that does not check out and reaches the end of the
//!   file, and a length that reaches past the end whose tail the search for a record could not
//!   rule out within its budget, may be an append still landing, and a later
//!   [`Store::take_in_local_changes`] reads it again. The entries that are final (the log is
//!   stopped for good, the segment belongs to another workspace, the library refused a record)
//!   are also in [`OpenReport::damage`], which a caller that has to tell the user keeps, since
//!   no later scan reports a stopped log again. The reload of the logs that [`Store::compact`]
//!   makes meets the same damage in a log another process wrote since the last look; what no
//!   open, scan or earlier compaction reported is kept for [`Store::take_compaction_damage`],
//!   also when the compaction then fails.
//! * A segment or snapshot that belongs to another workspace is never merged into the document
//!   (the library cannot undo an import, and `meta.workspace_id` would resolve to either
//!   workspace's value); it is [`SkipKind::WrongWorkspace`]. A snapshot of another workspace
//!   above the one loaded also makes the store read-only, as above; a segment does not.
//!
//! [`Store::compact`] writes its snapshot above every file, so it fails, writing no snapshot and
//! removing nothing, while a snapshot newer than the one the document is based on is damaged or
//! belongs to another workspace, and it removes no snapshot that is either.
//!
//! # A document the folder no longer gives back
//!
//! An open store holds a whole document, which the folder may have stopped holding: the snapshot
//! it loaded removed or damaged from outside, next to a newer one that does not load. A caller
//! that opens the folder again after a failure therefore does it through
//! [`Store::open_again`], which replaces the store only by an open that gives back everything
//! the store's document holds. Otherwise the store stays, read-only, as what may be the only
//! complete copy: it serves the document, says so
//! ([`Store::damaged_snapshot_notice`]) and writes it to a backup, passing over the newer
//! snapshots that do not load.
//!
//! # When a record of another peer may be imported
//!
//! A record is imported when it is complete and its checksum matches. That does **not** prove
//! it is durable: the writer's flush may not have returned, and a power loss then can remove it
//! while a record of the importer that depends on it survives. So a store that imported
//! another peer's records from a segment flushes that segment itself before it appends any
//! record of its own ([`Store::command`]), and a command whose flush fails is refused before it
//! writes anything. This holds for the records imported when the workspace is opened (and for
//! those a compaction imports, and for those [`Store::take_in_local_changes`] imports while the
//! workspace is open: the segments it imported from are flushed before the next append of its
//! own).
//!
//! # Updates handed in by another replica
//!
//! [`Store::import_updates`] takes a blob of updates another replica exported (another local
//! process now, the relay later). A blob that is in no log on this machine would be lost when the
//! process ends, so the blob is made durable the way a command's update is: it is appended, as
//! it arrived, to this peer's log and flushed before the call returns, after the foreign segments
//! the store still has to flush, so the order above holds. Loading imports every record of every
//! log whoever wrote it, so the record needs no other home. Before the document changes the blob
//! is checked: it must be an update (a snapshot would merge a whole other document), it must not
//! hold the creation of another workspace (the library cannot undo an import, and
//! `meta.workspace_id` would resolve to either workspace's value; the check imports the blob into
//! a document of its own, where the creation cannot lose), applied to a copy of this document it
//! must leave `meta.workspace_id` as it is, it must not raise the schema version above what
//! this client understands (judged by the version the blob's result would have, the highest of the
//! schema version register and the `schema_versions` set, so a register that the blob lowers
//! does not hide a version), and it must apply whole: a blob whose changes wait for changes this
//! document lacks is refused, because what it would do once they arrive cannot be checked now,
//! and nothing is logged for it. (The sender exports the updates since the version of this
//! document, which always apply.) The copy cannot hold the changes that wait in the logs for the
//! same reason (see the next section), so a blob that brings them makes them effective and the
//! result is checked on the real document: if it breaks a rule above the store is unusable,
//! which drops the document in memory, and nothing was logged, so what is on disk is what it
//! was before the call.
//! The same goes for a logged change that waited and turns out to move a node, in a tree below
//! another container, that the tree did not create. A document whose logs hold such a move is
//! refused by an open, a take-in, such an import, a compaction and a backup, but not by a peek
//! (the `limits` module docs have the rule).
//!
//! An import can leave the schema version register below the version of the document: two
//! replicas that migrated concurrently to different versions each wrote it, and the later write
//! wins whichever version it holds. The version itself does not go down (it is the highest of the
//! register and the set), and an import that finds the register low rewrites it once the blob is
//! durable, in a commit of the system identity (the `migrate` module docs have the details). A
//! rewrite that fails does not fail the import, which is on disk already; one that fails after
//! it wrote leaves the store unusable ([`Store::is_usable`]), as any failed command does, with
//! a commit in the document that no log holds, so the caller opens the workspace again before it
//! reads anything, and the next writing open rewrites the register.
//!
//! # What other processes append while the workspace is open
//!
//! [`Store::take_in_local_changes`] takes in the records the other processes of the workspace
//! appended to their logs since the store last looked, for a caller that polls (ADR-0012: 100 ms
//! gave a median pickup of 61 to 88 ms at 0.1 ms per idle scan). The caller decides when to look;
//! the store starts no thread. The `follow` module docs have the rules of the scan; in short:
//!
//! * The store keeps, for every segment it has read, where the next record starts and how long
//!   the file was. A call lists the peers and their segments, opens only the segments whose length
//!   changed (and those that end in a record that does not check out, see below), reads them from
//!   that offset on and imports the records that are complete and whose checksum matches. A call
//!   that finds nothing new writes nothing, and opens no segment whose length is what it was
//!   unless that segment ends in a record that does not check out. While
//!   the store holds its peer slot, the segments of its own peer are not read: it is their only
//!   writer. A store that holds none (it went read-only, and a newer build of the same person and
//!   client may take the slot it let go of) reads them like the others'; what it appended itself
//!   is in its document and is not counted.
//! * A record is imported from the other peer's log and is not written again to this peer's: it is
//!   in a log on this machine already, so the document is then marked as logged up to the version
//!   it holds, and the store's next command logs its own changes only. The segments records were
//!   imported from are flushed before that command appends (the rule of the previous section).
//! * A file that ends inside a record, or a record that does not check out and reaches exactly to
//!   the end of the file (a file whose size grew before its data landed), may be an append that
//!   is not finished: nothing is imported from it and nothing is reported. A file that ends
//!   inside a record is read again when it has grown, and is not opened while its length is what
//!   it was. A record that is all there but does not check out is read again at every call,
//!   whatever the length, until it is whole or until more bytes follow it, which is damage. A
//!   search inside an incomplete tail for a complete record that ran out of its budget, as one
//!   over a large append in flight does, is not damage for the scan; only a complete record found
//!   inside the tail is (the load and a compaction keep such a segment either way). Damage (a
//!   segment of another workspace, and a segment that became shorter than what was read from it,
//!   included) stops the reading of that segment, is reported once by the call
//!   that found it in [`TakenIn::skipped`], and leaves the other logs to be taken in. Logs are
//!   never cut. A record that checks out and that the library refuses is reported and passed
//!   over, as a load does.
//! * A record may depend on a record in a log that is read later, or in a segment or peer
//!   directory that does not exist yet. The library keeps it pending; it takes effect when the
//!   record it waits for is imported, by the same call or a later one. Such a record counts in
//!   [`TakenIn::records`] and does not make [`TakenIn::changed`] true.
//! * Another process can compact only while this store does not hold the workspace lock (inside
//!   [`Store::compact`], between the two halves of [`Store::finish_create`], where a migrating
//!   open takes its share back, or between the calls of a store that stands aside); the segments
//!   it removed are then in a snapshot this store has not read. The next call finds the snapshot,
//!   takes it in and reads every log again. A compaction of this store reads every log, and the
//!   store keeps where it stopped; what the compaction removes is forgotten, because a segment of
//!   the same name can be created again.
//! * Records that raise the schema version above what this client understands make the store
//!   read-only, as a compaction that meets them does: its peer slot is let go, it stands aside,
//!   nothing is written, and the call succeeds. A register that the records left below the
//!   version is rewritten, as after an import; that is the one write a call that took in changes
//!   makes (and only when the register is low), and a rewrite that fails after its commit leaves
//!   the store unusable ([`Store::is_usable`]).
//! * The document in memory is ahead of the logs this store wrote as soon as a record is
//!   imported, which is harmless: the record is in the log it came from. A call that fails after
//!   the document changed leaves the store unusable, so that the workspace is opened again.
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
//! slot of its own person and client kind whose log is clean, and a fresh peer ID otherwise: random
//! unless the caller injected a source, whose proposals are checked (see `peer_lock`). A slot is also retired once the logs are read if a record that waits for missing
//! predecessors holds operations of its peer ID or depends on operations of it beyond what the
//! document holds: the owner of such a slot would otherwise reuse operation IDs of the record
//! and could never write again. A retired slot is marked and never taken again. **A log is never
//! cut.** A log that does not end cleanly is retired: the bytes
//! after its last record are either an append that never finished or damage to records another
//! process may already have imported, and the log cannot tell which. Writing on after cutting
//! them would reuse operation IDs those other processes hold, and the library rejects the new
//! changes as `UsedOpID`. The cost is one retired slot per writer that died mid-append.
//! Before its first write a process imports its own log again with the slot held, so its
//! operation counters continue after everything it wrote before, also what a previous holder
//! of the slot appended after this process first read the logs.
//!
//! # Migrations and read-only documents
//!
//! Once the snapshot and the logs are loaded the document's schema version (the highest of the
//! `schema_version` register and the `schema_versions` set) decides what the rest of
//! [`Store::open`] does (the `migrate` module has the details). A document that is current is
//! opened as above, and its register is rewritten if a merge left it below the version. An older
//! one gets its pending migrations as commands under this process's peer ID, each flushed
//! before the next, before `open` returns, after a backup of the document as it was is written
//! to the data folder (the `backup` module has its place; when it cannot be written, the open
//! fails and nothing is migrated), unless an **older build** has the workspace open for
//! writing: a peer slot that is held by a process that does not show it writes this build's
//! schema version (see `peer_lock`). Migrating under it would leave it acknowledging edits it
//! checked against a schema the document has left, so the open migrates nothing and is read-only,
//! with [`Store::older_writer`] naming that process; like a read-only open of a newer document it
//! writes nothing. The older slots are looked for before a slot is taken and once more before
//! the migrations, where what the open already did stays done. Once no older build holds a slot,
//! the next open migrates.
//!
//! That open needs the workspace to itself (next paragraph), and a store that cannot write the
//! document for its schema version may stay open for as long as its process runs. So such a
//! store **stands aside**: it keeps no share of `workspace.lock`. That is a store an older build
//! holds back, and one whose document is newer than this build understands, whether it was opened
//! that way or became so while it was open (see "What other processes append while the workspace
//! is open" and "Compaction"). It stays read-only until it is opened again, and takes a share only
//! for a call that reads the folder. [`Store::take_in_local_changes`] does not wait for it: while
//! another process has the workspace to itself, as a migrating open does, the call takes in
//! nothing and the next one looks. A backup ([`Store::write_backup`]) waits for it as an open
//! does, holds it while the document is copied, so that no compaction removes a segment
//! meanwhile, and fails with [`StoreError::WorkspaceLocked`] after the wait. What another process
//! migrated, wrote and compacted meanwhile is taken in like any other change. So that
//! [`restore_workspace`] still does not move the folder under it, such a store holds
//! `held-back.lock` shared for as long as it is open, taken before it lets go of
//! `workspace.lock`. A restore tries that lock exclusively, with `workspace.lock` held, and is
//! refused when it cannot. Nothing else looks at it, and the operating system releases it when
//! the process ends; the empty file stays. A build that knows no `held-back.lock` neither takes
//! it nor looks at it: its restore moves the folder under a store that stands aside (which
//! Windows refuses while the file is open).
//!
//! A store that is read-only only because it was opened past a snapshot keeps its share.
//!
//! An older build that opens the workspace **while** it is being migrated is kept out by
//! `workspace.lock`, which every build takes shared before it reads the document: the migrating
//! open holds it exclusively from before it reads the document it migrates until the last step is
//! flushed, and takes its share back before it returns. A build that opens meanwhile waits for
//! the lock as long as it waits for a compaction and then finds the migrated document, which is
//! read-only for it, or it is refused with [`StoreError::WorkspaceLocked`]; it never writes at
//! the old schema. The lock is the operating system's, so a migration that dies lets go of it and
//! the next open finds whole steps. Only an open with a migration pending does any of this; every
//! other open takes the lock shared and nothing else.
//!
//! * One migrating open goes at a time, by `migration.lock`. It first lets go of its share, so
//!   that opens which all found the migration pending do not keep each other from the exclusive
//!   hold, and it reads the document again once it has the turn: one that waited usually finds the
//!   work done.
//! * The exclusive hold is waited for as long as an open waits for the shared one. A process that
//!   keeps the workspace open past that keeps it from being migrated. When it is an older build
//!   that holds a slot by then, the open is read-only as above; otherwise it fails with
//!   [`StoreError::Io`] and nothing is written. That other process may be an older build that has
//!   not taken its slot yet, or a process that keeps its share while it is read-only: a build
//!   that does not stand aside, or a store opened past a damaged snapshot.
//!
//! A **newer** one is
//! opened read-only, and then the open writes nothing: it takes no peer slot, creates no
//! log segment, removes no temporary file and never compacts, so every file in the folder is
//! what it was, but for the empty `held-back.lock` it makes when there is none, and
//! [`Store::command`] and [`Store::compact`] return [`StoreError::ReadOnly`].
//! That is why the logs are read once before a peer slot is taken, only to learn the schema
//! version. A writing open reads them again, in full, with the slot held (see the previous
//! section), and checks the schema version once more: a document that another process
//! migrated in between is opened read-only too, before a log is created or written and before
//! a migration runs. An open with no migration pending holds the workspace shared, so nothing
//! keeps another process from writing a newer schema between the two reads (an import from a newer
//! replica, or a newer build that migrates without the exclusive hold); what that open already did
//! stays done, the temporary files it removed and the peer slot it took (a directory with no
//! segment, whose lock is let go).
//! A store whose compaction imports a newer schema becomes read-only too (see Compaction), and so
//! does one that takes in other processes' records of a newer schema while it is open (see "What
//! other processes append while the workspace is open").
//!
//! # Compaction
//!
//! [`Store::compact`] takes `workspace.lock` exclusively, so no other process has the workspace
//! open (but one that stands aside, which writes nothing) and none can open it. It imports
//! every log (a process that ran and exited since this one loaded left records this one
//! has not seen), writes the whole document, history
//! included, as the next snapshot, reads it back and compares its version with the document's,
//! and only then deletes the segments whose records the snapshot holds and the older
//! snapshots, except any newer than the snapshot this store is based on that it did not take
//! in. Compaction takes in every valid snapshot of this workspace that another process wrote
//! since (and removes it after the new snapshot is verified); a newer one that belongs to
//! another workspace is neither merged nor removed, and one that cannot be read or is damaged
//! fails the compaction and stays where it is. No compaction removes a damaged snapshot: the one
//! the store is based on can be damaged after it was loaded, and the compaction then writes the
//! next one from the document, which holds its content, and leaves the damaged file.
//! A segment is kept when it has an orphaned or unimportable record, or
//! when it ends in anything but a clean end or an interrupted append with no record inside. A
//! crash at any point leaves either the previous snapshot with every segment or the new snapshot with some
//! segments that the next compaction removes. Dropping history is not done here. If what the
//! compaction imports is a newer schema than this process understands, it stops before it
//! writes anything: the store becomes read-only (its peer slot is let go), stands aside and the
//! call returns [`StoreError::ReadOnly`]. A compaction that took in changes and left the schema
//! version register below the version of the document rewrites it after the compaction is done, as
//! an import does; a rewrite that fails does not fail the compaction, and one that fails after it
//! wrote leaves the store unusable as it does after an import.
//!
//! # Looking at a workspace without opening it
//!
//! [`peek_workspace`] tells which workspace a folder holds, what it is called and whether it
//! would be opened read-only for its schema version or because a snapshot would be passed over,
//! for a client that lists the workspaces of a data folder. It reads
//! the files [`Store::open`] reads and writes nothing, takes no lock and no peer slot, and
//! reads a workspace that another process has open or compacts without making that process
//! wait or fail. The `peek` module docs have what it reads, what it refuses and what it
//! does while a writer appends or compacts.
//!
//! # Backups
//!
//! [`Store::write_backup`] writes the document and the attachments to one file outside the
//! workspace folder, and [`BackupArchive`] reads and checks such a file. The `backup` module
//! docs have the format and the rules.
//!
//! # Waiting for `workspace.lock`
//!
//! A lock that is released a moment late is waited for, not refused at once: on Unix a child
//! process forked while a lock is held keeps it alive until it execs. An open waits up to
//! `SHARED_WAIT` (2 s) for a creation, compaction or migration in another process to end, then
//! returns [`StoreError::WorkspaceLocked`]. A migrating open waits up to `SHARED_WAIT` for the
//! other shares to go and up to `MIGRATION_WAIT` (10 s) for another migrating open (see
//! "Migrations and read-only documents", which also has the waits of a store that keeps no
//! share). A compaction and a creation wait up to `EXCLUSIVE_WAIT`
//! (250 ms) for the other shares of the lock to go, then return
//! [`StoreError::CompactionBusy`] / [`StoreError::CreationBusy`]; it is short because the usual
//! holder is a process that has the workspace open for as long as it runs, so a refusal is the
//! common answer and the wait is spent inside the command that triggered the compaction.
//! Taking the share back after a compaction or a creation waits up to `RETAKE_WAIT` (5 s).
//! Peer slots are waited for in one case: the open that [`PeerPolicy::after_release_of`] marks,
//! which `keel-core` makes again after a failed command, import, compaction or repair commit
//! (the last also while a workspace is first opened). It tries the slot its caller held until it
//! dropped its store first and waits up to `RELEASED_WAIT` (250 ms) for its lock, then falls
//! back to the scan and a new slot as any open does. Nothing is written before a refusal, and no wait changes which lock is taken
//! when. The `peer_lock` module docs have the details.

mod backup;
mod blobs;
mod create;
mod follow;
mod layout;
mod log;
mod peek;
mod peer_lock;
mod restore;
mod snapshot;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use keel_domain::{
    AuthorContext, Client, Clock, CommitMeta, IdSource, PeerId, SystemClock, WorkspaceId,
};
use loro::{EncodedBlobMode, Frontiers, LoroDoc, VersionVector};

use crate::codec::Reader;
use crate::doc::{ChangeId, ImportReport, META, Version, WorkspaceDoc, read_schema_version};
use crate::error::StoreError;
use crate::migrate::{self, AppliedMigration, Registry};
use follow::{Follow, SegmentKey, SegmentRead};
use layout::{Layout, io_err, sync_dir};
use log::{AppendFault, LogWriter, Tail};

pub use backup::{
    BACKUP_FORMAT_VERSION, BackupArchive, BackupEntry, BackupManifest, BackupOptions, BackupOutcome,
};
pub use create::CreateStage;
pub use peek::{WorkspacePeek, peek_workspace};
pub use peer_lock::{BusyHook, LockWaits, on_lock_busy};
pub use restore::{RestoreOptions, RestoreOutcome, RestoreStage, restore_workspace};

type Result<T> = std::result::Result<T, StoreError>;

/// The file in the workspace folder a migrating open locks, so that only one goes at a time.
const MIGRATION_LOCK: &str = "migration.lock";
/// The file in the workspace folder a store that stands aside keeps a share of.
const HELD_BACK_LOCK: &str = "held-back.lock";

/// Where a process takes the peer ID of a new slot from. The default is random; a source can
/// be injected so that equal inputs give equal documents (the peer ID breaks ties between
/// concurrent writes). Whatever it returns is only a proposal: an ID that already has a slot
/// directory (retired slots included), that the document already holds operations of (or, for
/// the slot that replaces a retired one, that a record waiting for missing predecessors holds
/// or depends on), or that the library cannot write as is skipped and the source is asked again, so a source that repeats
/// itself never makes two writers share a peer ID.
pub trait PeerIdSource: Send + Sync {
    fn next_peer_id(&self) -> PeerId;
}

/// Which peer ID a process writes as.
#[derive(Clone)]
#[non_exhaustive]
pub struct PeerPolicy {
    /// The person and client the process writes for. A peer ID belongs to one such pair for
    /// its whole life.
    pub author: AuthorContext,
    /// Where the ID of a new slot comes from; `None` draws it at random.
    pub peer_ids: Option<Arc<dyn PeerIdSource>>,
    /// The slot the caller let go of just before this open, if the open is the one it makes again
    /// after a failed command, import, compaction or repair commit.
    released: Option<PeerId>,
}

impl PeerPolicy {
    #[must_use]
    pub fn new(author: AuthorContext) -> Self {
        Self {
            author,
            peer_ids: None,
            released: None,
        }
    }

    /// The same policy for the open that follows the drop of the store that wrote as `peer`:
    /// the open tries that slot first and waits a short, bounded time (`RELEASED_WAIT`) for its
    /// lock, which a process spawned meanwhile may still hold on Unix. The slot is taken only
    /// when its owner is this policy's, it is not retired and its log is clean, as for any slot;
    /// otherwise, and when the wait runs out, the open goes on as it would without this.
    #[must_use]
    pub const fn after_release_of(mut self, peer: PeerId) -> Self {
        self.released = Some(peer);
        self
    }

    /// The same policy, with new slots' peer IDs proposed by `peer_ids`.
    #[must_use]
    pub fn with_peer_ids(mut self, peer_ids: Arc<dyn PeerIdSource>) -> Self {
        self.peer_ids = Some(peer_ids);
        self
    }
}

impl std::fmt::Debug for PeerPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PeerPolicy")
            .field("author", &self.author)
            .field("peer_ids", &self.peer_ids.as_ref().map(|_| "injected"))
            .field("released", &self.released)
            .finish()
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
    /// The peer ID this process writes as. A read-only store writes nothing: the ID is one the
    /// document drew for itself, no log holds it and nothing is ever written under it.
    pub peer: PeerId,
    /// Whether the store is read-only: the document is newer than this Keel understands, an
    /// older build has the workspace open while migrations are pending (see
    /// [`Store::older_writer`]), or a damaged snapshot or one of another workspace was passed
    /// over (see [`Store::damaged_snapshot_notice`]).
    pub read_only: bool,
    /// The migrations this open ran, in order; empty when the document was current.
    pub migrated: Vec<AppliedMigration>,
    /// The number of the snapshot the load started from.
    pub snapshot: u64,
    /// How many log records were imported.
    pub records_loaded: usize,
    /// Everything a load did not accept; empty for a clean open.
    pub skipped: Vec<Skipped>,
    /// The part of `skipped` that is damage in a log and final: a log the load stopped reading
    /// at a record that does not check out, a segment of another workspace, a record the
    /// library refused. No later [`Store::take_in_local_changes`] reports these again, since a
    /// stopped segment is not read again. An append that may still be landing is in `skipped`
    /// (as [`SkipKind::IncompleteTail`], or [`SkipKind::Damaged`] when the search inside its tail
    /// ran out of budget or a record that does not check out reaches the end of the file) and
    /// not here: a later scan takes the record in when it is whole. A compaction's reload of the
    /// logs reports the damage it is the first to meet through
    /// [`Store::take_compaction_damage`] in the same way.
    pub damage: Vec<Skipped>,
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

/// What [`Store::take_in_local_changes`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakenIn {
    /// Whether the document holds changes it did not hold before.
    pub changed: bool,
    /// How many log records of other peers were imported by this call. A record that waits for
    /// changes the document does not have yet counts, though it changes nothing until they
    /// arrive.
    pub records: usize,
    /// What the call could not take in: damage, a segment of another workspace, a record the
    /// library refused, a file that could not be read. An append that is not finished is none of
    /// these and is not reported. Each damaged segment is reported once, by the call that finds
    /// it; opening the workspace again reports it again.
    pub skipped: Vec<Skipped>,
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
    mode: Mode,
    /// The snapshot the open passed over, which keeps the store read-only.
    fallback: Option<Fallback>,
    /// Why the folder does not give the document back, when [`open_again`](Self::open_again)
    /// kept this store for that reason; it is read-only then.
    kept: Option<String>,
    /// The newest schema version this process understands: the registry's current version.
    supported: u32,
    /// Segments of other peers that records were imported from and that this process has not
    /// flushed yet; flushed before the next append.
    unflushed_foreign: Vec<PathBuf>,
    /// The share of `workspace.lock`; `None` inside [`compact`](Self::compact), and between the
    /// calls of a store that stands aside.
    shared: Option<File>,
    /// The share of `held-back.lock` a store that stands aside keeps instead, which
    /// [`restore_workspace`] sees it by.
    held_back: Option<File>,
    /// How long [`compact`](Self::compact) waits for the other shares of the lock to go.
    waits: LockWaits,
    usable: bool,
    /// A test hook: the next rewrite of the schema version register finds the log unwritable.
    fail_next_rewrite: bool,
    /// A test hook: how many bytes the next backup writes before it fails.
    fail_next_backup: Option<u64>,
    /// What the logs hold that the snapshot does not: what this process read and appended.
    log: LogStats,
    /// How far the logs of the other processes were read, for
    /// [`take_in_local_changes`](Self::take_in_local_changes).
    follow: Follow,
    /// Whether the folder is an unfinished creation (see [`Store::begin_create`]): `shared` then
    /// holds the lock exclusively, and the folder is no workspace until
    /// [`finish_create`](Store::finish_create).
    creating: bool,
}

/// How much update log the workspace has gathered since its last snapshot, as far as this
/// process knows: the records it loaded or appended, and their bytes without the record framing.
/// The core compacts when it passes its threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LogStats {
    pub records: usize,
    pub bytes: u64,
}

/// Whether the store may write.
enum Mode {
    Writing(Writing),
    /// The document is newer than this client, `older_writer` keeps it from being migrated, or a
    /// snapshot was passed over; nothing is written.
    ReadOnly {
        doc_version: u32,
        supported: u32,
        older_writer: Option<Client>,
    },
}

/// What writing needs: the log of this process's peer and the lock on its slot.
struct Writing {
    writer: LogWriter,
    peer_lock: File,
    /// Held as long as `peer_lock`: shows the schema version this process writes.
    _schema_record: File,
}

/// A load that passed over a snapshot for an older one.
#[derive(Debug, Clone, Copy)]
struct Fallback {
    /// The number of the snapshot passed over that is reported.
    passed_over: u64,
    /// Whether that one belongs to another workspace; otherwise it is damaged.
    foreign: bool,
    /// The number of the snapshot the load started from.
    base: u64,
}

impl Fallback {
    /// The fallback `load_newest` made, when it loaded `base` and passed over `skipped`, which
    /// names snapshots newer than `base` only. The newest damaged one is reported, and without
    /// one the newest of another workspace.
    fn of(skipped: &[Skipped], base: u64) -> Option<Self> {
        skipped
            .iter()
            .filter_map(|skip| match (skip.source, skip.kind) {
                (Source::Snapshot { number }, kind) => Some(Self {
                    passed_over: number,
                    foreign: kind == SkipKind::WrongWorkspace,
                    base,
                }),
                _ => None,
            })
            .max_by_key(|fallback| (!fallback.foreign, fallback.passed_over))
    }

    fn message(self) -> String {
        let Self {
            passed_over,
            foreign,
            base,
        } = self;
        let (state, file) = if foreign {
            ("belongs to another workspace", "The file")
        } else {
            ("is damaged", "The damaged file")
        };
        format!(
            "the newest snapshot doc/snapshot-{passed_over}.bin {state}, so this workspace was \
             opened from the older doc/snapshot-{base}.bin and is read-only: changes made after \
             that older snapshot may be missing. {file} is kept; restore a backup to write to the \
             workspace again"
        )
    }
}

/// The hold on `workspace.lock` a load is made under.
struct Held {
    lock: File,
    /// No other process has the workspace open: a creation, or an open that migrates.
    exclusive: bool,
}

impl Store {
    /// Creates the workspace folder `dir` for `workspace_id`: `workspace.json`, the first
    /// snapshot of a new document, and the empty `doc/updates` and `attachments` folders. The
    /// workspace row is written by the first command. `workspace.json` is the last thing
    /// written, so a creation that is interrupted leaves a folder that is not a workspace and
    /// that creating again makes whole (see the module docs).
    ///
    /// # Errors
    ///
    /// [`StoreError::AlreadyExists`] when `dir` holds a workspace,
    /// [`StoreError::CreationBusy`] when another process still holds the folder after
    /// [`EXCLUSIVE_WAIT`](peer_lock::EXCLUSIVE_WAIT),
    /// [`StoreError::UnrecognisedFolder`] when it holds files that are not a workspace and not
    /// an unfinished creation, [`StoreError::Io`] for a file operation, [`StoreError::Crdt`]
    /// when the library refuses a write.
    pub fn create(
        dir: &Path,
        workspace_id: WorkspaceId,
        ids: &impl IdSource,
        clock: &impl Clock,
    ) -> Result<()> {
        Self::create_with_lock_waits(dir, workspace_id, ids, clock, LockWaits::default())
    }

    /// [`create`](Self::create) with other waits for the workspace lock than the defaults, for
    /// tests. Not part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`create`](Self::create).
    #[doc(hidden)]
    pub fn create_with_lock_waits(
        dir: &Path,
        workspace_id: WorkspaceId,
        ids: &impl IdSource,
        clock: &impl Clock,
        waits: LockWaits,
    ) -> Result<()> {
        let prepared = create::prepare(dir, workspace_id, ids, clock, waits.exclusive, &|_| {})?;
        create::commit(&prepared.layout)
    }

    /// Creates the folder `dir` like [`create`](Self::create) but leaves it unfinished and
    /// returns the store open on it, so that the caller can run its creation command before the
    /// folder becomes a workspace. Until [`finish_create`](Self::finish_create) the folder
    /// cannot be opened, and a store that is dropped first leaves it as it is: creating again at
    /// the same place clears it. The store holds the folder exclusively meanwhile.
    ///
    /// # Errors
    ///
    /// Those of [`create`](Self::create), and of [`open`](Self::open) for the store.
    pub fn begin_create(
        dir: &Path,
        workspace_id: WorkspaceId,
        ids: &impl IdSource,
        clock: &impl Clock,
        policy: &PeerPolicy,
    ) -> Result<Self> {
        Self::begin_create_hooked(dir, workspace_id, ids, clock, policy, &|_| {})
    }

    /// [`begin_create`](Self::begin_create) that calls `hook` at each [`CreateStage`], for
    /// tests that stop a creation there. Not part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`begin_create`](Self::begin_create).
    #[doc(hidden)]
    pub fn begin_create_hooked(
        dir: &Path,
        workspace_id: WorkspaceId,
        ids: &impl IdSource,
        clock: &impl Clock,
        policy: &PeerPolicy,
        hook: &dyn Fn(CreateStage),
    ) -> Result<Self> {
        let registry = Registry::shipped();
        registry.check()?;
        let prepared = create::prepare(
            dir,
            workspace_id,
            ids,
            clock,
            LockWaits::default().exclusive,
            hook,
        )?;
        let held = Held {
            lock: prepared.lock,
            exclusive: true,
        };
        let (store, _report) = Self::load(
            prepared.layout,
            workspace_id,
            held,
            policy,
            &registry,
            clock,
            true,
        )?
        .ok_or(StoreError::WorkspaceLocked)?;
        hook(CreateStage::StoreOpened);
        Ok(store)
    }

    /// Makes the folder [`begin_create`](Self::begin_create) made a workspace, by renaming
    /// `workspace.creating` to `workspace.json`, and takes the workspace lock shared like any
    /// open store. Everything the store wrote is flushed by then. A store that is not an
    /// unfinished creation is left as it is.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unusable`] after a failed write, [`StoreError::Io`] when the rename fails
    /// (the folder is then still unfinished) or when the flush after the rename fails (the
    /// folder is then a whole workspace that opens, and that creating again refuses),
    /// [`StoreError::WorkspaceLocked`] when another
    /// process compacted the new workspace before this one could take the shared lock back (the
    /// workspace exists; open it). When the shared lock cannot be taken back, or the peer's
    /// log cannot be made writable again after a compaction by another process removed its
    /// segments, the store is [`Unusable`](StoreError::Unusable) from then on.
    pub fn finish_create(&mut self) -> Result<()> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        if !self.creating {
            return Ok(());
        }
        self.writing()?;
        self.doc.require_committed("finishing the creation")?;
        create::commit(&self.layout)?;
        self.creating = false;
        // The exclusive hold is let go before the shared one is taken, as a compaction does,
        // and in that gap another process may compact and remove this peer's segments.
        self.shared = None;
        #[cfg(test)]
        tests::between_release_and_retake();
        if let Err(err) = self.retake_shared().and_then(|()| self.ensure_writer()) {
            self.usable = false;
            return Err(err);
        }
        Ok(())
    }

    /// Opens the workspace folder `dir` and loads it: the newest snapshot that loads, then
    /// every record of every peer's log, then runs the document migrations that are pending,
    /// after writing a backup of the document as it was outside the folder (see the `migrate`
    /// module docs). Migrations run while no other process can open the workspace (see
    /// "Migrations and read-only documents" in the module docs). Nothing in the folder is touched
    /// when the format is newer than this Keel reads.
    ///
    /// The store is read-only (see [`is_read_only`](Self::is_read_only)) when a newer snapshot
    /// is damaged or of another workspace and the load fell back to an older one (see
    /// [`damaged_snapshot_notice`](Self::damaged_snapshot_notice)): no migration runs and nothing
    /// is written. It is also read-only when the document's
    /// schema version is newer, and when it is older and an older build has the workspace open
    /// for writing (see [`older_writer`](Self::older_writer)): no migration runs then, so an
    /// `Ok` does not say that the document is current. Such an open writes nothing, with one
    /// exception: when the newer schema or the older writer is met only by the second look (another
    /// process wrote a newer schema, or an older one held a slot, meanwhile), the open has
    /// removed temporary files and taken a peer slot already. It then creates no segment and
    /// appends nothing, and lets the slot go. A store that is read-only because of the schema
    /// version, newer or held back by an older writer, keeps no share of the workspace lock, so it
    /// does not stop a later open from migrating.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotAWorkspace`], [`StoreError::BadWorkspaceFile`] and
    /// [`StoreError::NewerFormat`] for a folder that is not one this Keel can read,
    /// [`StoreError::WorkspaceLocked`] when a creation, a compaction or a migration in another
    /// process still holds the workspace after [`SHARED_WAIT`](peer_lock::SHARED_WAIT),
    /// [`StoreError::NoSnapshot`] when no snapshot loads, [`StoreError::Io`] for a file
    /// operation and, with a migration pending, when another process keeps the workspace open or
    /// goes on migrating it past the wait (nothing is written), [`StoreError::MigrationBackup`]
    /// when a migration is pending and the backup that comes first cannot be written (nothing is
    /// migrated),
    /// [`StoreError::Migration`] when a pending migration fails (the document on
    /// disk is as it was before that step, unless its record reached the log whole before a
    /// flush failed; see the `migrate` module docs). Damage in logs is not an error: it is in the
    /// [`OpenReport`].
    pub fn open(dir: &Path, policy: &PeerPolicy) -> Result<(Self, OpenReport)> {
        Self::open_with_registry(dir, policy, &Registry::shipped(), &SystemClock)
    }

    /// [`open`](Self::open) of a folder that has to hold `expected`: the check reads only
    /// `workspace.json`, so a folder that holds another workspace is refused before the
    /// workspace lock, a peer slot, a migration or anything else is written or taken.
    ///
    /// # Errors
    ///
    /// [`StoreError::OtherWorkspace`] for a folder that holds another workspace, and those of
    /// [`open`](Self::open).
    pub fn open_expecting(
        dir: &Path,
        policy: &PeerPolicy,
        expected: WorkspaceId,
    ) -> Result<(Self, OpenReport)> {
        Self::open_waiting(
            dir,
            policy,
            &Registry::shipped(),
            &SystemClock,
            LockWaits::default(),
            Some(expected),
        )
    }

    /// Opens the folder of this store again, as [`open_expecting`](Self::open_expecting) does,
    /// for a caller that does so after a failure of a store that is still usable. The new open
    /// takes this store's place only when its document holds every change this store's document
    /// holds. Returns the damage that open found in the logs ([`OpenReport::damage`]), whether
    /// or not it took the place: no later scan reports a log that stopped for good.
    ///
    /// Otherwise (the folder does not open, or gives back less) this store stays, since it may
    /// hold the only complete copy of the workspace: read-only from then on, its peer slot let
    /// go, with [`damaged_snapshot_notice`](Self::damaged_snapshot_notice) saying why. Nothing
    /// in the folder is deleted or written over either way.
    pub fn open_again(&mut self, policy: &PeerPolicy) -> Vec<Skipped> {
        // The open takes the slot, so it is let go first. The share of the workspace lock stays:
        // no compaction and no restore gets in between.
        if let Mode::Writing(_) = self.mode {
            self.mode = Mode::ReadOnly {
                doc_version: self.doc.schema_version().unwrap_or(self.supported),
                supported: self.supported,
                older_writer: None,
            };
        }
        // The document, not `logged`: a compaction that meets a newer schema version leaves
        // what it took in out of that record.
        let held = self.doc.doc.oplog_vv();
        let (why, damage) = match Self::open_expecting(self.layout.root(), policy, self.workspace) {
            Ok((again, report)) if again.doc.doc.oplog_vv().includes_vv(&held) => {
                *self = again;
                return report.damage;
            }
            Ok((_, report)) => (
                "what it holds now lacks changes that were read from it".to_owned(),
                report.damage,
            ),
            Err(err) => (err.to_string(), Vec::new()),
        };
        // The snapshots that are there now were looked at by that open: a scan for other
        // processes' changes does not stop on them again.
        if let Ok(numbers) = self.layout.snapshots()
            && let Some(newest) = numbers.last()
        {
            self.follow.snapshots_seen = self.follow.snapshots_seen.max(*newest);
        }
        self.kept = Some(why);
        damage
    }

    /// [`open`](Self::open) with other waits for the workspace lock than the defaults, for the
    /// open and for this store's later compactions, for tests. Not part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`open`](Self::open).
    #[doc(hidden)]
    pub fn open_with_lock_waits(
        dir: &Path,
        policy: &PeerPolicy,
        waits: LockWaits,
    ) -> Result<(Self, OpenReport)> {
        let (mut store, report) =
            Self::open_waiting(dir, policy, &Registry::shipped(), &SystemClock, waits, None)?;
        store.waits = waits;
        Ok((store, report))
    }

    /// [`open`](Self::open) with another migration registry and clock than this build's, for
    /// tests of the migration framework. Not part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`open`](Self::open), [`StoreError::BadRegistry`] for a registry with a gap,
    /// [`StoreError::NoMigration`] for a document older than the registry starts at, and
    /// [`StoreError::Migration`] when a migration fails.
    #[doc(hidden)]
    pub fn open_with_registry(
        dir: &Path,
        policy: &PeerPolicy,
        registry: &Registry,
        clock: &impl Clock,
    ) -> Result<(Self, OpenReport)> {
        Self::open_waiting(dir, policy, registry, clock, LockWaits::default(), None)
    }

    fn open_waiting(
        dir: &Path,
        policy: &PeerPolicy,
        registry: &Registry,
        clock: &impl Clock,
        waits: LockWaits,
        expected: Option<WorkspaceId>,
    ) -> Result<(Self, OpenReport)> {
        registry.check()?;
        let layout = Layout::new(dir);
        let file = layout::read_workspace_file(&layout)?;
        if let Some(expected) = expected
            && file.workspace_id != expected
        {
            return Err(StoreError::OtherWorkspace {
                dir: dir.display().to_string(),
                expected: expected.to_string(),
                found: file.workspace_id.to_string(),
            });
        }
        let workspace = file.workspace_id;
        let lock_path = layout.workspace_lock();
        let open_shared = || {
            let held = Held {
                lock: peer_lock::lock_shared(&lock_path, waits.shared)?,
                exclusive: false,
            };
            Self::load(
                layout.clone(),
                workspace,
                held,
                policy,
                registry,
                clock,
                false,
            )
        };
        if let Some(opened) = open_shared()? {
            return Ok(opened);
        }
        // A migration is pending. One open at a time goes on to it, and the others wait here
        // without a share of the workspace, which is what lets that one have it to itself.
        let _turn = peer_lock::take_migration_turn(&layout.root().join(MIGRATION_LOCK))?;
        // Another open may have migrated while this one waited.
        if let Some(opened) = open_shared()? {
            return Ok(opened);
        }
        let in_use = || StoreError::Io {
            path: lock_path.display().to_string(),
            message: "another process has the workspace open, so it cannot be migrated; close it \
                      and open the workspace again"
                .to_owned(),
        };
        let Some(lock) = peer_lock::lock_exclusive(&lock_path, waits.shared)? else {
            // It may be an older build that holds a slot by now, and then the open is read-only.
            return open_shared()?.ok_or_else(in_use);
        };
        let held = Held {
            lock,
            exclusive: true,
        };
        let (mut store, report) = Self::load(
            layout.clone(),
            workspace,
            held,
            policy,
            registry,
            clock,
            false,
        )?
        .ok_or_else(in_use)?;
        // The exclusive hold is let go before the shared one is taken, as a compaction does, and
        // in that gap another process may compact and remove this peer's segments. A store that
        // stands aside keeps neither.
        if store.shared.take().is_some() {
            #[cfg(test)]
            tests::between_release_and_retake();
            store.retake_shared()?;
            store.ensure_writer()?;
        }
        Ok((store, report))
    }

    /// Loads the workspace of `layout` while holding its lock as `held` says, and writes as a
    /// peer of `policy`. `None` when a migration is pending and the hold does not keep other
    /// processes out: the lock is let go and nothing was written.
    fn load(
        layout: Layout,
        workspace: WorkspaceId,
        held: Held,
        policy: &PeerPolicy,
        registry: &Registry,
        clock: &impl Clock,
        creating: bool,
    ) -> Result<Option<(Self, OpenReport)>> {
        let Held {
            lock: shared,
            exclusive,
        } = held;
        let mut skipped = Vec::new();
        let (snapshot, mut doc) = snapshot::load_newest(&layout, workspace, &mut skipped)?;
        let fallback = Fallback::of(&skipped, snapshot);
        let snapshots_seen = newest_snapshot(&layout, snapshot)?;
        let baseline = doc.doc.oplog_vv();
        // A first read of the logs, before any peer slot is taken, only to learn the schema
        // version: taking a slot writes files, and a read-only open writes none.
        let mut first_skipped = Vec::new();
        let first = load_logs(
            &layout,
            workspace,
            &mut doc,
            None,
            &baseline,
            &mut first_skipped,
        )?;
        doc.check_tree_moves(&baseline)?;

        if let Some(why) = why_read_only(&layout, &doc, registry, None, fallback)? {
            skipped.extend(first_skipped);
            let read = (first, skipped, snapshots_seen);
            return Self::read_only(layout, workspace, doc, snapshot, shared, why, read).map(Some);
        }
        if !exclusive && migration_pending(&doc, registry)? {
            return Ok(None);
        }

        #[cfg(test)]
        tests::between_read_and_slot();
        let removed_temp_files = layout.remove_temp_files()?;
        let new_peers = fresh_ids(policy, &doc, registry.current());
        let mut slot = peer_lock::allocate(&layout, workspace, &new_peers)?;
        #[cfg(test)]
        tests::between_slot_and_second_read();
        // With the slot held nobody else appends to its log, so the document must hold every
        // record of it before this process writes: another process may have appended to the
        // log and ended since the first read, and the next operation of this peer ID has to
        // continue after everything it ever wrote. The logs are read again, in full, and this
        // read is the one the report describes.
        let mut loaded = load_logs(
            &layout,
            workspace,
            &mut doc,
            Some(slot.peer),
            &baseline,
            &mut skipped,
        )?;
        doc.check_tree_moves(&baseline)?;
        // Another process may have brought a newer schema since the first read. The open result
        // follows the schema this read loaded and the slots held now: a newer schema, or an older
        // writer while migrations are pending, opens read-only, before a log is written or a
        // migration runs. What the open did before the first verdict was overturned (temporary
        // files removed, a slot taken) stays done.
        if let Some(why) = why_read_only(&layout, &doc, registry, Some(slot.peer), fallback)? {
            let read = (loaded, skipped, snapshots_seen);
            let (store, mut report) =
                Self::read_only(layout, workspace, doc, snapshot, shared, why, read)?;
            report.removed_temp_files = removed_temp_files;
            return Ok(Some((store, report)));
        }
        // If records that wait for missing predecessors hold or depend on operations of the
        // slot's peer ID, the document does not continue after them and a write would reuse
        // their IDs: the slot is retired.
        if loaded.blocked.contains(&slot.peer) {
            let new_peers = fresh_ids(policy, &doc, registry.current());
            slot = Self::replace_retired(&layout, new_peers, slot, &mut loaded)?;
        }
        doc.set_peer_id(slot.peer)?;
        let writer = open_writer(&layout, workspace, slot.peer)?;
        let logged = doc.version()?;
        let mut store = Self {
            layout,
            workspace,
            peer: slot.peer,
            doc,
            snapshot,
            logged,
            mode: Mode::Writing(Writing {
                writer,
                peer_lock: slot.lock,
                _schema_record: slot.writes,
            }),
            fallback: None,
            kept: None,
            supported: registry.current(),
            unflushed_foreign: loaded.foreign_to_flush,
            shared: Some(shared),
            held_back: None,
            waits: LockWaits::default(),
            usable: true,
            fail_next_rewrite: false,
            fail_next_backup: None,
            log: LogStats {
                records: loaded.records,
                bytes: loaded.bytes,
            },
            follow: Follow::new(loaded.reads, snapshots_seen, &loaded.damage),
            creating,
        };
        let migrated = migrate::run_pending(&mut store, registry, clock)?;
        let report = OpenReport {
            peer: slot.peer,
            read_only: false,
            migrated,
            snapshot,
            records_loaded: loaded.records,
            skipped,
            damage: loaded.damage.clone(),
            orphaned: loaded.orphaned,
            removed_temp_files,
        };
        Ok(Some((store, report)))
    }

    /// Retires `slot` and takes a new one; the records of the retired peer, read as its own,
    /// are another peer's now.
    fn replace_retired(
        layout: &Layout,
        mut avoid: peer_lock::NewPeers<'_>,
        slot: peer_lock::Slot,
        loaded: &mut LoadedLogs,
    ) -> Result<peer_lock::Slot> {
        let retired = slot.peer;
        // The operations of a peer whose records wait are not in the document, but its ID is
        // taken all the same.
        avoid.used.extend(loaded.blocked.iter().copied());
        let replacement = peer_lock::replace(layout, slot, &avoid)?;
        let held: Vec<PathBuf> = loaded
            .segments
            .iter()
            .filter(|segment| segment.peer == retired)
            .map(|segment| segment.path.clone())
            .collect();
        loaded.foreign_to_flush.extend(held);
        Ok(replacement)
    }

    /// The store of a document this process does not write (a newer one, one an older writer
    /// keeps from being migrated, or one loaded past a snapshot): loaded, never written.
    fn read_only(
        layout: Layout,
        workspace: WorkspaceId,
        doc: WorkspaceDoc,
        snapshot: u64,
        shared: File,
        why: ReadOnlyWhy,
        (loaded, skipped, snapshots_seen): (LoadedLogs, Vec<Skipped>, u64),
    ) -> Result<(Self, OpenReport)> {
        let ReadOnlyWhy {
            doc_version,
            supported,
            older_writer,
            fallback,
        } = why;
        let peer = doc.peer_id();
        let report = OpenReport {
            peer,
            read_only: true,
            migrated: Vec::new(),
            snapshot,
            records_loaded: loaded.records,
            skipped,
            damage: loaded.damage.clone(),
            orphaned: loaded.orphaned,
            removed_temp_files: 0,
        };
        let logged = doc.version()?;
        let mut store = Self {
            layout,
            workspace,
            peer,
            doc,
            snapshot,
            logged,
            mode: Mode::ReadOnly {
                doc_version,
                supported,
                older_writer,
            },
            fallback,
            kept: None,
            supported,
            unflushed_foreign: Vec::new(),
            shared: Some(shared),
            held_back: None,
            waits: LockWaits::default(),
            usable: true,
            fail_next_rewrite: false,
            fail_next_backup: None,
            log: LogStats {
                records: loaded.records,
                bytes: loaded.bytes,
            },
            follow: Follow::new(loaded.reads, snapshots_seen, &loaded.damage),
            creating: false,
        };
        if older_writer.is_some() || doc_version > supported {
            store.stand_aside()?;
        }
        Ok((store, report))
    }

    /// Lets go of the share of `workspace.lock`, for a store that cannot write the document for
    /// its schema version: it must not keep a later open from migrating, which takes the
    /// workspace exclusively. What a restore sees the store by is taken before the share is let
    /// go.
    fn stand_aside(&mut self) -> Result<()> {
        if self.held_back.is_none() {
            let path = self.layout.root().join(HELD_BACK_LOCK);
            self.held_back = Some(peer_lock::lock_shared(&path, peer_lock::SHARED_WAIT)?);
        }
        self.shared = None;
        Ok(())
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

    /// A second handle on this store's `peer.lock` that keeps the lock held after the store is
    /// dropped, for as long as it is open, as a child process forked meanwhile does on Unix. `None`
    /// for a read-only store, which holds no slot. Not part of the API.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the handle cannot be duplicated.
    #[doc(hidden)]
    pub fn duplicate_peer_lock(&self) -> Result<Option<File>> {
        match &self.mode {
            Mode::Writing(writing) => writing
                .peer_lock
                .try_clone()
                .map(Some)
                .map_err(|err| io_err(&self.layout.peer_lock(self.peer), &err)),
            Mode::ReadOnly { .. } => Ok(None),
        }
    }

    /// Whether the store is read-only: the document is newer than this client understands, an
    /// older build has the workspace open while migrations are pending
    /// ([`older_writer`](Self::older_writer)), a damaged snapshot or one of another workspace
    /// was passed over, or [`open_again`](Self::open_again) kept the store
    /// ([`damaged_snapshot_notice`](Self::damaged_snapshot_notice) for the last two). Such a store
    /// can be read;
    /// [`command`](Self::command) and [`compact`](Self::compact) return
    /// [`StoreError::ReadOnly`], [`StoreError::OlderWriter`] or [`StoreError::DamagedSnapshot`]
    /// and nothing is written.
    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        matches!(self.mode, Mode::ReadOnly { .. })
    }

    /// What to tell a user whose store is read-only because its newest snapshot is damaged or of
    /// another workspace and it was loaded from an older one: the files, and that changes made
    /// after the older one may be missing. For a store [`open_again`](Self::open_again) kept: why
    /// the folder does not give the document back, and how to save it. It is also the message of
    /// [`StoreError::DamagedSnapshot`]. `None` for any other store.
    #[must_use]
    pub fn damaged_snapshot_notice(&self) -> Option<String> {
        match &self.kept {
            Some(why) => Some(format!(
                "this workspace is read-only because its folder no longer gives back everything \
                 that was read from it ({why}). What Keel shows is kept in memory only: back up \
                 the workspace before closing Keel, then restore that backup to write to it again"
            )),
            None => self.fallback.map(Fallback::message),
        }
    }

    /// The writing half of the store, or [`StoreError::ReadOnly`],
    /// [`StoreError::OlderWriter`] or [`StoreError::DamagedSnapshot`], whichever says why it is
    /// read-only. Every path that writes goes through it, so a read-only store has no way to
    /// reach a log.
    fn writing(&mut self) -> Result<&mut Writing> {
        let notice = if self.is_read_only() {
            self.damaged_snapshot_notice()
        } else {
            None
        };
        match &mut self.mode {
            Mode::Writing(writing) => Ok(writing),
            Mode::ReadOnly {
                doc_version,
                supported,
                older_writer,
            } => Err(match (notice, *older_writer) {
                (Some(message), _) => StoreError::DamagedSnapshot {
                    message,
                    doc_version: *doc_version,
                    supported: *supported,
                },
                (None, Some(writer)) => StoreError::OlderWriter {
                    writer,
                    doc_version: *doc_version,
                    supported: *supported,
                },
                (None, None) => StoreError::ReadOnly {
                    doc_version: *doc_version,
                    supported: *supported,
                },
            }),
        }
    }

    /// The client of the older build that had the workspace open for writing when this store
    /// was opened and migrations were pending, so that the store is read-only; `None` otherwise.
    /// [`Client::System`] for a holder whose client could not be told.
    #[must_use]
    pub const fn older_writer(&self) -> Option<Client> {
        match self.mode {
            Mode::ReadOnly { older_writer, .. } => older_writer,
            Mode::Writing(_) => None,
        }
    }

    /// Whether a process other than this store holds a peer slot of the workspace, which every
    /// process that writes it does.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the slots cannot be listed or their locks tried.
    pub fn another_writer_is_open(&self) -> Result<bool> {
        let own = matches!(self.mode, Mode::Writing(_)).then_some(self.peer);
        peer_lock::another_holds_a_slot(&self.layout, own)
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
    /// What `write` returns, [`StoreError::ReadOnly`] or [`StoreError::OlderWriter`] for a
    /// read-only store (`write` does not run),
    /// [`StoreError::Unusable`], [`StoreError::Io`] when a flush or the append fails,
    /// [`StoreError::Crdt`] when the library refuses the commit or the export.
    pub fn command(
        &mut self,
        meta: &CommitMeta,
        write: impl FnOnce(&mut WorkspaceDoc) -> Result<()>,
    ) -> Result<Option<ChangeId>> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.writing()?;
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
        self.writing()?.writer.append(&update)?;
        self.logged = version;
        self.log.records += 1;
        self.log.bytes += update.len() as u64;
        Ok(change)
    }

    /// How much update log has gathered since the last snapshot, as far as this process knows.
    #[must_use]
    pub const fn log_stats(&self) -> LogStats {
        self.log
    }

    /// The changes made since `since`, as one blob [`import_updates`](Self::import_updates) of
    /// another replica takes. Reads only.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library cannot encode the changes.
    pub fn export_updates_since(&mut self, since: &Version) -> Result<Vec<u8>> {
        self.doc.export_updates_since(since)
    }

    /// Takes in a blob of updates another replica exported and makes it durable, as the module
    /// docs describe: it is on disk when this returns. A blob that brings nothing new is not
    /// written. Importing is idempotent; a blob has to apply whole, so one that depends on
    /// changes this document lacks is refused (the updates since the version the document is
    /// at always apply).
    ///
    /// # Errors
    ///
    /// [`StoreError::ReadOnly`] or [`StoreError::OlderWriter`] for a store that is read-only,
    /// [`StoreError::ReadOnly`] for a blob that would raise
    /// the document's schema version above what this client understands (the document is
    /// unchanged), [`StoreError::InvalidBlob`] for a blob that is damaged, is not an update,
    /// belongs to another workspace or waits for changes the document lacks (the document is
    /// unchanged and nothing is logged), [`StoreError::ImportRejected`] when the blob made
    /// effective changes that waited in the logs and the result broke one of these rules (the
    /// store is unusable and nothing is logged), [`StoreError::Unusable`],
    /// [`StoreError::Io`] when a flush or the append fails (the store is then unusable, because
    /// the document holds changes the log does not).
    pub fn import_updates(&mut self, bytes: &[u8]) -> Result<ImportReport> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.writing()?;
        self.doc.require_committed("importing")?;
        self.check_foreign_updates(bytes)?;
        self.flush_foreign()?;
        let before = self.doc.doc.oplog_vv();
        let mut report = self.doc.import(bytes)?;
        self.check_imported(report, &before)?;
        if report.changed {
            let logged = self
                .writing()
                .and_then(|writing| writing.writer.append(bytes))
                .and_then(|()| self.doc.version());
            match logged {
                Ok(version) => {
                    self.logged = version;
                    self.log.records += 1;
                    self.log.bytes += bytes.len() as u64;
                }
                Err(err) => {
                    self.usable = false;
                    return Err(err);
                }
            }
        }
        // The import is durable; the rewrite of the register that follows is not part of it.
        report.changed |= self.repair_register_after_taking_in();
        Ok(report)
    }

    /// Rewrites the schema version register if what was taken in (an import, a compaction)
    /// left it below the version of the document, and returns whether it wrote. What was taken
    /// in is durable already, so a rewrite that fails is not an error of the call that took it
    /// in: the version is right without the register, and the next writing open rewrites it. A
    /// failure after the first write leaves the store unusable, as any failed command does, and
    /// the document in memory then holds a commit no log holds: the caller reads
    /// [`is_usable`](Self::is_usable) after the call and opens the workspace again before it
    /// reads, indexes or announces anything.
    fn repair_register_after_taking_in(&mut self) -> bool {
        if !self.usable || self.is_read_only() {
            return false;
        }
        if std::mem::take(&mut self.fail_next_rewrite)
            && let Ok(writing) = self.writing()
        {
            let segment = writing.writer.path().to_path_buf();
            if let Ok(file) = File::open(&segment) {
                writing.writer = LogWriter::from_file(file, &segment);
            }
        }
        matches!(migrate::repair_register(self, &SystemClock), Ok(Some(_)))
    }

    /// Whether the store accepts calls. It is not after a write failed once the document had
    /// changed, which includes the rewrite of the schema version register that follows an
    /// import or a compaction whose call still succeeded: the document in memory then holds a
    /// commit no log holds, and only opening the workspace again reads what is on disk.
    #[must_use]
    pub const fn is_usable(&self) -> bool {
        self.usable
    }

    /// A test hook: the next append to the log fails before it writes the record (`after_write`
    /// false) or after it wrote it and before it flushed it (`after_write` true), so that the
    /// record is in the file while the call that made it fails. Not part of the API.
    #[doc(hidden)]
    pub fn fail_next_append(&mut self, after_write: bool) {
        let fault = if after_write {
            AppendFault::AfterWrite
        } else {
            AppendFault::BeforeWrite
        };
        if let Ok(writing) = self.writing() {
            writing.writer.fail_next_append(fault);
        }
    }

    /// A test hook: the log cannot be appended to when the next import or compaction rewrites
    /// the schema version register, so that the rewrite fails after its commit. Not part of the
    /// API.
    #[doc(hidden)]
    pub const fn fail_next_register_rewrite(&mut self) {
        self.fail_next_rewrite = true;
    }

    /// Takes in what the other processes of this workspace appended to their logs since this
    /// store last looked, as the module docs describe: complete records, read from the offset
    /// the store kept, imported from the other peer's log without being written again. Nothing
    /// is written for them, and a call that finds nothing new writes nothing and opens no segment
    /// whose length is what it was, unless that segment ends in a record that does not check out
    /// (see the module docs). The records are in the logs they came from, so a store
    /// that ends right after has lost none; it flushes those segments before its next append.
    /// A store that stands aside (see the module docs) takes nothing in while another process has
    /// the workspace to itself.
    ///
    /// When what was taken in raises the schema version above what this client understands the
    /// store becomes read-only, as a compaction that meets such records does (its peer slot is let
    /// go and nothing is written); the call still succeeds, and
    /// [`is_read_only`](Self::is_read_only) says so. When it leaves the schema version register
    /// below the version of the document, the register is rewritten as after an import (see
    /// [`is_usable`](Self::is_usable) for what a failed rewrite leaves).
    ///
    /// # Errors
    ///
    /// [`StoreError::Unusable`], [`StoreError::UncommittedWrites`] with writes pending,
    /// [`StoreError::Io`] when the peers or the snapshots cannot be listed (nothing was taken in)
    /// or a snapshot another process wrote cannot be read. A segment that cannot be read is in
    /// [`TakenIn::skipped`], and the others are still taken in. An error after the document
    /// changed leaves the store unusable.
    pub fn take_in_local_changes(&mut self) -> Result<TakenIn> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        if self.creating {
            // The folder is held exclusively and no other process has it open.
            return Ok(TakenIn::default());
        }
        self.doc.require_committed("taking in local changes")?;
        // A store that keeps no share of the workspace reads the logs under one, so that no
        // compaction removes a segment meanwhile. A process that has the workspace to itself is
        // not waited for: the next call looks.
        let _for_this_call = if self.shared.is_none() {
            let path = self.layout.workspace_lock();
            match peer_lock::lock_shared_within(&path, Duration::ZERO)? {
                Some(share) => Some(share),
                None => return Ok(TakenIn::default()),
            }
        } else {
            None
        };
        let before = self.doc.doc.oplog_vv();
        let mut skipped = Vec::new();
        let result = self.follow_other_logs(&mut skipped);
        let changed = self.doc.doc.oplog_vv() != before;
        let result = result.and_then(|followed| {
            self.doc.check_tree_moves(&before)?;
            Ok(followed)
        });
        let followed = match result {
            Ok(followed) => followed,
            Err(err) => {
                // The library cannot undo an import: what is in memory is ahead of `logged`.
                if changed {
                    self.usable = false;
                }
                return Err(err);
            }
        };
        if followed.records == 0 && !changed {
            return Ok(TakenIn {
                changed,
                records: 0,
                skipped,
            });
        }
        let records = followed.records;
        if let Err(err) = self.account_for_followed(followed, changed) {
            if changed {
                self.usable = false;
            }
            return Err(err);
        }
        if changed {
            // What was taken in is on disk already; the rewrite that may follow is not part of it.
            self.repair_register_after_taking_in();
        }
        Ok(TakenIn {
            changed,
            records,
            skipped,
        })
    }

    /// The part of [`take_in_local_changes`](Self::take_in_local_changes) that reads: the
    /// snapshots another process wrote since the folder was last looked at, then the new records
    /// of the logs.
    fn follow_other_logs(&mut self, skipped: &mut Vec<Skipped>) -> Result<follow::Followed> {
        let newest = self
            .layout
            .snapshots()?
            .last()
            .copied()
            .unwrap_or(self.follow.snapshots_seen);
        if newest > self.follow.snapshots_seen {
            // Another process compacted while this one did not hold the lock (in a compaction
            // or at the end of a creation of this store, or between the calls of one that stands
            // aside): the segments it removed are in its snapshot, and a segment of
            // the same name may be another file. Every log is read again.
            for (_, mut newer) in snapshot::load_newer(
                &self.layout,
                self.workspace,
                self.follow.snapshots_seen,
                snapshot::Unloadable::PassOverForeign,
            )? {
                self.doc.import(&newer.export_snapshot()?)?;
            }
            self.follow.snapshots_seen = newest;
            self.follow.forget_reads();
        }
        // A store that holds no slot (it went read-only) has let its peer go: another process
        // may write as that peer from then on, so its segments are read too.
        let writing = matches!(self.mode, Mode::Writing(_));
        self.follow.scan(
            &self.layout,
            self.workspace,
            &mut self.doc,
            (self.peer, writing),
            skipped,
        )
    }

    /// What a store keeps true once records of other logs are in its document: they are on disk
    /// where they were read, so they are not this peer's to log again, those segments are
    /// flushed before this peer appends, and a schema version above what this client
    /// understands ends its writing.
    fn account_for_followed(&mut self, followed: follow::Followed, changed: bool) -> Result<()> {
        self.log.records += followed.records;
        self.log.bytes += followed.bytes;
        if !changed {
            // Records that wait for changes the document lacks, or that it held.
            self.add_unflushed(followed.foreign_to_flush);
            return Ok(());
        }
        self.logged = self.doc.version()?;
        let doc_version = self.doc.schema_version()?;
        if doc_version > self.supported {
            self.mode = Mode::ReadOnly {
                doc_version,
                supported: self.supported,
                older_writer: None,
            };
            return self.stand_aside();
        }
        self.add_unflushed(followed.foreign_to_flush);
        Ok(())
    }

    fn add_unflushed(&mut self, paths: Vec<PathBuf>) {
        if self.is_read_only() {
            return;
        }
        for path in paths {
            if !self.unflushed_foreign.contains(&path) {
                self.unflushed_foreign.push(path);
            }
        }
    }

    /// How many segments the calls of [`take_in_local_changes`](Self::take_in_local_changes)
    /// opened for reading. Not part of the API.
    #[doc(hidden)]
    #[must_use]
    pub const fn segments_opened(&self) -> u64 {
        self.follow.opened()
    }

    /// What the import did to the real document. The copy the blob was tried on cannot hold
    /// the changes that wait in the logs for changes this document lacks (see "A record whose
    /// dependencies are in no log"), and a blob that brings those changes makes them effective.
    /// Imported changes cannot be taken back, so when the document ends up in a state the
    /// checks promised it never would, the store is unusable (the document in memory is
    /// dropped, and what is on disk is what it was before the call, as nothing was logged) and
    /// the call fails.
    fn check_imported(&mut self, report: ImportReport, before: &VersionVector) -> Result<()> {
        let problem = if report.pending {
            Some("some changes wait for changes this document lacks".to_owned())
        } else if self.doc.workspace_id()? != self.workspace {
            Some("it changes the workspace the document belongs to".to_owned())
        } else if self.doc.schema_version()? > self.supported {
            Some(format!(
                "it raises the schema version above {}",
                self.supported
            ))
        } else {
            self.doc
                .check_tree_moves(before)
                .err()
                .map(|err| err.to_string())
        };
        match problem {
            None => Ok(()),
            Some(why) => {
                self.usable = false;
                Err(StoreError::ImportRejected(why))
            }
        }
    }

    /// Refuses a blob that must not be merged, by trying it on a copy of the document.
    fn check_foreign_updates(&self, bytes: &[u8]) -> Result<()> {
        let meta = LoroDoc::decode_import_blob_meta(bytes, false)
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        if !matches!(meta.mode, EncodedBlobMode::Updates) {
            return Err(StoreError::InvalidBlob(format!(
                "a {} blob is not an update",
                meta.mode
            )));
        }
        // Which workspace the blob's own history starts in: a blob that holds the creation of
        // another workspace says so here. On a copy of this document that write could lose to
        // this workspace's own, so the check needs a document with nothing else in it.
        let alone = LoroDoc::new();
        alone
            .import(bytes)
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        let named: Option<WorkspaceId> = Reader::new(alone.get_map(META), "workspace", "meta")
            .opt_parse("workspace_id")
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        // The same blob on a copy of this document: what it would do to the document it joins.
        let probe = self.doc.doc.fork();
        let status = probe
            .import(bytes)
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        if status.pending.is_some() {
            return Err(StoreError::InvalidBlob(
                "some changes wait for changes this document lacks; export the updates since                  this document's version instead"
                    .to_owned(),
            ));
        }
        let row = Reader::new(probe.get_map(META), "workspace", "meta");
        let workspace: WorkspaceId = row.parse("workspace_id")?;
        for found in named.into_iter().chain([workspace]) {
            if found != self.workspace {
                return Err(StoreError::InvalidBlob(format!(
                    "the updates belong to workspace {found}, not to {}",
                    self.workspace
                )));
            }
        }
        let doc_version = read_schema_version(&probe.get_map(META))?;
        if doc_version > self.supported {
            return Err(StoreError::ReadOnly {
                doc_version,
                supported: self.supported,
            });
        }
        Ok(())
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
    /// of any kind except a lost lock and a failure while it takes in what other processes
    /// wrote after that changed the document, which make it [`Unusable`](StoreError::Unusable).
    ///
    /// # Errors
    ///
    /// [`StoreError::OlderWriter`] for a store an older build holds back from being migrated,
    /// [`StoreError::DamagedSnapshot`] for one opened past a damaged snapshot,
    /// [`StoreError::ReadOnly`] for a document newer than this client, also when the compaction
    /// itself finds one: it imports what other processes wrote since this one loaded, and when
    /// that is a newer schema the store becomes read-only and the compaction writes nothing,
    /// [`StoreError::CompactionBusy`] when another process still has the workspace open after
    /// [`EXCLUSIVE_WAIT`](peer_lock::EXCLUSIVE_WAIT) (and for a store that is an unfinished
    /// creation),
    /// [`StoreError::SnapshotVerify`] when the new snapshot does not load back to the document
    /// (it is removed and nothing else is), [`StoreError::UncommittedWrites`],
    /// [`StoreError::Unusable`], [`StoreError::Io`], also for a snapshot newer than the one the
    /// document is based on that is damaged or belongs to another workspace: no snapshot is
    /// written and nothing is removed then, and an open that finds that file newest is read-only.
    pub fn compact(&mut self) -> Result<CompactReport> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.writing()?;
        if self.creating {
            // The unfinished folder is held exclusively and is no workspace yet.
            return Err(StoreError::CompactionBusy);
        }
        self.doc.require_committed("compacting")?;
        // Locking exclusively on a second handle while this one holds a share would never
        // succeed, so the share is let go first. In that gap another process may open the
        // workspace (compaction then waits for a later try) or compact it itself. Shares that
        // are let go within `waits.exclusive` are waited for; others refuse the compaction.
        self.shared = None;
        let outcome =
            match peer_lock::lock_exclusive(&self.layout.workspace_lock(), self.waits.exclusive) {
                Ok(Some(exclusive)) => {
                    let outcome = self.compact_exclusive();
                    // A compaction that met a newer schema ended the store's writing. It stands
                    // aside while the workspace is still held, so that a restore finds the one
                    // lock or the other.
                    let aside = if self.is_read_only() {
                        self.stand_aside()
                    } else {
                        Ok(())
                    };
                    drop(exclusive);
                    aside.and(outcome)
                }
                Ok(None) => Err(StoreError::CompactionBusy),
                Err(err) => Err(err),
            };
        let restored = if self.held_back.is_some() {
            Ok(())
        } else {
            self.retake_shared().and_then(|()| self.ensure_writer())
        };
        if let Err(err) = restored {
            self.usable = false;
            return Err(err);
        }
        if outcome.is_ok() {
            self.repair_register_after_taking_in();
        }
        outcome
    }

    /// The final damage (see [`OpenReport::damage`]) that the reload of the logs in
    /// [`compact`](Self::compact) met and that no open, scan or earlier compaction reported,
    /// kept also when the compaction failed after the reload. Each call hands out what was found
    /// since the last one.
    pub fn take_compaction_damage(&mut self) -> Vec<Skipped> {
        self.follow.take_kept_damage()
    }

    /// Takes the shared lock back, waiting up to [`RETAKE_WAIT`](peer_lock::RETAKE_WAIT) for
    /// another process's compaction or creation to be over.
    fn retake_shared(&mut self) -> Result<()> {
        let file = peer_lock::lock_shared(&self.layout.workspace_lock(), peer_lock::RETAKE_WAIT)?;
        self.shared = Some(file);
        Ok(())
    }

    /// Another process that compacted while this one let go of the lock removed this peer's
    /// segments (their records were in its snapshot); the writer then points at a deleted
    /// file, and appending to it would acknowledge records nobody can read.
    fn ensure_writer(&mut self) -> Result<()> {
        // A compaction that found a newer schema ended the store's writing; there is no log to
        // check.
        let Mode::Writing(writing) = &self.mode else {
            return Ok(());
        };
        if writing.writer.path().is_file() {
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
        let writer = LogWriter::create(
            &self.layout.segment(self.peer, next),
            self.workspace,
            self.peer,
        )?;
        self.writing()?.writer = writer;
        Ok(())
    }

    /// Takes in what other processes wrote since this one loaded: the snapshots newer than
    /// the one the document is based on, then every log. The library cannot undo an import, so
    /// a failure after the document changed leaves it ahead of what `logged`,
    /// `unflushed_foreign` and the schema check account for, and the store is unusable. A
    /// failure before the document changed leaves everything as it was.
    fn merge_from_disk(&mut self, merged: &mut Vec<u64>) -> Result<(LoadedLogs, u32)> {
        let before = self.doc.doc.oplog_vv();
        let result = self.import_from_disk(merged);
        if result.is_err() && self.doc.doc.oplog_vv() != before {
            self.usable = false;
        }
        result
    }

    fn import_from_disk(&mut self, merged: &mut Vec<u64>) -> Result<(LoadedLogs, u32)> {
        let before = self.doc.doc.oplog_vv();
        // The compaction writes its snapshot above every file, so it must not go past one that
        // an open would stop at, a damaged one or one of another workspace.
        for (number, mut newer) in snapshot::load_newer(
            &self.layout,
            self.workspace,
            self.snapshot,
            snapshot::Unloadable::Refuse,
        )? {
            self.doc.import(&newer.export_snapshot()?)?;
            merged.push(number);
        }
        let known = self.doc.doc.oplog_vv();
        let mut skipped = Vec::new();
        let loaded = load_logs(
            &self.layout,
            self.workspace,
            &mut self.doc,
            Some(self.peer),
            &known,
            &mut skipped,
        )?;
        self.doc.check_tree_moves(&before)?;
        Ok((loaded, self.doc.schema_version()?))
    }

    /// The number of the next snapshot: one above every snapshot file in the folder.
    fn next_snapshot_number(&self) -> Result<u64> {
        let next = match self.layout.snapshots()?.last() {
            None => Some(1),
            Some(last) => last.checked_add(1),
        };
        next.ok_or_else(|| StoreError::Io {
            path: self.layout.doc_dir().display().to_string(),
            message: "no snapshot number is left above the newest snapshot file".to_owned(),
        })
    }

    fn compact_exclusive(&mut self) -> Result<CompactReport> {
        // Before anything is imported, written or deleted.
        let number = self.next_snapshot_number()?;
        // A process that compacted while this one had let go of the lock wrote a newer snapshot
        // and removed the segments it holds; this document may lack its changes, and a snapshot
        // written from it would shadow that one. Their changes are taken in first. The workspace
        // of each was checked when it was loaded, so the import cannot merge another document.
        let mut merged = Vec::new();
        let (mut loaded, doc_version) = self.merge_from_disk(&mut merged)?;
        // The reload may be the first to meet damage in a log another process wrote; it is kept
        // for the caller whatever the compaction does next, since no scan reads a stopped
        // segment again.
        self.follow.keep_unreported(&loaded.damage);
        // Every log was read just now, whatever the compaction does next.
        self.follow.replace_reads(std::mem::take(&mut loaded.reads));
        // What was just imported may be a newer schema than this process understands: a newer
        // client migrated while this one had the workspace open. This store then stops writing,
        // before it writes anything. A snapshot of that document would be written by a client
        // that does not understand it, and a snapshot of the older document would drop the newer
        // client's changes; the next open of a newer client compacts.
        if doc_version > self.supported {
            self.mode = Mode::ReadOnly {
                doc_version,
                supported: self.supported,
                older_writer: None,
            };
            return Err(StoreError::ReadOnly {
                doc_version,
                supported: self.supported,
            });
        }
        // What was imported is on disk in the logs it came from, so it is not this peer's to
        // log again; those segments must still be flushed before this peer appends.
        self.logged = self.doc.version()?;
        self.unflushed_foreign.extend(loaded.foreign_to_flush);

        snapshot::write(&self.layout, number, &self.doc.export_snapshot()?)?;
        if let Err(err) = self.verify_snapshot(number) {
            // The file is this call's own and is not trusted; the previous snapshot and every
            // segment are untouched.
            let _ = fs::remove_file(self.layout.snapshot(number));
            return Err(err);
        }
        let loaded_from = std::mem::replace(&mut self.snapshot, number);
        self.follow.snapshots_seen = number;

        // The own writer moves to a new segment first, so that a failure while deleting leaves
        // the store writing to a segment that stays.
        self.roll_writer()?;
        let mut removed = 0;
        let mut kept = 0;
        let mut touched = BTreeSet::new();
        for segment in &loaded.segments {
            if segment.removable {
                fs::remove_file(&segment.path).map_err(|err| io_err(&segment.path, &err))?;
                // A segment of that name can be created again (a process that takes the slot of
                // a peer left with no segment starts at 0); nothing is known of that file.
                self.follow.forget_segment((segment.peer, segment.number));
                touched.insert(self.layout.peer_dir(segment.peer));
                removed += 1;
            } else {
                kept += 1;
            }
        }
        for dir in touched {
            sync_dir(&dir)?;
        }
        let redundant = self.redundant_snapshots(loaded_from, &merged)?;
        // Exactly the listed ones: no snapshot is numbered 0 or below.
        let snapshots_removed = snapshot::remove_older(&self.layout, number, 0, &redundant)?;
        self.unflushed_foreign.clear();
        self.log = LogStats::default();
        Ok(CompactReport {
            snapshot: number,
            segments_removed: removed,
            segments_kept: kept,
            snapshots_removed,
        })
    }

    /// The snapshots a verified new one makes redundant: those a compaction merged, and those up
    /// to `loaded_from`, the one the document was based on, that still load as this workspace's.
    /// A damaged one and one of another workspace stay, also where a store had loaded the file
    /// before it became one: neither is deleted.
    fn redundant_snapshots(&self, loaded_from: u64, merged: &[u64]) -> Result<Vec<u64>> {
        let loads = |number| snapshot::load(&self.layout, number, self.workspace).is_ok();
        Ok(self
            .layout
            .snapshots()?
            .into_iter()
            .filter(|&number| merged.contains(&number) || (number <= loaded_from && loads(number)))
            .collect())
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

/// The number of the newest snapshot file in the folder, or `loaded` when no file is newer. A
/// snapshot another process writes from here on is a compaction that happened while this store
/// let go of the lock; one that is there now was skipped by the load.
fn newest_snapshot(layout: &Layout, loaded: u64) -> Result<u64> {
    Ok(layout
        .snapshots()?
        .last()
        .map_or(loaded, |newest| (*newest).max(loaded)))
}

/// Why a document is not written.
#[derive(Clone, Copy)]
struct ReadOnlyWhy {
    /// The schema version of the document.
    doc_version: u32,
    /// The schema version this build writes.
    supported: u32,
    /// The client of the older build that has the workspace open, when that is why.
    older_writer: Option<Client>,
    /// The snapshot that was passed over, when that is why.
    fallback: Option<Fallback>,
}

/// Whether an open of `doc` with `registry` has migrations to run that other builds have to be
/// kept from: a registry that migrates under an open process (see [`Registry::new`]) has none.
fn migration_pending(doc: &WorkspaceDoc, registry: &Registry) -> Result<bool> {
    Ok(registry.waits_for_older_writers() && doc.schema_version()? < registry.current())
}

/// Why an open of `doc` by a build with the migrations of `registry` has to be read-only, or
/// `None` when it may write: the load made the `fallback` past a snapshot, the document
/// is newer, or it has migrations pending while an older build, other than the holder of `own`,
/// has the workspace open for writing. After a fallback no migration can follow, whatever is
/// pending, so no older build is looked for.
fn why_read_only(
    layout: &Layout,
    doc: &WorkspaceDoc,
    registry: &Registry,
    own: Option<PeerId>,
    fallback: Option<Fallback>,
) -> Result<Option<ReadOnlyWhy>> {
    let doc_version = doc.schema_version()?;
    let supported = registry.current();
    let older_writer = if fallback.is_none() && migration_pending(doc, registry)? {
        peer_lock::older_writer(layout, supported, own)?
    } else {
        None
    };
    let read_only = fallback.is_some() || doc_version > supported || older_writer.is_some();
    Ok(read_only.then_some(ReadOnlyWhy {
        doc_version,
        supported,
        older_writer,
        fallback,
    }))
}

/// The writer of the own peer's log: its last segment, or its first.
fn open_writer(layout: &Layout, workspace: WorkspaceId, peer: PeerId) -> Result<LogWriter> {
    match layout.segments(peer)?.last() {
        Some(number) => LogWriter::resume(&layout.segment(peer, *number)),
        None => LogWriter::create(&layout.segment(peer, 0), workspace, peer),
    }
}

/// What a new slot's peer ID must avoid, and where it comes from.
fn fresh_ids<'a>(
    policy: &'a PeerPolicy,
    doc: &WorkspaceDoc,
    writes: u32,
) -> peer_lock::NewPeers<'a> {
    peer_lock::NewPeers {
        author: policy.author,
        writes,
        source: policy.peer_ids.as_deref(),
        released: policy.released,
        used: doc
            .doc
            .oplog_vv()
            .keys()
            .map(|peer| PeerId::new(*peer))
            .collect(),
    }
}

struct SegmentInfo {
    peer: PeerId,
    number: u64,
    path: PathBuf,
    /// Every record is in the document and nothing but an interrupted append follows them.
    removable: bool,
}

struct LoadedLogs {
    records: usize,
    /// The bytes of those records' blobs.
    bytes: u64,
    segments: Vec<SegmentInfo>,
    orphaned: Vec<LogPosition>,
    /// Segments of other peers with records the document did not hold before.
    foreign_to_flush: Vec<PathBuf>,
    /// How far each segment was read.
    reads: BTreeMap<SegmentKey, SegmentRead>,
    /// The entries of `skipped` that are final damage (see [`OpenReport::damage`]).
    damage: Vec<Skipped>,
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
/// `baseline` is what the document held before: a segment of a peer other than `own` is worth
/// flushing only if it has a record beyond it.
fn load_logs(
    layout: &Layout,
    workspace: WorkspaceId,
    doc: &mut WorkspaceDoc,
    own: Option<PeerId>,
    baseline: &VersionVector,
    skipped: &mut Vec<Skipped>,
) -> Result<LoadedLogs> {
    let mut segments = Vec::new();
    let mut reads = BTreeMap::new();
    let mut foreign_to_flush = Vec::new();
    // Each record that imported, with its segment and the version it ends at.
    let mut imported: Vec<(usize, LogPosition, RecordSpan)> = Vec::new();
    let mut blob_bytes = 0_u64;
    let mut damage = Vec::new();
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
                        blob_bytes += record.blob.len() as u64;
                        brings_new |= !baseline.includes_vv(&span.end);
                        imported.push((index, at(record.offset), span));
                    }
                    Err(detail) => {
                        intact = false;
                        let entry = Skipped {
                            source: Source::Log(at(record.offset)),
                            kind: SkipKind::Unimportable,
                            detail,
                        };
                        damage.push(entry.clone());
                        skipped.push(entry);
                    }
                }
            }
            let read = SegmentRead::after(&parsed.tail, bytes.len() as u64);
            if let Some(entry) = skip_for_tail(&parsed.tail, bytes.len(), &at) {
                if read.is_stopped() {
                    damage.push(entry.clone());
                }
                skipped.push(entry);
            }
            reads.insert((peer, number), read);
            if Some(peer) != own && brings_new {
                foreign_to_flush.push(path.clone());
            }
            segments.push(SegmentInfo {
                peer,
                number,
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
        bytes: blob_bytes,
        segments,
        orphaned,
        foreign_to_flush,
        reads,
        damage,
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
            ..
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
            ..
        } => (
            SkipKind::Damaged,
            *offset,
            format!(
                "a record's length reaches past the end of the log, and a complete record starts \
                 inside it or the search for one ran out of its budget; {} bytes not read",
                unread(*offset)
            ),
        ),
        Tail::Invalid { offset, reason, .. } => (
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
            .field("read_only", &self.is_read_only())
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

    type Hook = std::cell::RefCell<Option<Box<dyn FnOnce()>>>;

    thread_local! {
        static HOOK: Hook = const { std::cell::RefCell::new(None) };
        static RELEASED: Hook = const { std::cell::RefCell::new(None) };
        static SLOTTED: Hook = const { std::cell::RefCell::new(None) };
        static COPYING: Hook = const { std::cell::RefCell::new(None) };
    }

    fn run_hook(slot: &'static std::thread::LocalKey<Hook>) {
        if let Some(hook) = slot.with(|hook| hook.borrow_mut().take()) {
            hook();
        }
    }

    /// Runs the hook a test set, once: what another process does after `open` read the logs and
    /// before it takes its peer slot.
    pub(super) fn between_read_and_slot() {
        run_hook(&HOOK);
    }

    /// Runs the hook a test set, once: what another process does after `open` took its peer
    /// slot and before it reads the logs again.
    pub(super) fn between_slot_and_second_read() {
        run_hook(&SLOTTED);
    }

    /// Runs the hook a test set, once: what another process does after a creation or a migrating
    /// open let go of its exclusive hold on the workspace and before it takes the shared one.
    pub(super) fn between_release_and_retake() {
        run_hook(&RELEASED);
    }

    /// Runs the hook a test set, once: what another process does while a copy of the document is
    /// made, after the snapshots were read and before the logs are.
    pub(super) fn between_snapshots_and_logs_of_a_copy() {
        run_hook(&COPYING);
    }

    #[test]
    fn a_slot_freed_after_the_logs_were_read_is_written_after_its_whole_log() {
        let scratch = ScratchDir::new("late-slot");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(8);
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
        let people = [person(&ids), person(&ids), person(&ids)];

        let (mut first, _) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        first
            .command(&meta(), |doc| doc.put_person(&people[0]))
            .unwrap();
        // While the second process reads the logs the first still holds the slot; then it
        // appends one more command and ends, which frees the slot with a record the second
        // process has not read.
        let (second_person, second_meta) = (people[1].clone(), meta());
        HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                first
                    .command(&second_meta, |doc| doc.put_person(&second_person))
                    .unwrap();
                drop(first);
            }));
        });
        let (mut second, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(report.is_clean());
        assert!(second.doc().get_person(people[1].id).unwrap().is_some());
        second
            .command(&meta(), |doc| doc.put_person(&people[2]))
            .unwrap();
        drop(second);

        let (store, again) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(again.is_clean(), "{:?}", again.skipped);
        for expected in &people {
            assert!(store.doc().get_person(expected.id).unwrap().is_some());
        }
        drop(store);
    }

    #[test]
    fn a_looping_move_logged_while_the_slot_is_taken_is_refused_by_the_open() {
        use crate::history::{ForeignEdit, foreign_update};

        let scratch = ScratchDir::new("late-looping-move");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(13);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let node: keel_domain::NodeId = ids.next_id();

        let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        let meta = CommitMeta::new(
            ids.next_id(),
            author,
            "create_node",
            Timestamp::from_millis(1_760_000_000_000),
        );
        store
            .command(&meta, |doc| {
                let tree = doc.doc.get_tree(crate::doc::TREE);
                tree.enable_fractional_index(0);
                let found = tree.create(None).map_err(StoreError::crdt)?;
                let keys = tree.get_meta(found).map_err(StoreError::crdt)?;
                keys.insert("id", node.to_string())
                    .map_err(StoreError::crdt)
            })
            .unwrap();
        let full = store
            .doc
            .doc
            .export(loro::ExportMode::all_updates())
            .unwrap();
        let blob = foreign_update(&full, 0xF00D, ForeignEdit::LoopingMove(node), None).unwrap();
        let segment = store.writing().unwrap().writer.path().to_path_buf();
        drop(store);

        // The first read of the logs does not meet the record: it is appended after it.
        SLOTTED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                LogWriter::resume(&segment).unwrap().append(&blob).unwrap();
            }));
        });
        let refused = Store::open(&dir, &PeerPolicy::new(author));
        assert!(
            matches!(refused, Err(StoreError::Malformed { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_compaction_while_a_creation_lets_go_of_the_lock_leaves_the_creator_a_segment() {
        let scratch = ScratchDir::new("create-gap");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(11);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let creator = AuthorContext::new(ids.next_id(), Client::App);
        let other = AuthorContext::new(ids.next_id(), Client::Cli);
        let meta = |author: AuthorContext| {
            CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };
        let people = [person(&ids), person(&ids), person(&ids)];

        let mut store =
            Store::begin_create(&dir, ids.next_id(), &ids, &clock, &PeerPolicy::new(creator))
                .unwrap();
        store
            .command(&meta(creator), |doc| doc.put_person(&people[0]))
            .unwrap();
        // The creation lets go of the folder; another process opens the workspace, writes and
        // compacts, which removes the creator's segment: its record is in the new snapshot.
        let (remote_dir, remote_person, remote_meta) =
            (dir.clone(), people[1].clone(), meta(other));
        RELEASED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (mut remote, _) = Store::open(&remote_dir, &PeerPolicy::new(other)).unwrap();
                remote
                    .command(&remote_meta, |doc| doc.put_person(&remote_person))
                    .unwrap();
                remote.compact().unwrap();
            }));
        });
        store.finish_create().unwrap();

        let segment = store.writing().unwrap().writer.path().to_path_buf();
        assert!(
            segment.is_file(),
            "the creator writes to a segment that exists"
        );
        store
            .command(&meta(creator), |doc| doc.put_person(&people[2]))
            .unwrap();
        drop(store);

        let (store, report) = Store::open(&dir, &PeerPolicy::new(creator)).unwrap();
        assert!(report.is_clean(), "{:?}", report.skipped);
        for expected in &people {
            assert!(store.doc().get_person(expected.id).unwrap().is_some());
        }
        drop(store);
    }

    #[test]
    fn a_compaction_by_another_process_while_a_creation_lets_go_is_taken_in_by_the_next_call() {
        let scratch = ScratchDir::new("create-gap-follow");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(12);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let creator = AuthorContext::new(ids.next_id(), Client::App);
        let other = AuthorContext::new(ids.next_id(), Client::Cli);
        let meta = |author: AuthorContext| {
            CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };
        let people = [person(&ids), person(&ids), person(&ids)];

        let mut store =
            Store::begin_create(&dir, ids.next_id(), &ids, &clock, &PeerPolicy::new(creator))
                .unwrap();
        store
            .command(&meta(creator), |doc| doc.put_person(&people[0]))
            .unwrap();
        // The creation lets go of the folder; another process opens the workspace, writes and
        // compacts: its record, like the creator's, is in a snapshot and in no segment.
        let (remote_dir, remote_person, remote_meta) =
            (dir.clone(), people[1].clone(), meta(other));
        RELEASED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (mut remote, _) = Store::open(&remote_dir, &PeerPolicy::new(other)).unwrap();
                remote
                    .command(&remote_meta, |doc| doc.put_person(&remote_person))
                    .unwrap();
                remote.compact().unwrap();
            }));
        });
        store.finish_create().unwrap();
        assert!(store.doc().get_person(people[1].id).unwrap().is_none());

        let taken = store.take_in_local_changes().unwrap();
        assert!(taken.changed, "{taken:?}");
        assert!(store.doc().get_person(people[1].id).unwrap().is_some());
        assert!(!store.take_in_local_changes().unwrap().changed);

        // What was taken in from the snapshot is not logged again as this peer's.
        store
            .command(&meta(creator), |doc| doc.put_person(&people[2]))
            .unwrap();
        drop(store);
        let (store, report) = Store::open(&dir, &PeerPolicy::new(creator)).unwrap();
        assert!(report.is_clean(), "{:?}", report.skipped);
        for expected in &people {
            assert!(store.doc().get_person(expected.id).unwrap().is_some());
        }
    }

    #[test]
    fn a_segment_that_became_shorter_than_what_was_read_is_damage_and_stops_there() {
        let scratch = ScratchDir::new("shorter");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(13);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let (writer_author, reader_author) = (
            AuthorContext::new(ids.next_id(), Client::Cli),
            AuthorContext::new(ids.next_id(), Client::App),
        );
        let meta = |author: AuthorContext| {
            CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };
        let people = [person(&ids), person(&ids), person(&ids)];
        let (mut reader, _) = Store::open(&dir, &PeerPolicy::new(reader_author)).unwrap();
        let (mut writer, report) = Store::open(&dir, &PeerPolicy::new(writer_author)).unwrap();
        writer
            .command(&meta(writer_author), |doc| doc.put_person(&people[0]))
            .unwrap();
        writer
            .command(&meta(writer_author), |doc| doc.put_person(&people[1]))
            .unwrap();
        assert_eq!(reader.take_in_local_changes().unwrap().records, 2);

        // The file is cut back behind the first record, which no writer does.
        let path = dir
            .join("doc")
            .join("updates")
            .join(report.peer.to_string())
            .join("0.seg");
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() - 5]).unwrap();
        let taken = reader.take_in_local_changes().unwrap();
        assert!(!taken.changed && taken.records == 0, "{taken:?}");
        assert_eq!(taken.skipped.len(), 1, "{taken:?}");
        assert_eq!(taken.skipped[0].kind, SkipKind::Damaged);
        // Reported once; the segment is not read again, even when it grows past what it was.
        let mut grown = bytes.clone();
        grown.extend([0_u8; 40]);
        fs::write(&path, &grown).unwrap();
        let later = reader.take_in_local_changes().unwrap();
        assert!(later.skipped.is_empty() && later.records == 0, "{later:?}");
        drop(writer);
        drop(reader);
    }

    /// A segment of a peer that is not this store's, holding a record that checks out as bytes
    /// and that the library refuses (a snapshot where an update belongs).
    fn refused_record_segment(store: &mut Store, peer: u64) -> PathBuf {
        let peer = PeerId::new(peer);
        let dir = store.layout.peer_dir(peer);
        fs::create_dir_all(&dir).unwrap();
        let path = store.layout.segment(peer, 0);
        let mut writer = LogWriter::create(&path, store.workspace, peer).unwrap();
        writer
            .append(&store.doc.export_snapshot().unwrap())
            .unwrap();
        path
    }

    #[test]
    fn a_compaction_keeps_the_final_damage_it_is_the_first_to_meet_and_reports_it_once() {
        let scratch = ScratchDir::new("compaction-damage");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(14);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(report.damage.is_empty(), "{:?}", report.damage);

        // A refused record that a scan reports is not reported again by a compaction.
        let first = refused_record_segment(&mut store, 11);
        let taken = store.take_in_local_changes().unwrap();
        assert_eq!(taken.skipped.len(), 1, "{taken:?}");
        assert_eq!(taken.skipped[0].kind, SkipKind::Unimportable);
        store.compact().unwrap();
        let none = store.take_compaction_damage();
        assert!(none.is_empty(), "{none:?}");
        assert!(first.is_file(), "a segment with a refused record stays");

        // One that the compaction meets first is kept, once, and then is no news.
        let second = refused_record_segment(&mut store, 12);
        store.compact().unwrap();
        let found = store.take_compaction_damage();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, SkipKind::Unimportable);
        assert_eq!(
            found[0].source,
            Source::Log(LogPosition {
                peer: PeerId::new(12),
                segment: 0,
                offset: u64::try_from(log::HEADER_LEN).unwrap(),
            })
        );
        let none = store.take_compaction_damage();
        assert!(none.is_empty(), "{none:?}");
        store.compact().unwrap();
        assert!(
            store.take_compaction_damage().is_empty(),
            "met again, not news"
        );
        assert!(second.is_file());
        let taken = store.take_in_local_changes().unwrap();
        assert!(taken.skipped.is_empty(), "{taken:?}");

        // An open reports the damage it finds again, and a compaction after it does not.
        drop(store);
        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert_eq!(report.damage.len(), 2, "{:?}", report.damage);
        store.compact().unwrap();
        let none = store.take_compaction_damage();
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn a_newer_schema_that_appears_after_the_slot_is_taken_opens_read_only() {
        use crate::doc::CURRENT_SCHEMA_VERSION;
        use crate::migrate::Migration;

        let scratch = ScratchDir::new("late-schema");
        let dir = scratch.path().join("ws");
        let ids = SeededIdSource::new(9);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);

        // A client one schema version ahead of this build migrates while the open below is
        // between taking its slot and reading the logs again.
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.push(Migration {
            from: CURRENT_SCHEMA_VERSION,
            to: CURRENT_SCHEMA_VERSION + 1,
            name: "test-newer",
            apply: |_, _| Ok(()),
        });
        let newer = Registry::new(
            Box::leak(steps.into_boxed_slice()),
            CURRENT_SCHEMA_VERSION + 1,
        );
        let (hook_dir, hook_clock) = (dir.clone(), clock);
        SLOTTED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (ahead, report) = Store::open_with_registry(
                    &hook_dir,
                    &PeerPolicy::new(author),
                    &newer,
                    &hook_clock,
                )
                .unwrap();
                assert_eq!(report.migrated.len(), 1);
                drop(ahead);
            }));
        });
        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(report.read_only);
        assert_eq!(report.migrated.len(), 0);
        assert!(store.is_read_only());
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION + 1
        );
        // It was found newer only by the second look and stands aside all the same.
        let lock = Layout::new(&dir).workspace_lock();
        assert!(peer_lock::try_lock_exclusive(&lock).unwrap().is_some());
        let refused = store.command(
            &CommitMeta::new(
                ids.next_id(),
                author,
                "add_person",
                Timestamp::from_millis(1),
            ),
            |_| Ok(()),
        );
        assert!(matches!(refused, Err(StoreError::ReadOnly { .. })));
        drop(store);

        // The slot this open took has no segment and is free again; the only segment is the
        // newer client's.
        let layout = Layout::new(&dir);
        let mut empty = Vec::new();
        for peer in layout.peers().unwrap() {
            if layout.segments(peer).unwrap().is_empty() {
                empty.push(peer);
            }
        }
        assert_eq!(empty.len(), 1, "{empty:?}");
        assert!(
            peer_lock::try_lock_exclusive(&layout.peer_lock(empty[0]))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn an_older_writer_that_opens_after_the_slot_is_taken_holds_the_migration_back() {
        let scratch = ScratchDir::new("late-older-writer");
        let dir = scratch.path().join("ws");
        let ids = SeededIdSource::new(9);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let workspace = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        Store::create(&dir, workspace, &ids, &clock).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/schema-v4.bin");
        fs::write(Layout::new(&dir).snapshot(1), fs::read(fixture).unwrap()).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);

        // An older build, which records nothing, opens the workspace while the open below is
        // between taking its slot and reading the logs again.
        let older = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (held, hook_dir) = (std::rc::Rc::clone(&older), dir.clone());
        SLOTTED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let layout = Layout::new(&hook_dir);
                let peer = PeerId::new(77);
                fs::create_dir_all(layout.peer_dir(peer)).unwrap();
                fs::write(layout.peer_owner(peer), b"app\nsomeone\n").unwrap();
                *held.borrow_mut() =
                    peer_lock::try_lock_exclusive(&layout.peer_lock(peer)).unwrap();
            }));
        });

        let (store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(older.borrow().is_some(), "the older build took its slot");
        assert!(report.read_only && report.migrated.is_empty(), "{report:?}");
        assert_eq!(store.older_writer(), Some(Client::App));
        assert_eq!(store.doc().schema_version().unwrap(), 4);
        // Held back under the exclusive hold, it keeps neither that nor a share.
        let lock = Layout::new(&dir).workspace_lock();
        assert!(peer_lock::try_lock_exclusive(&lock).unwrap().is_some());
        drop(store);
        older.borrow_mut().take();

        let (store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert_eq!(report.migrated.len(), 2);
        assert_eq!(store.older_writer(), None);
        assert_eq!(store.doc().schema_version().unwrap(), 6);
    }

    /// Why a store keeps no share of the workspace lock.
    #[derive(Debug, Clone, Copy)]
    enum StandsAside {
        HeldBack,
        ReadsANewerDocument,
    }

    #[test]
    fn a_compaction_cannot_take_records_from_under_the_backup_of_a_store_without_a_share() {
        for why in [StandsAside::HeldBack, StandsAside::ReadsANewerDocument] {
            backup_under_a_compaction(why);
        }
    }

    fn backup_under_a_compaction(why: StandsAside) {
        let scratch = ScratchDir::new("no-share-backup");
        let dir = scratch.path().join("ws");
        let ids = SeededIdSource::new(16);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let workspace = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        Store::create(&dir, workspace, &ids, &clock).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/schema-v4.bin");
        fs::write(Layout::new(&dir).snapshot(1), fs::read(fixture).unwrap()).unwrap();
        let held = AuthorContext::new(ids.next_id(), Client::App);
        let other = AuthorContext::new(ids.next_id(), Client::Cli);
        let added = person(&ids);

        let layout = Layout::new(&dir);
        let mut store = match why {
            // An older build has the workspace open while the store under test opens it.
            StandsAside::HeldBack => {
                let peer = PeerId::new(77);
                fs::create_dir_all(layout.peer_dir(peer)).unwrap();
                fs::write(layout.peer_owner(peer), b"app\nsomeone\n").unwrap();
                let older = peer_lock::try_lock_exclusive(&layout.peer_lock(peer)).unwrap();
                let (store, _) = Store::open(&dir, &PeerPolicy::new(held)).unwrap();
                assert!(store.older_writer().is_some());
                drop(older);
                store
            }
            // The store under test is of schema version 3, and the document of version 4.
            StandsAside::ReadsANewerDocument => {
                let oldest = Registry::new(&Registry::shipped().migrations()[..2], 3);
                let (store, report) =
                    Store::open_with_registry(&dir, &PeerPolicy::new(held), &oldest, &clock)
                        .unwrap();
                assert!(report.read_only && store.older_writer().is_none());
                store
            }
        };
        // Another process migrates and writes what the store under test has not read.
        let (mut writer, _) = Store::open(&dir, &PeerPolicy::new(other)).unwrap();
        let meta = CommitMeta::new(
            ids.next_id(),
            other,
            "add_person",
            Timestamp::from_millis(1_760_000_000_000),
        );
        writer.command(&meta, |doc| doc.put_person(&added)).unwrap();
        drop(writer);

        // While the backup is between the snapshots and the logs, another process compacts.
        let compacted = std::rc::Rc::new(std::cell::Cell::new(None));
        let (seen, hook_dir) = (std::rc::Rc::clone(&compacted), dir.clone());
        COPYING.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (mut remote, _) = Store::open(&hook_dir, &PeerPolicy::new(other)).unwrap();
                seen.set(Some(remote.compact().map(drop)));
            }));
        });
        let dest = scratch.path().join("copy.keelbackup");
        let options = BackupOptions {
            replace: false,
            document_only: true,
        };
        let at = Timestamp::from_millis(1_760_000_000_000);
        store.write_backup(&dest, at, options).unwrap();

        let mut snapshot = Vec::new();
        BackupArchive::open(&dest)
            .unwrap()
            .read_entry(backup::SNAPSHOT_ENTRY, &mut snapshot)
            .unwrap();
        let copy = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        assert!(
            copy.get_person(added.id).unwrap().is_some(),
            "the backup misses a record"
        );
        assert_eq!(compacted.take(), Some(Err(StoreError::CompactionBusy)));
        // The share was for the copy only.
        let lock = layout.workspace_lock();
        assert!(peer_lock::try_lock_exclusive(&lock).unwrap().is_some());
    }

    #[test]
    fn a_compaction_while_a_migrating_open_lets_go_of_the_lock_leaves_it_a_segment() {
        let scratch = ScratchDir::new("migrate-gap");
        let dir = scratch.path().join("ws");
        let ids = SeededIdSource::new(15);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let workspace = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        Store::create(&dir, workspace, &ids, &clock).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/schema-v4.bin");
        fs::write(Layout::new(&dir).snapshot(1), fs::read(fixture).unwrap()).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::App);
        let other = AuthorContext::new(ids.next_id(), Client::Cli);
        let added = person(&ids);

        // Between the two halves of the hand-back another process opens the migrated workspace
        // and compacts it, which removes the segment the migration was written to.
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let (seen, hook_dir) = (std::rc::Rc::clone(&ran), dir.clone());
        RELEASED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (mut remote, _) = Store::open(&hook_dir, &PeerPolicy::new(other)).unwrap();
                remote.compact().unwrap();
                seen.set(true);
            }));
        });
        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(ran.get(), "the other process ran in the gap");
        assert_eq!(report.migrated.len(), 2);

        let segment = store.writing().unwrap().writer.path().to_path_buf();
        assert!(
            segment.is_file(),
            "the store writes to a segment that exists"
        );
        let meta = CommitMeta::new(
            ids.next_id(),
            author,
            "add_person",
            Timestamp::from_millis(1_760_000_000_000),
        );
        store.command(&meta, |doc| doc.put_person(&added)).unwrap();
        drop(store);

        let (store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert!(report.is_clean(), "{:?}", report.skipped);
        assert!(store.doc().get_person(added.id).unwrap().is_some());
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
        let segment = store.writing().unwrap().writer.path().to_path_buf();
        store.writing().unwrap().writer =
            LogWriter::from_file(File::open(&segment).unwrap(), &segment);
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
    #[test]
    fn a_failed_register_rewrite_does_not_fail_the_import_and_the_next_open_repairs_it() {
        use crate::doc::CURRENT_SCHEMA_VERSION;

        let scratch = ScratchDir::new("failed-rewrite");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(12);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let meta = || {
            CommitMeta::new(
                ids.next_id(),
                author,
                "lower_the_register",
                Timestamp::from_millis(1_760_000_000_000),
            )
        };
        let (mut store, report) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();

        // A replica that has done more than this store writes the register at a lower version
        // last, which the library resolves to that value.
        let mut remote =
            WorkspaceDoc::from_snapshot(&store.doc.export_snapshot().unwrap()).unwrap();
        remote.set_peer_id(PeerId::new(0x5eed)).unwrap();
        for n in 0..3 {
            remote
                .put_person(&person(&SeededIdSource::new(40 + n)))
                .unwrap();
            remote.commit(&meta()).unwrap().unwrap();
        }
        remote
            .set_schema_register(CURRENT_SCHEMA_VERSION - 1)
            .unwrap();
        remote.commit(&meta()).unwrap().unwrap();
        let blob = remote
            .export_updates_since(&store.doc.version().unwrap())
            .unwrap();

        // The log cannot be appended to once the import is on disk.
        store.fail_next_register_rewrite();
        let imported = store.import_updates(&blob).unwrap();
        assert!(imported.changed);
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        // The failed rewrite left the document ahead of the log: the store says so and refuses
        // everything from here on, as after any failed command.
        assert!(!store.is_usable());
        assert_eq!(
            store.command(&meta(), |_| Ok(())),
            Err(StoreError::Unusable)
        );
        drop(store);

        // What is on disk is the import without the rewrite: the register reads low, the
        // version does not, and a writing open rewrites the register.
        let (peeked, _) = {
            let layout = Layout::new(&dir);
            let workspace = layout::read_workspace_file(&layout).unwrap().workspace_id;
            let mut skipped = Vec::new();
            let (_, mut doc) = snapshot::load_newest(&layout, workspace, &mut skipped).unwrap();
            let baseline = doc.doc.oplog_vv();
            let loaded =
                load_logs(&layout, workspace, &mut doc, None, &baseline, &mut skipped).unwrap();
            (doc, loaded)
        };
        assert_eq!(
            peeked.schema_register().unwrap(),
            CURRENT_SCHEMA_VERSION - 1
        );
        assert_eq!(peeked.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

        let (store, again) = Store::open(&dir, &PeerPolicy::new(author)).unwrap();
        assert_eq!(again.peer, report.peer);
        assert_eq!(again.migrated.len(), 0);
        assert_eq!(
            store.doc().schema_register().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        drop(store);
    }
}

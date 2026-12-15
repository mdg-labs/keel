//! Who may write: the workspace lock every open process holds, and the peer slots.
//!
//! Two Loro replicas that write with one peer ID cannot merge: each rejects the other's changes
//! as reusing operation IDs. So a peer ID is held by one process at a time, through an OS file
//! lock the system releases when the process ends, however it ends. A slot is
//! `doc/updates/<peer>/` with its `peer.lock`, its `owner` and its segments.
//!
//! A slot belongs to one person and one client kind for its whole life, so the document's map
//! of peers (ARCHITECTURE.md section 4) keeps one person per peer ID and an agent's changes are
//! never credited to a human through it. A process takes the first slot of its own person and
//! client whose lock is free, whose log is clean and that is not retired (a `retired` file in
//! its directory), and makes a new one with a random peer ID
//! otherwise. A caller may inject the source the new ID is proposed by (so that equal inputs give
//! equal documents); a proposal is never trusted: an ID that has a directory (a retired slot
//! keeps its own), that the document holds operations of (a replacement for a retired slot
//! also avoids those of records waiting for missing predecessors), or that the library does
//! not write as is skipped and the source asked again, and after 16 proposals that were not
//! usable the call fails. A lock that cannot be taken, or an error taking it, means "do not write as this
//! peer"; nothing falls back to writing.
//!
//! # Waiting for a lock
//!
//! A lock that is released a moment late is waited for. On Unix a child process that is forked
//! while a lock is held keeps a duplicate of the lock's open file description until it execs,
//! so the lock outlives the handle that took it by a few milliseconds. The workspace lock is
//! therefore taken with a bounded wait, polling every [`POLL`] until the budget
//! of the caller has passed, and always with at least one attempt:
//!
//! * Shared (an open): [`SHARED_WAIT`], because what holds it exclusively is another
//!   process's creation or compaction, which is short.
//! * Exclusive (a compaction, a creation): [`EXCLUSIVE_WAIT`], much shorter, because the
//!   usual holder is another process that has the workspace open and keeps its share for as
//!   long as it is open, so a refusal is the common answer and the wait is only the price of
//!   the release that is late. It is spent inside the command that triggered a compaction.
//! * The share a compaction or a finished creation takes back: [`RETAKE_WAIT`].
//!
//! A peer slot is waited for in one case only: an open that names the slot its own store held
//! until it dropped it (`NewPeers::released`). `keel-core` makes that open only when it opens the
//! store again after a failure: a failed command, import or compaction, or a failed repair
//! commit, whether it followed an import or a compaction or was made while the workspace was
//! first opened. A first open that held no slot, or a read-only one, names none. The open tries
//! the named slot first and waits up to [`RELEASED_WAIT`] for its lock, with the owner,
//! retirement and clean-log checks of any slot. When the wait runs out, or the slot is not
//! usable, the scan runs as usual and may make a new slot. Every other slot, and every open that
//! names no released slot, is taken or skipped without waiting: a busy slot is skipped, as a slot
//! held by a live process is, and the next one is tried. [`LockWaits`] lets a test shorten or
//! lengthen the first two.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use keel_domain::{AuthorContext, Client, PeerId, WorkspaceId};

use super::PeerIdSource;
use super::layout::{Layout, io_err, sync_dir, write_atomic};
use super::log::{self, Tail};
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

fn open_lock_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|err| io_err(path, &err))
}

/// How long an open waits for the workspace lock to be released by a creation or a compaction.
pub(crate) const SHARED_WAIT: Duration = Duration::from_secs(2);
/// How long a compaction or a creation waits for the other shares of the workspace lock to go.
pub(crate) const EXCLUSIVE_WAIT: Duration = Duration::from_millis(250);
/// How long the share a compaction or a finished creation let go of is waited for.
pub(crate) const RETAKE_WAIT: Duration = Duration::from_secs(5);
/// How long an open that names a released slot (the open `keel-core` makes again after a failed
/// command, import, compaction or repair commit, the last also at the first open of a workspace)
/// waits for the lock of the slot the core held until it dropped its store.
pub(crate) const RELEASED_WAIT: Duration = Duration::from_millis(250);
/// The pause between two attempts to take a lock that is held.
const POLL: Duration = Duration::from_millis(5);

/// How long the workspace lock is waited for, by what takes it. Not part of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockWaits {
    /// An open takes the lock shared.
    pub shared: Duration,
    /// A compaction and a creation take it exclusively.
    pub exclusive: Duration,
}

impl Default for LockWaits {
    fn default() -> Self {
        Self {
            shared: SHARED_WAIT,
            exclusive: EXCLUSIVE_WAIT,
        }
    }
}

thread_local! {
    static ON_BUSY: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// Keeps a callback installed by [`on_lock_busy`] until it runs or this guard drops. Not part
/// of the API.
#[doc(hidden)]
#[must_use = "the callback is uninstalled when the guard drops"]
pub struct BusyHook(());

impl Drop for BusyHook {
    fn drop(&mut self) {
        // After the callback ran the slot is empty already; otherwise this clears it.
        ON_BUSY.with(|slot| drop(slot.take()));
    }
}

/// Installs `callback` for the lock waits of the calling thread: it runs once, after the first
/// attempt that finds a lock held while the wait still has budget and before the wait sleeps,
/// and the wait tries again afterwards however long the callback took. A test uses it to let go of the
/// conflicting lock from inside the call that waits for it, so that the release does not
/// depend on another thread being scheduled in time. Production code never installs one, and
/// a wait on another thread never runs it. Not part of the API.
#[doc(hidden)]
pub fn on_lock_busy(callback: impl FnOnce() + 'static) -> BusyHook {
    ON_BUSY.with(|slot| *slot.borrow_mut() = Some(Box::new(callback)));
    BusyHook(())
}

/// Runs the callback of [`on_lock_busy`], if one is installed on this thread. It is taken out
/// of the slot first, so that a lock the callback itself waits for does not find it again.
fn run_busy_hook() {
    if let Some(callback) = ON_BUSY.with(|slot| slot.borrow_mut().take()) {
        callback();
    }
}

/// Opens `path` and calls `attempt` on it until it takes the lock or `wait` has passed;
/// `None` when the lock is still held then. There is always one attempt.
fn lock_for(
    path: &Path,
    wait: Duration,
    attempt: impl Fn(&File) -> std::result::Result<(), TryLockError>,
) -> Result<Option<File>> {
    let file = open_lock_file(path)?;
    let deadline = Instant::now() + wait;
    loop {
        match attempt(&file) {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                run_busy_hook();
                std::thread::sleep(left.min(POLL));
            }
            Err(TryLockError::Error(err)) => return Err(io_err(path, &err)),
        }
    }
}

/// Takes the workspace lock shared, waiting up to `wait` for it. Every open process holds it, so
/// a process that holds it exclusively knows that no other one has the workspace open.
pub(crate) fn lock_shared(path: &Path, wait: Duration) -> Result<File> {
    lock_for(path, wait, File::try_lock_shared)?.ok_or(StoreError::WorkspaceLocked)
}

/// Takes `path` exclusively, waiting up to `wait` for it; `None` when another handle still
/// holds it then.
pub(crate) fn lock_exclusive(path: &Path, wait: Duration) -> Result<Option<File>> {
    lock_for(path, wait, File::try_lock)
}

/// Takes `path` exclusively without waiting; `None` when another handle holds it.
pub(crate) fn try_lock_exclusive(path: &Path) -> Result<Option<File>> {
    lock_exclusive(path, Duration::ZERO)
}

/// A peer ID this process holds the lock of.
#[derive(Debug)]
pub(crate) struct Slot {
    pub peer: PeerId,
    /// Held for as long as the process writes as `peer`.
    pub lock: File,
}

fn owner_text(author: AuthorContext) -> String {
    let client = match author.client {
        Client::App => "app",
        Client::Cli => "cli",
        Client::Mcp => "mcp",
        Client::System => "system",
    };
    format!("{client}\n{}\n", author.person)
}

/// Who a slot is for and what the peer ID of a new one has to avoid.
pub(crate) struct NewPeers<'a> {
    pub author: AuthorContext,
    /// Where IDs are proposed from; `None` draws them at random.
    pub source: Option<&'a dyn PeerIdSource>,
    /// Peer IDs that are taken though they may have no directory: the ones the document holds
    /// operations of, and, for a replacement slot, the ones records waiting for missing
    /// predecessors hold or depend on.
    pub used: BTreeSet<PeerId>,
    /// The slot this process held until it dropped its store a moment ago, named by the open
    /// `keel-core` makes again after a failed command, import, compaction or repair commit (the
    /// last also at the first open of a workspace); `None` for every open that names none.
    pub released: Option<PeerId>,
}

/// Takes the first free slot of the person and client whose log is clean, or makes a new one.
/// The slot `new.released` names, the one this process let go of a moment ago, is tried first and
/// waited for up to [`RELEASED_WAIT`]; every other slot is taken or skipped without waiting.
pub(crate) fn allocate(
    layout: &Layout,
    workspace: WorkspaceId,
    new: &NewPeers<'_>,
) -> Result<Slot> {
    let wanted = owner_text(new.author);
    if let Some(peer) = new.released
        && let Some(slot) = take_slot(layout, workspace, peer, &wanted, RELEASED_WAIT)?
    {
        return Ok(slot);
    }
    for peer in layout.peers()? {
        if new.released == Some(peer) {
            continue;
        }
        if let Some(slot) = take_slot(layout, workspace, peer, &wanted, Duration::ZERO)? {
            return Ok(slot);
        }
    }
    new_slot(layout, wanted.as_bytes(), new)
}

/// Takes the slot of `peer`, waiting up to `wait` for its lock, when it is not retired, belongs
/// to the owner `wanted` and its log is clean. The wait only decides how long a held lock is
/// given to go; every check applies as for a slot found by the scan, and none is made before
/// the owner file has shown the slot is there. Retirement is checked again once the lock is held.
fn take_slot(
    layout: &Layout,
    workspace: WorkspaceId,
    peer: PeerId,
    wanted: &str,
    wait: Duration,
) -> Result<Option<Slot>> {
    if layout.peer_retired(peer).exists() {
        return Ok(None);
    }
    let owner = layout.peer_owner(peer);
    match fs::read_to_string(&owner) {
        Ok(text) if text == wanted => {}
        // Another owner's slot, or one whose owner file is not written yet.
        Ok(_) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&owner, &err)),
    }
    let Some(lock) = lock_exclusive(&layout.peer_lock(peer), wait)? else {
        return Ok(None);
    };
    // The mark is looked at again: a process that replaces a slot writes it while it still
    // holds the lock, so a mark written during the wait, or between the first look and the
    // attempt, is there by the time the lock is ours. The first look stays, so that a retired
    // slot's lock file is not opened for nothing.
    if layout.peer_retired(peer).exists() {
        return Ok(None);
    }
    // With the lock held nobody else appends to the log, so what is read here is final.
    // A log that does not end cleanly is never written to again: the bytes after its last
    // record may be an append that never finished, or damage to records another process
    // already imported, and cutting them could hand out operation IDs that process holds.
    if log_is_clean(layout, workspace, peer)? {
        Ok(Some(Slot { peer, lock }))
    } else {
        Ok(None)
    }
}

/// Retires `slot` for good and makes a new one. The mark is written before the
/// new slot is made, so a failure leaves no writer on the retired peer ID; the lock on the
/// retired slot is released when it drops.
pub(crate) fn replace(layout: &Layout, slot: Slot, new: &NewPeers<'_>) -> Result<Slot> {
    write_atomic(&layout.peer_retired(slot.peer), b"")?;
    drop(slot);
    new_slot(layout, owner_text(new.author).as_bytes(), new)
}

fn log_is_clean(layout: &Layout, workspace: WorkspaceId, peer: PeerId) -> Result<bool> {
    for number in layout.segments(peer)? {
        let path = layout.segment(peer, number);
        let bytes = fs::read(&path).map_err(|err| io_err(&path, &err))?;
        if log::parse(&bytes, workspace, peer).tail != Tail::Clean {
            return Ok(false);
        }
    }
    Ok(true)
}

fn new_slot(layout: &Layout, owner: &[u8], new: &NewPeers<'_>) -> Result<Slot> {
    let updates = layout.updates_dir();
    fs::create_dir_all(&updates).map_err(|err| io_err(&updates, &err))?;
    for _ in 0..16 {
        let peer = new
            .source
            .map_or_else(random_peer, PeerIdSource::next_peer_id);
        // An ID the document holds operations of is never taken, whether or not its directory
        // is still there, and the library does not write as 0 or the largest ID. The
        // directory below is created, not opened, so an ID that has one (a retired slot too)
        // is skipped as well, whatever the source proposes.
        if new.used.contains(&peer) || peer.get() == 0 || peer.get() == u64::MAX {
            continue;
        }
        let dir = layout.peer_dir(peer);
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_err(&dir, &err)),
        }
        // The directory's own entry is made durable before anything is written in it, or a
        // power loss could take the directory with the records acknowledged in it. The
        // directory stays as it is when this fails; with no `owner` file nobody takes the slot.
        sync_dir(&updates)?;
        let lock_path = layout.peer_lock(peer);
        let Some(lock) = try_lock_exclusive(&lock_path)? else {
            return Err(StoreError::Io {
                path: lock_path.display().to_string(),
                message: "a new peer directory is already locked".to_owned(),
            });
        };
        // The owner file marks the slot as usable, so it is written last and whole.
        write_atomic(&layout.peer_owner(peer), owner)?;
        return Ok(Slot { peer, lock });
    }
    Err(StoreError::Io {
        path: updates.display().to_string(),
        message: "no unused peer ID found".to_owned(),
    })
}

/// A random peer ID, drawn the way the library draws its own.
fn random_peer() -> PeerId {
    PeerId::new(loro::LoroDoc::new().peer_id())
}

#[cfg(test)]
mod tests {
    use super::super::layout::ScratchDir;
    use super::*;

    #[test]
    fn a_held_exclusive_lock_cannot_be_taken_again_and_is_freed_by_dropping_it() {
        let dir = ScratchDir::new("peer-lock");
        let path = dir.path().join("peer.lock");
        let first = try_lock_exclusive(&path).unwrap().expect("free");
        assert!(try_lock_exclusive(&path).unwrap().is_none());
        assert!(matches!(
            lock_shared(&path, Duration::ZERO),
            Err(StoreError::WorkspaceLocked)
        ));
        drop(first);
        assert!(try_lock_exclusive(&path).unwrap().is_some());
    }

    #[test]
    fn shared_locks_coexist_and_exclude_the_exclusive_one() {
        let dir = ScratchDir::new("ws-lock");
        let path = dir.path().join("workspace.lock");
        let first = lock_shared(&path, Duration::ZERO).unwrap();
        let second = lock_shared(&path, Duration::ZERO).unwrap();
        assert!(try_lock_exclusive(&path).unwrap().is_none());
        drop((first, second));
        assert!(try_lock_exclusive(&path).unwrap().is_some());
    }
}

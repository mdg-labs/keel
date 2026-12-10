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
//! keeps its own), that the document holds operations of, or that the library does not write as
//! is skipped and the source asked again, and after 16 proposals that were not usable the call
//! fails. A lock that cannot be taken, or an error taking it, means "do not write as this
//! peer"; nothing falls back to writing.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

use keel_domain::{AuthorContext, Client, PeerId, WorkspaceId};

use super::PeerIdSource;
use super::layout::{Layout, io_err, write_atomic};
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

/// Takes the workspace lock shared, without waiting. Every open process holds it, so a process
/// that holds it exclusively knows that no other one has the workspace open.
pub(crate) fn lock_shared(path: &Path) -> Result<File> {
    let file = open_lock_file(path)?;
    match file.try_lock_shared() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(StoreError::WorkspaceLocked),
        Err(TryLockError::Error(err)) => Err(io_err(path, &err)),
    }
}

/// Takes `path` exclusively without waiting; `None` when another handle holds it.
pub(crate) fn try_lock_exclusive(path: &Path) -> Result<Option<File>> {
    let file = open_lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(io_err(path, &err)),
    }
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
    /// Peer IDs the document already holds operations of.
    pub used: BTreeSet<PeerId>,
}

/// Takes the first free slot of the person and client whose log is clean, or makes a new one.
pub(crate) fn allocate(
    layout: &Layout,
    workspace: WorkspaceId,
    new: &NewPeers<'_>,
) -> Result<Slot> {
    let wanted = owner_text(new.author);
    for peer in layout.peers()? {
        if layout.peer_retired(peer).exists() {
            continue;
        }
        let owner = layout.peer_owner(peer);
        match fs::read_to_string(&owner) {
            Ok(text) if text == wanted => {}
            // Another owner's slot, or one whose owner file is not written yet.
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(io_err(&owner, &err)),
        }
        let Some(lock) = try_lock_exclusive(&layout.peer_lock(peer))? else {
            continue;
        };
        // With the lock held nobody else appends to the log, so what is read here is final.
        // A log that does not end cleanly is never written to again: the bytes after its last
        // record may be an append that never finished, or damage to records another process
        // already imported, and cutting them could hand out operation IDs that process holds.
        if log_is_clean(layout, workspace, peer)? {
            return Ok(Slot { peer, lock });
        }
    }
    new_slot(layout, wanted.as_bytes(), new)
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
            lock_shared(&path),
            Err(StoreError::WorkspaceLocked)
        ));
        drop(first);
        assert!(try_lock_exclusive(&path).unwrap().is_some());
    }

    #[test]
    fn shared_locks_coexist_and_exclude_the_exclusive_one() {
        let dir = ScratchDir::new("ws-lock");
        let path = dir.path().join("workspace.lock");
        let first = lock_shared(&path).unwrap();
        let second = lock_shared(&path).unwrap();
        assert!(try_lock_exclusive(&path).unwrap().is_none());
        drop((first, second));
        assert!(try_lock_exclusive(&path).unwrap().is_some());
    }
}

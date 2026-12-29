//! Creating a workspace folder so that a crash leaves either a whole workspace or a folder that
//! is not one yet.
//!
//! `workspace.json` is what makes a folder a workspace, and it is the last thing a creation
//! brings into being. Until then the folder holds `workspace.creating`, which has the content
//! `workspace.json` will have, and the creation is made under it:
//!
//! 1. The folder is made, with any ancestors that are missing, and on Unix the parent of each
//!    directory made is flushed, so that the folder can be found again after a power loss. No
//!    test can observe a flush; one shows which directories are made and so which parents are
//!    flushed. `workspace.lock` is taken exclusively, waiting up to
//!    [`EXCLUSIVE_WAIT`](super::peer_lock::EXCLUSIVE_WAIT) for a hold that is let go late. The
//!    process holds it until the creation is over, so no other process creates, opens or
//!    compacts the folder meanwhile, and one that tries is refused with
//!    [`StoreError::CreationBusy`]. A creation that is refused has written nothing.
//! 2. Under the lock the folder is checked again. A folder with `workspace.json` is refused with
//!    [`StoreError::AlreadyExists`] and left as it is. A folder with no marker that holds
//!    anything but what a creation writes before its marker is refused with
//!    [`StoreError::UnrecognisedFolder`]; that is checked before the lock file is made as well,
//!    so a refused folder gets no file from this code. The leftovers of an unfinished creation
//!    are removed (see below).
//! 3. `workspace.creating` is written, then `doc/`, `doc/updates/`, `attachments/` and the first
//!    snapshot.
//! 4. The caller runs the creation command against the opened store (see
//!    [`Store::begin_create`](super::Store::begin_create)), which flushes it like any command.
//! 5. [`Store::finish_create`](super::Store::finish_create) renames `workspace.creating` to
//!    `workspace.json` and flushes the file, so that the rename is durable before the creation
//!    is acknowledged (see `commit`). The rename is the commit point: a workspace with `workspace.json` has
//!    everything the creation command wrote, and a folder without it is not a workspace, so
//!    [`Store::open`](super::Store::open) refuses it with [`StoreError::NotAWorkspace`].
//!
//! A kill at any point before the rename leaves a folder that creating again at the same place
//! makes whole. What a creation removes, it removes only because it positively recognises it as
//! the leftovers of an unfinished creation of this code: `workspace.creating` is there and
//! reads as a marker of a format this Keel understands, and `workspace.json` is not. Then
//! `doc/` and an empty `attachments/` (the folders the creation made) and the marker's own
//! temporary file are removed, and the marker last, so a creation interrupted while removing
//! is recognised again. A restore (see the `restore` module) makes a folder by the same
//! sequence and also copies the backup's files into `attachments/`; it writes
//! `workspace.restoring` before it does, and what it left is removed with everything in
//! `attachments/`. Anything else is left alone and refused: a folder with no marker that
//! holds anything but `workspace.lock` and the marker's temporary file (`doc/` and
//! `attachments/` included) is [`StoreError::UnrecognisedFolder`], a marker that is not
//! readable or is of a newer format is refused as `workspace.json` would be, and files this
//! code does not know, next to a marker, are not touched. Nothing outside the given folder is
//! touched.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use keel_domain::{Clock, IdSource, WorkspaceId};

use super::layout::{
    FORMAT_VERSION, Layout, WorkspaceFile, flush_file, io_err, read_creating_file, sync_dir,
    write_atomic,
};
use super::{peer_lock, snapshot};
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

/// The points of a creation where a test stops it, to see what a process killed there leaves.
/// Not part of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateStage {
    /// The folder exists, this process holds its lock and has removed what an earlier creation
    /// left; nothing of this creation is written yet.
    FolderLocked,
    /// `workspace.creating` is written.
    MarkerWritten,
    /// The first snapshot is written.
    SnapshotWritten,
    /// The store is open on the unfinished folder.
    StoreOpened,
    /// The creation command is flushed; only the rename of the marker is left.
    CommandDurable,
}

/// A folder ready for the creation command: marker and first snapshot written, lock held.
pub(super) struct Prepared {
    pub layout: Layout,
    /// The exclusive workspace lock, held until the creation is over.
    pub lock: File,
}

/// Steps 1 to 3 above, taking the lock within `lock_wait`. Everything that can fail before the
/// first write (the document) is built first.
pub(super) fn prepare(
    dir: &Path,
    workspace_id: WorkspaceId,
    ids: &impl IdSource,
    clock: &impl Clock,
    lock_wait: Duration,
    hook: &dyn Fn(CreateStage),
) -> Result<Prepared> {
    check_target(&Layout::new(dir))?;
    let mut doc = WorkspaceDoc::new(workspace_id, ids, clock)?;
    let snapshot_bytes = doc.export_snapshot()?;
    let file = WorkspaceFile {
        format_version: FORMAT_VERSION,
        workspace_id,
        created_at: clock.now(),
    };
    let marker =
        serde_json::to_vec_pretty(&file).map_err(|err| StoreError::Crdt(err.to_string()))?;

    let (layout, lock) = claim(dir, lock_wait)?;
    hook(CreateStage::FolderLocked);

    write_atomic(&layout.creating_file(), &marker)?;
    hook(CreateStage::MarkerWritten);
    for folder in [layout.updates_dir(), layout.attachments_dir()] {
        fs::create_dir_all(&folder).map_err(|err| io_err(&folder, &err))?;
    }
    snapshot::write(&layout, 1, &snapshot_bytes)?;
    hook(CreateStage::SnapshotWritten);
    Ok(Prepared { layout, lock })
}

/// Refuses a folder a creation may not write to, writing nothing.
fn check_target(layout: &Layout) -> Result<()> {
    refuse_existing(layout)?;
    // Before the lock file is made, so that a folder that is refused gets no file from here.
    if read_creating_file(layout)?.is_none() {
        refuse_unrecognised_entries(layout)?;
    }
    Ok(())
}

/// Steps 1 and 2 above: the folder is there, its lock is held exclusively, taken within
/// `lock_wait`, and what an unfinished creation or restore left in it is gone.
pub(super) fn claim(dir: &Path, lock_wait: Duration) -> Result<(Layout, File)> {
    let layout = Layout::new(dir);
    check_target(&layout)?;
    let made = missing_directories(dir)?;
    fs::create_dir_all(dir).map_err(|err| io_err(dir, &err))?;
    // The creation is acknowledged only when the folder can be found again after a power loss.
    sync_parents(&made)?;
    let lock = peer_lock::lock_exclusive(&layout.workspace_lock(), lock_wait)?
        .ok_or_else(|| StoreError::CreationBusy(dir.display().to_string()))?;
    // Another creation may have finished between the first check and the lock.
    refuse_existing(&layout)?;
    clear_unfinished(&layout)?;
    Ok((layout, lock))
}

/// Clears what a restore wrote into the folder of `layout`, which it claimed, whose lock it
/// still holds, and failed to finish: what clearing an unfinished creation removes. The folder
/// and its `workspace.lock` stay. A process that waits for the lock has the file open already,
/// so removing it would let that process lock a file that is gone while another locks a new
/// one at the same path. A folder that is a workspace, or that is not recognised, is left as it
/// is. Nothing is reported: what stays is not a workspace, the next restore or creation at that
/// place clears it, and the caller has the restore's own failure to report.
pub(super) fn discard(layout: &Layout) {
    if refuse_existing(layout).is_ok() {
        let _ = clear_unfinished(layout);
    }
}

/// Step 5: the folder becomes a workspace. The caller has flushed everything the creation wrote.
///
/// The rename is then made durable before this returns, because the creation is acknowledged
/// right after it: `workspace.json` is opened for writing (nothing is written or truncated)
/// and flushed with `sync_all`, and on Unix the folder is flushed too. On Windows this relies
/// on `FlushFileBuffers`, which `sync_all` calls, committing the file system's metadata log
/// through the rename on NTFS; the standard library has no directory flush there. If a flush
/// fails the error is returned and the creation is not acknowledged, but the rename has
/// happened: the folder holds a whole workspace, which `Store::open` opens and which creating
/// again refuses as [`StoreError::AlreadyExists`], so nothing is cleared.
pub(super) fn commit(layout: &Layout) -> Result<()> {
    // `workspace.json` is absent under the lock; the rename would replace it if it were not.
    refuse_existing(layout)?;
    let (from, to) = (layout.creating_file(), layout.workspace_file());
    fs::rename(&from, &to).map_err(|err| io_err(&to, &err))?;
    flush_file(&to)?;
    sync_dir(layout.root())
}

/// [`StoreError::AlreadyExists`] when `workspace.json` is there, whatever it holds.
fn refuse_existing(layout: &Layout) -> Result<()> {
    match fs::metadata(layout.workspace_file()) {
        Ok(_) => Err(StoreError::AlreadyExists(
            layout.root().display().to_string(),
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_err(&layout.workspace_file(), &err)),
    }
}

/// Removes what an unfinished creation left, when it is recognised as that; see the module docs.
fn clear_unfinished(layout: &Layout) -> Result<()> {
    // Only this code writes a file of this name, and only while it writes the marker.
    remove_file_if_present(&layout.creating_temp())?;
    if read_creating_file(layout)?.is_none() {
        return refuse_unrecognised_entries(layout);
    }
    // A creation makes `attachments/` and never writes into it: a folder with anything in it
    // is not what the creation left, and `remove_dir` refuses it. A restore does write into it,
    // and says so with `workspace.restoring` before it does.
    let restoring = match fs::symlink_metadata(layout.restoring_file()) {
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(err) => return Err(io_err(&layout.restoring_file(), &err)),
    };
    let attachments = if restoring {
        fs::remove_dir_all(layout.attachments_dir())
    } else {
        fs::remove_dir(layout.attachments_dir())
    };
    match attachments {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&layout.attachments_dir(), &err)),
    }
    match fs::remove_dir_all(layout.doc_dir()) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&layout.doc_dir(), &err)),
    }
    remove_file_if_present(&layout.restoring_file())?;
    remove_file_if_present(&layout.creating_file())
}

/// The directories `create_dir_all(dir)` would make, deepest first: `dir` and each ancestor of
/// it up to, not including, the first one that exists.
pub(super) fn missing_directories(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut missing = Vec::new();
    let mut at = Some(dir);
    while let Some(path) = at.filter(|path| !path.as_os_str().is_empty()) {
        match fs::symlink_metadata(path) {
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::NotFound => missing.push(path.to_path_buf()),
            Err(err) => return Err(io_err(path, &err)),
        }
        at = path.parent();
    }
    Ok(missing)
}

/// Makes the entry of each directory in `made` durable by flushing its parent. A relative path
/// with no parent part sits in the current directory.
pub(super) fn sync_parents(made: &[PathBuf]) -> Result<()> {
    for path in made {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => sync_dir(parent)?,
            Some(_) => sync_dir(Path::new("."))?,
            None => {}
        }
    }
    Ok(())
}

/// [`StoreError::UnrecognisedFolder`] when the folder, which has no marker, holds an entry that
/// a creation does not write before its marker (see [`Layout::is_written_before_marker`]); a
/// folder that does not exist yet holds none. Reads only.
pub(super) fn refuse_unrecognised_entries(layout: &Layout) -> Result<()> {
    let entries = match fs::read_dir(layout.root()) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(io_err(layout.root(), &err)),
    };
    for entry in entries {
        let entry = entry.map_err(|err| io_err(layout.root(), &err))?;
        if !entry
            .file_name()
            .to_str()
            .is_some_and(Layout::is_written_before_marker)
        {
            return Err(StoreError::UnrecognisedFolder(
                layout.root().display().to_string(),
            ));
        }
    }
    Ok(())
}

pub(super) fn remove_file_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_err(path, &err)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use keel_domain::{FixedClock, IdSourceExt, SeededIdSource, Timestamp};

    use std::fs::OpenOptions;

    use super::*;
    use crate::persist::Store;
    use crate::persist::layout::ScratchDir;

    fn create_in(dir: &Path) -> Result<()> {
        let ids = SeededIdSource::new(7);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(dir, ids.next_id(), &ids, &clock)
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_folder_with_an_unrelated_file_and_no_marker_is_refused_and_written_to_not_at_all() {
        let scratch = ScratchDir::new("create-unrelated");
        let notes = scratch.path().join("notes.txt");
        fs::write(&notes, b"my notes").unwrap();

        let refused = create_in(scratch.path());

        assert!(
            matches!(refused, Err(StoreError::UnrecognisedFolder(_))),
            "{refused:?}"
        );
        // No lock file, no marker, no workspace.json, and the file as it was.
        assert_eq!(names_in(scratch.path()), ["notes.txt"]);
        assert_eq!(fs::read(&notes).unwrap(), b"my notes");
    }

    #[test]
    fn an_unrelated_folder_is_refused_too() {
        let scratch = ScratchDir::new("create-unrelated-dir");
        fs::create_dir(scratch.path().join("photos")).unwrap();
        assert!(matches!(
            create_in(scratch.path()),
            Err(StoreError::UnrecognisedFolder(_))
        ));
        assert_eq!(names_in(scratch.path()), ["photos"]);
    }

    #[test]
    fn an_entry_that_appears_after_the_first_check_is_refused_under_the_lock() {
        let scratch = ScratchDir::new("create-unrelated-late");
        let layout = Layout::new(scratch.path());
        // What a concurrent writer could add between the first check and the lock.
        fs::write(layout.workspace_lock(), b"").unwrap();
        clear_unfinished(&layout).unwrap();
        fs::write(scratch.path().join("notes.txt"), b"my notes").unwrap();

        assert!(matches!(
            clear_unfinished(&layout),
            Err(StoreError::UnrecognisedFolder(_))
        ));
        assert_eq!(names_in(scratch.path()), ["notes.txt", "workspace.lock"]);
    }

    #[test]
    fn the_directories_a_creation_makes_are_the_missing_ones_deepest_first() {
        let scratch = ScratchDir::new("create-missing");
        let root = scratch.path();
        let (a, b, c) = (root.join("a"), root.join("a").join("b"), root.join("a/b/c"));

        assert_eq!(
            missing_directories(&c).unwrap(),
            [c.clone(), b.clone(), a.clone()]
        );
        fs::create_dir(&a).unwrap();
        assert_eq!(missing_directories(&c).unwrap(), [c.clone(), b.clone()]);
        fs::create_dir_all(&c).unwrap();
        assert_eq!(missing_directories(&c).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(missing_directories(root).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_relative_folder_in_the_current_directory_is_one_missing_directory() {
        let name = Path::new("keel-create-relative-never-made");
        assert_eq!(missing_directories(name).unwrap(), [name.to_path_buf()]);
        sync_parents(&[name.to_path_buf()]).unwrap();
    }

    #[test]
    fn a_creation_makes_the_missing_ancestors_of_the_folder() {
        let scratch = ScratchDir::new("create-nested");
        let dir = scratch.path().join("one").join("two").join("workspace");
        create_in(&dir).unwrap();
        assert!(dir.join("workspace.json").is_file());
    }

    #[test]
    fn an_empty_folder_and_one_with_only_what_a_creation_writes_before_its_marker_are_created() {
        let empty = ScratchDir::new("create-empty");
        create_in(empty.path()).unwrap();
        assert!(empty.path().join("workspace.json").is_file());

        let leftovers = ScratchDir::new("create-leftovers");
        fs::write(leftovers.path().join("workspace.lock"), b"").unwrap();
        fs::write(leftovers.path().join("workspace.creating.tmp"), b"half").unwrap();
        create_in(leftovers.path()).unwrap();
        assert!(leftovers.path().join("workspace.json").is_file());
        assert!(!leftovers.path().join("workspace.creating.tmp").exists());
    }

    #[test]
    fn a_failed_flush_of_the_new_workspace_file_is_an_error() {
        let scratch = ScratchDir::new("flush-missing");
        let missing = scratch.path().join("workspace.json");
        assert!(matches!(flush_file(&missing), Err(StoreError::Io { .. })));
    }

    #[test]
    fn the_flush_leaves_the_file_as_it_is() {
        let scratch = ScratchDir::new("flush-intact");
        let path = scratch.path().join("workspace.json");
        fs::write(&path, b"content").unwrap();
        flush_file(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"content");
    }

    /// Makes the file writable again when it drops, so the scratch folder can be removed.
    struct Writable(PathBuf);

    impl Drop for Writable {
        fn drop(&mut self) {
            if let Ok(meta) = fs::metadata(&self.0) {
                let mut permissions = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&self.0, permissions);
            }
        }
    }

    #[test]
    fn a_flush_that_fails_after_the_rename_is_returned_and_leaves_a_whole_workspace() {
        let scratch = ScratchDir::new("commit-flush-fails");
        let layout = Layout::new(scratch.path());
        fs::write(layout.creating_file(), b"marker").unwrap();
        // The rename keeps the file's permissions, so a marker that cannot be opened for
        // writing makes the flush after the rename fail while the rename itself succeeds.
        let _restore = Writable(layout.creating_file());
        let mut permissions = fs::metadata(layout.creating_file()).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(layout.creating_file(), permissions).unwrap();
        if OpenOptions::new()
            .write(true)
            .open(layout.creating_file())
            .is_ok()
        {
            // A process that may write read-only files (root) cannot show the failure.
            return;
        }

        let committed = commit(&layout);
        assert!(
            matches!(committed, Err(StoreError::Io { .. })),
            "{committed:?}"
        );
        // The rename happened and the file is whole: the folder is a workspace, which creating
        // again refuses.
        assert!(!layout.creating_file().exists());
        assert_eq!(fs::read(layout.workspace_file()).unwrap(), b"marker");
        assert!(matches!(
            refuse_existing(&layout),
            Err(StoreError::AlreadyExists(_))
        ));
    }

    #[test]
    fn commit_renames_the_marker_to_workspace_json() {
        let scratch = ScratchDir::new("commit-renames");
        let layout = Layout::new(scratch.path());
        fs::write(layout.creating_file(), b"marker").unwrap();
        commit(&layout).unwrap();
        assert_eq!(fs::read(layout.workspace_file()).unwrap(), b"marker");
        assert!(!layout.creating_file().exists());
        // With no marker the rename fails and the error is returned.
        fs::remove_file(layout.workspace_file()).unwrap();
        assert!(matches!(commit(&layout), Err(StoreError::Io { .. })));
    }
}

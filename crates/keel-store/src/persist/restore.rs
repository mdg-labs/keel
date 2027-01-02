//! Making a workspace folder of a data folder from a backup file.
//!
//! A restore keeps the workspace ID: the folder it makes is the same workspace, with the
//! document and history of the backup. It is a write to the data folder and not a command on a
//! document: it makes no commit and no change has it as its author. No peer slot and no index is
//! restored; the first open takes a slot of its own and builds the index.
//!
//! # The sequence
//!
//! 1. The backup is checked whole before anything is written: [`BackupArchive::open`] reads the
//!    manifest and compares the size and checksum of every entry, and then `workspace.json` and
//!    the snapshot have to be readable and name the manifest's workspace. A file that is refused
//!    here leaves the data folder as it was.
//! 2. The folders of `workspaces/` that hold the workspace are looked for: every one whose
//!    `workspace.json` names its ID, and one named by the ID, or as a restore names it, that
//!    cannot be read as a workspace and is not an unfinished creation (a damaged one). With one
//!    of them there and no request to set it aside, the restore is refused with
//!    [`StoreError::WorkspaceExists`]. With the request, each has to be free of processes: its
//!    `workspace.lock` is taken exclusively, which every open process holds shared, and held
//!    until the folder is moved; its `held-back.lock`, which a process that stands aside (see
//!    the `persist` module docs) keeps instead, can be taken exclusively too; and no peer slot
//!    of it is held. A lock that is held, or that cannot be asked about, refuses the restore
//!    with [`StoreError::WorkspaceInUse`], before anything of the backup is written.
//! 3. The new folder is made by the creation sequence (the `create` module): its lock is held,
//!    `workspace.creating` holds the backup's `workspace.json`, `workspace.restoring` says that
//!    `attachments/` will hold copies, and the snapshot and the attachments are written and
//!    flushed, each entry checked against the manifest again as it is copied. The folder is
//!    named `<id>-restored`, or `<id>-restored-2` and so on while a folder of that name is
//!    there, and never by the bare ID: a creation that finishes an unfinished folder may take
//!    the workspace ID from a name that is one, and would then make another workspace under the
//!    backup's ID. Until it has `workspace.json` the folder is not a workspace. A restore that
//!    fails clears what it wrote and leaves the folder with only `workspace.lock`, which is
//!    never removed, since a process that waits for it has it open already. Such a folder is not
//!    listed, not finished by the app and free for the next restore. What a restore that was
//!    killed left is cleared by the next restore or creation at that place. Once the lock of the
//!    new folder is held the folders of step 2 are looked for again, and one that has appeared
//!    meanwhile refuses the restore.
//! 4. Each folder that holds the workspace is moved to
//!    `<data folder>/replaced/<id>-<time>/`. Nothing in it is changed or removed.
//! 5. The commit point: `workspace.creating` is renamed to `workspace.json`.
//!
//! A step that fails after a folder was moved moves it back, before the new folder is cleared.
//! A process that dies between steps 4 and 5 leaves the replaced folder whole under `replaced/`
//! and the new one not yet a workspace: moving the replaced folder back to `workspaces/`, or
//! restoring again, gets the workspace back.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use keel_domain::{Timestamp, WorkspaceId};

use super::backup::{BackupArchive, SNAPSHOT_ENTRY, WORKSPACE_ENTRY};
use super::create::{self, missing_directories, sync_parents};
use super::layout::{
    Layout, REPLACED_DIR, WORKSPACES_DIR, io_err, parse_workspace_file, read_creating_file,
    read_workspace_file, sync_dir, write_atomic,
};
use super::{HELD_BACK_LOCK, peek_workspace, peer_lock, snapshot};
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

/// How many folder names a restored workspace is tried under: `<id>-restored`, then
/// `<id>-restored-2` on.
const FOLDER_NAMES: u32 = 100;
/// How many names a replaced folder is tried under: the plain one, then `-2` on.
const REPLACED_NAMES: u32 = 1_000;

/// What [`restore_workspace`] is asked for besides the backup and the data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RestoreOptions {
    /// Move a folder that holds the backup's workspace already to `replaced/`, instead of
    /// refusing.
    pub set_aside_existing: bool,
}

/// What [`restore_workspace`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub workspace: WorkspaceId,
    /// The name the manifest gives the workspace.
    pub name: Option<String>,
    /// The new workspace folder.
    pub dir: PathBuf,
    /// The schema version of the restored document.
    pub schema_version: u32,
    /// Whether the backup holds attachments; `false` for a backup of the document only, whose
    /// restored workspace has none.
    pub attachments_in_backup: bool,
    /// How many attachment files were written.
    pub attachments: usize,
    /// Where the folders that held the workspace are now.
    pub set_aside: Vec<PathBuf>,
}

/// The points of a restore where a test stops it. Not part of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStage {
    /// The new folder exists and its lock is held; nothing of the backup is in it.
    FolderLocked,
    /// `workspace.creating` is written.
    MarkerWritten,
    /// The snapshot is written.
    SnapshotWritten,
    /// Every file is written; nothing that was there before has been moved.
    FilesWritten,
    /// The folders that held the workspace are moved; only the rename of the marker is left.
    /// Not reached by a restore that sets nothing aside.
    ExistingSetAside,
}

/// A backup that was checked, with what a restore writes besides the attachments.
struct Checked {
    archive: BackupArchive,
    workspace_file: Vec<u8>,
    snapshot: Vec<u8>,
    schema_version: u32,
}

/// What a folder under `workspaces/`, or a name there, is to a restore.
enum Folder {
    /// Nothing, or only what a creation writes before its marker.
    Free,
    /// An unfinished creation or restore of this workspace ID.
    Unfinished(WorkspaceId),
    /// Anything else: a workspace, a file, a link, a folder this code does not recognise.
    Taken,
}

/// Restores the backup at `file` into the data folder `data_dir`, as the module docs describe;
/// `at` names the folders that are set aside, and `hook` is called at each [`RestoreStage`].
///
/// # Errors
///
/// [`StoreError::BadBackup`], [`StoreError::NewerBackup`] and [`StoreError::NewerFormat`] for a
/// file that is not a backup this Keel can restore, [`StoreError::WorkspaceExists`] and
/// [`StoreError::WorkspaceInUse`] as the module docs say; nothing of the backup is written
/// then.
/// [`StoreError::CreationBusy`] when another process is making the new folder, and
/// [`StoreError::Io`] for a file operation, after which the data folder holds what it held,
/// but for a new folder that is not a workspace: it holds only `workspace.lock`, or what could
/// not be cleared. When the flush after the commit point fails, the error says that the
/// workspace is restored.
pub fn restore_workspace(
    data_dir: &Path,
    file: &Path,
    options: RestoreOptions,
    at: Timestamp,
    hook: &dyn Fn(RestoreStage),
) -> Result<RestoreOutcome> {
    let backup = check(file)?;
    let manifest = backup.archive.manifest().clone();
    let id = manifest.workspace_id;
    let workspaces = data_dir.join(WORKSPACES_DIR);
    let existing = folders_of(&workspaces, id)?;
    if !existing.is_empty() && !options.set_aside_existing {
        return Err(exists(id, &existing));
    }
    // Held from here until the folder is moved, so that no process opens it meanwhile.
    let held = existing
        .into_iter()
        .map(|dir| hold(&dir).map(|lock| (dir, lock)))
        .collect::<Result<Vec<_>>>()?;

    let target = free_folder(&workspaces, id)?;
    let (layout, _lock) = create::claim(&target, peer_lock::EXCLUSIVE_WAIT)?;
    let schema_version = backup.schema_version;
    let placed = place(data_dir, &layout, backup, held, at, hook);
    let (attachments, moved) = match placed {
        Ok(placed) => placed,
        Err(err) => {
            create::discard(&layout);
            return Err(err);
        }
    };
    // Nothing reads the file in a workspace, so one that stays does no harm.
    let _ = create::remove_file_if_present(&layout.restoring_file());
    Ok(RestoreOutcome {
        workspace: id,
        name: manifest.workspace_name,
        dir: target,
        schema_version,
        attachments_in_backup: manifest.attachments,
        attachments,
        set_aside: moved.into_iter().map(|(_, to)| to).collect(),
    })
}

/// Steps 3 to 5 in the claimed folder of `layout`. Returns how many attachment files were
/// written, and where each folder that was set aside was and is.
fn place(
    data_dir: &Path,
    layout: &Layout,
    mut backup: Checked,
    held: Vec<(PathBuf, File)>,
    at: Timestamp,
    hook: &dyn Fn(RestoreStage),
) -> Result<(usize, Vec<(PathBuf, PathBuf)>)> {
    let id = backup.archive.manifest().workspace_id;
    hook(RestoreStage::FolderLocked);
    // Another restore may have made the workspace since the first look; from here on one finds
    // the folder held and is refused.
    let now = folders_of(&data_dir.join(WORKSPACES_DIR), id)?;
    if now
        .iter()
        .any(|dir| held.iter().all(|(known, _)| known != dir))
    {
        return Err(exists(id, &now));
    }
    let attachments = fill(layout, &mut backup, hook)?;
    hook(RestoreStage::FilesWritten);
    // The backup may lie in a folder that is about to be moved, which Windows refuses while
    // the file is open.
    drop(backup);

    let moved = set_aside(data_dir, id, held, at)?;
    if !moved.is_empty() {
        hook(RestoreStage::ExistingSetAside);
    }
    if let Err(err) = create::commit(layout) {
        // A flush can fail after the rename: the folder is the workspace then, and what it
        // replaced stays where it was moved.
        return Err(match fs::symlink_metadata(layout.workspace_file()) {
            Ok(_) => StoreError::Io {
                path: layout.root().display().to_string(),
                message: format!("the workspace is restored here, but not flushed: {err}"),
            },
            Err(_) => put_back(&moved, err),
        });
    }
    Ok((attachments, moved))
}

/// The refusal that names the workspace and the folders that hold it.
fn exists(id: WorkspaceId, folders: &[PathBuf]) -> StoreError {
    StoreError::WorkspaceExists {
        workspace: id.to_string(),
        name: folders
            .iter()
            .find_map(|dir| peek_workspace(dir).and_then(|peek| peek.name)),
        folders: folders
            .iter()
            .map(|dir| dir.display().to_string())
            .collect(),
    }
}

/// Step 1: reads the backup at `file` and refuses what a restore could not use, writing nothing.
fn check(file: &Path) -> Result<Checked> {
    let mut archive = BackupArchive::open(file)?;
    let bad = |reason: String| StoreError::BadBackup {
        path: file.display().to_string(),
        reason,
    };
    let id = archive.manifest().workspace_id;
    let mut workspace_file = Vec::new();
    archive.read_entry(WORKSPACE_ENTRY, &mut workspace_file)?;
    let parsed =
        parse_workspace_file(&workspace_file, WORKSPACE_ENTRY).map_err(|err| match err {
            StoreError::NewerFormat { .. } => err,
            other => bad(other.to_string()),
        })?;
    let mut snapshot = Vec::new();
    archive.read_entry(SNAPSHOT_ENTRY, &mut snapshot)?;
    let doc = WorkspaceDoc::from_snapshot(&snapshot).map_err(|err| bad(err.to_string()))?;
    let held = doc.workspace_id().map_err(|err| bad(err.to_string()))?;
    if parsed.workspace_id != id || held != id {
        return Err(bad(format!(
            "the manifest names workspace {id}, workspace.json {} and the document {held}",
            parsed.workspace_id
        )));
    }
    let schema_version = doc.schema_version().map_err(|err| bad(err.to_string()))?;
    // Windows drops a trailing period or space from a name, so such a file would be written
    // under another one.
    if cfg!(windows)
        && let Some(entry) = archive
            .manifest()
            .entries
            .iter()
            .find(|entry| entry.path.split('/').any(|part| part.ends_with(['.', ' '])))
    {
        return Err(bad(format!(
            "it holds {:?}, a name Windows cannot keep",
            entry.path
        )));
    }
    Ok(Checked {
        archive,
        workspace_file,
        snapshot,
        schema_version,
    })
}

/// The folders of `workspaces` that hold the workspace `id`, as step 2 says, in the order of
/// their names.
fn folders_of(workspaces: &Path, id: WorkspaceId) -> Result<Vec<PathBuf>> {
    match fs::symlink_metadata(workspaces) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(StoreError::Io {
                path: workspaces.display().to_string(),
                message: "it is a link; links are not followed".to_owned(),
            });
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(io_err(workspaces, &err)),
    }
    let bare = id.to_string();
    let restored = format!("{bare}-restored");
    let mut found = Vec::new();
    for entry in fs::read_dir(workspaces).map_err(|err| io_err(workspaces, &err))? {
        let entry = entry.map_err(|err| io_err(workspaces, &err))?;
        let dir = entry.path();
        // The type of the entry itself: a link is not followed.
        if !entry
            .file_type()
            .map_err(|err| io_err(&dir, &err))?
            .is_dir()
        {
            continue;
        }
        let named = entry.file_name().to_str().is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            name == bare || name.starts_with(&restored)
        });
        let holds = match read_workspace_file(&Layout::new(&dir)) {
            Ok(file) => file.workspace_id == id,
            Err(StoreError::NotAWorkspace(_)) => {
                named && matches!(folder_state(&dir)?, Folder::Taken)
            }
            Err(StoreError::BadWorkspaceFile { .. } | StoreError::NewerFormat { .. }) => named,
            Err(err) => return Err(err),
        };
        if holds {
            found.push(dir);
        }
    }
    found.sort();
    Ok(found)
}

fn folder_state(dir: &Path) -> Result<Folder> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(Folder::Taken),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Folder::Free),
        Err(err) => return Err(io_err(dir, &err)),
    }
    let layout = Layout::new(dir);
    match fs::symlink_metadata(layout.workspace_file()) {
        Ok(_) => return Ok(Folder::Taken),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&layout.workspace_file(), &err)),
    }
    match read_creating_file(&layout) {
        Ok(Some(marker)) => Ok(Folder::Unfinished(marker.workspace_id)),
        Ok(None) => match create::refuse_unrecognised_entries(&layout) {
            Ok(()) => Ok(Folder::Free),
            Err(StoreError::UnrecognisedFolder(_)) => Ok(Folder::Taken),
            Err(err) => Err(err),
        },
        Err(StoreError::BadWorkspaceFile { .. } | StoreError::NewerFormat { .. }) => {
            Ok(Folder::Taken)
        }
        Err(err) => Err(err),
    }
}

/// Where the restored workspace goes: what an unfinished restore or creation of `id` left, if
/// there is such a folder, else the first name that is free.
fn free_folder(workspaces: &Path, id: WorkspaceId) -> Result<PathBuf> {
    let mut free = None;
    for number in 1..=FOLDER_NAMES {
        let name = if number == 1 {
            format!("{id}-restored")
        } else {
            format!("{id}-restored-{number}")
        };
        let dir = workspaces.join(name);
        match folder_state(&dir)? {
            Folder::Unfinished(of) if of == id => return Ok(dir),
            Folder::Unfinished(_) | Folder::Free => {
                free.get_or_insert(dir);
            }
            Folder::Taken => {}
        }
    }
    free.ok_or_else(|| StoreError::Io {
        path: workspaces.display().to_string(),
        message: "every folder name for the workspace is taken".to_owned(),
    })
}

/// The exclusive workspace lock of `dir`, when no process has that workspace open.
fn hold(dir: &Path) -> Result<File> {
    let layout = Layout::new(dir);
    let in_use = |reason: String| StoreError::WorkspaceInUse {
        folder: dir.display().to_string(),
        reason,
    };
    let unknown = |err: StoreError| {
        in_use(format!(
            "whether a process has it open cannot be told: {err}"
        ))
    };
    let open = || in_use("a process has it open; close it and restore again".to_owned());
    let lock = peer_lock::lock_exclusive(&layout.workspace_lock(), peer_lock::EXCLUSIVE_WAIT)
        .map_err(unknown)?
        .ok_or_else(open)?;
    // A process that stands aside keeps no share of that lock between its calls and holds this
    // one instead. No other one can take it while the workspace lock is held, so it is let go
    // at once. Only a file that is there is tried: the folder gets none from here.
    let held_back = layout.root().join(HELD_BACK_LOCK);
    if held_back
        .try_exists()
        .map_err(|err| unknown(io_err(&held_back, &err)))?
        && peer_lock::lock_exclusive(&held_back, peer_lock::EXCLUSIVE_WAIT)
            .map_err(unknown)?
            .is_none()
    {
        return Err(open());
    }
    if peer_lock::another_holds_a_slot(&layout, None).map_err(unknown)? {
        return Err(open());
    }
    Ok(lock)
}

/// Step 3, under the lock of the new folder. Returns how many attachment files it wrote.
fn fill(layout: &Layout, backup: &mut Checked, hook: &dyn Fn(RestoreStage)) -> Result<usize> {
    write_atomic(&layout.creating_file(), &backup.workspace_file)?;
    hook(RestoreStage::MarkerWritten);
    // Before the first copy into `attachments/`, so that clearing what a killed restore left
    // knows that the files there are copies.
    let restoring = layout.restoring_file();
    File::create(&restoring)
        .and_then(|file| file.sync_all())
        .map_err(|err| io_err(&restoring, &err))?;
    sync_dir(layout.root())?;
    for folder in [layout.updates_dir(), layout.attachments_dir()] {
        fs::create_dir_all(&folder).map_err(|err| io_err(&folder, &err))?;
    }
    snapshot::write(layout, 1, &backup.snapshot)?;
    hook(RestoreStage::SnapshotWritten);

    let names: Vec<String> = backup
        .archive
        .manifest()
        .entries
        .iter()
        .map(|entry| entry.path.clone())
        .filter(|path| path != WORKSPACE_ENTRY && path != SNAPSHOT_ENTRY)
        .collect();
    let mut folders = BTreeSet::new();
    for name in &names {
        // The archive's check holds every name below `attachments/`.
        let path = name
            .split('/')
            .fold(layout.root().to_path_buf(), |path, part| path.join(part));
        for folder in path
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != layout.root())
        {
            folders.insert(folder.to_path_buf());
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|err| io_err(folder, &err))?;
        }
        let mut file = File::create_new(&path).map_err(|err| io_err(&path, &err))?;
        backup
            .archive
            .read_entry(name, &mut file)
            .map_err(|err| match err {
                StoreError::Io { message, .. } => StoreError::Io {
                    path: path.display().to_string(),
                    message,
                },
                other => other,
            })?;
        file.sync_all().map_err(|err| io_err(&path, &err))?;
    }
    for folder in folders {
        sync_dir(&folder)?;
    }
    Ok(names.len())
}

/// Step 4: moves every folder of `held` below `replaced/`, giving where each was and is. All
/// are moved or, as far as that can be done, none.
fn set_aside(
    data_dir: &Path,
    id: WorkspaceId,
    held: Vec<(PathBuf, File)>,
    at: Timestamp,
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut moved = Vec::new();
    if held.is_empty() {
        return Ok(moved);
    }
    let replaced = data_dir.join(REPLACED_DIR);
    let made = missing_directories(&replaced)?;
    fs::create_dir_all(&replaced).map_err(|err| io_err(&replaced, &err))?;
    sync_parents(&made)?;
    for (from, lock) in held {
        // Windows renames no folder a file of which is open, this lock's included, so the
        // lock is let go first; a process that opens the folder in between makes the rename
        // fail. Elsewhere the lock is held through the move.
        let _lock = (!cfg!(windows)).then_some(lock);
        match move_aside(&replaced, id, &from, at) {
            Ok(to) => moved.push((from, to)),
            Err(err) => return Err(put_back(&moved, err)),
        }
    }
    sync_dir(&replaced)
        .and_then(|()| sync_dir(&data_dir.join(WORKSPACES_DIR)))
        .map_err(|err| put_back(&moved, err))?;
    Ok(moved)
}

fn move_aside(replaced: &Path, id: WorkspaceId, from: &Path, at: Timestamp) -> Result<PathBuf> {
    for attempt in 1..=REPLACED_NAMES {
        let again = if attempt > 1 {
            format!("-{attempt}")
        } else {
            String::new()
        };
        let to = replaced.join(format!("{id}-{}{again}", at.as_millis()));
        match fs::symlink_metadata(&to) {
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(io_err(&to, &err)),
        }
        return match fs::rename(from, &to) {
            Ok(()) => Ok(to),
            Err(err) => Err(StoreError::Io {
                path: from.display().to_string(),
                message: format!(
                    "it could not be moved to {} (a program may have a file of it open): {err}",
                    to.display()
                ),
            }),
        };
    }
    Err(StoreError::Io {
        path: replaced.display().to_string(),
        message: "every name for the folder to set aside is taken".to_owned(),
    })
}

/// Moves the folders that were set aside back after `cause`, and returns what to report: the
/// cause, with where a folder is that could not be moved back.
fn put_back(moved: &[(PathBuf, PathBuf)], cause: StoreError) -> StoreError {
    let stranded: Vec<String> = moved
        .iter()
        .rev()
        .filter_map(|(from, to)| {
            fs::rename(to, from).err().map(|err| {
                format!(
                    "the folder that was {} is at {} ({err})",
                    from.display(),
                    to.display()
                )
            })
        })
        .collect();
    if stranded.is_empty() {
        return cause;
    }
    StoreError::Io {
        path: "a replaced workspace folder was not moved back".to_owned(),
        message: format!("{}; after: {cause}", stranded.join("; ")),
    }
}

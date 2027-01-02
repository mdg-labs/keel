//! A backup of a workspace: one zip file, by convention `*.keelbackup`, format version 1.
//!
//! ```text
//! manifest.json       format version, workspace ID and name, document schema version, creation
//!                     time, Keel version, and the size and SHA-256 of every other entry
//! workspace.json      the folder's file, byte for byte
//! doc/snapshot.bin    one snapshot of the whole document, history included
//! attachments/…       every file under the folder's attachments/, unless left out
//! ```
//!
//! Entries are stored uncompressed.
//!
//! # Writing
//!
//! [`Store::write_backup`] writes nothing in the workspace folder: no commit, no log record, no
//! flush of another peer's segment, no compaction. The snapshot is exported from a copy of the
//! document in memory into which the records and newer snapshots on disk were read, so it holds
//! what this store holds and what other processes have written since it last looked. The store's
//! own document is not changed, so a later
//! [`take_in_local_changes`](Store::take_in_local_changes) still reports those changes. It works
//! on a read-only store.
//!
//! A snapshot newer than the one the document is based on that cannot be read or is damaged
//! fails the backup, as it fails a compaction: it may hold changes whose segments are gone, also
//! when the open passed it over for an older one. The exception is a store that
//! [`Store::open_again`] kept: its document may be the only complete copy, so it is saved and
//! such a file is left out.
//!
//! The archive is written to `<destination>.<process id>.tmp`, flushed and moved to the
//! destination, so a file of the destination's name is a whole backup or what was there before.
//! A process that dies while writing leaves the temporary file.
//!
//! An attachment is a plain file in a plain folder: anything else under `attachments/` (a link,
//! for one, which could lead anywhere on the machine) fails the backup, and so does a name that
//! an archive entry cannot carry. Nothing under `attachments/` is left out silently.
//!
//! # Before a migration
//!
//! A writing open writes a backup of the document before the first pending migration runs (see
//! the `migrate` module), to
//! `<data folder>/backups/<workspace id>/pre-schema-v<from>-<time>.keelbackup`, where `<from>` is
//! the schema version of the document in the file and `<time>` the open's time in milliseconds
//! since 1970. The data folder of `<data folder>/workspaces/<folder>` is `<data folder>`; for a
//! workspace folder that is not in a `workspaces` folder it is the folder the workspace folder is
//! in. It holds the document only, since migrations never touch attachments, and everything above
//! holds for it. A name that is taken gets `-2`, `-3` and so on before the extension, so no
//! backup replaces another, and nothing in Keel removes one. `<from>` differs from the version
//! the open started from only when another process migrated the workspace in between. A build
//! that writes these backups wrote its own before that migration, and that one holds the
//! document from before.
//!
//! # Reading
//!
//! [`BackupArchive::open`] checks a backup whole before anything of it is used: the manifest,
//! that the archive holds exactly the entries it lists, and every entry's size and checksum.
//! A workspace is made from a backup by a restore (the `restore` module).

use std::collections::BTreeSet;
use std::fmt::Write as _;
#[cfg(windows)]
use std::fs::OpenOptions;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use keel_domain::{Sha256Hex, Timestamp, WorkspaceId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::create::{missing_directories, sync_parents};
use super::layout::{Layout, flush_file, io_err, read_workspace_bytes, sync_dir};
use super::{LogPosition, SkipKind, Skipped, Store, load_logs, peer_lock, snapshot};
use crate::doc::{Version, WorkspaceDoc};
use crate::entities::read_workspace_row;
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

/// The backup format this Keel writes and reads.
pub const BACKUP_FORMAT_VERSION: u32 = 1;

const MANIFEST_ENTRY: &str = "manifest.json";
pub(super) const WORKSPACE_ENTRY: &str = "workspace.json";
pub(super) const SNAPSHOT_ENTRY: &str = "doc/snapshot.bin";
const ATTACHMENTS: &str = "attachments";

/// The most a manifest may hold, about 400,000 entries. A backup whose manifest would be larger
/// is not written, and a larger one is not read.
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

/// An entry this large or larger is written with the 64-bit size fields of the zip format.
const LARGE_ENTRY_BYTES: u64 = 0xF000_0000;

const CHUNK_BYTES: usize = 64 * 1024;

/// How many names a backup before a migration is tried under: the plain one, then `-2` on.
const PRE_MIGRATION_NAMES: u32 = 1_000;

const NOT_PLAIN: &str = "is not a plain file or folder; a backup does not follow links";

/// What `manifest.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    pub format_version: u32,
    pub workspace_id: WorkspaceId,
    /// `None` for a document that names no workspace.
    pub workspace_name: Option<String>,
    /// The schema version of the document in the snapshot.
    pub schema_version: u32,
    pub created_at: Timestamp,
    pub keel_version: String,
    /// Whether the attachments were written; `false` for a backup of the document only.
    pub attachments: bool,
    /// Every other entry of the archive.
    pub entries: Vec<BackupEntry>,
}

/// One entry of the archive other than the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupEntry {
    /// The name in the archive, with `/` between folders.
    pub path: String,
    pub size: u64,
    pub sha256: Sha256Hex,
}

/// What [`Store::write_backup`] is asked for besides the destination. The default is a backup of
/// everything that replaces no file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackupOptions {
    /// Replace a file that is at the destination already.
    pub replace: bool,
    /// Leave the attachments out.
    pub document_only: bool,
}

/// What [`Store::write_backup`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOutcome {
    /// The size of the file.
    pub size: u64,
    pub manifest: BackupManifest,
    /// The version of the document in the snapshot.
    pub version: Version,
    /// The entries under `attachments/` whose content does not have the SHA-256 their path says
    /// (`attachments/sha256/<first two characters>/<the rest>`). They are in the backup as they
    /// are.
    pub mismatched_attachments: Vec<String>,
    /// Where the logs on disk could not be read: what only they hold from there on is not in
    /// the backup. An append that has not finished is not among them, and neither is a
    /// snapshot: a damaged one that may hold changes fails the backup.
    pub skipped: Vec<Skipped>,
    /// Records whose predecessors are in no log: they are not part of the document.
    pub orphaned: Vec<LogPosition>,
}

/// A file under `attachments/`.
struct Attachment {
    entry: String,
    path: PathBuf,
    size: u64,
}

/// The copy of the document a backup is written from, and what of the disk is not in it.
struct Copied {
    doc: WorkspaceDoc,
    skipped: Vec<Skipped>,
    orphaned: Vec<LogPosition>,
}

impl Store {
    /// Whether the file `dest` is in the workspace folder `workspace`: the one rule for where
    /// Keel does not write a file it is given a path for, a backup or an export.
    ///
    /// The folder `dest` is in, or as much of it as exists, and every folder on the way up from
    /// it are compared with the workspace folder by what they are on disk (the volume and the
    /// file's number on it), not by how they are spelled. So `..`, a relative path, another case
    /// on Windows and a link or junction on the way make no difference, and neither does a network
    /// share or mapped drive whose server reports the disk's own numbers, as Windows does for a
    /// share of a local drive. A `dest` that is itself a link into the folder counts as in it.
    /// Not recognised are a share or mount that reports numbers of its own, and one that starts at
    /// a folder below the workspace folder and so has no way up to it.
    ///
    /// # Errors
    ///
    /// When the workspace folder, `dest` or a folder above it cannot be looked at: what cannot
    /// be told is not to be taken as outside.
    pub fn lies_in_workspace(workspace: &Path, dest: &Path) -> io::Result<bool> {
        let workspace = Identity::of(workspace)?;
        if workspace.holds(&existing_folder(dest)?)? {
            return Ok(true);
        }
        let linked = match fs::symlink_metadata(dest) {
            Ok(metadata) => metadata.file_type().is_symlink(),
            Err(err) if nothing_there(&err) => false,
            Err(err) => return Err(err),
        };
        if !linked {
            return Ok(false);
        }
        match fs::canonicalize(dest) {
            Ok(target) => workspace.holds(&target),
            Err(err) if nothing_there(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Writes a backup of the workspace to the file `dest`, as the module docs describe, with
    /// `at` as its creation time.
    ///
    /// # Errors
    ///
    /// [`StoreError::BackupExists`] when something is at `dest` and `options` does not replace
    /// it, [`StoreError::BackupInsideWorkspace`] for a destination in the workspace folder,
    /// [`StoreError::Unusable`], [`StoreError::Io`] when a file of the workspace cannot be read
    /// or is not a plain file, when a snapshot newer than the one the document is based on is
    /// damaged, or when the backup cannot be written. [`StoreError::WorkspaceLocked`] for a store
    /// that stands aside (see the `persist` module docs), while another process has the workspace
    /// to itself past the wait. Nothing is at `dest` then that was not there before, except when
    /// the flush after the move fails: the error is returned and the whole backup is at `dest`.
    pub fn write_backup(
        &mut self,
        dest: &Path,
        at: Timestamp,
        options: BackupOptions,
    ) -> Result<BackupOutcome> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        let folder = destination_folder(&self.layout, dest)?;
        if !options.replace && occupied(dest)? {
            return Err(StoreError::BackupExists(dest.display().to_string()));
        }
        let mut copied = self.copy_with_local_changes()?;
        self.write_copy(&mut copied, dest, &folder, at, options)
    }

    /// Writes the backup that comes before a migration, as the module docs describe.
    ///
    /// # Errors
    ///
    /// Those of [`write_backup`](Self::write_backup), and [`StoreError::Io`] when the backups
    /// folder cannot be made or every name in it is taken.
    pub(crate) fn write_pre_migration_backup(&mut self, at: Timestamp) -> Result<()> {
        let backups = self.layout.backups_dir(self.workspace)?;
        let made = missing_directories(&backups)?;
        fs::create_dir_all(&backups).map_err(|err| io_err(&backups, &err))?;
        sync_parents(&made)?;
        let mut copied = self.copy_with_local_changes()?;
        // The name says what the file holds, which another process may have migrated since this
        // store read it.
        let version = copied.doc.schema_version()?;
        let options = BackupOptions {
            replace: false,
            document_only: true,
        };
        for attempt in 1..=PRE_MIGRATION_NAMES {
            let dest = backups.join(pre_migration_name(version, at, attempt));
            let folder = destination_folder(&self.layout, &dest)?;
            if occupied(&dest)? {
                continue;
            }
            match self.write_copy(&mut copied, &dest, &folder, at, options) {
                // Another process took the name since it was looked at.
                Err(StoreError::BackupExists(_)) => {}
                written => return written.map(drop),
            }
        }
        Err(StoreError::Io {
            path: backups.display().to_string(),
            message: "every name for the backup is taken".to_owned(),
        })
    }

    /// Writes `copied` to `dest`, a file in `folder`, which the caller has checked.
    fn write_copy(
        &mut self,
        copied: &mut Copied,
        dest: &Path,
        folder: &Path,
        at: Timestamp,
        options: BackupOptions,
    ) -> Result<BackupOutcome> {
        let Copied {
            doc,
            skipped,
            orphaned,
        } = copied;
        let (workspace_file, parsed) = read_workspace_bytes(&self.layout)?;
        if parsed.workspace_id != self.workspace {
            return Err(StoreError::OtherWorkspace {
                dir: self.layout.root().display().to_string(),
                expected: self.workspace.to_string(),
                found: parsed.workspace_id.to_string(),
            });
        }
        let attachments = if options.document_only {
            Vec::new()
        } else {
            attachment_files(&self.layout)?
        };
        let manifest = BackupManifest {
            format_version: BACKUP_FORMAT_VERSION,
            workspace_id: self.workspace,
            workspace_name: read_workspace_row(doc)?.map(|row| row.name),
            schema_version: doc.schema_version()?,
            created_at: at,
            keel_version: env!("CARGO_PKG_VERSION").to_owned(),
            attachments: !options.document_only,
            entries: Vec::new(),
        };
        let version = doc.version()?;
        let snapshot = doc.export_snapshot()?;

        let temporary = temporary_path(dest);
        let file = File::create_new(&temporary).map_err(|err| io_err(&temporary, &err))?;
        let sink = Sink::new(file, self.fail_next_backup.take());
        let written = write_archive(
            sink,
            dest,
            manifest,
            &[
                (WORKSPACE_ENTRY, workspace_file.as_slice()),
                (SNAPSHOT_ENTRY, snapshot.as_slice()),
            ],
            &attachments,
        )
        .and_then(|written| {
            move_into_place(&temporary, dest, options.replace)?;
            Ok(written)
        });
        let (size, manifest, mismatched_attachments) = match written {
            Ok(written) => written,
            Err(err) => {
                // The temporary file is this call's own; what is reported is why it failed.
                let _ = fs::remove_file(&temporary);
                return Err(err);
            }
        };
        flush_file(dest)?;
        sync_dir(folder)?;
        Ok(BackupOutcome {
            size,
            manifest,
            version,
            mismatched_attachments,
            skipped: skipped.clone(),
            orphaned: orphaned.clone(),
        })
    }

    /// A test hook: the next backup fails to write once its file holds `after_bytes` bytes, as
    /// a full disk would. Not part of the API.
    #[doc(hidden)]
    pub const fn fail_next_backup_write(&mut self, after_bytes: u64) {
        self.fail_next_backup = Some(after_bytes);
    }

    /// A copy of the document in memory with what is on disk read into it: every snapshot
    /// newer than the one the document is based on, then every log. A share of the workspace
    /// lock keeps a compaction from removing a segment meanwhile: the one this store holds, or,
    /// for a store that stands aside and keeps none, one taken for the copy.
    fn copy_with_local_changes(&mut self) -> Result<Copied> {
        let _for_the_copy = if self.shared.is_none() {
            let path = self.layout.workspace_lock();
            Some(peer_lock::lock_shared(&path, self.waits.shared)?)
        } else {
            None
        };
        let mut doc = WorkspaceDoc::from_snapshot(&self.doc.export_snapshot()?)?;
        let held = doc.doc.oplog_vv();
        let unloadable = if self.kept.is_some() {
            snapshot::Unloadable::PassOver
        } else {
            snapshot::Unloadable::PassOverForeign
        };
        for (_, mut newer) in
            snapshot::load_newer(&self.layout, self.workspace, self.snapshot, unloadable)?
        {
            doc.import(&newer.export_snapshot()?)?;
        }
        #[cfg(test)]
        super::tests::between_snapshots_and_logs_of_a_copy();
        let baseline = doc.doc.oplog_vv();
        let mut skipped = Vec::new();
        let loaded = load_logs(
            &self.layout,
            self.workspace,
            &mut doc,
            None,
            &baseline,
            &mut skipped,
        )?;
        // A backup that holds one could not be opened again once it is restored.
        doc.check_tree_moves(&held)?;
        skipped.retain(|entry| entry.kind != SkipKind::IncompleteTail);
        Ok(Copied {
            doc,
            skipped,
            orphaned: loaded.orphaned,
        })
    }
}

/// The folder of `dest`, checked to be there and to lie outside the workspace: a backup in the
/// folder it backs up could replace one of its files, or be read into itself.
fn destination_folder(layout: &Layout, dest: &Path) -> Result<PathBuf> {
    if dest.file_name().is_none() {
        return Err(StoreError::Io {
            path: dest.display().to_string(),
            message: "it names no file".to_owned(),
        });
    }
    let folder = match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    if Store::lies_in_workspace(layout.root(), dest).map_err(|err| io_err(&folder, &err))? {
        return Err(StoreError::BackupInsideWorkspace(
            dest.display().to_string(),
        ));
    }
    fs::canonicalize(&folder).map_err(|err| io_err(&folder, &err))?;
    Ok(folder)
}

/// Which folder or file a path leads to, whichever path that is.
struct Identity {
    volume: u64,
    index: u64,
    /// Windows gives these numbers to compare between files that are open.
    #[cfg(windows)]
    _open: File,
}

impl Identity {
    #[cfg(unix)]
    fn of(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;

        let metadata = fs::metadata(path)?;
        Ok(Self {
            volume: metadata.dev(),
            index: metadata.ino(),
        })
    }

    #[cfg(windows)]
    fn of(path: &Path) -> io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;

        // Without it no folder is opened.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        // No access to the content is asked for, so a folder that may not be listed is told
        // apart as well.
        let open = OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let information = winapi_util::file::information(&open)?;
        Ok(Self {
            volume: information.volume_serial_number(),
            index: information.file_index(),
            _open: open,
        })
    }

    /// Whether `path`, or a folder on the way up from it, leads here.
    fn holds(&self, path: &Path) -> io::Result<bool> {
        for step in path.ancestors() {
            let found = Self::of(step)?;
            if (found.volume, found.index) == (self.volume, self.index) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The canonical path of the folder the file `dest` is in or, when that is not there, of the
/// nearest folder above it that is.
fn existing_folder(dest: &Path) -> io::Result<PathBuf> {
    let mut folder = dest.parent().unwrap_or_else(|| Path::new(""));
    loop {
        let named = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        match fs::canonicalize(named) {
            Ok(real) => return Ok(real),
            Err(err) => match folder.parent() {
                Some(above) if nothing_there(&err) => folder = above,
                _ => return Err(err),
            },
        }
    }
}

/// Whether `err` says that a path names nothing, a path through a file included.
fn nothing_there(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Whether anything is at `path`, a link that leads nowhere included.
fn occupied(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io_err(path, &err)),
    }
}

/// The file name of the `attempt`th try, counted from 1, at a backup before a migration.
fn pre_migration_name(version: u32, at: Timestamp, attempt: u32) -> String {
    let again = if attempt > 1 {
        format!("-{attempt}")
    } else {
        String::new()
    };
    format!("pre-schema-v{version}-{}{again}.keelbackup", at.as_millis())
}

fn temporary_path(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    PathBuf::from(name)
}

/// Gives the finished file at `temporary` the name `dest`. Without `replace` a hard link makes
/// the name, which fails when something took it meanwhile; a file system without hard links
/// (FAT) is asked whether the name is free and renamed to.
fn move_into_place(temporary: &Path, dest: &Path, replace: bool) -> Result<()> {
    let exists = || StoreError::BackupExists(dest.display().to_string());
    if !replace {
        match fs::hard_link(temporary, dest) {
            Ok(()) => {
                // The backup is in place; a second name that stays costs only its listing.
                let _ = fs::remove_file(temporary);
                return Ok(());
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(exists()),
            Err(_) if occupied(dest)? => return Err(exists()),
            Err(_) => {}
        }
    }
    fs::rename(temporary, dest).map_err(|err| io_err(dest, &err))
}

/// Every file under `attachments/`, in the order of their entry names. A folder that is missing
/// holds none.
fn attachment_files(layout: &Layout) -> Result<Vec<Attachment>> {
    let root = layout.attachments_dir();
    let refused = |path: &Path, message: &str| StoreError::Io {
        path: path.display().to_string(),
        message: message.to_owned(),
    };
    match fs::symlink_metadata(&root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(refused(&root, NOT_PLAIN)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(io_err(&root, &err)),
    }
    let mut found = Vec::new();
    let mut folders = vec![(root, ATTACHMENTS.to_owned())];
    while let Some((folder, prefix)) = folders.pop() {
        for item in fs::read_dir(&folder).map_err(|err| io_err(&folder, &err))? {
            let item = item.map_err(|err| io_err(&folder, &err))?;
            let path = item.path();
            let entry = item
                .file_name()
                .into_string()
                .ok()
                .map(|name| format!("{prefix}/{name}"))
                .filter(|entry| is_attachment_entry(entry))
                .ok_or_else(|| refused(&path, "has a name a backup cannot hold"))?;
            let kind = item.file_type().map_err(|err| io_err(&path, &err))?;
            if kind.is_dir() {
                folders.push((path, entry));
            } else if kind.is_file() {
                let size = item.metadata().map_err(|err| io_err(&path, &err))?.len();
                found.push(Attachment { entry, path, size });
            } else {
                return Err(refused(&path, NOT_PLAIN));
            }
        }
    }
    found.sort_by(|a, b| a.entry.cmp(&b.entry));
    Ok(found)
}

/// Whether `name` is an entry below `attachments/` that stays below it wherever it is unpacked.
fn is_attachment_entry(name: &str) -> bool {
    let mut parts = name.split('/');
    parts.next() == Some(ATTACHMENTS)
        && parts.clone().next().is_some()
        && parts.all(|part| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':', '\0']))
}

/// The file the archive is written to.
///
/// After a write fails it takes everything and keeps nothing, moving its position as a file
/// would: `ZipWriter` finishes its archive when it is dropped and prints to standard error when
/// that fails, and the caller has the first failure already. [`Sink::whole`] tells whether the
/// file holds everything that was written.
struct Sink {
    file: File,
    /// How many more bytes [`Store::fail_next_backup_write`] lets through.
    left: Option<u64>,
    position: u64,
    length: u64,
    failed: bool,
}

impl Sink {
    const fn new(file: File, left: Option<u64>) -> Self {
        Self {
            file,
            left,
            position: 0,
            length: 0,
            failed: false,
        }
    }

    const fn whole(&self) -> bool {
        !self.failed
    }

    fn write_through(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(left) = &mut self.left {
            *left = left
                .checked_sub(bytes.len() as u64)
                .ok_or_else(|| io::Error::new(io::ErrorKind::StorageFull, "no space left"))?;
        }
        self.file.write(bytes)
    }
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = if self.failed {
            bytes.len()
        } else {
            self.write_through(bytes).inspect_err(|err| {
                self.failed = err.kind() != io::ErrorKind::Interrupted;
            })?
        };
        self.position += written as u64;
        self.length = self.length.max(self.position);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.failed {
            Ok(())
        } else {
            self.file.flush()
        }
    }
}

impl Seek for Sink {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = if self.failed {
            match to {
                SeekFrom::Start(at) => at,
                SeekFrom::End(by) => self.length.saturating_add_signed(by),
                SeekFrom::Current(by) => self.position.saturating_add_signed(by),
            }
        } else {
            self.file.seek(to)?
        };
        Ok(self.position)
    }
}

/// The archive being written, with the entries it holds so far.
struct Archive<'a> {
    zip: ZipWriter<Sink>,
    entries: Vec<BackupEntry>,
    /// The destination, which write errors name.
    dest: &'a Path,
}

impl Archive<'_> {
    fn failed(&self, err: &impl std::fmt::Display) -> StoreError {
        StoreError::Io {
            path: self.dest.display().to_string(),
            message: err.to_string(),
        }
    }

    fn start(&mut self, name: &str, size: u64) -> Result<()> {
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(size >= LARGE_ENTRY_BYTES);
        self.zip
            .start_file(name, options)
            .map_err(|err| self.failed(&err))
    }

    /// Adds `source`, read from `path`, as the entry `name`, and returns its checksum.
    fn add(
        &mut self,
        name: &str,
        size: u64,
        path: &Path,
        mut source: impl Read,
    ) -> Result<Sha256Hex> {
        self.start(name, size)?;
        let mut hasher = Sha256::new();
        let mut written = 0_u64;
        let mut chunk = vec![0; CHUNK_BYTES];
        loop {
            let read = match source.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(io_err(path, &err)),
            };
            hasher.update(&chunk[..read]);
            self.zip
                .write_all(&chunk[..read])
                .map_err(|err| self.failed(&err))?;
            written += read as u64;
        }
        let sha256 = hex(&hasher.finalize(), self.dest)?;
        self.entries.push(BackupEntry {
            path: name.to_owned(),
            size: written,
            sha256: sha256.clone(),
        });
        Ok(sha256)
    }
}

pub(super) fn hex(digest: &[u8], path: &Path) -> Result<Sha256Hex> {
    let mut text = String::with_capacity(64);
    for byte in digest {
        let _ = write!(text, "{byte:02x}");
    }
    text.parse().map_err(|err| StoreError::Io {
        path: path.display().to_string(),
        message: format!("{err}"),
    })
}

/// Writes the whole archive into `sink` and flushes it: `documents`, the attachments and, once
/// their checksums are known, the manifest. Returns the size of the file, the manifest as
/// written and the attachments whose content does not match their name.
fn write_archive(
    sink: Sink,
    dest: &Path,
    mut manifest: BackupManifest,
    documents: &[(&str, &[u8])],
    attachments: &[Attachment],
) -> Result<(u64, BackupManifest, Vec<String>)> {
    let mut archive = Archive {
        zip: ZipWriter::new(sink),
        entries: Vec::new(),
        dest,
    };
    for (name, bytes) in documents {
        archive.add(name, bytes.len() as u64, dest, *bytes)?;
    }
    let mut mismatched = Vec::new();
    for attachment in attachments {
        let file = File::open(&attachment.path).map_err(|err| io_err(&attachment.path, &err))?;
        let sha256 = archive.add(&attachment.entry, attachment.size, &attachment.path, file)?;
        let (folder, rest) = sha256.as_str().split_at(2);
        if attachment.entry != format!("{ATTACHMENTS}/sha256/{folder}/{rest}") {
            mismatched.push(attachment.entry.clone());
        }
    }
    manifest.entries = std::mem::take(&mut archive.entries);
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| archive.failed(&err))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(archive.failed(&"the workspace has too many files for one backup"));
    }
    archive.start(MANIFEST_ENTRY, bytes.len() as u64)?;
    archive
        .zip
        .write_all(&bytes)
        .map_err(|err| archive.failed(&err))?;
    let Archive { zip, .. } = archive;
    let failed = |err: &dyn std::fmt::Display| StoreError::Io {
        path: dest.display().to_string(),
        message: err.to_string(),
    };
    let sink = zip.finish().map_err(|err| failed(&err))?;
    if !sink.whole() {
        return Err(failed(&"a write to the backup failed"));
    }
    sink.file.sync_all().map_err(|err| failed(&err))?;
    let size = sink.file.metadata().map_err(|err| failed(&err))?.len();
    Ok((size, manifest, mismatched))
}

/// A backup file that was read and checked whole.
pub struct BackupArchive {
    path: PathBuf,
    zip: ZipArchive<BufReader<File>>,
    manifest: BackupManifest,
}

impl BackupArchive {
    /// Opens the backup at `path` and checks all of it, writing nothing.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the file cannot be opened, [`StoreError::NewerBackup`] for a
    /// format newer than this Keel reads, and [`StoreError::BadBackup`] for a file that is not
    /// a zip archive, has no valid manifest, does not hold exactly the entries the manifest
    /// lists, or has an entry whose size or checksum differ.
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|err| io_err(path, &err))?;
        let mut zip =
            ZipArchive::new(BufReader::new(file)).map_err(|err| bad_backup(path, &err))?;
        // The crate keeps one entry of each name, so the count below would not see a second.
        if zip.has_duplicate_names() {
            return Err(bad_backup(path, &"it holds two entries of one name"));
        }
        let manifest = read_manifest(&mut zip, path)?;
        check_listing(&manifest, zip.len()).map_err(|why| bad_backup(path, &why))?;
        for entry in &manifest.entries {
            copy_checked(&mut zip, path, entry, &mut io::sink())?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            zip,
            manifest,
        })
    }

    #[must_use]
    pub const fn manifest(&self) -> &BackupManifest {
        &self.manifest
    }

    /// Writes the content of the entry `name` into `into`, checking it against the manifest
    /// again. What was written is not to be used when this fails.
    ///
    /// # Errors
    ///
    /// [`StoreError::BadBackup`] for a name the manifest does not list or content that no
    /// longer matches it, [`StoreError::Io`] when `into` refuses a write.
    pub fn read_entry(&mut self, name: &str, into: &mut dyn Write) -> Result<()> {
        let entry = self
            .manifest
            .entries
            .iter()
            .find(|entry| entry.path == name)
            .ok_or_else(|| bad_backup(&self.path, &format!("it has no entry {name:?}")))?;
        copy_checked(&mut self.zip, &self.path, entry, into)
    }
}

impl std::fmt::Debug for BackupArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupArchive")
            .field("path", &self.path)
            .field("manifest", &self.manifest)
            .finish_non_exhaustive()
    }
}

fn bad_backup(path: &Path, reason: &impl std::fmt::Display) -> StoreError {
    StoreError::BadBackup {
        path: path.display().to_string(),
        reason: reason.to_string(),
    }
}

/// The manifest of `zip`. The format version is checked before the rest is read, so a newer
/// backup is refused as such even if its other fields look different.
fn read_manifest(zip: &mut ZipArchive<BufReader<File>>, path: &Path) -> Result<BackupManifest> {
    let mut bytes = Vec::new();
    zip.by_name(MANIFEST_ENTRY)
        .map_err(|err| bad_backup(path, &format!("{MANIFEST_ENTRY}: {err}")))?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| bad_backup(path, &format!("{MANIFEST_ENTRY}: {err}")))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(bad_backup(path, &"the manifest is too large"));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|err| bad_backup(path, &err))?;
    let version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| bad_backup(path, &"the manifest has no format_version"))?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    if version > BACKUP_FORMAT_VERSION {
        return Err(StoreError::NewerBackup {
            found: version,
            supported: BACKUP_FORMAT_VERSION,
        });
    }
    if version == 0 {
        return Err(bad_backup(path, &"format_version 0"));
    }
    serde_json::from_value(value).map_err(|err| bad_backup(path, &err))
}

/// Whether the manifest lists what a backup holds, and as many entries as the archive has.
fn check_listing(manifest: &BackupManifest, archived: usize) -> std::result::Result<(), String> {
    let mut listed = BTreeSet::new();
    for entry in &manifest.entries {
        let path = entry.path.as_str();
        let attachment = manifest.attachments && is_attachment_entry(path);
        if !(path == WORKSPACE_ENTRY || path == SNAPSHOT_ENTRY || attachment) {
            return Err(format!("it lists an entry {path:?} a backup does not hold"));
        }
        if !listed.insert(path) {
            return Err(format!("it lists {path:?} twice"));
        }
    }
    for required in [WORKSPACE_ENTRY, SNAPSHOT_ENTRY] {
        if !listed.contains(required) {
            return Err(format!("it lists no {required}"));
        }
    }
    if archived != listed.len() + 1 {
        return Err("it holds entries the manifest does not list, or lacks some".to_owned());
    }
    Ok(())
}

/// Copies the entry into `into`, reading no more than the manifest says it holds plus one byte,
/// and compares size and checksum.
fn copy_checked(
    zip: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    entry: &BackupEntry,
    into: &mut dyn Write,
) -> Result<()> {
    let name = &entry.path;
    let damaged = |err: &dyn std::fmt::Display| bad_backup(path, &format!("{name}: {err}"));
    let file = zip.by_name(name).map_err(|err| damaged(&err))?;
    let mut source = file.take(entry.size.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut chunk = vec![0; CHUNK_BYTES];
    loop {
        let read = match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(damaged(&err)),
        };
        hasher.update(&chunk[..read]);
        into.write_all(&chunk[..read])
            .map_err(|err| io_err(path, &err))?;
        size += read as u64;
    }
    if size != entry.size || hex(&hasher.finalize(), path)? != entry.sha256 {
        return Err(damaged(&"its size or checksum differs from the manifest"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate::Registry;
    use crate::persist::PeerPolicy;
    use crate::persist::layout::ScratchDir;
    use keel_domain::{AuthorContext, Client, FixedClock, IdSourceExt, SeededIdSource};

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else if entry.path().extension().is_none_or(|ext| ext != "lock") {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Another process migrated the workspace after this store read it: the backup holds the
    /// migrated document, and its name says so.
    #[test]
    fn a_backup_before_a_migration_is_named_after_the_version_it_holds() {
        let scratch = ScratchDir::new("backup-named");
        let dir = scratch.path().join("workspaces").join("ws");
        let clock = FixedClock::new(Timestamp::from_millis(5));
        let workspace: WorkspaceId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        Store::create(&dir, workspace, &SeededIdSource::new(7), &clock).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            include_bytes!("../../tests/fixtures/schema-v4.bin"),
        )
        .unwrap();
        let ids = SeededIdSource::new(9);
        let policy = |_| PeerPolicy::new(AuthorContext::new(ids.next_id(), Client::Cli));
        let shipped = Registry::shipped();
        let v4 = Registry::new(&shipped.migrations()[..3], 4);
        let (mut reader, _) = Store::open_with_registry(&dir, &policy(1), &v4, &clock).unwrap();

        let replica = scratch.path().join("replica");
        copy_dir(&dir, &replica);
        let (migrated, report) =
            Store::open_with_registry(&replica, &policy(2), &shipped, &clock).unwrap();
        drop(migrated);
        let log = |dir: &Path| {
            dir.join("doc")
                .join("updates")
                .join(report.peer.to_string())
        };
        copy_dir(&log(&replica), &log(&dir));

        reader
            .write_pre_migration_backup(Timestamp::from_millis(6))
            .unwrap();

        let written = scratch
            .path()
            .join("backups")
            .join(workspace.to_string())
            .join("pre-schema-v6-6.keelbackup");
        assert_eq!(
            BackupArchive::open(&written)
                .unwrap()
                .manifest()
                .schema_version,
            6
        );
    }

    /// The comparison [`Store::lies_in_workspace`] makes, on a path whose text does not start
    /// with the folder's.
    #[test]
    fn a_folder_is_known_by_what_it_is_and_not_by_how_the_way_to_it_is_spelled() {
        let scratch = ScratchDir::new("backup-identity");
        let (dir, beside) = (scratch.path().join("ws"), scratch.path().join("ws-beside"));
        fs::create_dir_all(dir.join("doc")).unwrap();
        fs::create_dir_all(&beside).unwrap();
        let workspace = Identity::of(&dir).unwrap();
        let around = beside.join("..").join("ws").join("doc");
        assert!(!around.starts_with(&dir));

        assert!(workspace.holds(&around).unwrap());
        assert!(workspace.holds(&dir).unwrap());
        assert!(!workspace.holds(&beside).unwrap());
        assert!(!workspace.holds(scratch.path()).unwrap());
        // A step that cannot be looked at is an error, not another folder.
        workspace.holds(&beside.join("not there")).unwrap_err();
    }

    /// A file that takes the name between the check and the move is not replaced.
    #[test]
    fn a_name_that_was_taken_meanwhile_is_not_replaced() {
        let scratch = ScratchDir::new("backup-move");
        let (temporary, dest) = (
            scratch.path().join("new.tmp"),
            scratch.path().join("old.keelbackup"),
        );
        fs::write(&temporary, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();

        let refused = move_into_place(&temporary, &dest, false);

        assert!(
            matches!(refused, Err(StoreError::BackupExists(_))),
            "{refused:?}"
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        move_into_place(&temporary, &dest, true).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
    }

    #[test]
    fn a_sink_that_failed_once_takes_the_rest_and_is_not_whole() {
        let scratch = ScratchDir::new("backup-sink");
        let path = scratch.path().join("sink");
        let mut sink = Sink::new(File::create_new(&path).unwrap(), Some(4));
        sink.write_all(b"good").unwrap();
        assert!(sink.whole());

        sink.write_all(b"lost").unwrap_err();

        assert!(!sink.whole());
        sink.write_all(b"after").unwrap();
        assert_eq!(sink.stream_position().unwrap(), 9);
        assert_eq!(sink.seek(SeekFrom::End(-9)).unwrap(), 0);
        sink.flush().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"good");
    }

    #[test]
    fn an_attachment_entry_stays_below_the_attachments() {
        for good in ["attachments/a", "attachments/sha256/ab/cd"] {
            assert!(is_attachment_entry(good), "{good}");
        }
        for bad in [
            "attachments",
            "attachments/",
            "attachments/../workspace.json",
            "attachments/./a",
            "attachments//a",
            "attachments/a\\..\\b",
            "attachments/C:b",
            "other/a",
            "/attachments/a",
        ] {
            assert!(!is_attachment_entry(bad), "{bad}");
        }
    }
}

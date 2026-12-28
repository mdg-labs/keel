//! The workspace folder: its paths, `workspace.json` and the small file helpers the other
//! persistence modules share.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use keel_domain::{PeerId, Timestamp, WorkspaceId};
use serde::{Deserialize, Serialize};

use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

/// The folder format this Keel writes and reads.
pub(crate) const FORMAT_VERSION: u32 = 1;

const WORKSPACE_FILE: &str = "workspace.json";
const CREATING_FILE: &str = "workspace.creating";
const RESTORING_FILE: &str = "workspace.restoring";
const WORKSPACE_LOCK: &str = "workspace.lock";
const SNAPSHOT_PREFIX: &str = "snapshot-";
const SNAPSHOT_SUFFIX: &str = ".bin";
const SEGMENT_SUFFIX: &str = ".seg";
const WRITES_PREFIX: &str = "writes-v";
const WRITES_SUFFIX: &str = ".lock";
const TEMP_SUFFIX: &str = ".tmp";
/// The folder of a data folder that holds one folder per workspace, the one that holds the
/// backups Keel writes on its own, and the one a restore moves the folders it replaces to
/// (ADR-0014).
pub(crate) const WORKSPACES_DIR: &str = "workspaces";
const BACKUPS_DIR: &str = "backups";
pub(crate) const REPLACED_DIR: &str = "replaced";

/// The most `workspace.json` or its creation marker may hold. A real one is about 150 bytes. A
/// read takes at most this many bytes and one more, and a file that has that one more is
/// refused without being parsed, so a folder of unknown origin cannot make a read allocate
/// what it likes.
const MAX_WORKSPACE_FILE_BYTES: u64 = 64 * 1024;

/// The only content of `workspace.json`: no business data lives outside the document.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct WorkspaceFile {
    pub format_version: u32,
    pub workspace_id: WorkspaceId,
    pub created_at: Timestamp,
}

/// The paths of one workspace folder.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    root: PathBuf,
}

impl Layout {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn workspace_file(&self) -> PathBuf {
        self.root.join(WORKSPACE_FILE)
    }

    /// The marker of a creation that has not finished: the content `workspace.json` will have.
    pub(crate) fn creating_file(&self) -> PathBuf {
        self.root.join(CREATING_FILE)
    }

    /// Beside the creation marker while a restore fills the folder: `attachments/` then holds
    /// copies of the backup's files, which clearing an unfinished creation removes with the rest.
    pub(crate) fn restoring_file(&self) -> PathBuf {
        self.root.join(RESTORING_FILE)
    }

    /// The temporary file [`write_atomic`] writes the creation marker to first.
    pub(crate) fn creating_temp(&self) -> PathBuf {
        let mut temp = self.creating_file().into_os_string();
        temp.push(TEMP_SUFFIX);
        PathBuf::from(temp)
    }

    pub(crate) fn workspace_lock(&self) -> PathBuf {
        self.root.join(WORKSPACE_LOCK)
    }

    /// Whether `name`, a file directly in the workspace folder, is one a creation writes before
    /// its marker: the lock it takes first and the temporary file the marker is written to.
    pub(crate) fn is_written_before_marker(name: &str) -> bool {
        name == WORKSPACE_LOCK || name == format!("{CREATING_FILE}{TEMP_SUFFIX}")
    }

    /// Where the backups Keel writes of `workspace` on its own go:
    /// `<data folder>/backups/<workspace id>`. A workspace folder lies in the data folder's
    /// `workspaces/`; for one that lies elsewhere, the folder it is in stands for the data
    /// folder. Either way the backups are outside the workspace folder.
    pub(crate) fn backups_dir(&self, workspace: WorkspaceId) -> Result<PathBuf> {
        let root = std::path::absolute(&self.root).map_err(|err| io_err(&self.root, &err))?;
        let parent = root.parent().ok_or_else(|| StoreError::Io {
            path: root.display().to_string(),
            message: "it lies in no folder a backup could be written to".to_owned(),
        })?;
        let data = match parent.parent() {
            Some(above)
                if parent
                    .file_name()
                    .is_some_and(|name| name == WORKSPACES_DIR) =>
            {
                above
            }
            _ => parent,
        };
        Ok(data.join(BACKUPS_DIR).join(workspace.to_string()))
    }

    pub(crate) fn attachments_dir(&self) -> PathBuf {
        self.root.join("attachments")
    }

    pub(crate) fn doc_dir(&self) -> PathBuf {
        self.root.join("doc")
    }

    pub(crate) fn updates_dir(&self) -> PathBuf {
        self.doc_dir().join("updates")
    }

    pub(crate) fn peer_dir(&self, peer: PeerId) -> PathBuf {
        self.updates_dir().join(peer.to_string())
    }

    pub(crate) fn peer_lock(&self, peer: PeerId) -> PathBuf {
        self.peer_dir(peer).join("peer.lock")
    }

    pub(crate) fn peer_owner(&self, peer: PeerId) -> PathBuf {
        self.peer_dir(peer).join("owner")
    }

    /// The lock the holder of a slot keeps to show that it writes schema version `version`.
    pub(crate) fn peer_writes(&self, peer: PeerId, version: u32) -> PathBuf {
        self.peer_dir(peer)
            .join(format!("{WRITES_PREFIX}{version}{WRITES_SUFFIX}"))
    }

    /// The schema versions the slot of `peer` has a lock file for, held or left behind.
    pub(crate) fn peer_written_versions(&self, peer: PeerId) -> Result<Vec<u64>> {
        numbered(&self.peer_dir(peer), WRITES_PREFIX, WRITES_SUFFIX)
    }

    pub(crate) fn peer_retired(&self, peer: PeerId) -> PathBuf {
        self.peer_dir(peer).join("retired")
    }

    pub(crate) fn segment(&self, peer: PeerId, number: u64) -> PathBuf {
        self.peer_dir(peer)
            .join(format!("{number}{SEGMENT_SUFFIX}"))
    }

    pub(crate) fn snapshot(&self, number: u64) -> PathBuf {
        self.doc_dir()
            .join(format!("{SNAPSHOT_PREFIX}{number}{SNAPSHOT_SUFFIX}"))
    }

    /// Every peer that has a directory under `doc/updates`, in ascending order.
    pub(crate) fn peers(&self) -> Result<Vec<PeerId>> {
        let mut found: Vec<u64> = names(&self.updates_dir(), true)?
            .iter()
            .filter_map(|name| canonical_u64(name))
            .collect();
        found.sort_unstable();
        Ok(found.into_iter().map(PeerId::new).collect())
    }

    /// The segment numbers of one peer, in ascending order.
    pub(crate) fn segments(&self, peer: PeerId) -> Result<Vec<u64>> {
        numbered(&self.peer_dir(peer), "", SEGMENT_SUFFIX)
    }

    /// The snapshot numbers in the folder, in ascending order.
    pub(crate) fn snapshots(&self) -> Result<Vec<u64>> {
        numbered(&self.doc_dir(), SNAPSHOT_PREFIX, SNAPSHOT_SUFFIX)
    }

    /// Removes the temporary files an interrupted write left in `doc/`, and returns how many.
    /// Only the exclusive writer of a file creates its temporary, so one found here belongs to
    /// a write that did not finish.
    pub(crate) fn remove_temp_files(&self) -> Result<usize> {
        let mut removed = 0;
        for name in names(&self.doc_dir(), false)? {
            if name.ends_with(TEMP_SUFFIX) {
                let path = self.doc_dir().join(&name);
                fs::remove_file(&path).map_err(|err| io_err(&path, &err))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// The bytes of `workspace.json` and what they say, for a caller that copies the file.
pub(crate) fn read_workspace_bytes(layout: &Layout) -> Result<(Vec<u8>, WorkspaceFile)> {
    read_file_at(layout, &layout.workspace_file())
}

/// Reads and checks `workspace.json`, writing nothing. The format version is checked before
/// the rest of the file is read, so a newer Keel's file is refused as such even if its other
/// fields look different.
pub(crate) fn read_workspace_file(layout: &Layout) -> Result<WorkspaceFile> {
    Ok(read_workspace_bytes(layout)?.1)
}

/// Reads and checks the marker of an unfinished creation like `workspace.json`; `None` when
/// there is no marker.
pub(crate) fn read_creating_file(layout: &Layout) -> Result<Option<WorkspaceFile>> {
    match read_file_at(layout, &layout.creating_file()) {
        Ok((_, file)) => Ok(Some(file)),
        Err(StoreError::NotAWorkspace(_)) => Ok(None),
        Err(err) => Err(err),
    }
}

fn read_file_at(layout: &Layout, path: &Path) -> Result<(Vec<u8>, WorkspaceFile)> {
    let shown = path.display().to_string();
    let bytes = match read_bounded(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(StoreError::NotAWorkspace(
                layout.root().display().to_string(),
            ));
        }
        Err(err) => return Err(io_err(path, &err)),
    };
    let file = parse_workspace_file(&bytes, &shown)?;
    Ok((bytes, file))
}

/// What the bytes of a `workspace.json`, shown as `shown` in an error, say.
pub(crate) fn parse_workspace_file(bytes: &[u8], shown: &str) -> Result<WorkspaceFile> {
    let bad = |reason: String| StoreError::BadWorkspaceFile {
        path: shown.to_owned(),
        reason,
    };
    if bytes.len() as u64 > MAX_WORKSPACE_FILE_BYTES {
        return Err(bad(format!("larger than {MAX_WORKSPACE_FILE_BYTES} bytes")));
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|err| bad(err.to_string()))?;
    let version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| bad("no format_version".to_owned()))?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    if version > FORMAT_VERSION {
        return Err(StoreError::NewerFormat {
            found: version,
            supported: FORMAT_VERSION,
        });
    }
    let file: WorkspaceFile = serde_json::from_value(value).map_err(|err| bad(err.to_string()))?;
    if file.format_version == 0 {
        return Err(bad("format_version 0".to_owned()));
    }
    Ok(file)
}

/// The file's first `MAX_WORKSPACE_FILE_BYTES + 1` bytes: more than the limit means too big.
fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_WORKSPACE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn io_err(path: &Path, err: &io::Error) -> StoreError {
    StoreError::Io {
        path: path.display().to_string(),
        message: err.to_string(),
    }
}

/// The names in `dir` (only directories when `dirs_only`); a missing `dir` has none.
fn names(dir: &Path, dirs_only: bool) -> Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(io_err(dir, &err)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| io_err(dir, &err))?;
        let is_dir = entry.file_type().map_err(|err| io_err(dir, &err))?.is_dir();
        if is_dir == dirs_only
            && let Ok(name) = entry.file_name().into_string()
        {
            found.push(name);
        }
    }
    Ok(found)
}

fn numbered(dir: &Path, prefix: &str, suffix: &str) -> Result<Vec<u64>> {
    let mut found: Vec<u64> = names(dir, false)?
        .iter()
        .filter_map(|name| canonical_u64(name.strip_prefix(prefix)?.strip_suffix(suffix)?))
        .collect();
    found.sort_unstable();
    Ok(found)
}

/// The number in `text`, only when `text` is its canonical decimal spelling.
fn canonical_u64(text: &str) -> Option<u64> {
    let value: u64 = text.parse().ok()?;
    (value.to_string() == text).then_some(value)
}

/// Writes `bytes` to `path` so that a reader sees the old file or the whole new one: to a
/// temporary file next to it, flushed, then renamed over it.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(TEMP_SUFFIX);
    let temp = PathBuf::from(temp);
    let written = (|| -> io::Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if let Err(err) = written {
        // The temporary is this call's own; the write error is what the caller needs.
        let _ = fs::remove_file(&temp);
        return Err(io_err(path, &err));
    }
    path.parent().map_or(Ok(()), sync_dir)
}

/// Flushes the file at `path` through a handle opened for writing, without changing it.
pub(crate) fn flush_file(path: &Path) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|err| io_err(path, &err))
}

/// Makes the directory entries of `dir` (a new or renamed file) durable. Unix syncs the
/// directory. Windows has no call to flush a directory through the standard library; there the
/// file system journals the rename and creation itself, and nothing here depends on their
/// order relative to later file writes except that a snapshot's own contents are flushed
/// before it is renamed. The one rename that is acknowledged with nothing after it, the one
/// that finishes a creation, is made durable by flushing the renamed file (see `create`).
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> Result<()> {
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|err| io_err(dir, &err))
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn sync_dir(_dir: &Path) -> Result<()> {
    Ok(())
}

/// The most names [`ScratchDir`] tries for one directory.
#[cfg(test)]
const SCRATCH_ATTEMPTS: u32 = 100;

/// A temporary directory for the unit tests, removed when it drops, also on a failed assertion.
#[cfg(test)]
pub(crate) struct ScratchDir(PathBuf);

#[cfg(test)]
impl ScratchDir {
    /// The directory is made new: a name that is taken, such as one a crashed run left, is never
    /// reused, and the next suffix is tried instead.
    pub(crate) fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};

        static NEXT: AtomicU32 = AtomicU32::new(0);
        let parent = std::env::temp_dir();
        Self(make_new_dir(&parent, |_| {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            format!(
                "keel-{tag}-{}-{}-{nanos}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )
        }))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for ScratchDir {
    fn drop(&mut self) {
        // Made by `new`, named for this test and process.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Makes a directory in `parent` under the first of up to [`SCRATCH_ATTEMPTS`] names from
/// `name_for` (given the attempt number) that is not taken, with `create_dir`, which fails on
/// an existing entry. What is already there is never entered or reused.
#[cfg(test)]
fn make_new_dir(parent: &Path, mut name_for: impl FnMut(u32) -> String) -> PathBuf {
    for attempt in 0..SCRATCH_ATTEMPTS {
        let path = parent.join(name_for(attempt));
        match fs::create_dir(&path) {
            Ok(()) => return path,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => panic!("cannot make {}: {err}", path.display()),
        }
    }
    panic!(
        "no unused name for a scratch directory in {}",
        parent.display()
    );
}

#[cfg(test)]
mod tests {
    use keel_domain::{IdSourceExt, SeededIdSource};

    use super::*;

    /// A valid file of `len` bytes: the content of a real one, padded with trailing whitespace.
    fn file_of(len: usize) -> Vec<u8> {
        let file = WorkspaceFile {
            format_version: FORMAT_VERSION,
            workspace_id: SeededIdSource::new(3).next_id(),
            created_at: Timestamp::from_millis(1),
        };
        let mut bytes = serde_json::to_vec_pretty(&file).unwrap();
        assert!(bytes.len() < len);
        bytes.resize(len, b' ');
        bytes
    }

    #[test]
    fn a_scratch_directory_is_never_one_that_was_there_before() {
        let scratch = ScratchDir::new("scratch-fresh");
        let stale = scratch.path().join("stale");
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join("workspace.json"), b"left by a crashed run").unwrap();

        let made = make_new_dir(scratch.path(), |attempt| {
            if attempt < 2 { "stale" } else { "fresh" }.to_owned()
        });

        assert_eq!(made, scratch.path().join("fresh"));
        assert_eq!(fs::read_dir(&made).unwrap().count(), 0);
        assert_eq!(
            fs::read(stale.join("workspace.json")).unwrap(),
            b"left by a crashed run"
        );
    }

    #[test]
    #[should_panic(expected = "no unused name")]
    fn a_scratch_directory_name_that_stays_taken_is_given_up_on() {
        let scratch = ScratchDir::new("scratch-taken");
        fs::create_dir(scratch.path().join("taken")).unwrap();
        make_new_dir(scratch.path(), |_| "taken".to_owned());
    }

    #[test]
    fn the_backups_of_a_workspace_folder_are_in_its_data_folder() {
        let workspace: WorkspaceId = SeededIdSource::new(3).next_id();
        let data = std::env::temp_dir().join("data");
        let backups = |root: &Path| Layout::new(root).backups_dir(workspace).unwrap();
        let expected = data.join("backups").join(workspace.to_string());

        assert_eq!(backups(&data.join("workspaces").join("Home")), expected);
        // A folder that is not in a `workspaces` folder: the folder it is in.
        assert_eq!(backups(&data.join("Home")), expected);
        // A relative path is read from the current directory, not taken as having no parent.
        assert_eq!(
            backups(Path::new("Home")),
            std::env::current_dir()
                .unwrap()
                .join("backups")
                .join(workspace.to_string())
        );
    }

    #[test]
    fn workspace_json_and_the_marker_are_read_up_to_the_limit_and_refused_past_it() {
        let scratch = ScratchDir::new("file-limit");
        let layout = Layout::new(scratch.path());
        let limit = usize::try_from(MAX_WORKSPACE_FILE_BYTES).unwrap();
        for (path, read) in [
            (
                layout.workspace_file(),
                (|layout: &Layout| read_workspace_file(layout).map(Some))
                    as fn(&Layout) -> Result<Option<WorkspaceFile>>,
            ),
            (layout.creating_file(), read_creating_file),
        ] {
            fs::write(&path, file_of(limit)).unwrap();
            let read_back = read(&layout).unwrap().expect("a file at the limit is read");
            assert_eq!(read_back.format_version, FORMAT_VERSION);

            // The same valid content, one byte longer: only the size differs.
            fs::write(&path, file_of(limit + 1)).unwrap();
            match read(&layout) {
                Err(StoreError::BadWorkspaceFile { reason, .. }) => {
                    assert_eq!(reason, format!("larger than {limit} bytes"));
                }
                other => panic!("{}: {other:?}", path.display()),
            }
            fs::remove_file(&path).unwrap();
        }
    }
}

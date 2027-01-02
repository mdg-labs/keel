//! Looking at a workspace folder without opening it: which workspace it holds, what it is
//! called and whether this Keel could only read it. For a client that lists the workspaces of a
//! data folder before it opens one.
//!
//! [`peek_workspace`] reads what [`Store::open`](super::Store::open) reads (`workspace.json`,
//! the newest snapshot that loads, every record of every log) and builds the document in
//! memory, and it decides "read-only" with two rules of `open`: the load passes over a newer
//! snapshot that is damaged or of another workspace, or the document's schema version is above the
//! newest this build migrates to. It does not look for an
//! older build that would hold an older document back from being migrated, which makes `open`
//! read-only too. What it does not do is everything `open` does
//! besides reading:
//!
//! * It takes no lock. `workspace.lock`, `peer.lock` and the other files that a lock or a slot
//!   is made of are not opened, so a peek never makes a process that has the workspace open
//!   or compacts it wait or fail, and never waits for one.
//! * It takes no peer slot and creates, renames, truncates and removes nothing: no migration,
//!   no repair, no compaction, no index, no temporary file, no folder. The only calls that
//!   touch the file system are `symlink_metadata`, `read_dir` and reads of files (`workspace.json`
//!   and the creation marker up to 64 KiB and one byte more, every other file whole), which std opens for reading with
//!   every sharing mode, so a writer's append, rename or delete of
//!   the same file is not refused while a peek has it.
//! * It follows no link. A folder, `workspace.json` or anything in `doc/` that is a symbolic
//!   link or a junction makes the peek refuse the workspace rather than read through it. The
//!   check lists the folders before they are read, so it is a check and not a guarantee against
//!   a link that is made in between.
//!
//! # While another process writes
//!
//! A log that is being appended to is read up to its last whole record: the half-written tail
//! is not read, the same as `open` reads it (see the module docs of `persist`), so the name is
//! the one the document had at some moment. A compaction writes the next snapshot before it
//! removes the segments that snapshot holds, and the older snapshots after that, so a peek
//! that reads a snapshot and then a log that has been removed in between would show a document
//! without what the removed records held. To rule that out the folder's snapshots are listed
//! before the read and again after it, and a read during which a newer snapshot appeared is
//! made again, as is one that fails with an I/O error (a file removed between the listing and
//! the read). After a few attempts that all fail the workspace is reported with a `problem`,
//! and never with a name from a read that a compaction overtook.

use std::fs;
use std::io;
use std::path::Path;

use keel_domain::WorkspaceId;

use super::layout::{Layout, io_err, read_creating_file, read_workspace_file};
use super::{Fallback, load_logs, snapshot};
use crate::entities::read_workspace_row;
use crate::error::StoreError;
use crate::migrate::Registry;

/// How often a read that a writer got in the way of is made again.
const ATTEMPTS: usize = 4;

/// The longest text of a [`WorkspacePeek::problem`] taken from a message of the file system, the
/// CRDT library or a file's parser, in characters.
const MAX_REASON_CHARS: usize = 160;

/// What a folder holds, as far as a read that writes nothing could tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePeek {
    /// The workspace the folder holds, from `workspace.json`; `None` when that file could not
    /// be read.
    pub id: Option<WorkspaceId>,
    /// The workspace's name; `None` when the workspace could not be read, or when its document
    /// has no workspace row yet.
    pub name: Option<String>,
    /// Whether it would be opened read-only: the document is newer than this Keel understands,
    /// or `damaged_snapshot` has a reason.
    pub read_only: bool,
    /// What an open would tell ([`Store::damaged_snapshot_notice`](super::Store::damaged_snapshot_notice))
    /// when it would pass over a newer snapshot that is damaged or of another workspace.
    pub damaged_snapshot: Option<String>,
    /// Why the folder could not be read as a workspace, in words for a person; it names paths
    /// only relative to the folder.
    pub problem: Option<String>,
}

impl WorkspacePeek {
    fn failed(id: Option<WorkspaceId>, problem: String) -> Self {
        Self {
            id,
            name: None,
            read_only: false,
            damaged_snapshot: None,
            problem: Some(problem),
        }
    }
}

/// Looks at the workspace folder `dir` without opening it, as the module docs describe.
///
/// `None` when the folder is positively not a workspace: it has no `workspace.json` and either
/// carries the marker of an unfinished creation (`workspace.creating`, a regular file that
/// reads as a marker of a format this Keel understands) or holds nothing but what a creation
/// writes before that marker (nothing at all, `workspace.lock`, the marker's temporary file). Whatever else is wrong with the folder is a `problem` of the returned
/// peek, so that one folder that cannot be read never hides the others.
#[must_use]
pub fn peek_workspace(dir: &Path) -> Option<WorkspacePeek> {
    let layout = Layout::new(dir);
    if let Err(problem) = refuse_link(dir, "the folder") {
        return Some(WorkspacePeek::failed(None, problem));
    }
    if let Err(problem) = refuse_link(&layout.workspace_file(), "workspace.json") {
        return Some(WorkspacePeek::failed(None, problem));
    }
    let id = match read_workspace_file(&layout) {
        Ok(file) => file.workspace_id,
        Err(StoreError::NotAWorkspace(_)) => return not_yet_a_workspace(&layout),
        Err(err) => return Some(WorkspacePeek::failed(None, describe(dir, &err))),
    };
    let mut problem = String::new();
    for _ in 0..ATTEMPTS {
        match read_document(&layout, id) {
            Ok(Some(seen)) => return Some(seen),
            Ok(None) => {
                problem = String::from("the workspace was being compacted while it was read");
            }
            Err(err) => {
                problem = describe(dir, &err);
                if !matches!(err, StoreError::Io { .. }) {
                    break;
                }
            }
        }
    }
    Some(WorkspacePeek::failed(Some(id), problem))
}

/// The folder has no `workspace.json`: `None` when that is all an unfinished creation leaves
/// (a marker that reads as one, or nothing but what a creation writes before its marker),
/// otherwise the folder holds something that is not recognised, or a marker that is not valid,
/// and is reported.
fn not_yet_a_workspace(layout: &Layout) -> Option<WorkspacePeek> {
    let failed = |problem: String| Some(WorkspacePeek::failed(None, problem));
    match fs::symlink_metadata(layout.creating_file()) {
        Ok(meta) if !meta.file_type().is_file() => {
            return failed("workspace.creating is not a regular file".to_owned());
        }
        Ok(_) => match read_creating_file(layout) {
            Ok(Some(_)) => return None,
            // Removed between the two calls: the folder is looked at as one without a marker.
            Ok(None) => {}
            Err(err) => return failed(describe(layout.root(), &err)),
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            return failed(describe(
                layout.root(),
                &io_err(&layout.creating_file(), &err),
            ));
        }
    }
    let entries = match fs::read_dir(layout.root()) {
        Ok(entries) => entries,
        Err(err) => return failed(describe(layout.root(), &io_err(layout.root(), &err))),
    };
    for entry in entries {
        match entry {
            Ok(entry)
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(Layout::is_written_before_marker) => {}
            Ok(_) => {
                return failed("the folder has no workspace.json but holds other files".to_owned());
            }
            Err(err) => {
                return failed(describe(layout.root(), &io_err(layout.root(), &err)));
            }
        }
    }
    None
}

/// What the folder holds, read from one consistent state of it; `None` when a compaction
/// finished during the read.
fn read_document(
    layout: &Layout,
    workspace: WorkspaceId,
) -> Result<Option<WorkspacePeek>, StoreError> {
    refuse_links(&layout.doc_dir(), 0)?;
    let newest_before = layout.snapshots()?.last().copied();
    let mut skipped = Vec::new();
    let (base, mut doc) = snapshot::load_newest(layout, workspace, &mut skipped)?;
    let damaged_snapshot = Fallback::of(&skipped, base).map(Fallback::message);
    #[cfg(test)]
    tests::after_snapshot_loaded();
    let baseline = doc.doc.oplog_vv();
    load_logs(layout, workspace, &mut doc, None, &baseline, &mut skipped)?;
    if layout.snapshots()?.last().copied() != newest_before {
        return Ok(None);
    }
    // The rules `Store::open` decides read-only with for a passed-over snapshot and a newer
    // document.
    let read_only =
        damaged_snapshot.is_some() || doc.schema_version()? > Registry::shipped().current();
    let name = read_workspace_row(&doc)?.map(|row| row.name);
    Ok(Some(WorkspacePeek {
        id: Some(workspace),
        name,
        read_only,
        damaged_snapshot,
        problem: None,
    }))
}

/// Refuses `path` when it is a link (a symbolic link, or a junction on Windows); a missing
/// `path` is fine.
fn refuse_link(path: &Path, what: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(format!("{what} is a link; links are not followed"))
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("cannot read {what}: {}", reason(&err.to_string()))),
    }
}

/// Fails when `dir` or anything directly in it is a link, going into the folders of `doc/`
/// (`updates`, then one folder per peer) and no deeper. A missing `dir` is fine.
fn refuse_links(dir: &Path, depth: u32) -> Result<(), StoreError> {
    let linked = |path: &Path| StoreError::Io {
        path: path.display().to_string(),
        message: "a link; links are not followed".to_owned(),
    };
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(linked(dir)),
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(io_err(dir, &err)),
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(io_err(dir, &err)),
    };
    for entry in entries {
        let entry = entry.map_err(|err| io_err(dir, &err))?;
        let kind = entry.file_type().map_err(|err| io_err(dir, &err))?;
        if kind.is_symlink() {
            return Err(linked(&entry.path()));
        }
        if kind.is_dir() && depth < 2 {
            refuse_links(&entry.path(), depth + 1)?;
        }
    }
    Ok(())
}

/// What went wrong, in words for a person. Paths are relative to the workspace folder `dir`, and
/// texts that come from a file's content or the file system are cut short.
fn describe(dir: &Path, err: &StoreError) -> String {
    match err {
        StoreError::Io { path, message } => {
            let shown = Path::new(path)
                .strip_prefix(dir)
                .ok()
                .filter(|relative| !relative.as_os_str().is_empty())
                .map_or_else(
                    || "the workspace folder".to_owned(),
                    |p| p.display().to_string(),
                );
            format!("{shown}: {}", reason(message))
        }
        StoreError::BadWorkspaceFile { path, reason: why } => {
            let file = Path::new(path)
                .file_name()
                .map_or_else(|| "workspace.json".into(), |name| name.to_string_lossy());
            format!("{file} is not valid: {}", reason(why))
        }
        StoreError::NewerFormat { found, supported } => format!(
            "written by a newer Keel (folder format {found}; this Keel reads up to {supported})"
        ),
        StoreError::NoSnapshot(_) => "no snapshot of the document loads".to_owned(),
        StoreError::Malformed { .. } | StoreError::InvalidBlob(_) | StoreError::Crdt(_) => {
            format!("the document cannot be read: {}", reason(&err.to_string()))
        }
        _ => "the workspace cannot be read".to_owned(),
    }
}

/// `text` cut to [`MAX_REASON_CHARS`] characters, on one line.
fn reason(text: &str) -> String {
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut shown: String = one_line.chars().take(MAX_REASON_CHARS).collect();
    if one_line.chars().count() > MAX_REASON_CHARS {
        shown.push('…');
    }
    shown
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use keel_domain::{
        Audit, AuthorContext, Client, CommitMeta, FixedClock, IdSourceExt, PersonId,
        SeededIdSource, Timestamp, Workspace,
    };

    use super::super::layout::{FORMAT_VERSION, ScratchDir, WorkspaceFile};
    use super::super::{PeerPolicy, Store};
    use super::*;

    thread_local! {
        static HOOK: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// Runs the hook a test set, once: what a writer does after a peek loaded the snapshot and
    /// before it reads the logs.
    pub(super) fn after_snapshot_loaded() {
        if let Some(hook) = HOOK.with(|hook| hook.borrow_mut().take()) {
            hook();
        }
    }

    fn marker_of(format_version: u32) -> Vec<u8> {
        let file = WorkspaceFile {
            format_version,
            workspace_id: SeededIdSource::new(3).next_id(),
            created_at: Timestamp::from_millis(1),
        };
        serde_json::to_vec_pretty(&file).unwrap()
    }

    fn peeked_with_marker(tag: &str, marker: &[u8]) -> Option<WorkspacePeek> {
        let scratch = ScratchDir::new(tag);
        fs::write(scratch.path().join("workspace.creating"), marker).unwrap();
        peek_workspace(scratch.path())
    }

    #[test]
    fn a_valid_creation_marker_hides_the_folder_as_an_unfinished_creation() {
        assert_eq!(
            peeked_with_marker("peek-marker-valid", &marker_of(FORMAT_VERSION)),
            None
        );
    }

    #[test]
    fn a_marker_that_is_not_valid_is_a_problem_of_the_folder() {
        for (tag, marker, expected) in [
            (
                "peek-marker-garbage",
                b"not json".to_vec(),
                "workspace.creating is not valid: ",
            ),
            (
                "peek-marker-empty",
                Vec::new(),
                "workspace.creating is not valid: ",
            ),
            (
                "peek-marker-newer",
                marker_of(FORMAT_VERSION + 1),
                "written by a newer Keel",
            ),
        ] {
            let peeked = peeked_with_marker(tag, &marker).expect("a problem is reported");
            let problem = peeked.problem.unwrap_or_default();
            assert!(problem.starts_with(expected), "{tag}: {problem}");
            assert_eq!((peeked.id, peeked.name), (None, None));
        }
    }

    #[test]
    fn a_marker_that_is_not_a_file_is_a_problem_of_the_folder() {
        let scratch = ScratchDir::new("peek-marker-dir");
        fs::create_dir(scratch.path().join("workspace.creating")).unwrap();
        let peeked = peek_workspace(scratch.path()).expect("a problem is reported");
        assert_eq!(
            peeked.problem.as_deref(),
            Some("workspace.creating is not a regular file")
        );
    }

    #[test]
    fn a_compaction_between_the_snapshot_and_the_logs_is_read_again() {
        let scratch = ScratchDir::new("peek-compaction");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(5);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        let id: WorkspaceId = ids.next_id();
        Store::create(&dir, id, &ids, &clock).unwrap();
        let by: PersonId = ids.next_id();
        let author = AuthorContext::new(by, Client::Cli);
        let policy = PeerPolicy::new(author);
        // The name is in a log record, not in the first snapshot.
        let (mut store, _) = Store::open(&dir, &policy).unwrap();
        let meta = CommitMeta::new(
            ids.next_id(),
            author,
            "rename_workspace",
            Timestamp::from_millis(1_760_000_000_001),
        );
        let row = Workspace {
            id,
            name: "Named in the log".to_owned(),
            schema_version: crate::CURRENT_SCHEMA_VERSION,
            audit: Audit::created(Timestamp::from_millis(1_760_000_000_001), by),
        };
        store.command(&meta, |doc| doc.put_workspace(&row)).unwrap();
        drop(store);

        // Another process compacts after the peek has loaded snapshot 1 and before it reads the
        // logs, which the compaction removes: what the peek read so far has no name.
        let (compacting, policy_for_hook) = (dir.clone(), policy.clone());
        HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let (mut store, _) = Store::open(&compacting, &policy_for_hook).unwrap();
                store.compact().unwrap();
            }));
        });

        let peeked = peek_workspace(&dir).unwrap();

        assert_eq!(peeked.problem, None);
        assert_eq!(peeked.name.as_deref(), Some("Named in the log"));
        assert_eq!(peeked.id, Some(id));
        assert!(!peeked.read_only);
        assert!(
            HOOK.with(|hook| hook.borrow().is_none()),
            "the compaction did not run"
        );
        assert_eq!(Layout::new(&dir).snapshots().unwrap().last(), Some(&2));
    }
    #[test]
    fn a_version_only_the_set_holds_makes_the_workspace_read_only() {
        let scratch = ScratchDir::new("peek-set");
        let dir = scratch.path().to_path_buf();
        let ids = SeededIdSource::new(6);
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, ids.next_id(), &ids, &clock).unwrap();
        let author = AuthorContext::new(ids.next_id(), Client::Cli);
        let policy = PeerPolicy::new(author);
        let (mut store, _) = Store::open(&dir, &policy).unwrap();
        assert!(!peek_workspace(&dir).unwrap().read_only);

        // The register stays where it is, as after a merge that a later register write won.
        let meta = CommitMeta::new(
            ids.next_id(),
            author,
            "record_a_newer_version",
            Timestamp::from_millis(1_760_000_000_001),
        );
        store
            .command(&meta, |doc| {
                doc.record_schema_version(crate::CURRENT_SCHEMA_VERSION + 1)
            })
            .unwrap();
        assert_eq!(
            store.doc().schema_register().unwrap(),
            crate::CURRENT_SCHEMA_VERSION
        );
        drop(store);

        assert!(peek_workspace(&dir).unwrap().read_only);
        let (store, report) = Store::open(&dir, &policy).unwrap();
        assert!(report.read_only && store.is_read_only());
    }
}

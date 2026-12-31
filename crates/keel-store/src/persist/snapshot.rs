//! Snapshot files: `doc/snapshot-<n>.bin`, the whole document as Loro exports it.
//!
//! A snapshot is written to a temporary file, flushed and renamed, so a file named
//! `snapshot-<n>.bin` is whole or absent. The newest one that loads and belongs to the folder's
//! workspace is the base of a load. One that cannot be read at all (an I/O error) fails the
//! load instead of being passed over: a compaction deletes the segments a snapshot holds before
//! it deletes the older snapshots, so falling back to an older one could open the workspace
//! without acknowledged changes. An older snapshot is deleted only after the next one has been
//! read back, and never a newer one than the snapshot the store loaded from unless the new
//! snapshot was built with its changes imported (a compaction takes in every valid snapshot
//! another process wrote since, and fails if a newer one cannot be read, is damaged or belongs to
//! another workspace).

use std::fs;

use keel_domain::WorkspaceId;

use super::layout::{Layout, io_err, write_atomic};
use super::{SkipKind, Skipped, Source};
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

pub(crate) fn write(layout: &Layout, number: u64, bytes: &[u8]) -> Result<()> {
    write_atomic(&layout.snapshot(number), bytes)
}

/// The snapshot `number`, loaded and checked against `workspace`. Never merged into another
/// document: it is built standalone, so one that belongs elsewhere is only refused.
pub(crate) fn load(
    layout: &Layout,
    number: u64,
    workspace: WorkspaceId,
) -> std::result::Result<WorkspaceDoc, (SkipKind, String)> {
    let path = layout.snapshot(number);
    let bytes = fs::read(&path).map_err(|err| (SkipKind::Unreadable, err.to_string()))?;
    let doc =
        WorkspaceDoc::from_snapshot(&bytes).map_err(|err| (SkipKind::Damaged, err.to_string()))?;
    let found = doc
        .workspace_id()
        .map_err(|err| (SkipKind::Damaged, err.to_string()))?;
    if found == workspace {
        Ok(doc)
    } else {
        Err((
            SkipKind::WrongWorkspace,
            format!("the snapshot belongs to workspace {found}"),
        ))
    }
}

/// The newest snapshot that loads, with its number. The ones that are damaged or belong to
/// another workspace are named in `skipped`; one that cannot be read is an error. With none
/// left to load the workspace is not opened: starting from an empty document would turn the
/// loss into silent data loss.
pub(crate) fn load_newest(
    layout: &Layout,
    workspace: WorkspaceId,
    skipped: &mut Vec<Skipped>,
) -> Result<(u64, WorkspaceDoc)> {
    for number in layout.snapshots()?.into_iter().rev() {
        match load(layout, number, workspace) {
            Ok(doc) => return Ok((number, doc)),
            Err((SkipKind::Unreadable, message)) => {
                return Err(StoreError::Io {
                    path: layout.snapshot(number).display().to_string(),
                    message,
                });
            }
            Err((kind, detail)) => skipped.push(Skipped {
                source: Source::Snapshot { number },
                kind,
                detail,
            }),
        }
    }
    Err(StoreError::NoSnapshot(
        layout.doc_dir().display().to_string(),
    ))
}

/// What [`load_newer`] does with a newer snapshot that does not load as this workspace's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unloadable {
    /// Leaves one of another workspace out and fails on any other: the caller writes no
    /// snapshot that would lie above it.
    PassOverForeign,
    /// Fails on every one.
    Refuse,
    /// Leaves every one out: the caller saves a document the folder no longer gives back.
    PassOver,
}

/// The snapshots numbered above `base` that load and belong to `workspace`, each with its
/// number: what another process wrote since the document was based on `base`. One that cannot
/// be read or is damaged is an error, because another process's compaction wrote it and deleted
/// the segments it holds, so it may hold changes the caller must not write a newer snapshot
/// without, and a newer snapshot would shadow it at every later load. One of another workspace
/// may lie where such a snapshot was. `unloadable` says which of the two are errors; one that is
/// passed over stays on disk and, unlike in a load, is not reported.
pub(crate) fn load_newer(
    layout: &Layout,
    workspace: WorkspaceId,
    base: u64,
    unloadable: Unloadable,
) -> Result<Vec<(u64, WorkspaceDoc)>> {
    let mut found = Vec::new();
    for number in layout.snapshots()? {
        if number <= base {
            continue;
        }
        match load(layout, number, workspace) {
            Ok(doc) => found.push((number, doc)),
            Err((SkipKind::WrongWorkspace, _)) if unloadable == Unloadable::PassOverForeign => {}
            Err(_) if unloadable == Unloadable::PassOver => {}
            Err((kind, message)) => {
                let message = match kind {
                    SkipKind::Damaged => format!("a newer snapshot is damaged: {message}"),
                    SkipKind::WrongWorkspace => {
                        format!("a newer snapshot is of another workspace: {message}")
                    }
                    _ => message,
                };
                return Err(StoreError::Io {
                    path: layout.snapshot(number).display().to_string(),
                    message,
                });
            }
        }
    }
    Ok(found)
}

/// Deletes every snapshot older than `newest` that is not newer than `loaded`, the snapshot
/// the store loaded from, or is one of `merged`, and returns how many. Any other snapshot above
/// `loaded` was skipped by the load: it may hold changes the store does not.
pub(crate) fn remove_older(
    layout: &Layout,
    newest: u64,
    loaded: u64,
    merged: &[u64],
) -> Result<usize> {
    let mut removed = 0;
    for number in layout.snapshots()? {
        if number < newest && (number <= loaded || merged.contains(&number)) {
            let path = layout.snapshot(number);
            fs::remove_file(&path).map_err(|err| io_err(&path, &err))?;
            removed += 1;
        }
    }
    Ok(removed)
}

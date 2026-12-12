//! Keeping the SQLite index of a workspace current: what the core does with it after a command,
//! an import, a compaction and an open.
//!
//! # The index is derived data
//!
//! The document is the source of truth and a command is acknowledged once its commit is on
//! disk. The index is updated after that, in one SQLite transaction together with the document
//! version it then reflects, and before the subscribers are told, so a query issued on an
//! event sees the change. The core remembers the version the index holds; an update names the
//! version it starts from, and the index refuses to patch rows it does not hold that version of
//! (see `keel_index::Index::apply_changes`).
//!
//! # What an index failure does
//!
//! An index update that fails after a durable commit never fails the command (it happened, and
//! a caller that retried it would do it twice) and never leaves the index quietly stale. The
//! core tries a full rebuild at once; if that fails too, the index is *unavailable*: queries
//! are answered from the document (`Query::Items`, `Query::Search`, `Query::History` and
//! `Query::Activity` through a temporary index built from it, the others by reading it), so they
//! are right, only without the index (what the history of a change log that other clients wrote
//! cannot describe is a record of its own, see `keel_domain::history`; the derivation returns an
//! error only for a document that is corrupt locally, and what a very deeply nested structure in
//! such a log costs is stated in the history docs of `keel_store`), and the next command that
//! reaches the commit stage (also one that changes nothing), the next import (also one that
//! brings nothing new) and the next open try to bring the index current again by opening the
//! file (a damaged one is replaced) and rebuilding it, as does a compaction that took in
//! changes. A command that is refused before the commit stage, and a query, never retry.
//!
//! A crash between the commit and the index update leaves the index at the version before it.
//! The next open finds the recorded version differs from the document's and rebuilds. A
//! rebuild, not a catch-up from the entities changed since the recorded version, is what runs
//! there: the document library's diff between two versions is not part of the store's API, and
//! the recorded version need not even be an ancestor of the document's (the index of another
//! history).
//!
//! # Which workspaces have an index
//!
//! A workspace written by a newer Keel opens read-only and has no index: creating or updating
//! the file would write into a folder that open promises not to change, and its document may
//! not be readable by this client's index code. Its queries are answered from the document. A
//! workspace being created has none until the creation is finished.
//!
//! # Several processes on one workspace
//!
//! Each process builds its index from its own document, and they share the file `index.sqlite`.
//! Sharing one index file is not supported (ADR-0012 decides what replaces it): SQLite's
//! locking serialises their writes, and a query reads the version the file records and the rows
//! in one read transaction, so it uses the index only if the file, as that transaction sees it,
//! records the version of this process's document; otherwise the document answers (as above). A process
//! rebuilds the file from its own document at its next update instead of patching rows it does
//! not know the state of. A locked or busy file is an unavailable index, never a damaged one.

use std::path::Path;

use keel_domain::{
    FieldDef, FieldId, HistoryRecords, Node, NodeEntry, NodeId, Person, PersonId, ReadError,
    TreeView, Workflow, WorkflowId, Workspace, WorkspaceRead,
};
use keel_index::{Index, IndexChange, IndexSource, IndexState};
use keel_store::{ChangeId, StoreError, WorkspaceDoc};

use crate::event::ChangedEntity;

/// The document as the index reads it.
pub(crate) struct DocSource<'a>(pub &'a WorkspaceDoc);

fn unreadable(err: &StoreError) -> ReadError {
    ReadError::new(err.to_string())
}

impl WorkspaceRead for DocSource<'_> {
    fn workspace(&self) -> Result<Option<Workspace>, ReadError> {
        self.0.workspace()
    }

    fn people(&self) -> Result<Vec<Person>, ReadError> {
        self.0.people()
    }

    fn peers(&self) -> Result<Vec<keel_domain::PeerInfo>, ReadError> {
        self.0.peers()
    }

    fn workflows(&self) -> Result<Vec<Workflow>, ReadError> {
        self.0.workflows()
    }

    fn fields(&self) -> Result<Vec<FieldDef>, ReadError> {
        self.0.fields()
    }

    fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError> {
        self.0.nodes()
    }

    fn description(&self, node: NodeId) -> Result<Option<String>, ReadError> {
        self.0.description(node)
    }

    fn history(&self) -> Result<HistoryRecords<'_>, ReadError> {
        self.0.history()
    }
}

impl IndexSource for DocSource<'_> {
    fn person(&self, id: PersonId) -> Result<Option<Person>, ReadError> {
        self.0.get_person(id).map_err(|err| unreadable(&err))
    }

    fn workflow(&self, id: WorkflowId) -> Result<Option<Workflow>, ReadError> {
        self.0.get_workflow(id).map_err(|err| unreadable(&err))
    }

    fn field(&self, id: FieldId) -> Result<Option<FieldDef>, ReadError> {
        self.0.get_field(id).map_err(|err| unreadable(&err))
    }

    fn node(&self, id: NodeId) -> Result<Option<(Node, Option<NodeId>)>, ReadError> {
        Ok(self
            .0
            .get_node(id)
            .map_err(|err| unreadable(&err))?
            .map(|node| (node, self.0.parent(id))))
    }

    fn children(&self, parent: Option<NodeId>) -> Result<Vec<NodeId>, ReadError> {
        match self.0.children(parent) {
            Ok(children) => Ok(children),
            Err(StoreError::UnknownNode(_)) => Ok(Vec::new()),
            Err(err) => Err(unreadable(&err)),
        }
    }
}

/// The index entities a command's changed entities stand for.
///
/// A `Status` is reported only next to the `Workflow` that holds it, and a `FieldOption` next
/// to its `Field`, and those rewrite the statuses and options; they add nothing here. A
/// `DroppedValue` is a value cleared from an item, reported next to the `Item` the same command
/// rewrote, so it stands for that item. The workspace row and the saved views have no table in
/// the index: a view is read from the document, and only its history is materialized.
pub(crate) fn index_changes(changed: &[ChangedEntity]) -> Vec<IndexChange> {
    changed
        .iter()
        .filter_map(|entity| match entity {
            ChangedEntity::Workspace(_)
            | ChangedEntity::View(_)
            | ChangedEntity::Status(_)
            | ChangedEntity::FieldOption(_) => None,
            ChangedEntity::Person(id) => Some(IndexChange::Person(*id)),
            ChangedEntity::Workflow(id) => Some(IndexChange::Workflow(*id)),
            ChangedEntity::Field(id) => Some(IndexChange::Field(*id)),
            ChangedEntity::Project(id) | ChangedEntity::Item(id) => Some(IndexChange::Node(*id)),
            ChangedEntity::DroppedValue(dropped) => Some(IndexChange::Node(dropped.item)),
        })
        .collect()
}

enum Slot {
    /// No index: a read-only workspace, or one whose creation is not finished.
    Off,
    /// An index is wanted and is not usable; the next sync opens it again and rebuilds it.
    Unavailable,
    /// The index holds the document as of `version`.
    Current { index: Index, version: Vec<u8> },
}

/// The index of one open workspace.
pub(crate) struct IndexPipeline {
    slot: Slot,
    /// A test hook: the next update fails and leaves the index unavailable.
    fail_next_update: bool,
}

impl IndexPipeline {
    pub(crate) const fn off() -> Self {
        Self {
            slot: Slot::Off,
            fail_next_update: false,
        }
    }

    /// Turns the index on, for a workspace that is open for writing, and brings it current.
    pub(crate) fn start(&mut self, path: &Path, doc: &WorkspaceDoc) {
        self.slot = Slot::Unavailable;
        self.sync(path, doc);
    }

    pub(crate) const fn is_on(&self) -> bool {
        !matches!(self.slot, Slot::Off)
    }

    /// The index when it reflects the document, `None` when queries have to use the document.
    /// The file is asked which version it records, so an index file another process wrote to
    /// since is not answered from.
    pub(crate) fn current(&self) -> Option<&Index> {
        match &self.slot {
            Slot::Current { index, version }
                if index.doc_version().ok().flatten().as_deref() == Some(version.as_slice()) =>
            {
                Some(index)
            }
            _ => None,
        }
    }

    /// The index and the document version it was last brought to, for a read that checks the
    /// file's recorded version itself (inside the read transaction that reads the rows).
    pub(crate) fn reader(&self) -> Option<(&Index, &[u8])> {
        match &self.slot {
            Slot::Current { index, version } => Some((index, version.as_slice())),
            Slot::Off | Slot::Unavailable => None,
        }
    }

    pub(crate) fn fail_next_update(&mut self) {
        self.fail_next_update = true;
    }

    /// Updates the index after a command made the commit `change` that changed `changed`: the
    /// rows of the entities, and the history records of the commit, in one update. Never fails:
    /// an update that does not work (the history of the commit cannot be derived, say) leaves the
    /// index to be rebuilt (see the module docs).
    pub(crate) fn after_command(
        &mut self,
        path: &Path,
        doc: &WorkspaceDoc,
        changed: &[ChangedEntity],
        change: ChangeId,
    ) {
        if self.fail_next_update {
            self.fail_next_update = false;
            if self.is_on() {
                self.slot = Slot::Unavailable;
            }
            return;
        }
        let (mut index, version) = match std::mem::replace(&mut self.slot, Slot::Unavailable) {
            Slot::Off => {
                self.slot = Slot::Off;
                return;
            }
            // An index that is unavailable is tried again.
            Slot::Unavailable => {
                self.sync(path, doc);
                return;
            }
            Slot::Current { index, version } => (index, version),
        };
        let Ok(now) = doc.version().map(|now| now.to_bytes()) else {
            return;
        };
        let source = DocSource(doc);
        let Ok(history) = doc.history_of(change) else {
            self.rebuild(path, doc, Some(index));
            return;
        };
        match index.apply_changes(&source, &index_changes(changed), &history, &version, &now) {
            Ok(_) => {
                self.slot = Slot::Current {
                    index,
                    version: now,
                };
            }
            Err(_) => self.rebuild(path, doc, Some(index)),
        }
    }

    /// Makes the index reflect the document when something other than a command may have
    /// changed it (an import, a compaction, a reopen, an open): a no-op when the recorded
    /// version is the document's, a rebuild otherwise.
    pub(crate) fn sync(&mut self, path: &Path, doc: &WorkspaceDoc) {
        let held = match std::mem::replace(&mut self.slot, Slot::Unavailable) {
            Slot::Off => {
                self.slot = Slot::Off;
                return;
            }
            Slot::Unavailable => None,
            Slot::Current { index, version } => {
                match doc.version() {
                    Ok(now) if now.to_bytes() == version => {
                        self.slot = Slot::Current { index, version };
                        return;
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
                Some(index)
            }
        };
        self.rebuild(path, doc, held);
    }

    /// Rebuilds the index from the document, opening the file first when there is no handle.
    /// A file that already records the document's version is used as it is.
    fn rebuild(&mut self, path: &Path, doc: &WorkspaceDoc, held: Option<Index>) {
        self.slot = Slot::Unavailable;
        let Ok(now) = doc.version().map(|now| now.to_bytes()) else {
            return;
        };
        let mut index = match held {
            Some(index) => index,
            None => match Index::open(path, &now) {
                Ok((index, IndexState::Fresh)) => {
                    self.slot = Slot::Current {
                        index,
                        version: now,
                    };
                    return;
                }
                Ok((index, _)) => index,
                Err(_) => return,
            },
        };
        if index.rebuild_from(&DocSource(doc), &now).is_ok() {
            self.slot = Slot::Current {
                index,
                version: now,
            };
        }
    }
}

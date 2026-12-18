//! The workspace document: one Loro document holding every entity of a workspace.
//!
//! The root containers are `meta`, `people`, `peers`, `workflows`, `fields`, `views`, `dependencies` (maps) and
//! `tree` (the movable tree of nodes); ARCHITECTURE.md section 4 lists their rows. The typed
//! accessors live next to the entity they map: [`entities`](crate::entities) for people, peers,
//! workflows, field definitions, saved views and dependencies, [`tree`](crate::tree) for nodes and their place in the hierarchy,
//! [`text`](crate::text) for descriptions.
//!
//! Writes accumulate in the document until [`WorkspaceDoc::commit`] closes them as one change
//! carrying a [`CommitMeta`]. The commit is the unit a command records, and a document with
//! uncommitted writes refuses to export or import so that no change is ever recorded without its
//! metadata.
//!
//! The library has no rollback, so every writer validates and encodes everything it was given
//! before its first write; what can still fail after that is the library refusing an operation
//! on a container the document itself holds. The caller treats such a failure as fatal for the
//! document in memory and reloads it from what is stored.

use std::collections::HashMap;

use keel_domain::{
    AuthorContext, Clock, CommitMeta, IdSource, IdSourceExt, NodeId, PeerId, Workspace, WorkspaceId,
};
use loro::{
    CommitOptions, ExportMode, ID, LoroDoc, LoroMap, LoroTree, LoroValue, TreeID, TreeParentId,
    ValueOrContainer, VersionVector,
};

use crate::codec::{Reader, Result, Writer};
use crate::error::StoreError;

/// The schema version a new document is written with and the newest this client opens for
/// writing. Raising it needs a migration from the previous version in the registry and a
/// fixture of that version (see the `migrate` module).
pub const CURRENT_SCHEMA_VERSION: u32 = 5;

pub(crate) const META: &str = "meta";
/// The register in `meta` that older clients read as the schema version.
const SCHEMA_REGISTER: &str = "schema_version";
/// The set in `meta` of the schema versions the document was written at: member `"<n>"` is
/// `true` for each version `n` a creation or a migration step recorded.
const SCHEMA_VERSIONS: &str = "schema_versions";
pub(crate) const PEOPLE: &str = "people";
pub(crate) const PEERS: &str = "peers";
pub(crate) const WORKFLOWS: &str = "workflows";
pub(crate) const FIELDS: &str = "fields";
pub(crate) const VIEWS: &str = "views";
pub(crate) const DEPENDENCIES: &str = "dependencies";
pub(crate) const TREE: &str = "tree";

/// The bytes of a Loro blob before its checksummed part: 4 bytes of magic, 12 reserved bytes
/// (always zero in blobs Loro 1.20.0 writes, and covered by no checksum), a 4-byte checksum and
/// the 2-byte encoding mode.
const BLOB_MAGIC: &[u8; 4] = b"loro";
const BLOB_RESERVED: std::ops::Range<usize> = 4..16;
const BLOB_MIN_LEN: usize = 22;

/// A version of the document: which changes of which peers it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version(pub(crate) VersionVector);

impl Version {
    /// The version of a document without any change.
    #[must_use]
    pub fn empty() -> Self {
        Self(VersionVector::default())
    }

    /// The version as bytes, the same for equal versions: every peer that has made a change,
    /// in ascending order of peer ID, with the number of its changes the version holds (8 bytes
    /// of peer ID and 4 of count, big endian). Whoever stores a version to compare it with a
    /// later one compares these bytes, or turns them back with [`from_bytes`](Self::from_bytes).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut entries: Vec<(u64, i32)> = self
            .0
            .iter()
            .filter(|(_, counter)| **counter > 0)
            .map(|(peer, counter)| (*peer, *counter))
            .collect();
        entries.sort_unstable();
        let mut bytes = Vec::with_capacity(entries.len() * 12);
        for (peer, counter) in entries {
            bytes.extend_from_slice(&peer.to_be_bytes());
            bytes.extend_from_slice(&counter.to_be_bytes());
        }
        bytes
    }

    /// The version [`to_bytes`](Self::to_bytes) wrote, or `None` for bytes that are not one: a
    /// length that is not a whole number of entries, peers that are not in ascending order, or a
    /// count that is not above 0.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (entries, rest) = bytes.as_chunks::<12>();
        if !rest.is_empty() {
            return None;
        }
        let mut found: Vec<(u64, i32)> = Vec::with_capacity(entries.len());
        for entry in entries {
            let (peer, counter) = entry.split_at(8);
            let peer = u64::from_be_bytes(peer.try_into().ok()?);
            let counter = i32::from_be_bytes(counter.try_into().ok()?);
            if counter <= 0 || found.last().is_some_and(|(last, _)| *last >= peer) {
                return None;
            }
            found.push((peer, counter));
        }
        Some(Self(found.into_iter().collect()))
    }

    /// How this version relates to `other`: `Greater` when it holds every change `other` holds
    /// and more, `Less` when `other` holds every change it holds and more, `Equal` for the same
    /// changes, and `None` when each holds changes the other lacks.
    #[must_use]
    pub fn compare(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

/// What one import did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    /// Whether the document holds changes it did not hold before.
    pub changed: bool,
    /// Whether some imported changes wait for changes the document does not have yet. They
    /// apply once those arrive, in any order.
    pub pending: bool,
}

/// A change in the document, named by its last operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChangeId {
    pub peer: PeerId,
    pub counter: i32,
}

/// One workspace's CRDT document.
pub struct WorkspaceDoc {
    pub(crate) doc: LoroDoc,
    pub(crate) tree: LoroTree,
    pub(crate) by_id: HashMap<NodeId, TreeID>,
    pub(crate) by_tree: HashMap<TreeID, NodeId>,
}

impl WorkspaceDoc {
    /// A new document for workspace `workspace_id`, at [`CURRENT_SCHEMA_VERSION`].
    ///
    /// The workspace row (name, creator) is written by [`put_workspace`](Self::put_workspace).
    /// The document starts under a random peer ID; the caller sets the ID it allocated with
    /// [`set_peer_id`](Self::set_peer_id) before writing anything else. The creation is one
    /// commit by the system author.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn new(workspace_id: WorkspaceId, ids: &impl IdSource, clock: &impl Clock) -> Result<Self> {
        let mut doc = Self::wrap(LoroDoc::new());
        let meta = doc.doc.get_map(META);
        let row = Writer::new(&meta);
        row.set(SCHEMA_REGISTER, i64::from(CURRENT_SCHEMA_VERSION))?;
        row.set("workspace_id", workspace_id.to_string())?;
        record_schema_version(&meta, CURRENT_SCHEMA_VERSION)?;
        let commit = CommitMeta::new(
            ids.next_id(),
            AuthorContext::system(),
            "create_workspace",
            clock.now(),
        );
        doc.commit(&commit)?;
        Ok(doc)
    }

    /// Loads a document from a snapshot [`export_snapshot`](Self::export_snapshot) wrote.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidBlob`] when the bytes are damaged, not a snapshot, or not a Keel
    /// workspace document.
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self> {
        check_blob(bytes)?;
        let loaded = LoroDoc::from_snapshot(bytes)
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        let mut doc = Self::wrap(loaded);
        doc.rescan();
        doc.workspace_id()
            .and_then(|_| doc.schema_version())
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        Ok(doc)
    }

    fn wrap(doc: LoroDoc) -> Self {
        // Neither setting is stored in the update blobs a document is built from, so both are
        // applied whenever a document is created or loaded (ADR-0003).
        doc.set_record_timestamp(true);
        let tree = doc.get_tree(TREE);
        tree.enable_fractional_index(0);
        Self {
            doc,
            tree,
            by_id: HashMap::new(),
            by_tree: HashMap::new(),
        }
    }

    /// Sets the CRDT peer ID this document writes under. One process holds a peer ID at a time
    /// (ADR-0012); the caller allocates it.
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Crdt`] when the
    /// library does not accept the ID.
    pub fn set_peer_id(&mut self, peer: PeerId) -> Result<()> {
        self.require_committed("changing the peer ID")?;
        self.doc.set_peer_id(peer.get()).map_err(StoreError::crdt)
    }

    /// The peer ID this document writes under.
    #[must_use]
    pub fn peer_id(&self) -> PeerId {
        PeerId::new(self.doc.peer_id())
    }

    /// The workspace this document belongs to.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the row is missing or not an ID.
    pub fn workspace_id(&self) -> Result<WorkspaceId> {
        Reader::new(self.doc.get_map(META), "workspace", "meta").parse("workspace_id")
    }

    /// The schema version of the document: the highest of the version recorded in the
    /// `schema_version` register and the members of the `schema_versions` set.
    ///
    /// The register is one value the library resolves by last writer, so when two replicas
    /// migrate concurrently it can read the lower of their versions. The set is merged as a
    /// union, so its highest member never goes down, and a version read as the maximum of both
    /// never goes down when updates are imported. A document written before the set existed
    /// (schema version 3 and below) has no member, and its version is the register. A set that
    /// lacks the register's version (a merge of such a document with one that has a set) does
    /// not lower the version below the register either.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the register is missing or not a version number, or the
    /// set holds an entry that is not `true` or whose key is not a version number.
    pub fn schema_version(&self) -> Result<u32> {
        read_schema_version(&self.doc.get_map(META))
    }

    /// The value of the `schema_version` register alone, which is what a client that does not
    /// know the set reads. It is never below [`schema_version`](Self::schema_version) once a
    /// writing open, import or compaction has rewritten it; Keel itself decides by
    /// [`schema_version`](Self::schema_version).
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the register is missing or not a version number.
    pub fn schema_register(&self) -> Result<u32> {
        read_schema_register(&Reader::new(self.doc.get_map(META), "workspace", "meta"))
    }

    /// Records that the document is at schema version `version`, in the register and in the set.
    /// Only the migration runner calls it, in the commit of the step that reached it.
    pub(crate) fn set_schema_version(&mut self, version: u32) -> Result<()> {
        let meta = self.doc.get_map(META);
        Writer::new(&meta).set(SCHEMA_REGISTER, i64::from(version))?;
        record_schema_version(&meta, version)
    }

    /// Records `version` in the set only, leaving the register as it is.
    pub(crate) fn record_schema_version(&mut self, version: u32) -> Result<()> {
        record_schema_version(&self.doc.get_map(META), version)
    }

    /// Writes the register alone: the repair that brings it up to the version of the document.
    pub(crate) fn set_schema_register(&mut self, version: u32) -> Result<()> {
        let meta = self.doc.get_map(META);
        Writer::new(&meta).set(SCHEMA_REGISTER, i64::from(version))
    }

    /// Writes the workspace row: its name and creation and update fields. The ID must be the
    /// document's own and the schema version stays what it is; only a migration changes it.
    ///
    /// # Errors
    ///
    /// [`StoreError::WrongWorkspace`] for another workspace's row, [`StoreError::Crdt`] when the
    /// library refuses a write.
    pub fn put_workspace(&mut self, workspace: &Workspace) -> Result<()> {
        let own = self.workspace_id()?;
        if workspace.id != own {
            return Err(StoreError::WrongWorkspace {
                expected: own.to_string(),
                found: workspace.id.to_string(),
            });
        }
        let meta = self.doc.get_map(META);
        let row = Writer::new(&meta);
        row.set("name", workspace.name.as_str())?;
        row.audit(&workspace.audit)
    }

    /// Closes the writes since the last commit as one change carrying `meta`, and returns the
    /// change, or `None` when nothing was written (a write of values the document already holds
    /// adds no operation, so a command that only repeats them leaves no change).
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses the commit.
    pub fn commit(&mut self, meta: &CommitMeta) -> Result<Option<ChangeId>> {
        if self.doc.get_pending_txn_len() == 0 {
            return Ok(None);
        }
        let seconds = meta.ts.as_millis().div_euclid(1000);
        self.doc
            .try_commit_with(
                CommitOptions::new()
                    .commit_msg(&meta.to_message())
                    .timestamp(seconds),
            )
            .map_err(StoreError::crdt)?;
        let own = self.doc.peer_id();
        let next = self.doc.oplog_vv().get(&own).copied().unwrap_or(0);
        Ok(Some(ChangeId {
            peer: PeerId::new(own),
            counter: next - 1,
        }))
    }

    /// The metadata the commit of `change` recorded, or `None` for a change the document does
    /// not hold.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the change has no message or one that is not a
    /// [`CommitMeta`] (a change committed by something other than [`commit`](Self::commit)).
    pub fn read_commit_meta(&self, change: ChangeId) -> Result<Option<CommitMeta>> {
        let Some(found) = self
            .doc
            .get_change(ID::new(change.peer.get(), change.counter))
        else {
            return Ok(None);
        };
        let describe = format!("{}@{}", change.peer, change.counter);
        let message = found
            .message
            .as_deref()
            .ok_or_else(|| StoreError::malformed("change", &describe, "no commit message"))?;
        CommitMeta::from_message(message)
            .map(Some)
            .map_err(|err| StoreError::malformed("change", describe, err))
    }

    /// The version of the document, as of its last commit. A version read while writes are
    /// pending would already count them, and the updates exported since it after the commit
    /// would be empty, so it is refused until they are committed.
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending.
    pub fn version(&self) -> Result<Version> {
        self.require_committed("reading the version")?;
        Ok(Version(self.doc.oplog_vv()))
    }

    /// The changes made since `since`, as one blob another replica can
    /// [`import`](Self::import).
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Crdt`] when the
    /// library cannot encode the changes.
    pub fn export_updates_since(&mut self, since: &Version) -> Result<Vec<u8>> {
        self.require_committed("exporting")?;
        self.doc
            .export(ExportMode::updates(&since.0))
            .map_err(StoreError::crdt)
    }

    /// The whole document as one blob, [`from_snapshot`](Self::from_snapshot) loads it.
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Crdt`] when the
    /// library cannot encode the document.
    pub fn export_snapshot(&mut self) -> Result<Vec<u8>> {
        self.require_committed("exporting")?;
        self.doc
            .export(ExportMode::Snapshot)
            .map_err(StoreError::crdt)
    }

    /// Applies a blob another replica exported. Importing is idempotent and order-independent:
    /// the same blobs in any order, with repeats, give the same document, and changes that
    /// arrive before the changes they build on wait until those arrive.
    ///
    /// A blob that is damaged or not Keel's is refused and the document stays as it was.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidBlob`] for a damaged blob, [`StoreError::UncommittedWrites`] with
    /// writes pending.
    pub fn import(&mut self, bytes: &[u8]) -> Result<ImportReport> {
        self.require_committed("importing")?;
        check_blob(bytes)?;
        let before = self.doc.oplog_vv();
        let status = self
            .doc
            .import(bytes)
            .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
        self.rescan();
        Ok(ImportReport {
            changed: self.doc.oplog_vv() != before,
            pending: status.pending.is_some(),
        })
    }

    pub(crate) fn require_committed(&self, action: &'static str) -> Result<()> {
        if self.doc.get_pending_txn_len() == 0 {
            Ok(())
        } else {
            Err(StoreError::UncommittedWrites(action))
        }
    }

    /// Rebuilds the node ID to tree node maps from the tree. A node whose row has no readable
    /// ID is left out; reading the nodes reports it.
    pub(crate) fn rescan(&mut self) {
        self.by_id.clear();
        self.by_tree.clear();
        let mut found: Vec<(TreeID, NodeId)> = self
            .tree
            .get_nodes(false)
            .into_iter()
            .filter_map(|node| {
                let meta = self.tree.get_meta(node.id).ok()?;
                match meta.get("id")? {
                    ValueOrContainer::Value(LoroValue::String(text)) => {
                        Some((node.id, text.parse().ok()?))
                    }
                    _ => None,
                }
            })
            .collect();
        // Two nodes carrying one ID cannot come from Keel's ID sources; the one with the
        // lower tree ID answers, the same on every replica.
        found.sort_by_key(|(tree_id, _)| (tree_id.peer, tree_id.counter));
        for (tree_id, node_id) in found {
            self.by_tree.insert(tree_id, node_id);
            self.by_id.entry(node_id).or_insert(tree_id);
        }
    }

    pub(crate) fn parent_param(parent: Option<TreeID>) -> TreeParentId {
        parent.map_or(TreeParentId::Root, TreeParentId::Node)
    }
}

fn read_schema_register(row: &Reader) -> Result<u32> {
    u32::try_from(row.i64(SCHEMA_REGISTER)?)
        .map_err(|_| row.bad(SCHEMA_REGISTER, "not a version number"))
}

/// The schema version of the `meta` map `meta`: the highest of the register and the members of
/// the set (see [`WorkspaceDoc::schema_version`]).
pub(crate) fn read_schema_version(meta: &LoroMap) -> Result<u32> {
    let row = Reader::new(meta.clone(), "workspace", "meta");
    let mut highest = read_schema_register(&row)?;
    for member in row.members(SCHEMA_VERSIONS)? {
        // Only the canonical spelling of a version is a member, so one version has one key.
        let version = member
            .parse::<u32>()
            .ok()
            .filter(|version| *version > 0 && version.to_string() == member)
            .ok_or_else(|| {
                row.bad(
                    SCHEMA_VERSIONS,
                    format!("entry {member} is not a version number"),
                )
            })?;
        highest = highest.max(version);
    }
    Ok(highest)
}

/// Adds `version` to the set of `meta`. Replicas that create the set concurrently get the same
/// container (see [`Writer::child_map`]), and a member is only ever added with `true`, so the
/// sets merge as a union.
fn record_schema_version(meta: &LoroMap, version: u32) -> Result<()> {
    let set = Writer::new(meta).child_map(SCHEMA_VERSIONS)?;
    Writer::new(&set).set(&version.to_string(), true)
}

/// Refuses a blob that cannot be one Loro 1.20.0 wrote. Loro checks the magic and a checksum
/// over everything after byte 20, but reads none of bytes 4 to 16, so a flip there would be
/// accepted unnoticed; Loro writes them as zero, and so a blob with anything else there is not
/// the blob that was exported.
fn check_blob(bytes: &[u8]) -> Result<()> {
    if bytes.len() < BLOB_MIN_LEN {
        return Err(StoreError::InvalidBlob(format!(
            "{} bytes is shorter than a header",
            bytes.len()
        )));
    }
    if &bytes[..BLOB_MAGIC.len()] != BLOB_MAGIC {
        return Err(StoreError::InvalidBlob("wrong magic bytes".to_owned()));
    }
    if bytes[BLOB_RESERVED].iter().any(|byte| *byte != 0) {
        return Err(StoreError::InvalidBlob(
            "the reserved header bytes are not zero".to_owned(),
        ));
    }
    Ok(())
}

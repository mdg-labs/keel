//! History derived from the change log: what every commit did to which entity.
//!
//! # Commits and changes
//!
//! A command writes one commit. The CRDT library stores a commit as one change, or, when its
//! operations are too large for one block (about 4 KiB of encoded operations; a batch of a few
//! dozen items or a long description does it), as several *consecutive changes of one peer*.
//! The parts of one commit are told by their form: each part depends on exactly the last
//! operation of the part before it (the first one carries the commit's own dependencies), the
//! counters and the Lamport times run on without a gap, and every part has the same commit
//! message and timestamp. The commit message holds the command ID, so two commits never have
//! the same message and never look like parts of one another; the parts of a commit without
//! readable metadata are told by the same form (identical messages and timestamps, adjacent
//! counters), which is also what the library merges. `splits_a_large_commit_into_parts` pins
//! this against the library.
//!
//! The unit of history is that commit, named by its first part: [`HistoryChange`] holds the
//! peer, the counter and the Lamport time of the commit's first operation, the same on every
//! replica and after a rebuild. A replica that holds only some parts of a commit (a blob that
//! ends inside one) describes the parts it holds; the record is complete again at the rebuild
//! that follows the import of the rest: [`WorkspaceDoc::history_since`] gives no history for a
//! version inside a commit, so the index is rebuilt from the whole log then.
//!
//! # How a commit becomes records
//!
//! For a commit the library is asked for two diffs: the commit's net effect on the state its
//! first part's own causal parents describe, and the way back from the state its last part
//! left to that state. The first gives the new values, the second the old ones, so a field
//! written twice inside one commit shows its value before the commit and its value after it,
//! and an entity created and edited in one commit is one creation. Both diffs depend on the
//! commit and its ancestors only, so a record is the same on every replica whatever the order
//! commits were merged in, and the same after a rebuild or a compaction (a snapshot keeps the
//! whole change log).
//!
//! # What it costs
//!
//! The library diffs two versions in time that grows with the operations *after* them, so
//! diffing every commit on the document itself would be quadratic in the length of the log
//! (measured on a log of 100,000 changes: about 300 ms per diff near its start, under 1 ms near
//! its end). [`WorkspaceDoc::history_walk`] therefore diffs on a copy of the document that it
//! builds as it goes, importing each commit just before diffing it, in causal order: no diff
//! goes back over a commit that builds on the one it is of, only over commits made beside it.
//! The copy is held in memory for the length of the walk. [`WorkspaceDoc::history_of`] diffs on
//! the document itself and is for the newest commit, the one a command just made; for an older
//! one it costs as much as the operations after it.
//!
//! The library's diff also grows faster than the commit when containers are nested deep (a
//! commit of 10,000 nested containers took 2.6 s to diff in a release build). The walk
//! therefore does not hand a commit to the diff when the commit *acts on* a container nested
//! deeper than `MAX_PATH_DEPTH`: from the commit's own operations (which name the containers they
//! act on, and which create containers inside which) each container's depth is learned as it is
//! created. Such a commit is described by one [`HistoryEntity::Unplaced`] record and costs the
//! walk its import into the copy (about 0.18 s for 100,000 nested containers), the listing of its
//! operations and one lookup per container.
//!
//! This does not cover a commit that removes or overwrites, from a container within that depth,
//! a structure nested deeper (it deletes the key that holds a deep subtree): it acts only on the
//! shallow container, so it is diffed like any other commit, and the library's diff of it costs
//! time and memory that grow faster than linearly with the nesting, on the import and again on
//! every later rebuild, up to running out of memory. Keel never writes such a structure, and
//! [`WorkspaceDoc::check_update`], which `keel-core` calls before an import, refuses an update
//! that holds one; it is a limit for a log that holds one already. Every other commit costs the
//! library calls below, which work on the commit's own operations; the diffs and the checkout
//! also go back past the commits that the document they run on holds after it or beside it, and
//! out again. The whole derivation of one commit of each wide shape was measured to grow in
//! proportion to it (4 times the size, 4 to 5.5 times the time):
//!
//! | call | cost |
//! |---|---|
//! | `travel_change_ancestors` (once per walk) | the number of changes |
//! | `get_change` (`history_of`) | one lookup |
//! | `export` of the commit's span | the commit's size |
//! | `import` into the copy | the commit's size |
//! | `export_json_in_id_span` | the commit's size |
//! | `get_path_to_container` | the container's depth: at most `MAX_PATH_DEPTH` for a container of a commit that does not remove a deeper structure; for one that does, at most `MAX_UNPLACED_CONTAINERS` lookups of any depth are made |
//! | `diff`, twice | the commit's size and the way past the commits after it or beside it, except for a commit that removes or overwrites a structure nested deeper than `MAX_PATH_DEPTH` (see above) |
//! | `checkout` to the commit and back, at most once per commit and only for one that gives a field its first `field_states` entry, or removes an entry, while the document diffed on holds commits after it or beside it | the way past those and back, which each `diff` also goes: no more than one `diff` |
//!
//! Measured in a release build for one commit of 100,000 sibling containers (about 2.3 s for the
//! whole derivation), keys in one map (0.5 s), tree nodes (1.0 s), operations on one list
//! (0.08 s) and a text of 5 MB (0.03 s).
//!
//! [`WorkspaceDoc::history_since`] also diffs the two versions it lies between, once each way, to
//! name the entities whose merged state differs and to find the containers the commits took out of
//! the document; those diffs cost what the operations after `since` do, as the diff of a commit
//! does, and are not taken when a commit cannot be placed.
//!
//! # Placing a container
//!
//! A container is placed by its path from the document root: `people/<id>`, `views/<id>`,
//! `dependencies/<id>`, `workflows/<id>/statuses/<id>`, `tree/<node>/fields`, and so on. The
//! entity is the first row on the path, the rest of the path prefixes the field name. The `peers` map is bookkeeping the
//! first commit of a peer writes next to the command's own changes; it is the one place left out
//! of history on purpose.
//!
//! A record is placed by what the document holds when it is derived, not by what it held when the
//! commit was made, so a later commit can change where an older record belongs. Placement reads
//! the container's path (the root's name and the keys below it, which a container keeps for as
//! long as it is in the document), and, for a tree node, the `id` in the node's meta map. A later
//! commit changes them in these ways, and [`WorkspaceDoc::history_since`] returns no history for
//! a version that has them in the commits after it, so that the index is rebuilt:
//!
//! * a container `since` held is out of the document (a row replaced by a second writer's row
//!   under the same key, or removed): it has no path now;
//! * a tree node `since` held has its `id` set again, to another ID or to none, or comes back into
//!   the tree after `since` had it out (its `id` is read again then). A node a commit after
//!   `since` creates sets its `id` in its own commit and has no older record, so it is no case;
//! * a node removed from the tree after `since`, or a tree node without a readable `id`: the
//!   record of that commit is placed under [`HistoryEntity::Unplaced`], which a catch-up cannot
//!   write.
//!
//! The author of a commit without metadata is read from the `peers` map as it is now, which
//! [`HistorySince::peers_written`] reports.
//!
//! # What history cannot place
//!
//! History is a derived view of a change log that other clients also write, so what a change
//! holds is described, or listed as unplaced, and does not make the derivation return an error
//! or panic (what a deeply nested structure costs is the limit named under "What it costs").
//! A commit that acts on a container nested deeper than
//! `MAX_PATH_DEPTH`, or that the library cannot diff, is described by one
//! [`HistoryEntity::Unplaced`] record saying so, and nothing else of it is described. In any other
//! commit, a container that cannot be placed (an unknown root, an unexpected kind of container,
//! a row key that is not an ID, a tree node without an ID) or a value that is not plain data, is
//! nested deeper than `MAX_HISTORY_VALUE_DEPTH` levels or is larger than
//! `MAX_HISTORY_VALUE_SIZE` (counted as its nodes plus the UTF-8 bytes of its strings and map
//! keys) is
//! described under [`HistoryEntity::Unplaced`] with one change per such container naming it and
//! saying why; the rest of the commit is described as usual. A change log that cannot be
//! traversed at all is described by one such record of its own. The commit's author comes from
//! its metadata, or, without readable metadata, from the `peers` map, or is the system person
//! with [`Attribution::Unknown`] (a peers row that cannot be read counts as missing).
//!
//! Apart from the library's calls, what history does per commit is bounded by what the commit
//! holds: values are read to a fixed depth and size, so no recursion follows the nesting of what
//! a change wrote; at most
//! `MAX_UNPLACED_CONTAINERS` unplaceable containers are described and the rest are counted in
//! one change (the containers are taken in the order of their IDs, so which ones are described
//! is the same everywhere); a record keeps at most `MAX_FIELD_CHANGES_PER_RECORD` changes and
//! ends in a count of those left out.
//!
//! One value is read that a commit need not hold: the list `field_ids` of a project's node,
//! which says what a field without an entry in `field_states` was. It is read only for a commit
//! that gives a field its first entry or removes one, for each node it does that to, and each
//! time only as far as `MAX_HISTORY_VALUE_SIZE`. A longer list is not compared: that change of
//! `field_states` is listed under [`HistoryEntity::Unplaced`]. Reads of the project have no such
//! limit.
//!
//! The functions here return an error only when the document has writes pending (a caller's
//! mistake), cannot name its workspace (the store refuses imports that change the workspace ID,
//! so only a document that is corrupt locally), or, for `history_of`, when given a change the
//! document does not hold.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use keel_domain::{
    Attribution, Client, CommandId, CommitMeta, DependencyId, FieldChange, FieldId, HistoryChange,
    HistoryEntity, HistoryRecord, MAX_FIELD_CHANGES_PER_RECORD, MAX_HISTORY_VALUE_DEPTH,
    MAX_HISTORY_VALUE_SIZE, NodeId, PeerId, PersonId, SYSTEM_PERSON, SizeDelta, Timestamp, ViewId,
    WorkspaceId, cap_changes, derived_id,
};
use loro::event::{Diff, DiffBatch, ListDiffItem, MapDelta};
use loro::{
    ChangeMeta, Container, ContainerID, ContainerType, ExportMode, Frontiers, ID, IdSpan, Index,
    JsonListOp, JsonMapOp, JsonMovableListOp, JsonOpContent, JsonTreeOp, LoroValue, TextDelta,
    TreeExternalDiff, TreeParentId, ValueOrContainer,
};

use crate::codec::Result;
use crate::doc::{ChangeId, TREE, Version, WorkspaceDoc};
use crate::error::StoreError;
use crate::tree::FIELD_STATES;

/// Keys every row carries that restate the record's own author and time.
const AUDIT_KEYS: [&str; 5] = [
    "created_at",
    "created_by",
    "updated_at",
    "updated_by",
    "deleted_by",
];

/// The longest name of a container a record keeps.
const MAX_CONTAINER_NAME: usize = 160;

/// The deepest path from the root to a container history places (the entity's row and what is
/// nested in it: a workflow's status row is four deep).
const MAX_PATH_DEPTH: usize = 8;

/// The most containers of one commit that may be unplaceable before the rest are not examined.
const MAX_UNPLACED_CONTAINERS: usize = 100;

/// A container nested deeper than [`MAX_PATH_DEPTH`] is known only as this deep.
#[allow(clippy::cast_possible_truncation)]
const TOO_DEEP: u8 = MAX_PATH_DEPTH as u8 + 1;

/// Why a commit that touches a container nested deeper than [`MAX_PATH_DEPTH`] is not described.
fn too_deep() -> String {
    format!("it touches a container nested deeper than {MAX_PATH_DEPTH} containers")
}

/// Why a value over [`MAX_HISTORY_VALUE_SIZE`] is not read.
fn too_large() -> String {
    format!("a value larger than {MAX_HISTORY_VALUE_SIZE} (nodes plus bytes of strings and keys)")
}

/// Why something cannot be described; it ends up in an [`HistoryEntity::Unplaced`] record.
type Placed<T> = std::result::Result<T, String>;

/// Where a container sits in the document.
#[derive(Clone)]
enum Place {
    /// The `peers` map and its rows.
    Skipped,
    /// A root map that holds rows only (`people`, `workflows`, `fields`).
    Rows,
    /// The movable tree of nodes.
    Tree,
    /// A container of an entity's row; its path below the row prefixes the field names.
    Row {
        entity: HistoryEntity,
        prefix: String,
    },
}

/// What describing a container reads of its commit besides the container's own diff, and what is
/// left to tell once the containers are described.
struct Around<'a> {
    /// The way back from the commit to the state before it.
    back: HashMap<&'a ContainerID, &'a Diff<'static>>,
    /// The commit's first operation.
    first: ID,
    /// The changes of `field_states` that need the list `field_ids`.
    listed: Vec<Listed>,
}

/// The entry of one field in a project's `field_states` before and after a commit: its key, then
/// for each side `true` for a rank, `false` for `false` and `None` for no entry.
type Entry = (String, Option<bool>, Option<bool>);

/// A commit's change of a project's `field_states` that is told with the node's list
/// `field_ids`, a field having no entry on one side. The commit need not hold that list.
struct Listed {
    /// The `field_states` map.
    container: ContainerID,
    /// The node's metadata map, which holds the list.
    meta: ContainerID,
    entity: HistoryEntity,
    entries: Vec<Entry>,
}

/// What one commit records about its author.
struct Who {
    command_id: CommandId,
    ts: Timestamp,
    author: keel_domain::PersonId,
    client: Client,
    attribution: Attribution,
    command: String,
}

/// The changes one commit was stored as, oldest part first.
struct Commit {
    parts: Vec<ChangeMeta>,
}

impl Commit {
    fn first(&self) -> &ChangeMeta {
        &self.parts[0]
    }

    /// The counter after the commit's last operation.
    fn end(&self) -> Placed<i32> {
        let last = &self.parts[self.parts.len() - 1];
        end_of(last).ok_or_else(|| "a change that is too long".to_owned())
    }
}

/// The counter after the last operation of `change`.
fn end_of(change: &ChangeMeta) -> Option<i32> {
    change
        .id
        .counter
        .checked_add(i32::try_from(change.len).ok()?)
}

/// Whether `next` is the part of a commit that follows `prev`.
fn continues(prev: &ChangeMeta, next: &ChangeMeta) -> bool {
    let Some(end) = end_of(prev) else {
        return false;
    };
    next.id.peer == prev.id.peer
        && next.id.counter == end
        && next.deps.as_single() == Some(ID::new(prev.id.peer, end - 1))
        && next.message == prev.message
        && next.timestamp == prev.timestamp
        && u64::from(next.lamport) == u64::from(prev.lamport) + prev.len as u64
}

/// Joins the changes (oldest first, each after the changes it builds on) into commits, ordered
/// by their first part.
fn commits_of(changes: Vec<ChangeMeta>) -> Vec<Commit> {
    let mut commits: Vec<Commit> = Vec::new();
    // The commit a part with this peer and counter would continue.
    let mut open: HashMap<(u64, i32), usize> = HashMap::new();
    for change in changes {
        let continued = open
            .remove(&(change.id.peer, change.id.counter))
            .filter(|at| continues(&commits[*at].parts[commits[*at].parts.len() - 1], &change));
        let at = continued.unwrap_or_else(|| {
            commits.push(Commit { parts: Vec::new() });
            commits.len() - 1
        });
        if let Some(end) = end_of(&change) {
            open.insert((change.id.peer, end), at);
        }
        commits[at].parts.push(change);
    }
    commits
}

/// The records of the changes of a document, one commit after the other, oldest first.
pub struct HistoryWalk<'a> {
    doc: &'a WorkspaceDoc,
    workspace: WorkspaceId,
    commits: std::vec::IntoIter<Commit>,
    /// The document the diffs are taken on: a copy built commit by commit as the walk goes, or
    /// `None` to take them on the document itself.
    replay: Option<loro::LoroDoc>,
    buffer: VecDeque<HistoryRecord>,
    places: HashMap<ContainerID, Placed<Place>>,
    /// How deep each container the walk has seen created lies (a root is 1; at most [`TOO_DEEP`]),
    /// learned from the operations that create containers, so no commit looks up the path of a
    /// container nested deep.
    depths: HashMap<ContainerID, u8>,
    /// Whether a commit the walk described wrote to the `peers` map, which history leaves out.
    peers_touched: bool,
}

/// The history of the commits a document holds that another version of it does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySince {
    /// The records of those commits, each commit after the commits it builds on.
    pub records: Vec<HistoryRecord>,
    /// Whether any of those commits wrote to the `peers` map. Which person and client a commit
    /// without readable metadata is attributed to is read from that map, so the records of
    /// earlier commits without metadata can read differently now.
    pub peers_written: bool,
    /// The entities whose state, as the merged document reads it, differs from what `since`
    /// held, each once. The commits' own records name the entities each commit changed on its own
    /// causal parents; a write that wins against a concurrent one (a commit that sets and clears a
    /// key, say) can change an entity the records of its commit do not name, or name with no
    /// field. These are the entities to read again, together with the records' own. Empty when a
    /// record is under [`HistoryEntity::Unplaced`]: the merged state is not diffed then, and the
    /// caller cannot name what to read again from such a record either.
    pub changed: Vec<HistoryEntity>,
}

impl WorkspaceDoc {
    /// The records of every commit of the document, oldest first (each commit after the commits
    /// it builds on), produced as the iterator is read. A commit that cannot be described
    /// still yields a record (see the module docs), so the iterator yields no errors.
    ///
    /// The walk keeps a copy of the document in memory (see the module docs).
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Malformed`] when
    /// the document has no workspace ID.
    pub fn history_walk(&self) -> Result<HistoryWalk<'_>> {
        self.require_committed("reading the history")?;
        let mut changes = Vec::new();
        let tips: Vec<ID> = self.doc.oplog_frontiers().iter().collect();
        let traversed = self.doc.travel_change_ancestors(&tips, &mut |meta| {
            changes.push(meta);
            std::ops::ControlFlow::Continue(())
        });
        changes.reverse();
        let replay = loro::LoroDoc::new();
        replay.get_tree(TREE).enable_fractional_index(0);
        let mut walk = HistoryWalk::new(self, commits_of(changes), Some(replay))?;
        if let Err(err) = traversed {
            walk.buffer.push_back(walk.unreadable_log(&err.to_string()));
        }
        Ok(walk)
    }

    /// The records of the commit the change `change` belongs to: one per entity it changed.
    /// Every part of the commit is covered, whichever one `change` names. Empty for a commit
    /// that only wrote the `peers` map.
    ///
    /// The cost grows with the operations that came after the commit (see the module docs): it
    /// is meant for the newest one. It also looks up the depth of every container the commit acts
    /// on that an earlier commit created, which costs that depth.
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Crdt`] for a change
    /// the document does not hold, [`StoreError::Malformed`] when the document has no workspace
    /// ID.
    pub fn history_of(&self, change: ChangeId) -> Result<Vec<HistoryRecord>> {
        self.require_committed("reading the history")?;
        let find = |id: ID| self.doc.get_change(id);
        let meta = find(ID::new(change.peer.get(), change.counter)).ok_or_else(|| {
            StoreError::crdt(format!(
                "the document holds no change {}@{}",
                change.peer, change.counter
            ))
        })?;
        let mut parts = vec![meta];
        // Backwards from the named part, so the commit is collected in time linear in its parts.
        while let Some(before) = parts[parts.len() - 1]
            .id
            .counter
            .checked_sub(1)
            .and_then(|counter| find(ID::new(parts[0].id.peer, counter)))
            .filter(|before| continues(before, &parts[parts.len() - 1]))
        {
            parts.push(before);
        }
        parts.reverse();
        while let Some(after) = end_of(&parts[parts.len() - 1])
            .and_then(|end| find(ID::new(parts[0].id.peer, end)))
            .filter(|after| continues(&parts[parts.len() - 1], after))
        {
            parts.push(after);
        }
        let mut walk = HistoryWalk::new(self, vec![Commit { parts }], None)?;
        Ok(walk.next_commit())
    }

    /// The records of the commits the document holds that `since` does not, each commit after the
    /// commits it builds on, or `None` when they cannot be told commit by commit: `since` is not
    /// a version this document holds (it has a change the document lacks), or a commit began
    /// before `since` and goes on after it (the rest of a commit whose first parts `since` holds,
    /// whose record has to be derived again with them), or the commits change where a record
    /// `since` already holds belongs (see "Placing a container" in the module docs: a container
    /// `since` held that is out of the document, a tree node `since` held whose `id` is set again
    /// or that returns to the tree), or the entities that differ cannot be placed.
    ///
    /// The records are those [`history_walk`](Self::history_walk) gives for the same commits.
    /// Each commit is diffed on the document itself, as [`history_of`](Self::history_of) does, so
    /// the cost of a commit grows with the operations that came after it (see the module docs):
    /// for a version recent enough to hold most of the document it does not grow with the length
    /// of the change log.
    ///
    /// # Errors
    ///
    /// [`StoreError::UncommittedWrites`] with writes pending, [`StoreError::Malformed`] when the
    /// document has no workspace ID.
    pub fn history_since(&self, since: &Version) -> Result<Option<HistorySince>> {
        self.require_committed("reading the history")?;
        let now = self.doc.oplog_vv();
        if !matches!(
            since.0.partial_cmp(&now),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        ) {
            return Ok(None);
        }
        let mut changes = Vec::new();
        for (peer, end) in now.iter() {
            let held = since.0.get(peer).copied().unwrap_or(0).max(0);
            let mut counter = held;
            while counter < *end {
                let Some(change) = self.doc.get_change(ID::new(*peer, counter)) else {
                    return Ok(None);
                };
                if change.id.counter != counter {
                    return Ok(None);
                }
                if counter == held
                    && held > 0
                    && self
                        .doc
                        .get_change(ID::new(*peer, held - 1))
                        .is_some_and(|before| continues(&before, &change))
                {
                    return Ok(None);
                }
                match end_of(&change) {
                    Some(next) if next > counter => counter = next,
                    _ => return Ok(None),
                }
                changes.push(change);
            }
        }
        // A change builds on changes of a lower Lamport time.
        changes.sort_by_key(|change| (change.lamport, change.id.peer, change.id.counter));
        let mut walk = HistoryWalk::new(self, commits_of(changes), None)?;
        let mut records = Vec::new();
        while !walk.commits.as_slice().is_empty() {
            records.extend(walk.next_commit());
        }
        // A commit that history could not place may hold containers the library diffs at a cost
        // that grows faster than the commit (see the module docs): the merged state is not diffed
        // for it. The caller cannot name the rows to write for such a record anyway.
        let merged = if records
            .iter()
            .any(|record| record.entity == HistoryEntity::Unplaced)
        {
            Vec::new()
        } else {
            let Some(entities) = walk.changed_since(since) else {
                return Ok(None);
            };
            entities
        };
        Ok(Some(HistorySince {
            records,
            peers_written: walk.peers_touched,
            changed: merged,
        }))
    }

    /// Walks the whole history and checks every container depth the walk learned from operations
    /// against the length of the container's path in the document, returning how many it checked.
    /// For tests. Not part of the API.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] naming the first container whose depth differs.
    #[doc(hidden)]
    pub fn check_history_depths(&self) -> Result<usize> {
        let mut walk = self.history_walk()?;
        while !walk.commits.as_slice().is_empty() {
            walk.next_commit();
        }
        for (container, depth) in &walk.depths {
            let path = self
                .doc
                .get_path_to_container(container)
                .map_or(0, |path| path.len());
            let expected = u8::try_from(path).map_or(TOO_DEEP, |n| n.min(TOO_DEEP));
            if path != 0 && expected != *depth {
                return Err(StoreError::malformed(
                    "container",
                    container,
                    format!("learned depth {depth}, path of {path}"),
                ));
            }
        }
        Ok(walk.depths.len())
    }

    /// Closes the pending writes as a change whose commit message is `message` (or none), not a
    /// [`CommitMeta`]: the commit no command makes, which history attributes through the `peers`
    /// map. For tests of exactly that. Not part of the API.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses the commit.
    #[doc(hidden)]
    pub fn commit_without_metadata(&mut self, message: Option<&str>) -> Result<Option<ChangeId>> {
        if self.doc.get_pending_txn_len() == 0 {
            return Ok(None);
        }
        let mut options = loro::CommitOptions::new();
        if let Some(message) = message {
            options = options.commit_msg(message);
        }
        self.doc
            .try_commit_with(options)
            .map_err(StoreError::crdt)?;
        let own = self.doc.peer_id();
        let next = self.doc.oplog_vv().get(&own).copied().unwrap_or(0);
        Ok(Some(ChangeId {
            peer: PeerId::new(own),
            counter: next - 1,
        }))
    }
}

/// A change another client could write, for tests of what history does with changes it cannot
/// place. Not part of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum ForeignEdit {
    /// A map at the root the document does not define (`mystery`) with a value in it.
    UnknownRootMap,
    /// A list holding a map, under the `meta` map.
    MapInListUnderMeta,
    /// A row in `views` that holds only a name, so that it is not a whole view.
    HalfView(ViewId),
    /// A whole row in `dependencies`, written by `created_by` at `created_at` (milliseconds),
    /// and deleted by the same person at `deleted_at` when that is set.
    Dependency {
        id: DependencyId,
        from: NodeId,
        to: NodeId,
        created_by: PersonId,
        created_at: i64,
        deleted_at: Option<i64>,
    },
    /// A row in `dependencies` that holds only its predecessor, so that it is not a whole
    /// dependency.
    HalfDependency(DependencyId, NodeId),
    /// A key no entity defines on the node, holding a plain value.
    UnknownKey(NodeId),
    /// A key on the node holding a number that is not finite.
    NonFiniteValue(NodeId),
    /// The node's `id` key set to another ID, so that the node is known by `to` from then on.
    SetNodeId { node: NodeId, to: NodeId },
    /// The node removed from the tree.
    RemoveNode(NodeId),
    /// The node moved to the top of the tree.
    MoveNodeToTop(NodeId),
    /// A row in `people` whose key is not an ID.
    BadRowKey,
    /// A string of `count` times `character` under `meta.text`.
    LongString { character: char, count: usize },
    /// A list nested this many levels deep (built without recursion) under `meta.deep`.
    DeepValue(usize),
    /// This many root maps the document does not define.
    UnknownRootMaps(usize),
    /// Maps nested this many deep under `meta`.
    DeepContainers(usize),
    /// Maps nested this many deep under `meta` and removed again in the same commit.
    RemovedDeepContainers(usize),
    /// `value` under the last key of `path`, in the maps the keys before it name (made when
    /// absent) below `place`. With an empty `path`, `value` takes the place of the row itself.
    Put {
        place: ForeignPlace,
        path: &'static [&'static str],
        value: ForeignValue,
    },
    /// The key removed from the row at `place`.
    Remove {
        place: ForeignPlace,
        key: &'static str,
    },
    /// A tree node without any key, below the node named or at the top of the tree.
    BareNode(Option<NodeId>),
    /// A second tree node holding every plain value of the node's meta map, its `id` included.
    CopyNode(NodeId),
    /// The copy [`CopyNode`](Self::CopyNode) makes, below the node named or at the top of the
    /// tree instead of beside the original.
    CopyNodeUnder {
        node: NodeId,
        parent: Option<NodeId>,
    },
    /// The node moved below the node named.
    MoveNodeUnder { node: NodeId, parent: NodeId },
    /// `length` tree nodes, each below the one before it and the first below the node named,
    /// each holding the node's plain values under an `id` of its own.
    NodeChain { below: NodeId, length: usize },
    /// A tree below the node's meta map, and a move of that node into it, so that the meta map
    /// comes to hold itself.
    LoopingMove(NodeId),
}

/// Where a [`ForeignEdit`] writes. Part of the test support, not of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum ForeignPlace {
    /// The metadata map of a node.
    Node(NodeId),
    /// The row of the root map named under the key named.
    Row(&'static str, &'static str),
    Person(PersonId),
    Workflow(keel_domain::WorkflowId),
    Field(keel_domain::FieldId),
    Peer(PeerId),
    Meta,
}

/// What a [`ForeignEdit`] writes. Part of the test support, not of the API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum ForeignValue {
    Text(&'static str),
    Number(i64),
    /// An empty map container.
    Map,
    /// An empty list container.
    List,
    /// A plain list nested this many levels deep.
    DeepList(usize),
    /// A plain list of this many field IDs, as schema version 5 stored the enabled fields.
    FieldIds(usize),
}

/// The update a peer `peer` that is not part of the workspace would send after reading `full`
/// (every update of a document) and making `edit` in one commit with commit message `message`.
/// Not part of the API.
///
/// # Errors
///
/// [`StoreError::InvalidBlob`] when `full` is not an update, [`StoreError::Crdt`] when the
/// library refuses the edit.
#[doc(hidden)]
#[allow(clippy::too_many_lines)] // one arm per edit
pub fn foreign_update(
    full: &[u8],
    peer: u64,
    edit: ForeignEdit,
    message: Option<&str>,
) -> Result<Vec<u8>> {
    let doc = loro::LoroDoc::new();
    doc.set_record_timestamp(true);
    doc.import(full)
        .map_err(|err| StoreError::InvalidBlob(err.to_string()))?;
    let before = doc.oplog_vv();
    doc.set_peer_id(peer).map_err(StoreError::crdt)?;
    let node_meta = |node: NodeId| -> Result<loro::LoroMap> {
        let found = tree_node(&doc, node)?;
        doc.get_tree(TREE).get_meta(found).map_err(StoreError::crdt)
    };
    match edit {
        ForeignEdit::UnknownRootMap => {
            doc.get_map("mystery")
                .insert("v", 1)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::HalfView(view) => {
            let row = doc
                .get_map("views")
                .insert_container(&view.to_string(), loro::LoroMap::new())
                .map_err(StoreError::crdt)?;
            row.insert("name", "Half").map_err(StoreError::crdt)?;
        }
        ForeignEdit::Dependency {
            id,
            from,
            to,
            created_by,
            created_at,
            deleted_at,
        } => {
            let row = doc
                .get_map("dependencies")
                .insert_container(&id.to_string(), loro::LoroMap::new())
                .map_err(StoreError::crdt)?;
            let set = |key: &str, value: loro::LoroValue| row.insert(key, value);
            set("from", from.to_string().into()).map_err(StoreError::crdt)?;
            set("to", to.to_string().into()).map_err(StoreError::crdt)?;
            set("kind", "finish_to_start".into()).map_err(StoreError::crdt)?;
            set("created_at", created_at.into()).map_err(StoreError::crdt)?;
            set("created_by", created_by.to_string().into()).map_err(StoreError::crdt)?;
            if let Some(at) = deleted_at {
                set("deleted_at", at.into()).map_err(StoreError::crdt)?;
                set("deleted_by", created_by.to_string().into()).map_err(StoreError::crdt)?;
            }
        }
        ForeignEdit::HalfDependency(id, from) => {
            let row = doc
                .get_map("dependencies")
                .insert_container(&id.to_string(), loro::LoroMap::new())
                .map_err(StoreError::crdt)?;
            row.insert("from", from.to_string())
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::MapInListUnderMeta => {
            let list = doc
                .get_map("meta")
                .insert_container("odd", loro::LoroList::new())
                .map_err(StoreError::crdt)?;
            let map = list
                .insert_container(0, loro::LoroMap::new())
                .map_err(StoreError::crdt)?;
            map.insert("k", 1).map_err(StoreError::crdt)?;
        }
        ForeignEdit::UnknownKey(node) => {
            node_meta(node)?
                .insert("mystery", 5)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::SetNodeId { node, to } => {
            node_meta(node)?
                .insert("id", to.to_string())
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::RemoveNode(node) => {
            let tree = doc.get_tree(TREE);
            let found = tree_node(&doc, node)?;
            tree.delete(found).map_err(StoreError::crdt)?;
        }
        ForeignEdit::MoveNodeToTop(node) => {
            let tree = doc.get_tree(TREE);
            let found = tree_node(&doc, node)?;
            tree.mov(found, loro::TreeParentId::Root)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::NonFiniteValue(node) => {
            node_meta(node)?
                .insert("mystery", f64::NAN)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::DeepValue(depth) => {
            doc.get_map("meta")
                .insert("deep", deep_list(depth))
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::UnknownRootMaps(count) => {
            for at in 0..count {
                doc.get_map(format!("unknown{at}").as_str())
                    .insert("v", 1)
                    .map_err(StoreError::crdt)?;
            }
        }
        ForeignEdit::DeepContainers(depth) => {
            let text = deep_containers_update(peer, depth, message)?;
            doc.import_json_updates(text.as_str())
                .map_err(StoreError::crdt)?;
            return doc
                .export(ExportMode::updates(&before))
                .map_err(StoreError::crdt);
        }
        ForeignEdit::RemovedDeepContainers(depth) => {
            let text = deep_containers_update(peer, depth, message)?;
            doc.import_json_updates(text.as_str())
                .map_err(StoreError::crdt)?;
            doc.get_map("meta").delete("k").map_err(StoreError::crdt)?;
        }
        ForeignEdit::Put { place, path, value } => foreign_put(&doc, place, path, value)?,
        ForeignEdit::Remove { place, key } => {
            foreign_row(&doc, place)?
                .delete(key)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::BareNode(parent) => {
            let tree = doc.get_tree(TREE);
            tree.enable_fractional_index(0);
            let parent = match parent {
                Some(parent) => loro::TreeParentId::Node(tree_node(&doc, parent)?),
                None => loro::TreeParentId::Root,
            };
            tree.create(parent).map_err(StoreError::crdt)?;
        }
        ForeignEdit::NodeChain { below, length } => {
            let tree = doc.get_tree(TREE);
            tree.enable_fractional_index(0);
            let mut parent = tree_node(&doc, below)?;
            let meta = tree.get_meta(parent).map_err(StoreError::crdt)?;
            for at in 0..length {
                parent = tree
                    .create(loro::TreeParentId::Node(parent))
                    .map_err(StoreError::crdt)?;
                let copy = tree.get_meta(parent).map_err(StoreError::crdt)?;
                for key in meta.keys() {
                    if let Some(ValueOrContainer::Value(value)) = meta.get(&key) {
                        copy.insert(&key, value).map_err(StoreError::crdt)?;
                    }
                }
                copy.insert("id", format!("01890000-0000-7000-9000-{at:012x}"))
                    .map_err(StoreError::crdt)?;
            }
        }
        ForeignEdit::CopyNode(node) => {
            let found = tree_node(&doc, node)?;
            let parent = doc
                .get_tree(TREE)
                .parent(found)
                .ok_or(StoreError::UnknownNode(node))?;
            foreign_copy(&doc, found, parent)?;
        }
        ForeignEdit::CopyNodeUnder { node, parent } => {
            let parent = match parent {
                Some(parent) => loro::TreeParentId::Node(tree_node(&doc, parent)?),
                None => loro::TreeParentId::Root,
            };
            foreign_copy(&doc, tree_node(&doc, node)?, parent)?;
        }
        ForeignEdit::MoveNodeUnder { node, parent } => {
            let tree = doc.get_tree(TREE);
            tree.enable_fractional_index(0);
            let parent = loro::TreeParentId::Node(tree_node(&doc, parent)?);
            tree.mov(tree_node(&doc, node)?, parent)
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::LoopingMove(node) => {
            let found = tree_node(&doc, node)?;
            let below = node_meta(node)?
                .insert_container("loop", loro::LoroTree::new())
                .map_err(StoreError::crdt)?;
            below.enable_fractional_index(0);
            let parent = below.create(None).map_err(StoreError::crdt)?;
            let child = below.create(None).map_err(StoreError::crdt)?;
            below.mov(child, parent).map_err(StoreError::crdt)?;
            doc.commit();
            // The library's handlers move only a node of the tree, so the target is rewritten.
            let mut json = doc
                .export_json_updates_without_peer_compression(&before, &doc.oplog_vv())
                .map_err(StoreError::crdt)?;
            for op in json.changes.iter_mut().flat_map(|change| &mut change.ops) {
                if let JsonOpContent::Tree(JsonTreeOp::Move { target, .. }) = &mut op.content {
                    *target = found;
                }
            }
            let looping = loro::LoroDoc::new();
            looping.import(full).map_err(StoreError::crdt)?;
            looping
                .import_json_updates(json)
                .map_err(StoreError::crdt)?;
            return looping
                .export(ExportMode::updates(&before))
                .map_err(StoreError::crdt);
        }
        ForeignEdit::LongString { character, count } => {
            doc.get_map("meta")
                .insert("text", character.to_string().repeat(count))
                .map_err(StoreError::crdt)?;
        }
        ForeignEdit::BadRowKey => {
            let row = doc
                .get_map("people")
                .insert_container("not-an-id", loro::LoroMap::new())
                .map_err(StoreError::crdt)?;
            row.insert("display_name", "Nobody")
                .map_err(StoreError::crdt)?;
        }
    }
    let mut options = loro::CommitOptions::new();
    if let Some(message) = message {
        options = options.commit_msg(message);
    }
    doc.try_commit_with(options).map_err(StoreError::crdt)?;
    doc.export(ExportMode::updates(&before))
        .map_err(StoreError::crdt)
}

/// A new tree node under `parent` holding every plain value of the node `found`.
fn foreign_copy(
    doc: &loro::LoroDoc,
    found: loro::TreeID,
    parent: loro::TreeParentId,
) -> Result<()> {
    let tree = doc.get_tree(TREE);
    tree.enable_fractional_index(0);
    let meta = tree.get_meta(found).map_err(StoreError::crdt)?;
    let copy = tree.create(parent).map_err(StoreError::crdt)?;
    let copy = tree.get_meta(copy).map_err(StoreError::crdt)?;
    for key in meta.keys() {
        if let Some(ValueOrContainer::Value(value)) = meta.get(&key) {
            copy.insert(&key, value).map_err(StoreError::crdt)?;
        }
    }
    Ok(())
}

/// The root map and key a row of `place` sits under, or `None` for a place that is not a row.
fn foreign_slot(place: ForeignPlace) -> Option<(&'static str, String)> {
    match place {
        ForeignPlace::Node(_) | ForeignPlace::Meta => None,
        ForeignPlace::Row(root, key) => Some((root, key.to_owned())),
        ForeignPlace::Person(id) => Some(("people", id.to_string())),
        ForeignPlace::Workflow(id) => Some(("workflows", id.to_string())),
        ForeignPlace::Field(id) => Some(("fields", id.to_string())),
        ForeignPlace::Peer(id) => Some(("peers", id.to_string())),
    }
}

/// The map `place` names.
fn foreign_row(doc: &loro::LoroDoc, place: ForeignPlace) -> Result<loro::LoroMap> {
    match place {
        ForeignPlace::Node(node) => doc
            .get_tree(TREE)
            .get_meta(tree_node(doc, node)?)
            .map_err(StoreError::crdt),
        ForeignPlace::Meta => Ok(doc.get_map("meta")),
        _ => {
            let (root, key) = foreign_slot(place).ok_or_else(|| StoreError::crdt("not a row"))?;
            child_of(&doc.get_map(root), &key)
        }
    }
}

/// The map under `key`, inserted when the key holds none.
fn child_of(map: &loro::LoroMap, key: &str) -> Result<loro::LoroMap> {
    match map.get(key) {
        Some(ValueOrContainer::Container(loro::Container::Map(child))) => Ok(child),
        _ => map
            .insert_container(key, loro::LoroMap::new())
            .map_err(StoreError::crdt),
    }
}

fn deep_list(depth: usize) -> loro::LoroValue {
    let mut value = loro::LoroValue::from(1);
    for _ in 0..depth {
        value = loro::LoroValue::List(loro::LoroListValue::from(vec![value]));
    }
    value
}

fn foreign_put(
    doc: &loro::LoroDoc,
    place: ForeignPlace,
    path: &[&str],
    value: ForeignValue,
) -> Result<()> {
    let (map, key) = if let Some((key, above)) = path.split_last() {
        let mut map = foreign_row(doc, place)?;
        for step in above {
            map = child_of(&map, step)?;
        }
        (map, (*key).to_owned())
    } else {
        let (root, key) = foreign_slot(place).ok_or_else(|| StoreError::crdt("not a row"))?;
        (doc.get_map(root), key)
    };
    match value {
        ForeignValue::Text(text) => map.insert(&key, text),
        ForeignValue::Number(number) => map.insert(&key, number),
        ForeignValue::DeepList(depth) => map.insert(&key, deep_list(depth)),
        ForeignValue::FieldIds(count) => {
            let ids: Vec<String> = (0..count)
                .map(|at| format!("01890000-0000-7000-a000-{at:012x}"))
                .collect();
            map.insert(&key, loro::LoroValue::from(ids))
        }
        ForeignValue::Map => map.insert_container(&key, loro::LoroMap::new()).map(drop),
        ForeignValue::List => map.insert_container(&key, loro::LoroList::new()).map(drop),
    }
    .map_err(StoreError::crdt)
}

/// The tree node of `doc` that holds the ID `node`.
fn tree_node(doc: &loro::LoroDoc, node: NodeId) -> Result<loro::TreeID> {
    let tree = doc.get_tree(TREE);
    tree.get_nodes(false)
        .into_iter()
        .find(|candidate| {
            tree.get_meta(candidate.id).is_ok_and(|meta| {
                matches!(
                    meta.get("id"),
                    Some(ValueOrContainer::Value(loro::LoroValue::String(text)))
                        if text.as_str() == node.to_string()
                )
            })
        })
        .map(|found| found.id)
        .ok_or(StoreError::UnknownNode(node))
}

/// The library's JSON form of an update by `peer` that nests `depth` maps in `meta`, each in the
/// one before it (making them one by one takes time quadratic in the depth).
fn deep_containers_update(peer: u64, depth: usize, message: Option<&str>) -> Result<String> {
    use std::fmt::Write;
    let mut ops = String::new();
    let container = |at: usize| {
        if at == 0 {
            "cid:root-meta:Map".to_owned()
        } else {
            format!("cid:{}@0:Map", at - 1)
        }
    };
    for at in 0..depth {
        let comma = if at == 0 { "" } else { "," };
        let parent = container(at);
        write!(
            ops,
            r#"{comma}{{"container":"{parent}","content":{{"type":"insert","key":"k","value":"🦜:cid:{at}@0:Map"}},"counter":{at}}}"#
        )
        .map_err(StoreError::crdt)?;
    }
    let comma = if depth == 0 { "" } else { "," };
    let last = container(depth);
    write!(
        ops,
        r#"{comma}{{"container":"{last}","content":{{"type":"insert","key":"x","value":1}},"counter":{depth}}}"#
    )
    .map_err(StoreError::crdt)?;
    let msg = serde_json::to_string(&message).map_err(StoreError::crdt)?;
    Ok(format!(
        r#"{{"schema_version":1,"start_version":{{}},"peers":["{peer}"],"changes":[{{"id":"0@0","timestamp":0,"deps":[],"lamport":0,"msg":{msg},"ops":[{ops}]}}]}}"#
    ))
}

impl<'a> HistoryWalk<'a> {
    fn new(
        doc: &'a WorkspaceDoc,
        commits: Vec<Commit>,
        replay: Option<loro::LoroDoc>,
    ) -> Result<Self> {
        Ok(Self {
            doc,
            workspace: doc.workspace_id()?,
            commits: commits.into_iter(),
            replay,
            buffer: VecDeque::new(),
            places: HashMap::new(),
            depths: HashMap::new(),
            peers_touched: false,
        })
    }

    /// The entities whose state differs between `since` and the document, from the diff of the
    /// two versions (which, unlike the diff of a commit, is of the merged state), or `None` when
    /// that cannot be told: the library cannot diff the versions, a container that differs cannot
    /// be placed, or a record `since` already holds is placed elsewhere now: a container `since`
    /// held is no longer in the document, or a tree node `since` held has another `id`. The
    /// records of the commits that wrote to them are placed by what the document holds now, so
    /// rows written for them while it held the other would be wrong.
    fn changed_since(&mut self, since: &Version) -> Option<Vec<HistoryEntity>> {
        let before = self.doc.doc.vv_to_frontiers(&since.0);
        let now = self.doc.doc.oplog_frontiers();
        let forward = self.doc.doc.diff(&before, &now).ok()?;
        let back = self.doc.doc.diff(&now, &before).ok()?;
        if back
            .iter()
            .any(|(container, _)| self.doc.doc.get_path_to_container(container).is_none())
        {
            return None;
        }
        let mut changed = BTreeSet::new();
        for (container, diff) in forward.iter() {
            // A record of a tree node is placed by the `id` the node holds now. A node `since`
            // already held whose `id` is set again (to another one, or removed), or that comes
            // back into the tree after `since` had it out (its `id` reads again then), takes the
            // records written for it so far with it.
            if let Diff::Map(delta) = diff
                && delta.updated.contains_key("id")
                && self.held_node_meta(container, since)
            {
                return None;
            }
            match (self.place(container).ok()?, diff) {
                (Place::Skipped | Place::Rows, _) => {}
                (Place::Tree, Diff::Tree(tree)) => {
                    for item in &tree.diff {
                        changed.insert(HistoryEntity::Node(self.node_of(item.target).ok()?));
                    }
                }
                (Place::Row { entity, .. }, _) => {
                    changed.insert(entity);
                }
                (Place::Tree, _) => return None,
            }
        }
        Some(changed.into_iter().collect())
    }

    /// Whether the tree node `tree_id` was created by an operation `since` holds.
    fn held_node(tree_id: loro::TreeID, since: &Version) -> bool {
        since
            .0
            .get(&tree_id.peer)
            .is_some_and(|end| tree_id.counter < *end)
    }

    /// Whether `container` is the meta map of a tree node `since` holds.
    fn held_node_meta(&self, container: &ContainerID, since: &Version) -> bool {
        let Some(path) = self.doc.doc.get_path_to_container(container) else {
            return false;
        };
        match path.as_slice() {
            [(_, Index::Key(root)), (_, Index::Node(tree_id))] => {
                root.to_string() == TREE && Self::held_node(*tree_id, since)
            }
            _ => false,
        }
    }

    /// The records of the next commit, or none when the commits are used up.
    fn next_commit(&mut self) -> Vec<HistoryRecord> {
        let Some(commit) = self.commits.next() else {
            return Vec::new();
        };
        self.records_of(&commit)
    }

    /// The one record of a change log that cannot be traversed.
    fn unreadable_log(&self, reason: &str) -> HistoryRecord {
        HistoryRecord {
            change: HistoryChange {
                peer: PeerId::new(0),
                counter: 0,
                lamport: 0,
            },
            command_id: derived_id(self.workspace, "history:change-log"),
            ts: Timestamp::from_millis(0),
            author: SYSTEM_PERSON,
            client: Client::System,
            attribution: Attribution::Unknown,
            command: "unknown".to_owned(),
            entity: HistoryEntity::Unplaced,
            changes: vec![FieldChange::values(
                "change log",
                serde_json::Value::Null,
                reason.into(),
            )],
        }
    }

    fn who(&self, first: &ChangeMeta) -> Who {
        let decoded = first
            .message
            .as_deref()
            .and_then(|message| CommitMeta::from_message(message).ok());
        if let Some(commit) = decoded {
            return Who {
                command_id: commit.command_id,
                ts: commit.ts,
                author: commit.author,
                client: commit.client,
                attribution: Attribution::Commit,
                command: commit.command,
            };
        }
        let peer = PeerId::new(first.id.peer);
        let (author, client, attribution) = match self.doc.get_peer(peer).ok().flatten() {
            Some(info) => (info.person, info.client, Attribution::Peer),
            None => (SYSTEM_PERSON, Client::System, Attribution::Unknown),
        };
        Who {
            command_id: derived_id(
                self.workspace,
                &format!("history:{}@{}", first.id.peer, first.id.counter),
            ),
            ts: Timestamp::from_millis(first.timestamp.saturating_mul(1000)),
            author,
            client,
            attribution,
            command: "unknown".to_owned(),
        }
    }

    /// How deep `container` lies: 1 for a root, one more than the container it was created in
    /// otherwise, at most [`TOO_DEEP`]. A container the walk saw created is answered from what it
    /// learned; any other (a root, or in `history_of` anything created before the commit) costs one
    /// path lookup.
    fn depth_of(&mut self, container: &ContainerID) -> u8 {
        if let Some(depth) = self.depths.get(container) {
            return *depth;
        }
        let depth = match container {
            ContainerID::Root { .. } if !container.is_mergeable() => 1,
            _ => self
                .doc
                .doc
                .get_path_to_container(container)
                .map_or(1, |path| {
                    u8::try_from(path.len()).map_or(TOO_DEEP, |n| n.min(TOO_DEEP))
                }),
        };
        self.depths.insert(container.clone(), depth);
        depth
    }

    /// Whether every container the commit has an operation on lies within [`MAX_PATH_DEPTH`],
    /// found from the commit's own operations (in time linear in them, plus one path lookup for
    /// each container an earlier commit created that the walk has not seen, which `history_of`
    /// pays), and what they create is recorded for the commits after it. It says nothing about
    /// what a commit removes or overwrites.
    fn within_depth(&mut self, commit: &Commit) -> Placed<bool> {
        let first = commit.first();
        let span = IdSpan::new(first.id.peer, first.id.counter, commit.end()?);
        let mut within = true;
        for change in self.doc.doc.export_json_in_id_span(span) {
            for op in change.ops {
                let depth = self.depth_of(&op.container);
                within &= depth < TOO_DEEP;
                let below = depth.saturating_add(1).min(TOO_DEEP);
                for created in created_by(&op.content) {
                    self.depths.insert(created, below);
                }
            }
        }
        Ok(within)
    }

    /// The two diffs of a commit: its effect on the state before it, and the way back, with the
    /// commit's last operation. A commit that acts on a container nested too deep is not diffed
    /// at all (it is still taken into the copy, which the commits after it build on); every other
    /// commit is diffed, whatever it removes or overwrites (see the module docs for what that
    /// costs).
    fn diffs(&mut self, commit: &Commit) -> Placed<(DiffBatch, DiffBatch, Frontiers)> {
        let first = commit.first();
        let end = commit.end()?;
        let last = Frontiers::from(ID::new(first.id.peer, end - 1));
        if let Some(replay) = &self.replay {
            let span = IdSpan::new(first.id.peer, first.id.counter, end);
            let update = self
                .doc
                .doc
                .export(ExportMode::updates_in_range(vec![span]))
                .map_err(|err| format!("the library cannot export it: {err}"))?;
            replay
                .import(&update)
                .map_err(|err| format!("the library cannot take it in: {err}"))?;
        }
        if !self.within_depth(commit)? {
            return Err(too_deep());
        }
        let diffed = self.replay.as_ref().unwrap_or(&self.doc.doc);
        let forward = diffed
            .diff(&first.deps, &last)
            .map_err(|err| format!("the library cannot diff it: {err}"))?;
        let back = diffed
            .diff(&last, &first.deps)
            .map_err(|err| format!("the library cannot diff it: {err}"))?;
        Ok((forward, back, last))
    }

    fn records_of(&mut self, commit: &Commit) -> Vec<HistoryRecord> {
        let mut by_entity: BTreeMap<HistoryEntity, Vec<FieldChange>> = BTreeMap::new();
        let mut unplaced: Vec<FieldChange> = Vec::new();
        match self.diffs(commit) {
            Err(reason) => unplaced.push(FieldChange::values(
                "commit",
                serde_json::Value::Null,
                reason.into(),
            )),
            Ok((forward, back, last)) => {
                let mut around = Around {
                    back: back.iter().collect(),
                    first: commit.first().id,
                    listed: Vec::new(),
                };
                // In an order that does not depend on the library's, so that the containers
                // examined before the limit below are the same wherever the walk runs.
                let mut containers: Vec<_> = forward.iter().collect();
                containers.sort_by_cached_key(|(container, _)| container.to_string());
                let total = containers.len();
                for (at, (container, diff)) in containers.into_iter().enumerate() {
                    if unplaced.len() >= MAX_UNPLACED_CONTAINERS {
                        unplaced.push(FieldChange::values(
                            "\u{2026}",
                            serde_json::Value::Null,
                            format!("{} more containers were not examined", total - at).into(),
                        ));
                        break;
                    }
                    let mut staged = Vec::new();
                    match self.describe(container, diff, &mut around, &mut staged) {
                        Ok(()) => {
                            for (entity, changes) in staged {
                                by_entity.entry(entity).or_default().extend(changes);
                            }
                        }
                        Err(reason) => unplaced.push(unplaced_container(container, reason)),
                    }
                }
                self.tell_listed(&mut around, &last, &mut by_entity, &mut unplaced);
            }
        }
        if !unplaced.is_empty() {
            by_entity.insert(HistoryEntity::Unplaced, unplaced);
        }

        let first = commit.first();
        let who = self.who(first);
        let change = HistoryChange {
            peer: PeerId::new(first.id.peer),
            counter: first.id.counter,
            lamport: first.lamport,
        };
        by_entity
            .into_iter()
            .map(|(entity, mut changes)| {
                // A total order, so that equal fields (an unknown key named like a field the
                // walk derives) cannot come out in different orders.
                changes.sort_by_cached_key(|change| {
                    (
                        change.field.clone(),
                        change.old.to_string(),
                        change.new.to_string(),
                    )
                });
                cap_changes(&mut changes, MAX_FIELD_CHANGES_PER_RECORD);
                HistoryRecord {
                    change,
                    command_id: who.command_id,
                    ts: who.ts,
                    author: who.author,
                    client: who.client,
                    attribution: who.attribution,
                    command: who.command.clone(),
                    entity,
                    changes,
                }
            })
            .collect()
    }

    /// The changes one container's diff makes, by entity, or why it cannot be described.
    fn describe(
        &mut self,
        container: &ContainerID,
        diff: &Diff<'static>,
        around: &mut Around<'_>,
        staged: &mut Vec<(HistoryEntity, Vec<FieldChange>)>,
    ) -> Placed<()> {
        match (self.place(container)?, diff) {
            (Place::Skipped, _) => self.peers_touched = true,
            (Place::Rows, Diff::Map(delta)) => ensure_only_rows(delta)?,
            (Place::Tree, Diff::Tree(tree)) => {
                for item in &tree.diff {
                    let node = self.node_of(item.target)?;
                    let mut changes = Vec::new();
                    self.tree_changes(&item.action, &mut changes)?;
                    staged.push((HistoryEntity::Node(node), changes));
                }
            }
            (Place::Row { entity, prefix }, Diff::Map(delta)) => {
                let old = match around.back.get(container).copied() {
                    Some(Diff::Map(old)) => Some(old),
                    _ => None,
                };
                let mut changes = Vec::new();
                let entries = match entity {
                    HistoryEntity::Node(_) if prefix == FIELD_STATES => field_entries(delta, old),
                    _ => None,
                };
                match entries {
                    None => map_changes(delta, old, &prefix, &mut changes)?,
                    Some(entries)
                        if entries
                            .iter()
                            .all(|(_, was, is)| was.is_some() && is.is_some()) =>
                    {
                        enabled_field_changes(&entries, None, None, &mut changes)?;
                    }
                    Some(entries) => {
                        let path = self.doc.doc.get_path_to_container(container);
                        // The second step of a path into the tree is the node's metadata map.
                        let Some((meta, _)) = path.as_ref().and_then(|path| path.get(1)) else {
                            return Err("it has no place in the document".to_owned());
                        };
                        around.listed.push(Listed {
                            container: container.clone(),
                            meta: meta.clone(),
                            entity,
                            entries,
                        });
                        return Ok(());
                    }
                }
                staged.push((entity, changes));
            }
            (Place::Row { entity, prefix }, Diff::Text(deltas)) => {
                let (added, removed) = text_size(deltas);
                staged.push((entity, sized(&prefix, added, removed)));
            }
            (Place::Row { entity, prefix }, Diff::List(items)) => {
                let (added, removed) = list_size(items);
                staged.push((entity, sized(&prefix, added, removed)));
            }
            _ => return Err("a kind of change history does not know".to_owned()),
        }
        Ok(())
    }

    /// Tells the changes of `field_states` that need the list `field_ids` of their node, a value
    /// of the node's metadata map. A side of the list the commit did not write is not in its
    /// diffs: it is what the commit left, so the state the diffs are taken on is read, checked
    /// out at the commit when that state holds later or concurrent ones. That is done once for
    /// all the nodes of a commit. Before the commit that creates a node there is no list, and no
    /// way back to one in the diffs either.
    fn tell_listed(
        &self,
        around: &mut Around<'_>,
        last: &Frontiers,
        by_entity: &mut BTreeMap<HistoryEntity, Vec<FieldChange>>,
        unplaced: &mut Vec<FieldChange>,
    ) {
        let listed = std::mem::take(&mut around.listed);
        if listed.is_empty() {
            return;
        }
        let diffed = self.replay.as_ref().unwrap_or(&self.doc.doc);
        let elsewhere = diffed.oplog_frontiers() != *last;
        let reached = if elsewhere {
            diffed
                .checkout(last)
                .map_err(|err| format!("the library cannot check it out: {err}"))
        } else {
            Ok(())
        };
        let lists: Vec<Placed<Option<ValueOrContainer>>> = listed
            .iter()
            .map(|change| {
                reached.clone()?;
                match diffed.get_container(change.meta.clone()) {
                    Some(Container::Map(node)) => Ok(node.get("field_ids")),
                    _ => Err("its node has no metadata map".to_owned()),
                }
            })
            .collect();
        // The state was at its latest version before, so the library has no reason to refuse to
        // return to it; if it does, these changes are listed as unplaced.
        let restored = if elsewhere {
            diffed
                .try_checkout_to_latest()
                .map_err(|err| format!("the library cannot check it out again: {err}"))
        } else {
            Ok(())
        };
        let mut left_out = 0;
        for (change, list) in listed.into_iter().zip(lists) {
            let told = restored.clone().and(list).and_then(|after| {
                // The metadata map of a node is named by the operation that created the node.
                let created = matches!(&change.meta, ContainerID::Normal { peer, counter, .. }
                    if *peer == around.first.peer && *counter >= around.first.counter);
                let before = if created {
                    None
                } else {
                    list_on(around.back.get(&change.meta).copied(), after.as_ref())
                };
                let mut changes = Vec::new();
                enabled_field_changes(&change.entries, before, after.as_ref(), &mut changes)?;
                Ok(changes)
            });
            match told {
                Ok(changes) => by_entity.entry(change.entity).or_default().extend(changes),
                Err(reason) if unplaced.len() < MAX_UNPLACED_CONTAINERS => {
                    unplaced.push(unplaced_container(&change.container, reason));
                }
                Err(_) => left_out += 1,
            }
        }
        if left_out > 0 {
            unplaced.push(FieldChange::values(
                "\u{2026}",
                serde_json::Value::Null,
                format!("{left_out} more containers were not described").into(),
            ));
        }
    }

    fn node_of(&self, tree_id: loro::TreeID) -> Placed<NodeId> {
        self.doc
            .by_tree
            .get(&tree_id)
            .copied()
            .ok_or_else(|| format!("tree node {}@{} has no ID", tree_id.peer, tree_id.counter))
    }

    fn parent_value(&self, parent: TreeParentId) -> Placed<serde_json::Value> {
        Ok(match parent {
            TreeParentId::Node(tree_id) => {
                serde_json::Value::String(self.node_of(tree_id)?.to_string())
            }
            _ => serde_json::Value::Null,
        })
    }

    /// The `parent` and `position` fields of a node's creation, move or removal from the tree.
    fn tree_changes(
        &self,
        action: &TreeExternalDiff,
        changes: &mut Vec<FieldChange>,
    ) -> Placed<()> {
        let number = |index: &usize| serde_json::Value::from(*index as u64);
        match action {
            TreeExternalDiff::Create { parent, index, .. } => {
                changes.push(FieldChange::values(
                    "parent",
                    serde_json::Value::Null,
                    self.parent_value(*parent)?,
                ));
                changes.push(FieldChange::values(
                    "position",
                    serde_json::Value::Null,
                    number(index),
                ));
            }
            TreeExternalDiff::Move {
                parent,
                index,
                old_parent,
                old_index,
                ..
            } => {
                if parent != old_parent {
                    changes.push(FieldChange::values(
                        "parent",
                        self.parent_value(*old_parent)?,
                        self.parent_value(*parent)?,
                    ));
                }
                if parent != old_parent || index != old_index {
                    changes.push(FieldChange::values(
                        "position",
                        number(old_index),
                        number(index),
                    ));
                }
            }
            TreeExternalDiff::Delete {
                old_parent,
                old_index,
            } => {
                changes.push(FieldChange::values(
                    "parent",
                    self.parent_value(*old_parent)?,
                    serde_json::Value::Null,
                ));
                changes.push(FieldChange::values(
                    "position",
                    number(old_index),
                    serde_json::Value::Null,
                ));
                changes.push(FieldChange::values(
                    "in_tree",
                    serde_json::Value::Bool(true),
                    serde_json::Value::Bool(false),
                ));
            }
        }
        Ok(())
    }

    fn place(&mut self, container: &ContainerID) -> Placed<Place> {
        if let Some(place) = self.places.get(container) {
            return place.clone();
        }
        let place = self.resolve(container);
        self.places.insert(container.clone(), place.clone());
        place
    }

    fn resolve(&self, container: &ContainerID) -> Placed<Place> {
        let path = self
            .doc
            .doc
            .get_path_to_container(container)
            .ok_or("it has no place in the document")?;
        if path.len() > MAX_PATH_DEPTH {
            return Err(format!("nested deeper than {MAX_PATH_DEPTH} containers"));
        }
        let key = |index: &Index| match index {
            Index::Key(key) => Ok(key.to_string()),
            _ => Err("a path step that is not a key".to_owned()),
        };
        let root = key(&path.first().ok_or("an empty path")?.1)?;
        let prefix_from = |from: usize| -> Placed<String> {
            Ok(path[from..]
                .iter()
                .map(|(_, step)| key(step))
                .collect::<Placed<Vec<_>>>()?
                .join("."))
        };
        let row_id = |what: &str| -> Placed<String> {
            path.get(1)
                .map(|(_, step)| key(step))
                .transpose()?
                .ok_or_else(|| what.to_owned())
        };
        let row = |entity: HistoryEntity| -> Placed<Place> {
            Ok(Place::Row {
                entity,
                prefix: prefix_from(2)?,
            })
        };
        Ok(match root.as_str() {
            "peers" => Place::Skipped,
            "meta" => Place::Row {
                entity: HistoryEntity::Workspace(self.workspace),
                prefix: prefix_from(1)?,
            },
            "tree" if path.len() == 1 => Place::Tree,
            "tree" => match path[1].1 {
                Index::Node(tree_id) => Place::Row {
                    entity: HistoryEntity::Node(self.node_of(tree_id)?),
                    prefix: prefix_from(2)?,
                },
                _ => return Err("a tree path step that is not a node".to_owned()),
            },
            "people" | "workflows" | "fields" | "views" | "dependencies" if path.len() == 1 => {
                Place::Rows
            }
            "people" => row(HistoryEntity::Person(
                row_id("a person row without an ID")?
                    .parse()
                    .map_err(|_| "the row key is not a person ID")?,
            ))?,
            "workflows" => row(HistoryEntity::Workflow(
                row_id("a workflow row without an ID")?
                    .parse()
                    .map_err(|_| "the row key is not a workflow ID")?,
            ))?,
            "fields" => row(HistoryEntity::Field(
                row_id("a field row without an ID")?
                    .parse()
                    .map_err(|_| "the row key is not a field ID")?,
            ))?,
            "views" => row(HistoryEntity::View(
                row_id("a view row without an ID")?
                    .parse()
                    .map_err(|_| "the row key is not a view ID")?,
            ))?,
            "dependencies" => row(HistoryEntity::Dependency(
                row_id("a dependency row without an ID")?
                    .parse()
                    .map_err(|_| "the row key is not a dependency ID")?,
            ))?,
            _ => return Err("a root container history does not know".to_owned()),
        })
    }
}

impl Iterator for HistoryWalk<'_> {
    type Item = Result<HistoryRecord>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(record) = self.buffer.pop_front() {
                return Some(Ok(record));
            }
            if self.commits.as_slice().is_empty() {
                return None;
            }
            let records = self.next_commit();
            self.buffer.extend(records);
        }
    }
}

/// The change that lists a container history cannot describe, with why.
fn unplaced_container(container: &ContainerID, reason: String) -> FieldChange {
    let mut name = format!("{container:?}");
    name.truncate(
        name.char_indices()
            .nth(MAX_CONTAINER_NAME)
            .map_or(name.len(), |(at, _)| at),
    );
    FieldChange::values(name, serde_json::Value::Null, reason.into())
}

/// A root map of rows holds nothing but the rows' containers.
fn ensure_only_rows(delta: &MapDelta<'_>) -> Placed<()> {
    for (key, new) in &delta.updated {
        if matches!(new, Some(ValueOrContainer::Value(_))) {
            return Err(format!("{key} is a plain value, not a row"));
        }
    }
    Ok(())
}

/// `value` as JSON, for a value of the shapes Keel writes: at most [`MAX_HISTORY_VALUE_DEPTH`]
/// levels deep and [`MAX_HISTORY_VALUE_SIZE`] in size (nodes plus the UTF-8 bytes of strings and
/// of map keys), so the conversion recurses a bounded number of times and builds a bounded value
/// whatever the value holds. A map whose entries and keys alone do not fit is refused before its
/// entries are collected; otherwise a value over both limits reports the first it meets, in key
/// order.
fn history_json(value: &LoroValue, depth: usize, budget: &mut usize) -> Placed<serde_json::Value> {
    if depth > MAX_HISTORY_VALUE_DEPTH {
        return Err(format!(
            "a value nested deeper than {MAX_HISTORY_VALUE_DEPTH} levels"
        ));
    }
    let cost = 1 + match value {
        LoroValue::String(text) => text.len(),
        _ => 0,
    };
    *budget = budget.checked_sub(cost).ok_or_else(too_large)?;
    Ok(match value {
        LoroValue::Null => serde_json::Value::Null,
        LoroValue::Bool(flag) => serde_json::Value::Bool(*flag),
        LoroValue::I64(number) => serde_json::Value::from(*number),
        LoroValue::Double(number) => serde_json::Number::from_f64(*number)
            .map(serde_json::Value::Number)
            .ok_or("a number that is not finite")?,
        LoroValue::String(text) => serde_json::Value::String(text.to_string()),
        LoroValue::List(items) => serde_json::Value::Array(
            items
                .iter()
                .map(|item| history_json(item, depth + 1, budget))
                .collect::<Placed<Vec<_>>>()?,
        ),
        LoroValue::Map(entries) => {
            // Each entry costs at least its own node, which its conversion charges, and its key,
            // which is charged here; a map that cannot afford that is refused before anything
            // is collected or sorted.
            let key_bytes = entries
                .keys()
                .try_fold(0_usize, |total, key| total.checked_add(key.len()))
                .ok_or_else(too_large)?;
            let minimum = key_bytes.checked_add(entries.len()).ok_or_else(too_large)?;
            if minimum > *budget {
                return Err(too_large());
            }
            *budget -= key_bytes;
            // In key order, so that a value over both limits always reports the same one.
            let mut sorted: Vec<_> = entries.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            let mut object = serde_json::Map::new();
            for (key, entry) in sorted {
                object.insert(key.clone(), history_json(entry, depth + 1, budget)?);
            }
            serde_json::Value::Object(object)
        }
        LoroValue::Binary(_) | LoroValue::Container(_) => {
            return Err("a value that is not plain data".to_owned());
        }
    })
}

/// The containers an operation creates, which are inside the container it is on: a container put
/// in a map or a list, or the metadata map of a tree node.
pub(crate) fn created_by(content: &JsonOpContent) -> Vec<ContainerID> {
    let container = |value: &LoroValue| match value {
        LoroValue::Container(id) => Some(id.clone()),
        _ => None,
    };
    match content {
        JsonOpContent::Map(JsonMapOp::Insert { value, .. })
        | JsonOpContent::MovableList(JsonMovableListOp::Set { value, .. }) => {
            container(value).into_iter().collect()
        }
        JsonOpContent::List(JsonListOp::Insert { value, .. })
        | JsonOpContent::MovableList(JsonMovableListOp::Insert { value, .. }) => {
            value.iter().filter_map(container).collect()
        }
        JsonOpContent::Tree(JsonTreeOp::Create { target, .. }) => vec![ContainerID::new_normal(
            ID::new(target.peer, target.counter),
            ContainerType::Map,
        )],
        _ => Vec::new(),
    }
}

fn plain(value: Option<&ValueOrContainer>) -> Placed<Option<serde_json::Value>> {
    match value {
        Some(ValueOrContainer::Value(value)) => {
            let mut budget = MAX_HISTORY_VALUE_SIZE;
            history_json(value, 1, &mut budget).map(Some)
        }
        _ => Ok(None),
    }
}

/// The changed keys of one map: the new value from the diff to the commit, the old one from
/// the diff back to the state before it. A key that holds a container is the container's own
/// business; a key whose value is the same on both sides changed nothing.
fn map_changes(
    delta: &MapDelta<'_>,
    old: Option<&MapDelta<'_>>,
    prefix: &str,
    changes: &mut Vec<FieldChange>,
) -> Placed<()> {
    let named = |key: &str| {
        if prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{prefix}.{key}")
        }
    };
    let mut keys: Vec<_> = delta.updated.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    for (key, new) in keys {
        if matches!(new, Some(ValueOrContainer::Container(_))) {
            continue;
        }
        let key: &str = key;
        if AUDIT_KEYS.contains(&key) {
            continue;
        }
        let new = plain(new.as_ref())?;
        let old = plain(
            old.and_then(|old| old.updated.get(key))
                .and_then(Option::as_ref),
        )?;
        if key == "deleted_at" {
            let (was, is) = (old.is_some(), new.is_some());
            if was != is {
                changes.push(FieldChange::values(
                    named("deleted"),
                    serde_json::Value::Bool(was),
                    serde_json::Value::Bool(is),
                ));
            }
            continue;
        }
        if old == new {
            continue;
        }
        changes.push(FieldChange::values(
            named(key),
            old.unwrap_or(serde_json::Value::Null),
            new.unwrap_or(serde_json::Value::Null),
        ));
    }
    Ok(())
}

/// What `field_ids` holds on the side a diff of a node's metadata map leads to: what the diff
/// writes there, or, when it does not write the list, `otherwise`.
fn list_on<'a>(
    diff: Option<&'a Diff<'_>>,
    otherwise: Option<&'a ValueOrContainer>,
) -> Option<&'a ValueOrContainer> {
    match diff {
        Some(Diff::Map(delta)) => delta
            .updated
            .get("field_ids")
            .map_or(otherwise, Option::as_ref),
        _ => otherwise,
    }
}

/// The fields a stored `field_ids` value names. The commit that is being described need not hold
/// the list, so what is done with it does not grow with it: a list over
/// [`MAX_HISTORY_VALUE_SIZE`] (itself, its entries and the bytes of those that are text) is
/// refused, having been read only that far and with no entry parsed.
fn named_fields(value: Option<&ValueOrContainer>) -> Placed<HashSet<FieldId>> {
    let Some(ValueOrContainer::Value(LoroValue::List(ids))) = value else {
        return Ok(HashSet::new());
    };
    let mut budget = MAX_HISTORY_VALUE_SIZE - 1;
    for entry in ids.iter() {
        let cost = 1 + entry_text(entry).map_or(0, str::len);
        budget = budget
            .checked_sub(cost)
            .ok_or_else(|| format!("the list field_ids of its node is {}", too_large()))?;
    }
    Ok(ids
        .iter()
        .filter_map(|entry| entry_text(entry)?.parse().ok())
        .collect())
}

/// The text of one entry of a stored list.
fn entry_text(entry: &LoroValue) -> Option<&str> {
    #[cfg(test)]
    tests::LIST_ENTRIES_READ.with(|read| read.set(read.get() + 1));
    match entry {
        LoroValue::String(text) => Some(text.as_str()),
        _ => None,
    }
}

/// The entries a commit wrote in a project's `field_states` map, by key, or `None` for a map
/// that holds anything but text and `false`, which is then told as it is stored.
fn field_entries(delta: &MapDelta<'_>, old: Option<&MapDelta<'_>>) -> Option<Vec<Entry>> {
    // `Some(None)` for a key without a value, `None` for a value of another shape.
    let entry = |value: Option<&ValueOrContainer>| match value {
        None => Some(None),
        Some(ValueOrContainer::Value(LoroValue::String(_))) => Some(Some(true)),
        Some(ValueOrContainer::Value(LoroValue::Bool(false))) => Some(Some(false)),
        Some(_) => None,
    };
    let mut keys: Vec<_> = delta.updated.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    keys.into_iter()
        .map(|(key, new)| {
            let before = old
                .and_then(|old| old.updated.get(key))
                .and_then(Option::as_ref);
            Some((key.to_string(), entry(before)?, entry(new.as_ref())?))
        })
        .collect()
}

/// The changes of a project's `field_states` map as the fields it enables and disables: one
/// `field_ids.<field>` per field, `true` for enabled and `null` for not, like a member of a set.
/// Each side of a commit reads as the field's entry there or, without one, as whether the list
/// `field_ids` named the field there (`list_before`, `list_after`); a field that reads alike on
/// both is no change, whatever the commit wrote. A list is read only for a side some field has no
/// entry on.
fn enabled_field_changes(
    entries: &[Entry],
    list_before: Option<&ValueOrContainer>,
    list_after: Option<&ValueOrContainer>,
    changes: &mut Vec<FieldChange>,
) -> Placed<()> {
    let listed_before =
        named_fields(list_before.filter(|_| entries.iter().any(|(_, was, _)| was.is_none())))?;
    let listed_after =
        named_fields(list_after.filter(|_| entries.iter().any(|(_, _, is)| is.is_none())))?;
    for (key, was, is) in entries {
        let field = key.parse::<FieldId>().ok();
        let named = |list: &HashSet<FieldId>| field.is_some_and(|field| list.contains(&field));
        let was = was.unwrap_or_else(|| named(&listed_before));
        let is = is.unwrap_or_else(|| named(&listed_after));
        if was != is {
            let member = |enabled: bool| {
                if enabled {
                    serde_json::Value::Bool(true)
                } else {
                    serde_json::Value::Null
                }
            };
            changes.push(FieldChange::values(
                format!("field_ids.{key}"),
                member(was),
                member(is),
            ));
        }
    }
    Ok(())
}

/// The change of a text or a list that gained `added` and lost `removed`; none when it did not
/// change.
fn sized(field: &str, added: usize, removed: usize) -> Vec<FieldChange> {
    if added == 0 && removed == 0 {
        return Vec::new();
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    vec![FieldChange::sized(
        field,
        SizeDelta {
            added: count(added),
            removed: count(removed),
        },
    )]
}

/// The characters a text diff adds and removes.
fn text_size(deltas: &[TextDelta]) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for delta in deltas {
        match delta {
            TextDelta::Insert { insert, .. } => added += insert.chars().count(),
            TextDelta::Delete { delete } => removed += delete,
            TextDelta::Retain { .. } => {}
        }
    }
    (added, removed)
}

/// The entries a list diff adds and removes.
fn list_size(items: &[ListDiffItem]) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for item in items {
        match item {
            ListDiffItem::Insert { insert, .. } => added += insert.len(),
            ListDiffItem::Delete { delete } => removed += delete,
            ListDiffItem::Retain { .. } => {}
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use keel_domain::{FixedClock, SeededIdSource};

    use super::*;

    thread_local! {
        /// How many entries of stored lists this thread has looked at.
        pub(super) static LIST_ENTRIES_READ: Cell<usize> = const { Cell::new(0) };
    }

    fn numbered(n: usize) -> String {
        format!("01900000-0000-7000-8000-{n:012x}")
    }

    /// A document whose one node has a `field_ids` list of `length` fields, after which
    /// `commits` commits each give another field its first entry.
    fn with_field_list(length: usize, commits: usize) -> WorkspaceDoc {
        let mut doc = WorkspaceDoc::new(
            numbered(1).parse().unwrap(),
            &SeededIdSource::new(7),
            &FixedClock::new(Timestamp::from_millis(1_760_000_000_000)),
        )
        .unwrap();
        let other = loro::LoroDoc::new();
        other.import(&doc.export_snapshot().unwrap()).unwrap();
        let held = other.oplog_vv();
        let tree = other.get_tree(TREE);
        tree.enable_fractional_index(0);
        let meta = tree.get_meta(tree.create(None).unwrap()).unwrap();
        meta.insert("id", numbered(2)).unwrap();
        let list: Vec<String> = (0..length).map(|n| numbered(1_000_000 + n)).collect();
        meta.insert("field_ids", LoroValue::from(list)).unwrap();
        other.set_next_commit_message("list");
        other.commit();
        for n in 0..commits {
            meta.ensure_mergeable_map(FIELD_STATES)
                .unwrap()
                .insert(&numbered(n), "80")
                .unwrap();
            other.set_next_commit_message(&n.to_string());
            other.commit();
        }
        let update = other.export(ExportMode::updates(&held)).unwrap();
        doc.import(&update).unwrap();
        doc
    }

    #[test]
    fn a_long_field_list_is_read_no_further_than_the_value_limit_for_each_commit() {
        // The list, then one node and 36 bytes for each ID: one entry more than fits.
        let read_of_one = (MAX_HISTORY_VALUE_SIZE - 1) / 37 + 1;
        for length in [10_000, 100_000] {
            let doc = with_field_list(length, 20);
            LIST_ENTRIES_READ.with(|read| read.set(0));
            let unplaced = doc
                .history_walk()
                .unwrap()
                .map(Result::unwrap)
                .filter(|record| record.entity == HistoryEntity::Unplaced)
                .flat_map(|record| record.changes)
                .filter(|change| change.new.to_string().contains("the list field_ids"))
                .count();
            assert_eq!(unplaced, 20, "{length}");
            let read = LIST_ENTRIES_READ.with(Cell::get);
            assert_eq!(read, 20 * read_of_one, "{length}");
        }
    }

    fn map(entries: impl IntoIterator<Item = (String, LoroValue)>) -> LoroValue {
        LoroValue::from(entries.into_iter().collect::<HashMap<_, _>>())
    }

    #[test]
    fn a_map_charges_its_nodes_and_the_bytes_of_its_keys_once() {
        let value = map([
            ("ab".to_owned(), LoroValue::Null),
            ("c".to_owned(), LoroValue::from("xyz")),
            ("d".to_owned(), LoroValue::from(vec![LoroValue::from(1)])),
        ]);
        // The map, three entries, the text's bytes, the list's one item and three key bytes.
        let cost = 1 + 3 + 3 + 1 + 4;
        let mut budget = cost;
        let json = history_json(&value, 1, &mut budget).unwrap();
        assert_eq!(json, serde_json::json!({"ab": null, "c": "xyz", "d": [1]}));
        assert_eq!(budget, 0);

        let mut short = cost - 1;
        assert!(history_json(&value, 1, &mut short).is_err());
    }

    #[test]
    fn a_map_whose_keys_alone_exceed_the_budget_is_refused() {
        // Nodes alone fit, nodes and keys together do not.
        let count = MAX_HISTORY_VALUE_SIZE / 4;
        let value = map((0..count).map(|at| (format!("{at:05}"), LoroValue::Null)));
        let mut budget = MAX_HISTORY_VALUE_SIZE;
        let err = history_json(&value, 1, &mut budget).unwrap_err();
        assert!(err.contains("a value larger than 65536"), "{err}");
    }

    #[test]
    fn a_map_that_cannot_afford_its_entries_is_refused_before_they_are_read() {
        // Read on, the entry would be refused as too deep; the size is what is reported.
        let value = map([("key".to_owned(), LoroValue::Null)]);
        let mut budget = 1;
        let err = history_json(&value, MAX_HISTORY_VALUE_DEPTH, &mut budget).unwrap_err();
        assert!(err.contains("a value larger than"), "{err}");
        assert_eq!(budget, 0, "nothing past the map's own node is charged");
    }
}

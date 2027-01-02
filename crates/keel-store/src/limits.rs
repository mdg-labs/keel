//! What an update may nest. Readers skip any shape they cannot read, but the cost of deep
//! structure is paid before a reader sees it: the library diffs nested containers in time and
//! memory that grow faster than their depth, on every derivation of the history, also for a
//! structure the same update removes again. So an update that nests deeper than Keel writes is
//! refused before it is taken in (ARCHITECTURE.md section 4.1).
//!
//! A tree move is refused when the tree it is in did not create the node it names. The library
//! holds the parent of a node and the node a delete names to that, but not the node a move names,
//! and such a move puts that node's meta map into the tree: a container can then hold itself, and
//! the library follows it without end when it diffs, in the import and in every later open.
//!
//! Both rules are properties of the update's own operations, of what they build on and of the
//! containers they act on, whose depth never changes, so every replica refuses the same updates.
//!
//! A log can hold such a move all the same (a build without the rule wrote it). The library cannot
//! take a change out again, so [`WorkspaceDoc::check_tree_moves`] refuses the document as a whole
//! in an open, a take-in of other processes' logs, an import that brings a logged change waiting
//! for it into effect, a compaction and a backup. A peek reads the logs without the check: it
//! never diffs, and it returns. The check looks at the trees that another container holds, which
//! are the only ones a loop can pass through: nothing leads back to a tree at the root.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use keel_domain::{MAX_HISTORY_VALUE_DEPTH, WorkspaceId};
use loro::{
    ContainerID, ContainerType, EncodedBlobMode, Frontiers, ID, IdSpan, JsonChange, JsonListOp,
    JsonMapOp, JsonMovableListOp, JsonOp, JsonOpContent, JsonTextOp, JsonTreeOp, LoroDoc,
    LoroValue, VersionVector,
};

use crate::codec::{Reader, Result};
use crate::doc::{META, WorkspaceDoc, check_blob, read_schema_version};
use crate::error::StoreError;
use crate::history::created_by;

/// The most containers on the way from a root to a container, both included: Keel writes four (a
/// status's row in its workflow), the rest is room for a newer client.
const MAX_CONTAINER_DEPTH: usize = 16;

fn invalid(err: impl std::fmt::Display) -> StoreError {
    StoreError::InvalidBlob(err.to_string())
}

fn too_deep_containers() -> StoreError {
    invalid(format!(
        "it nests containers deeper than {MAX_CONTAINER_DEPTH} levels"
    ))
}

impl WorkspaceDoc {
    /// Refuses an update that acts on or creates a container more than
    /// [`MAX_CONTAINER_DEPTH`] levels down, writes a value of lists and maps nested more than
    /// [`MAX_HISTORY_VALUE_DEPTH`] levels deep, moves a node in a tree that did not create it,
    /// leaves the workspace ID or the schema version unreadable, or makes the library panic. It
    /// tries the update on a copy of the document and changes nothing. A blob that is not an
    /// update is left for the import to refuse.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidBlob`] for an update it refuses, and for a damaged blob.
    pub fn check_update(&self, bytes: &[u8]) -> Result<()> {
        check_blob(bytes)?;
        let meta = LoroDoc::decode_import_blob_meta(bytes, false).map_err(invalid)?;
        if !matches!(meta.mode, EncodedBlobMode::Updates) {
            return Ok(());
        }
        let probe = self.doc.fork();
        // The library panics, instead of returning an error, on a mergeable container that is
        // made below itself.
        let Ok(imported) = catch_unwind(AssertUnwindSafe(|| probe.import(bytes))) else {
            // The copy it panicked in panics again when it is dropped.
            drop(catch_unwind(AssertUnwindSafe(move || drop(probe))));
            return Err(invalid("the library cannot take it in"));
        };
        imported.map_err(invalid)?;
        // What no reader can do without: the workspace the document belongs to and its version.
        let meta = probe.get_map(META);
        Reader::new(meta.clone(), "workspace", "meta")
            .parse::<WorkspaceId>("workspace_id")
            .and_then(|_| read_schema_version(&meta))
            .map_err(invalid)?;
        let before = self.doc.oplog_vv();
        let mut changes: Vec<JsonChange> = Vec::new();
        for (peer, end) in probe.oplog_vv().iter() {
            let start = before.get(peer).copied().unwrap_or(0);
            if *end > start {
                changes.extend(probe.export_json_in_id_span(IdSpan::new(*peer, start, *end)));
            }
        }
        // Causal order, so a container is created before an operation acts on it.
        changes.sort_by_key(|change| change.lamport);
        let mut depths = Depths {
            doc: &probe,
            known: HashMap::new(),
        };
        let ops = changes
            .iter()
            .flat_map(|change| change.ops.iter().map(move |op| (change, op)));
        for (change, op) in ops {
            if moves_foreign_node(&probe, change, op) {
                return Err(invalid("it moves a node in a tree that did not create it"));
            }
            let depth = depths.of(&op.container)?;
            let created = created_by(&op.content);
            if !created.is_empty() && depth >= MAX_CONTAINER_DEPTH {
                return Err(too_deep_containers());
            }
            for child in created {
                depths.known.insert(child, depth + 1);
            }
            if written(&op.content).iter().any(|value| too_deep(value)) {
                return Err(invalid(format!(
                    "it nests a value deeper than {MAX_HISTORY_VALUE_DEPTH} levels"
                )));
            }
        }
        Ok(())
    }

    /// Refuses a document in which a change after `since` moves a node in a tree that another
    /// container holds and that did not create the node. It reads only; the operations are
    /// listed for a peer only when such a tree is among what its changes touch.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] naming the move.
    pub(crate) fn check_tree_moves(&self, since: &VersionVector) -> Result<()> {
        for (peer, end) in self.doc.oplog_vv().iter() {
            let start = since.get(peer).copied().unwrap_or(0);
            let len = usize::try_from(end.saturating_sub(start)).unwrap_or(0);
            if len == 0
                || !self
                    .doc
                    .get_changed_containers_in(ID::new(*peer, start), len)
                    .iter()
                    .any(is_held_tree)
            {
                continue;
            }
            for change in self
                .doc
                .export_json_in_id_span(IdSpan::new(*peer, start, *end))
            {
                for op in &change.ops {
                    if is_held_tree(&op.container) && moves_foreign_node(&self.doc, &change, op) {
                        return Err(StoreError::malformed(
                            "tree move",
                            format!("{}@{peer}", op.counter),
                            "it moves a node in a tree that did not create it, which can make a \
                             container hold itself; restore a backup made before it",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Whether `container` is a tree that another container holds, not a root of the document.
fn is_held_tree(container: &ContainerID) -> bool {
    let at_root = matches!(container, ContainerID::Root { .. }) && !container.is_mergeable();
    container.container_type() == ContainerType::Tree && !at_root
}

/// Whether `op`, of `change`, is a tree move of a node that its tree had not created when the
/// move was made: by an operation the move builds on.
fn moves_foreign_node(doc: &LoroDoc, change: &JsonChange, op: &JsonOp) -> bool {
    let JsonOpContent::Tree(JsonTreeOp::Move { target, .. }) = &op.content else {
        return false;
    };
    let made = ID::new(target.peer, target.counter);
    let created_here = made.counter >= 0
        && doc
            .export_json_in_id_span(IdSpan::new(
                made.peer,
                made.counter,
                made.counter.saturating_add(1),
            ))
            .iter()
            .flat_map(|change| &change.ops)
            .any(|other| {
                other.container == op.container
                    && matches!(
                        other.content,
                        JsonOpContent::Tree(JsonTreeOp::Create { .. })
                    )
            });
    let built_on = || {
        (made.peer == change.id.peer && made.counter < op.counter)
            || doc
                .frontiers_to_vv(&Frontiers::from(change.deps.clone()))
                .is_some_and(|seen| seen.includes_id(made))
    };
    !(created_here && built_on())
}

/// How deep the containers of a document lie, found from how each was created, which no later
/// operation changes.
struct Depths<'a> {
    doc: &'a LoroDoc,
    known: HashMap<ContainerID, usize>,
}

impl Depths<'_> {
    /// The depth of `container` (a root is 1), an error past [`MAX_CONTAINER_DEPTH`]. It climbs
    /// at most that many containers.
    fn of(&mut self, container: &ContainerID) -> Result<usize> {
        let mut unknown = Vec::new();
        let mut at = container.clone();
        let above = loop {
            if let Some(depth) = self.known.get(&at) {
                break *depth;
            }
            let parent = match &at {
                ContainerID::Root { .. } => {
                    let Some((parent, _, _)) = at.parse_mergeable() else {
                        self.known.insert(at.clone(), 1);
                        break 1;
                    };
                    parent
                }
                ContainerID::Normal { peer, counter, .. } => self
                    .doc
                    .export_json_in_id_span(IdSpan::new(*peer, *counter, counter.saturating_add(1)))
                    .into_iter()
                    .flat_map(|change| change.ops)
                    .find(|op| created_by(&op.content).contains(&at))
                    .map(|op| op.container)
                    .ok_or_else(|| invalid("it acts on a container nothing creates"))?,
            };
            unknown.push(at);
            if unknown.len() >= MAX_CONTAINER_DEPTH {
                return Err(too_deep_containers());
            }
            at = parent;
        };
        let depth = above + unknown.len();
        if depth > MAX_CONTAINER_DEPTH {
            return Err(too_deep_containers());
        }
        for (below, container) in unknown.into_iter().rev().enumerate() {
            self.known.insert(container, above + below + 1);
        }
        Ok(depth)
    }
}

/// The values an operation writes.
fn written(content: &JsonOpContent) -> Vec<&LoroValue> {
    match content {
        JsonOpContent::Map(JsonMapOp::Insert { value, .. })
        | JsonOpContent::MovableList(JsonMovableListOp::Set { value, .. }) => vec![value],
        JsonOpContent::List(JsonListOp::Insert { value, .. })
        | JsonOpContent::MovableList(JsonMovableListOp::Insert { value, .. }) => {
            value.iter().collect()
        }
        JsonOpContent::Text(JsonTextOp::Mark { style_value, .. }) => vec![style_value],
        _ => Vec::new(),
    }
}

/// Whether lists and maps are nested deeper in `value` than [`MAX_HISTORY_VALUE_DEPTH`] levels,
/// the value itself being one. It does not recurse.
fn too_deep(value: &LoroValue) -> bool {
    let mut left = vec![(value, 1)];
    while let Some((value, depth)) = left.pop() {
        if depth > MAX_HISTORY_VALUE_DEPTH {
            return true;
        }
        match value {
            LoroValue::List(items) => left.extend(items.iter().map(|item| (item, depth + 1))),
            LoroValue::Map(entries) => {
                left.extend(entries.values().map(|entry| (entry, depth + 1)));
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use keel_domain::{FixedClock, SeededIdSource, Timestamp};
    use loro::{
        ContainerTrait, ExportMode, LoroList, LoroMap, LoroMovableList, LoroText, LoroTree, TreeID,
        TreeParentId,
    };

    use super::*;
    use crate::doc::TREE;

    /// The peer the forged changes are made by.
    const THEIRS: u64 = 9;

    fn workspace() -> WorkspaceDoc {
        WorkspaceDoc::new(
            "01900000-0000-7000-8000-000000000001".parse().unwrap(),
            &SeededIdSource::new(7),
            &FixedClock::new(Timestamp::from_millis(1_760_000_000_000)),
        )
        .unwrap()
    }

    /// A copy of `doc` that writes as [`THEIRS`].
    fn copy_of(doc: &WorkspaceDoc) -> LoroDoc {
        let copy = LoroDoc::new();
        copy.import(&doc.doc.export(ExportMode::Snapshot).unwrap())
            .unwrap();
        copy.set_peer_id(THEIRS).unwrap();
        copy
    }

    /// The update a copy of `base` sends after it wrote what `write` does and then had each of
    /// its operations changed by `forge`, which gets what `write` returned. The error is the
    /// library's, for operations it does not take in.
    fn forged<T>(
        base: &WorkspaceDoc,
        write: impl FnOnce(&LoroDoc) -> T,
        forge: impl Fn(&T, &mut JsonOp),
    ) -> std::result::Result<Vec<u8>, String> {
        let theirs = copy_of(base);
        let before = theirs.oplog_vv();
        let made = write(&theirs);
        theirs.commit();
        let mut json = theirs
            .export_json_updates_without_peer_compression(&before, &theirs.oplog_vv())
            .unwrap();
        for change in &mut json.changes {
            // Only the changes of the forger's own peer: the rest the base holds.
            assert_eq!(change.id.peer, THEIRS);
            for op in &mut change.ops {
                forge(&made, op);
            }
        }
        let other = copy_of(base);
        // Detached, so that the copy only logs what it could not apply.
        other.detach();
        other
            .import_json_updates(json)
            .map_err(|err| err.to_string())?;
        Ok(other.export(ExportMode::updates(&before)).unwrap())
    }

    fn tree_below(map: &LoroMap) -> LoroTree {
        let tree = map.insert_container("below", LoroTree::new()).unwrap();
        tree.enable_fractional_index(0);
        tree
    }

    /// A move of one new node of `tree` below another.
    fn some_move(tree: &LoroTree) {
        tree.enable_fractional_index(0);
        let parent = tree.create(None).unwrap();
        let child = tree.create(None).unwrap();
        tree.mov(child, parent).unwrap();
    }

    fn node_of(map: &LoroMap) -> TreeID {
        let ContainerID::Normal { peer, counter, .. } = map.id() else {
            panic!("a map an operation made");
        };
        TreeID::new(peer, counter)
    }

    fn retarget(to: &TreeID, op: &mut JsonOp) {
        if let JsonOpContent::Tree(JsonTreeOp::Move { target, .. }) = &mut op.content {
            *target = *to;
        }
    }

    fn refusal(doc: &WorkspaceDoc, blob: &[u8]) -> String {
        match doc.check_update(blob) {
            Err(StoreError::InvalidBlob(why)) => why,
            other => panic!("not refused: {other:?}"),
        }
    }

    type Write = fn(&LoroDoc, TreeID) -> TreeID;

    /// Every operation that names another container or node, forged to name one that would
    /// hold itself. Keel refuses the first group and the library the second.
    #[test]
    #[allow(clippy::too_many_lines)] // one case per operation kind
    fn no_operation_the_check_accepts_makes_a_container_hold_itself() {
        let mut doc = workspace();
        let unseen_by_them = copy_of(&doc);
        let local = doc.doc.get_tree(TREE);
        local.enable_fractional_index(0);
        let node = local.create(None).unwrap();
        doc.doc.commit();

        let kinds: [(&str, Write); 4] = [
            ("a tree move of the node above the tree", |theirs, node| {
                some_move(&tree_below(&theirs.get_tree(TREE).get_meta(node).unwrap()));
                node
            }),
            ("a tree move of a map above the tree", |theirs, _| {
                let map = theirs
                    .get_map("meta")
                    .insert_container("m", LoroMap::new())
                    .unwrap();
                some_move(&tree_below(&map));
                node_of(&map)
            }),
            ("a tree move of an ID nothing has yet", |theirs, _| {
                some_move(&tree_below(&theirs.get_map("meta")));
                TreeID::new(THEIRS, 1_000_000)
            }),
            (
                "a tree move into the root tree of a node of a tree below",
                |theirs, _| {
                    let below = tree_below(&theirs.get_map("meta"));
                    let theirs_node = below.create(None).unwrap();
                    some_move(&theirs.get_tree(TREE));
                    theirs_node
                },
            ),
        ];
        for (kind, write) in kinds {
            let blob = forged(&doc, |theirs| write(theirs, node), retarget).unwrap();
            assert!(refusal(&doc, &blob).contains("did not create"), "{kind}");
        }

        // A node of the same tree that the move does not build on.
        let earlier =
            WorkspaceDoc::from_snapshot(&unseen_by_them.export(ExportMode::Snapshot).unwrap())
                .unwrap();
        let blob = forged(
            &earlier,
            |theirs| some_move(&theirs.get_tree(TREE)),
            |(), op| retarget(&node, op),
        )
        .unwrap();
        assert!(refusal(&doc, &blob).contains("did not create"), "unseen");

        // A mergeable container whose parent is the container an operation on it makes.
        let blob = forged(
            &doc,
            |theirs| {
                theirs
                    .get_map("meta")
                    .insert_container("m", LoroMap::new())
                    .unwrap()
                    .id()
            },
            |made, op| {
                op.container = ContainerID::new_mergeable(made, "k", ContainerType::Map);
            },
        )
        .unwrap();
        assert!(refusal(&doc, &blob).contains("cannot take it in"));

        // What the library refuses by itself.
        let library = |what: &str, result: std::result::Result<Vec<u8>, String>| {
            assert!(result.is_err(), "{what}: the library takes it in");
        };
        library(
            "a tree delete of a node of another tree",
            forged(
                &doc,
                |theirs| {
                    let below = tree_below(&theirs.get_map("meta"));
                    let own = below.create(None).unwrap();
                    below.delete(own).unwrap();
                },
                |(), op| {
                    if let JsonOpContent::Tree(JsonTreeOp::Delete { target }) = &mut op.content {
                        *target = node;
                    }
                },
            ),
        );
        for moved in [false, true] {
            library(
                "a tree create or move below a node of another tree",
                forged(
                    &doc,
                    |theirs| {
                        let below = tree_below(&theirs.get_map("meta"));
                        if moved {
                            some_move(&below);
                        } else {
                            let parent = below.create(None).unwrap();
                            below.create(TreeParentId::Node(parent)).unwrap();
                        }
                    },
                    |(), op| {
                        if let JsonOpContent::Tree(
                            JsonTreeOp::Create {
                                parent: parent @ Some(_),
                                ..
                            }
                            | JsonTreeOp::Move {
                                parent: parent @ Some(_),
                                ..
                            },
                        ) = &mut op.content
                        {
                            *parent = Some(node);
                        }
                    },
                ),
            );
        }
        for set in [false, true] {
            library(
                "a movable list move or set of an element of another list",
                forged(
                    &doc,
                    |theirs| {
                        let meta = theirs.get_map("meta");
                        let outer = meta
                            .insert_container("outer", LoroMovableList::new())
                            .unwrap();
                        let map = outer.insert_container(0, LoroMap::new()).unwrap();
                        theirs.commit();
                        let element = theirs.oplog_frontiers().iter().next().unwrap();
                        let lamport = theirs.get_change(element).unwrap().lamport
                            + u32::try_from(element.counter).unwrap()
                            - u32::try_from(theirs.get_change(element).unwrap().id.counter)
                                .unwrap();
                        let inner = map
                            .insert_container("inner", LoroMovableList::new())
                            .unwrap();
                        inner.insert(0, 1).unwrap();
                        inner.insert(1, 2).unwrap();
                        if set {
                            inner.set(0, 3).unwrap();
                        } else {
                            inner.mov(0, 1).unwrap();
                        }
                        loro::IdLp::new(element.peer, lamport)
                    },
                    |element, op| {
                        if let JsonOpContent::MovableList(
                            JsonMovableListOp::Move { elem_id, .. }
                            | JsonMovableListOp::Set { elem_id, .. },
                        ) = &mut op.content
                        {
                            *elem_id = *element;
                        }
                    },
                ),
            );
        }
        let above = ContainerID::new_normal(ID::new(node.peer, node.counter), ContainerType::Map);
        for list in ["map", "list", "movable list", "text mark"] {
            library(
                "a value that names a container that is there already",
                forged(
                    &doc,
                    |theirs| {
                        let meta = theirs.get_map("meta");
                        match list {
                            "map" => meta.insert("v", 1).unwrap(),
                            "list" => meta
                                .insert_container("l", LoroList::new())
                                .unwrap()
                                .insert(0, 1)
                                .unwrap(),
                            "movable list" => meta
                                .insert_container("l", LoroMovableList::new())
                                .unwrap()
                                .insert(0, 1)
                                .unwrap(),
                            _ => {
                                let text = meta.insert_container("t", LoroText::new()).unwrap();
                                text.insert(0, "a").unwrap();
                                text.mark(0..1, "bold", true).unwrap();
                            }
                        }
                    },
                    |(), op| {
                        let named = LoroValue::Container(above.clone());
                        match &mut op.content {
                            JsonOpContent::Map(JsonMapOp::Insert { value, .. })
                                if !matches!(value, LoroValue::Container(_)) =>
                            {
                                *value = named;
                            }
                            JsonOpContent::List(JsonListOp::Insert { value, .. })
                            | JsonOpContent::MovableList(JsonMovableListOp::Insert {
                                value, ..
                            }) => *value = vec![named],
                            JsonOpContent::Text(JsonTextOp::Mark { style_value, .. }) => {
                                *style_value = named;
                            }
                            _ => {}
                        }
                    },
                ),
            );
        }

        // The refused updates left the document usable.
        doc.doc.get_map(META).insert("after", 1).unwrap();
        doc.doc.commit();
        doc.export_snapshot().unwrap();
    }

    /// A log is refused for a move in a tree another container holds. A move within such a tree
    /// is taken in, and one in the root tree closes no loop.
    #[test]
    fn a_log_is_refused_only_for_a_move_that_can_close_a_loop() {
        let mut doc = workspace();
        let node = {
            let tree = doc.doc.get_tree(TREE);
            tree.enable_fractional_index(0);
            tree.create(None).unwrap()
        };
        doc.doc.commit();

        let within = forged(
            &doc,
            |theirs| some_move(&tree_below(&theirs.get_map("meta"))),
            |(), _| {},
        )
        .unwrap();
        doc.check_update(&within).unwrap();

        let into_root = forged(
            &doc,
            |theirs| some_move(&theirs.get_tree(TREE)),
            |(), op| retarget(&TreeID::new(THEIRS, 1_000_000), op),
        )
        .unwrap();
        let looping = forged(
            &doc,
            |theirs| some_move(&tree_below(&theirs.get_tree(TREE).get_meta(node).unwrap())),
            |(), op| retarget(&node, op),
        )
        .unwrap();
        for (blob, refused) in [(within, false), (into_root, false), (looping, true)] {
            let mut doc = WorkspaceDoc::from_snapshot(&doc.export_snapshot().unwrap()).unwrap();
            let before = doc.doc.oplog_vv();
            doc.import(&blob).unwrap();
            let checked = doc.check_tree_moves(&before);
            assert_eq!(
                matches!(checked, Err(StoreError::Malformed { .. })),
                refused,
                "{checked:?}"
            );
            assert_eq!(checked.is_err(), refused);
        }
    }
}

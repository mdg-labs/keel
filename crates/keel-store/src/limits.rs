//! What an update may nest. Readers skip any shape they cannot read, but the cost of deep
//! structure is paid before a reader sees it: the library diffs nested containers in time and
//! memory that grow faster than their depth, on every derivation of the history, also for a
//! structure the same update removes again. So an update that nests deeper than Keel writes is
//! refused before it is taken in (ARCHITECTURE.md section 4.1).
//!
//! The rule is a property of the update's own operations and of the containers they act on, whose
//! depth never changes, so every replica refuses the same updates.

use std::collections::HashMap;

use keel_domain::{MAX_HISTORY_VALUE_DEPTH, WorkspaceId};
use loro::{
    ContainerID, EncodedBlobMode, IdSpan, JsonChange, JsonListOp, JsonMapOp, JsonMovableListOp,
    JsonOpContent, JsonTextOp, LoroDoc, LoroValue,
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
    /// [`MAX_HISTORY_VALUE_DEPTH`] levels deep, or leaves the workspace ID or the schema version
    /// unreadable. It tries the update on a copy of the document and changes nothing. A blob that
    /// is not an update is left for the import to refuse.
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
        probe.import(bytes).map_err(invalid)?;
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
        for op in changes.iter().flat_map(|change| &change.ops) {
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

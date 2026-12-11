//! Schema version 1 to 2: a node deleted before descendants were marked (`deleted_with`) keeps
//! its subtree hidden.
//!
//! Version 1 had no mark: a deleted node hid everything below it, and restoring it showed that
//! subtree again. From version 2 a node is deleted when it has a tombstone or a mark, a live
//! node below a deleted one is shown under its nearest live ancestor (which is how a node moved
//! under a deleted node by a concurrent edit reads), and deleting a project marks nothing: a
//! deleted project hides everything below it. The documents of version 1 must keep their
//! meaning, so this step marks every live node that has a deleted ancestor other than a project
//! with the nearest such ancestor: it stays hidden, and restoring that ancestor restores it. A
//! node whose only deleted ancestor is a project gets no mark: the project hides it, as it
//! does after a version 2 `DeleteProject`, and restoring the project restores it. A node below
//! both a deleted epic and a deleted project is marked by the epic and stays deleted when the
//! project is restored.
//!
//! The step is a pure function of the document: two replicas that migrate the same document
//! write the same marks, to registers, so their commits merge to one. It touches no node that
//! is not marked, and it needs no ID or time.

use std::collections::HashMap;

use keel_domain::{NodeEntry, NodeId, NodeKind, WorkspaceRead};

use super::MigrationContext;
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

pub(super) fn apply(doc: &mut WorkspaceDoc, _context: &MigrationContext) -> Result<(), StoreError> {
    let entries = doc.nodes().map_err(|err| StoreError::Malformed {
        entity: "node",
        id: "*".to_owned(),
        reason: err.to_string(),
    })?;
    let by_id: HashMap<NodeId, &NodeEntry> =
        entries.iter().map(|entry| (entry.node.id, entry)).collect();
    let mut marks = Vec::new();
    for entry in &entries {
        if entry.node.tombstone.is_some() {
            continue;
        }
        // A parent loop does not exist in a tree; the bound keeps a damaged one finite.
        let mut at = entry;
        for _ in 0..entries.len() {
            let Some(parent) = at.parent.and_then(|id| by_id.get(&id)) else {
                break;
            };
            if parent.node.tombstone.is_some() && parent.node.kind != NodeKind::Project {
                marks.push((entry.node.id, parent.node.id));
                break;
            }
            at = parent;
        }
    }
    for (node, root) in marks {
        doc.set_mark(node, root)?;
    }
    Ok(())
}

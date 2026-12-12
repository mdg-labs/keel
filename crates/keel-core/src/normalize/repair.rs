//! The repairs of normalization as plans: the writes `keel_domain::analyze` found, read back
//! from the document and cut into commits.

use std::collections::{BTreeMap, HashMap};

use keel_domain::{
    Node, NodeEntry, NodeId, NodeKey, NodeKind, ProjectKey, Renumber, Repairs, Respace, SetCounter,
};
use keel_store::WorkspaceDoc;

use super::Loaded;
use crate::commands::{Plan, rekeyed, rewrite_nodes};
use crate::error::KeelError;

/// The most nodes one repair commit rewrites. A larger repair is several commits; each leaves a
/// document that normalization can continue from.
pub(crate) const MAX_NODES_PER_COMMIT: usize = 500;

fn current(doc: &WorkspaceDoc, id: NodeId) -> Result<Node, KeelError> {
    doc.get_node(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "node",
        id: id.to_string(),
    })
}

/// The item with its new key, and its old key among its aliases.
fn renumbered(doc: &WorkspaceDoc, renumber: &Renumber) -> Result<Node, KeelError> {
    let item = current(doc, renumber.item)?;
    let mut aliases = item.key_aliases.clone();
    if !aliases.contains(&renumber.from) {
        aliases.push(renumber.from.clone());
        aliases.sort();
    }
    Ok(Node {
        key: NodeKey::Item(renumber.to.clone()),
        key_aliases: aliases,
        ..item
    })
}

/// An item whose key is under another prefix than the one its project holds: the project's
/// prefix changed while another replica created the item under the old one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rekey {
    pub item: NodeId,
    /// The prefix of the project the item is in.
    pub prefix: ProjectKey,
}

/// The items, deleted and hidden ones included, whose key is not under the prefix of the project
/// they are in, in node ID order. Command `SetProjectKeyPrefix` rewrites the keys of the items
/// it sees, so a merge is the only way to this state. An item that no chain of parents connects
/// to a project is left to the analysis, which reports it.
pub(crate) fn stale_prefixes(loaded: &Loaded) -> Vec<Rekey> {
    let by_id: HashMap<NodeId, &NodeEntry> = loaded
        .nodes()
        .iter()
        .map(|entry| (entry.node.id, entry))
        .collect();
    let mut entries: Vec<&NodeEntry> = loaded.nodes().iter().collect();
    entries.sort_by_key(|entry| entry.node.id);
    let mut found = Vec::new();
    for entry in entries {
        let NodeKey::Item(key) = &entry.node.key else {
            continue;
        };
        let mut top = entry;
        let mut hops = 0;
        while let Some(parent) = top.parent.and_then(|id| by_id.get(&id)) {
            top = parent;
            hops += 1;
            if hops > by_id.len() {
                break;
            }
        }
        if hops > by_id.len() || top.node.kind != NodeKind::Project {
            continue;
        }
        if let NodeKey::Project(prefix) = &top.node.key
            && key.project() != prefix
        {
            found.push(Rekey {
                item: entry.node.id,
                prefix: prefix.clone(),
            });
        }
    }
    found
}

/// The commit that gives each item its project's prefix with the number it holds and keeps the
/// key it had among its aliases (`commands::rekeyed`), written against `doc` as it is now.
pub(crate) fn rekey_plan(doc: &WorkspaceDoc, rekeys: &[Rekey]) -> Result<Plan, KeelError> {
    let mut items = Vec::with_capacity(rekeys.len());
    for rekey in rekeys {
        items.extend(rekeyed(current(doc, rekey.item)?, &rekey.prefix)?);
    }
    Ok(rewrite_nodes("normalize_keys", Vec::new(), items))
}

fn counted(doc: &WorkspaceDoc, project: NodeId, next: u32) -> Result<Node, KeelError> {
    Ok(Node {
        next_item_number: Some(next),
        ..current(doc, project)?
    })
}

/// One commit of repairs: what it writes, as the analysis computed it. The nodes it rewrites
/// are read from the document when [`Batch::plan`] is called, right before the commit, because
/// a node is rewritten as a whole row and an earlier commit of the same repair may have changed
/// other fields of it.
pub(crate) enum Batch<'a> {
    /// New keys for items, and the counters of the projects whose last renumbered item this is.
    Keys {
        renumbers: &'a [Renumber],
        counters: Vec<SetCounter>,
    },
    /// New ranks for items.
    Ranks(&'a [Respace]),
}

/// The commits that carry out `repairs`, in the order they are made: the display keys first,
/// then the ranks, each in chunks of at most [`MAX_NODES_PER_COMMIT`] nodes.
///
/// A project's item counter is written by the last commit that renumbers one of its items (or
/// by a commit of its own when none does). A repair that stops before it leaves the counter
/// where it was, and the next pass numbers the items that are left with the very numbers the
/// full repair would have given them.
pub(crate) fn batches(repairs: &Repairs) -> Vec<Batch<'_>> {
    let chunks: Vec<&[Renumber]> = repairs.renumbers.chunks(MAX_NODES_PER_COMMIT).collect();
    let mut last_chunk: BTreeMap<NodeId, usize> = BTreeMap::new();
    for (at, chunk) in chunks.iter().enumerate() {
        for renumber in *chunk {
            last_chunk.insert(renumber.project, at);
        }
    }
    let mut counters: BTreeMap<NodeId, SetCounter> = repairs
        .counters
        .iter()
        .map(|counter| (counter.project, *counter))
        .collect();
    let mut batches = Vec::new();
    for (at, chunk) in chunks.iter().enumerate() {
        let due: Vec<SetCounter> = last_chunk
            .iter()
            .filter(|(_, last)| **last == at)
            .filter_map(|(project, _)| counters.remove(project))
            .collect();
        batches.push(Batch::Keys {
            renumbers: chunk,
            counters: due,
        });
    }
    if !counters.is_empty() {
        batches.push(Batch::Keys {
            renumbers: &[],
            counters: counters.into_values().collect(),
        });
    }
    batches.extend(
        repairs
            .respaces
            .chunks(MAX_NODES_PER_COMMIT)
            .map(Batch::Ranks),
    );
    batches
}

impl Batch<'_> {
    /// The plan of this commit, written against `doc` as it is now.
    pub(crate) fn plan(&self, doc: &WorkspaceDoc) -> Result<Plan, KeelError> {
        Ok(match self {
            Self::Keys {
                renumbers,
                counters,
            } => {
                let items = renumbers
                    .iter()
                    .map(|renumber| renumbered(doc, renumber))
                    .collect::<Result<Vec<_>, _>>()?;
                let projects = counters
                    .iter()
                    .map(|counter| counted(doc, counter.project, counter.next))
                    .collect::<Result<Vec<_>, _>>()?;
                rewrite_nodes("normalize_keys", projects, items)
            }
            Self::Ranks(respaces) => {
                let items = respaces
                    .iter()
                    .map(|respace| {
                        Ok(Node {
                            rank: respace.to.clone(),
                            ..current(doc, respace.item)?
                        })
                    })
                    .collect::<Result<Vec<_>, KeelError>>()?;
                rewrite_nodes("normalize_ranks", Vec::new(), items)
            }
        })
    }
}

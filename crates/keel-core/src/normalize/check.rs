//! Reading the document for normalization: the invariant checker and the markers.

use keel_domain::{
    FieldDef, FilterError, MAX_PAGE_LIMIT, Marker, Node, NodeEntry, NodeId, NodeKind, ReadError,
    Snapshot, TreeView, Violation, Workflow, WorkspaceRead, allowed_parent, analyze,
    has_earlier_prefix, incomplete_fields, markers,
};
use keel_store::WorkspaceDoc;

use crate::error::{KeelError, ValidationError};

/// The parts of the document normalization reads, read once.
pub(crate) struct Loaded {
    nodes: Vec<NodeEntry>,
    workflows: Vec<Workflow>,
    fields: Vec<FieldDef>,
}

impl Loaded {
    pub(crate) fn read(doc: &dyn WorkspaceRead) -> Result<Self, ReadError> {
        Ok(Self {
            nodes: doc.nodes()?,
            workflows: doc.workflows()?,
            fields: doc.fields()?,
        })
    }

    pub(crate) fn nodes(&self) -> &[NodeEntry] {
        &self.nodes
    }

    pub(crate) fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            nodes: &self.nodes,
            workflows: &self.workflows,
            fields: &self.fields,
        }
    }
}

/// Every domain rule the document breaks, each with how normalization handles it
/// ([`Violation::handling`]): repaired, tolerated with a read-time interpretation, or
/// unhandled. It reads the whole document, writes nothing, and works on any document the
/// store can read, including one that holds states no command writes: it reports what it
/// cannot classify as unhandled and neither panics nor loops (a parent loop is a node outside
/// every project). The order is fixed: the same document gives the same list.
///
/// After [`Core::open`](crate::Core::open) and every
/// [`Core::import_updates`](crate::Core::import_updates), the list holds no
/// [`Handling::Repaired`](keel_domain::Handling::Repaired) violation unless the repair could
/// not be made ([`Normalized`](crate::Normalized) says why).
///
/// # Errors
///
/// [`KeelError::Storage`] when the document cannot be read.
pub fn check_invariants(doc: &dyn WorkspaceRead) -> Result<Vec<Violation>, KeelError> {
    let loaded = Loaded::read(doc)?;
    Ok(analyze(&loaded.snapshot()).violations)
}

/// The markers of the tolerated states, read from the document: every one when `nodes` is
/// `None`, which reads all nodes, workflows and fields; otherwise those on the nodes named, in
/// the order of `nodes`. For the nodes named that reads each node, the ancestors it climbs to
/// the live node it is shown under and to its project, every field definition, and, when a
/// project is named, the project nodes (the roots of the tree, one read each); it reads no
/// other node of the workspace and no workflow. A node that does not exist has none. The
/// markers on statuses and fields (a name used twice) belong to no node and are only in the
/// answer for `None`.
pub(crate) fn read_markers(
    doc: &WorkspaceDoc,
    nodes: Option<&[NodeId]>,
) -> Result<Vec<Marker>, KeelError> {
    let Some(nodes) = nodes else {
        return Ok(markers(&check_invariants(doc)?));
    };
    if nodes.len() > MAX_PAGE_LIMIT as usize {
        return Err(ValidationError::from(FilterError::TooManyNodes).into());
    }
    let fields = doc.fields()?;
    let mut projects: Option<Vec<Node>> = None;
    let mut found = Vec::new();
    for id in nodes {
        let Some(node) = doc.get_node(*id)? else {
            continue;
        };
        if !node.is_live() {
            continue;
        }
        if node.kind == NodeKind::Project {
            let all = match &projects {
                Some(all) => all,
                None => projects.insert(root_nodes(doc)?),
            };
            if has_earlier_prefix(&node, all) {
                found.push(Marker::DuplicatePrefix { project: node.id });
            }
            continue;
        }
        if let Some(shown) = shown_under(doc, node.id)?
            && !allowed_parent(node.kind, shown.kind)
        {
            found.push(Marker::Misplaced { node: node.id });
        }
        let project = match project_of(doc, node.id) {
            Some(project) => doc.get_node(project)?,
            None => None,
        };
        if let Some(project) = project.filter(|project| project.kind == NodeKind::Project) {
            let missing = incomplete_fields(&project, &node, &fields);
            if !missing.is_empty() {
                found.push(Marker::Incomplete {
                    item: node.id,
                    fields: missing,
                });
            }
        }
    }
    Ok(found)
}

/// The roots of the tree, read one by one.
fn root_nodes(doc: &WorkspaceDoc) -> Result<Vec<Node>, KeelError> {
    let mut roots = Vec::new();
    for id in doc.children(None)? {
        if let Some(root) = doc.get_node(id)? {
            roots.push(root);
        }
    }
    Ok(roots)
}

/// The live node `node` is shown under: its parent, or the nearest live ancestor when the
/// parent is deleted; `None` for a root and for a node with no live ancestor. The climb is
/// bounded so that a tree that loops ends.
fn shown_under(doc: &WorkspaceDoc, node: NodeId) -> Result<Option<Node>, KeelError> {
    let mut at = node;
    for _ in 0..4_096 {
        let Some(parent) = doc.parent(at) else {
            return Ok(None);
        };
        match doc.get_node(parent)? {
            Some(found) if found.is_live() => return Ok(Some(found)),
            Some(_) => at = parent,
            None => return Ok(None),
        }
    }
    Ok(None)
}

/// The top of the chain of parents of `node`, bounded so that a tree that loops ends.
fn project_of(doc: &WorkspaceDoc, node: NodeId) -> Option<NodeId> {
    let mut at = node;
    for _ in 0..4_096 {
        match doc.parent(at) {
            Some(parent) => at = parent,
            None => return Some(at),
        }
    }
    None
}

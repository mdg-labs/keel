//! Reading the document for normalization: the invariant checker and the markers.

use std::cell::RefCell;

use keel_domain::{
    Dependency, FieldDef, FilterError, MAX_PAGE_LIMIT, Marker, Node, NodeEntry, NodeId, NodeKind,
    PlaceView, Placement, Snapshot, TreeView, Violation, Workflow, WorkspaceRead, allowed_parent,
    analyze, has_earlier_prefix, incomplete_fields, markers, placement,
};
use keel_store::{StoreError, WorkspaceDoc};

use crate::error::{KeelError, ValidationError};

/// The parts of the document normalization reads, read once.
pub(crate) struct Loaded {
    nodes: Vec<NodeEntry>,
    workflows: Vec<Workflow>,
    fields: Vec<FieldDef>,
    dependencies: Vec<Dependency>,
}

impl Loaded {
    /// Reads the nodes, workflows, fields and readable dependencies. A row that cannot be read as
    /// a dependency is left out, as `Query::ListDependencies` reports it beside the others, and a
    /// `dependencies` map that cannot be read at all leaves out every dependency (the queries and
    /// commands that need them report it): what normalization repairs does not depend on them, so
    /// a damaged map does not keep it from repairing keys and ranks.
    pub(crate) fn read(doc: &WorkspaceDoc) -> Result<Self, KeelError> {
        Ok(Self {
            nodes: WorkspaceRead::nodes(doc)?,
            workflows: WorkspaceRead::workflows(doc)?,
            fields: WorkspaceRead::fields(doc)?,
            dependencies: doc
                .dependencies()
                .map_or_else(|_| Vec::new(), |stored| stored.dependencies),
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
            dependencies: &self.dependencies,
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
pub fn check_invariants(doc: &WorkspaceDoc) -> Result<Vec<Violation>, KeelError> {
    let loaded = Loaded::read(doc)?;
    Ok(analyze(&loaded.snapshot()).violations)
}

/// The markers of the tolerated states, read from the document: every one when `nodes` is
/// `None`, which reads all nodes, workflows, fields and dependencies; otherwise those on the nodes named, in
/// the order of `nodes`. For the nodes named that reads each node, the ancestors it climbs to
/// the top of the tree (to find where it is shown, see [`keel_domain::placement`], and its
/// project), every field definition, and, when a project is named, the project nodes (the roots
/// of the tree, one read each); it reads no other node of the workspace and no workflow. A node that does not exist has none. The
/// markers on statuses, fields, workflows and dependencies (a name used twice, a category without a
/// live status, a cycle) belong to no node and are only in the answer for `None`.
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
        let place = DocPlace::new(doc);
        let placed = placement(&place, node.id);
        place.finish()?;
        if let Placement::Under(shown) = placed
            && let Some(shown) = doc.get_node(shown)?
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

/// The document as [`placement`] reads it. A read that fails is kept in `failed` and reads as a
/// node that is not there; the caller returns the error through [`DocPlace::finish`].
struct DocPlace<'a> {
    doc: &'a WorkspaceDoc,
    failed: RefCell<Option<StoreError>>,
}

impl<'a> DocPlace<'a> {
    fn new(doc: &'a WorkspaceDoc) -> Self {
        Self {
            doc,
            failed: RefCell::new(None),
        }
    }

    fn node(&self, node: NodeId) -> Option<Node> {
        match self.doc.get_node(node) {
            Ok(found) => found,
            Err(err) => {
                self.failed.borrow_mut().get_or_insert(err);
                None
            }
        }
    }

    /// The read that failed, if one did: the answer of [`placement`] is not to be trusted.
    fn finish(self) -> Result<(), KeelError> {
        match self.failed.into_inner() {
            Some(err) => Err(err.into()),
            None => Ok(()),
        }
    }
}

impl TreeView for DocPlace<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.doc.parent(node)
    }
}

impl PlaceView for DocPlace<'_> {
    fn kind(&self, node: NodeId) -> Option<NodeKind> {
        self.node(node).map(|found| found.kind)
    }

    fn is_live(&self, node: NodeId) -> bool {
        self.node(node).is_some_and(|found| found.is_live())
    }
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

//! [`WorkspaceDoc`] as the domain's read view of a workspace.

use keel_domain::{
    FieldDef, HistoryRecords, NodeEntry, NodeId, PeerInfo, Person, ReadError, Workflow, Workspace,
    WorkspaceRead,
};
use loro::TreeParentId;

use crate::doc::WorkspaceDoc;
use crate::entities::read_workspace_row;

impl WorkspaceRead for WorkspaceDoc {
    fn workspace(&self) -> Result<Option<Workspace>, ReadError> {
        Ok(read_workspace_row(self)?)
    }

    fn people(&self) -> Result<Vec<Person>, ReadError> {
        Ok(self.read_people()?)
    }

    fn peers(&self) -> Result<Vec<PeerInfo>, ReadError> {
        Ok(self.read_peers()?)
    }

    fn workflows(&self) -> Result<Vec<Workflow>, ReadError> {
        Ok(self.read_workflows()?)
    }

    fn fields(&self) -> Result<Vec<FieldDef>, ReadError> {
        Ok(self.read_fields()?)
    }

    fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError> {
        let mut entries = Vec::new();
        // Pre-order, with an explicit stack: (node, parent, position among siblings).
        let roots = self.tree.children(TreeParentId::Root).unwrap_or_default();
        let mut stack: Vec<(loro::TreeID, Option<NodeId>, usize)> = roots
            .into_iter()
            .enumerate()
            .map(|(position, node)| (node, None, position))
            .rev()
            .collect();
        while let Some((tree_id, parent, position)) = stack.pop() {
            let node = self.read_node(tree_id)?;
            let id = node.id;
            entries.push(NodeEntry {
                node,
                parent,
                position,
            });
            let children = self
                .tree
                .children(TreeParentId::Node(tree_id))
                .unwrap_or_default();
            stack.extend(
                children
                    .into_iter()
                    .enumerate()
                    .map(|(position, child)| (child, Some(id), position))
                    .rev(),
            );
        }
        Ok(entries)
    }

    fn description(&self, node: NodeId) -> Result<Option<String>, ReadError> {
        if !self.by_id.contains_key(&node) {
            return Ok(None);
        }
        Ok(Some(self.description_text(node)?))
    }

    fn history(&self) -> Result<HistoryRecords<'_>, ReadError> {
        Ok(Box::new(
            self.history_walk()?
                .map(|record| record.map_err(ReadError::from)),
        ))
    }
}

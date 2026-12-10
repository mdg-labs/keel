//! Node descriptions: Markdown in a text container of the node's metadata map.
//!
//! The container is created on the first edit. Peers that create it concurrently get the same
//! container, so their edits merge: concurrent inserts at different positions are all kept.
//! Positions count Unicode scalar values (`char`s).

use keel_domain::NodeId;
use loro::{Container, LoroText, ValueOrContainer};

use crate::codec::Result;
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

impl WorkspaceDoc {
    fn description(&self, node: NodeId) -> Result<Option<LoroText>> {
        let tree_id = self.by_id.get(&node).ok_or(StoreError::UnknownNode(node))?;
        let meta = self.tree.get_meta(*tree_id).map_err(StoreError::crdt)?;
        match meta.get("description") {
            Some(ValueOrContainer::Container(Container::Text(text))) => Ok(Some(text)),
            Some(_) => Err(StoreError::malformed(
                "node",
                node,
                "description: not a text container",
            )),
            None => Ok(None),
        }
    }

    /// The Markdown description of a node, empty when none was written.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist, [`StoreError::Malformed`] when
    /// the stored description is not text.
    pub fn description_text(&self, node: NodeId) -> Result<String> {
        Ok(self
            .description(node)?
            .map_or_else(String::new, |text| text.to_string()))
    }

    /// Replaces `delete` characters of the description from character `position` with `insert`.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist, [`StoreError::OutOfRange`] when
    /// the edit reaches past the end of the text. Nothing is written when it fails.
    pub fn splice_description(
        &mut self,
        node: NodeId,
        position: usize,
        delete: usize,
        insert: &str,
    ) -> Result<()> {
        let existing = self.description(node)?;
        let len = existing.as_ref().map_or(0, LoroText::len_unicode);
        if position.checked_add(delete).is_none_or(|end| end > len) {
            return Err(StoreError::OutOfRange { len });
        }
        let text = if let Some(text) = existing {
            text
        } else {
            let tree_id = self.by_id.get(&node).ok_or(StoreError::UnknownNode(node))?;
            self.tree
                .get_meta(*tree_id)
                .and_then(|meta| meta.ensure_mergeable_text("description"))
                .map_err(StoreError::crdt)?
        };
        text.splice(position, delete, insert)
            .map(|_| ())
            .map_err(StoreError::crdt)
    }

    /// Makes the description hold `text`, writing only what differs: the library diffs the old
    /// text against the new one and applies the changed spans, so an edit of one paragraph does
    /// not overwrite a concurrent edit of another. Returns whether anything was written.
    ///
    /// # Errors
    ///
    /// [`StoreError::UnknownNode`] when the node does not exist, [`StoreError::Crdt`] when the
    /// library refuses the edit.
    pub fn set_description(&mut self, node: NodeId, text: &str) -> Result<bool> {
        let existing = self.description(node)?;
        let current = existing
            .as_ref()
            .map_or_else(String::new, loro::LoroText::to_string);
        if current == text {
            return Ok(false);
        }
        let container = if let Some(container) = existing {
            container
        } else {
            let tree_id = self.by_id.get(&node).ok_or(StoreError::UnknownNode(node))?;
            self.tree
                .get_meta(*tree_id)
                .and_then(|meta| meta.ensure_mergeable_text("description"))
                .map_err(StoreError::crdt)?
        };
        container
            .update(text, loro::UpdateOptions::default())
            .map_err(StoreError::crdt)?;
        Ok(true)
    }
}

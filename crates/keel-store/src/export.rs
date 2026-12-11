//! The canonical export: the whole document as JSON that is equal for equal documents.
//!
//! Built for tests and diagnostics. Every root container is rendered from the stored data, not
//! from the typed model, so a difference the typed readers would not notice still shows. Object
//! keys are sorted; the tree is a nested outline in the order the document resolves siblings to,
//! each node as `{"meta": <its metadata map, description included>, "children": [...]}`.

use loro::{LoroMap, LoroValue, TreeID, TreeParentId};

use crate::doc::{FIELDS, META, PEERS, PEOPLE, VIEWS, WORKFLOWS, WorkspaceDoc};
use crate::tree::loro_to_json;

fn plain(value: &LoroValue) -> serde_json::Value {
    loro_to_json(value).unwrap_or_else(serde_json::Value::String)
}

impl WorkspaceDoc {
    /// The document as sorted-key JSON: `meta`, `people`, `peers`, `workflows`, `fields`, `views`
    /// and `tree`.
    #[must_use]
    pub fn canonical_export(&self) -> serde_json::Value {
        let root = |name: &str| plain(&self.doc.get_map(name).get_deep_value());
        let mut export = serde_json::Map::new();
        for name in [FIELDS, META, PEERS, PEOPLE, VIEWS] {
            export.insert(name.to_owned(), root(name));
        }
        export.insert("tree".to_owned(), self.export_children(TreeParentId::Root));
        export.insert(WORKFLOWS.to_owned(), root(WORKFLOWS));
        let sorted: std::collections::BTreeMap<String, serde_json::Value> =
            export.into_iter().collect();
        serde_json::Value::Object(sorted.into_iter().collect())
    }

    fn export_children(&self, parent: TreeParentId) -> serde_json::Value {
        // An explicit stack, so a deep tree cannot overflow the call stack.
        enum Step {
            Open(TreeID),
            Close,
        }
        let mut outline: Vec<Vec<serde_json::Value>> = vec![Vec::new()];
        let mut open_meta: Vec<serde_json::Value> = Vec::new();
        let mut stack: Vec<Step> = self
            .tree
            .children(parent)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .map(Step::Open)
            .collect();
        while let Some(step) = stack.pop() {
            match step {
                Step::Open(node) => {
                    let meta = self
                        .tree
                        .get_meta(node)
                        .map_or(serde_json::Value::Null, |meta: LoroMap| {
                            plain(&meta.get_deep_value())
                        });
                    open_meta.push(meta);
                    outline.push(Vec::new());
                    stack.push(Step::Close);
                    let children = self
                        .tree
                        .children(TreeParentId::Node(node))
                        .unwrap_or_default();
                    stack.extend(children.into_iter().rev().map(Step::Open));
                }
                Step::Close => {
                    let children = outline.pop().unwrap_or_default();
                    let meta = open_meta.pop().unwrap_or(serde_json::Value::Null);
                    if let Some(siblings) = outline.last_mut() {
                        siblings.push(serde_json::json!({ "meta": meta, "children": children }));
                    }
                }
            }
        }
        serde_json::Value::Array(outline.pop().unwrap_or_default())
    }
}

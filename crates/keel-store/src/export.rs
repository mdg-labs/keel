//! The canonical export: the whole document as JSON that is equal for equal documents.
//!
//! Built for tests and diagnostics. It follows the storage layout and is not a format other tools
//! read: that is `keel-core`'s `Core::export_json` (`docs/export-format.md`). Every root
//! container, including one the schema does not know, is rendered from the stored data, not from
//! the typed model, so a difference the typed readers would not notice still shows. A stored value
//! JSON cannot hold is rendered as `{"$unsupported": <why>}` where it sits. Object keys are
//! sorted; the tree is a nested outline in the order the document resolves siblings to, each node
//! as `{"meta": <its metadata map, description included>, "children": [...]}`.
//!
//! What another client wrote can be nested deeper than the call stack takes, so the export
//! follows containers, values and the outline [`MAX_DEPTH`] levels: a container or value below
//! that is `{"$unsupported": "nested too deep"}`, and the nodes below that level are listed after
//! their parent instead of inside it.

use std::collections::{BTreeMap, BTreeSet};

use loro::{Container, LoroValue, TreeID, TreeParentId, ValueOrContainer};

use crate::doc::{DEPENDENCIES, FIELDS, META, PEERS, PEOPLE, TREE, VIEWS, WORKFLOWS, WorkspaceDoc};

/// The key of the object that stands for a value JSON cannot hold. Its value names why.
const UNSUPPORTED: &str = "$unsupported";

fn unsupported(why: &str) -> serde_json::Value {
    serde_json::json!({ UNSUPPORTED: why })
}

/// How deep the export follows what it renders; Keel nests a fraction of this.
const MAX_DEPTH: usize = 64;

const TOO_DEEP: &str = "nested too deep";

/// `value`, `depth` levels down, as JSON. A leaf that has no JSON form (a number that is not finite, binary data, a
/// container reference) becomes `{"$unsupported": <why>}` and the rest of the value is kept, so
/// one such leaf does not hide its neighbours.
fn plain(value: &LoroValue, depth: usize) -> serde_json::Value {
    if depth > MAX_DEPTH {
        return unsupported(TOO_DEEP);
    }
    match value {
        LoroValue::Null => serde_json::Value::Null,
        LoroValue::Bool(flag) => serde_json::Value::Bool(*flag),
        LoroValue::I64(number) => serde_json::Value::from(*number),
        LoroValue::Double(number) => serde_json::Number::from_f64(*number).map_or_else(
            || unsupported("non-finite number"),
            serde_json::Value::Number,
        ),
        LoroValue::String(text) => serde_json::Value::String(text.to_string()),
        LoroValue::List(items) => {
            serde_json::Value::Array(items.iter().map(|item| plain(item, depth + 1)).collect())
        }
        LoroValue::Map(entries) => {
            let sorted: BTreeMap<&String, &LoroValue> = entries.iter().collect();
            serde_json::Value::Object(
                sorted
                    .into_iter()
                    .map(|(key, entry)| (key.clone(), plain(entry, depth + 1)))
                    .collect(),
            )
        }
        LoroValue::Binary(_) => unsupported("binary"),
        LoroValue::Container(_) => unsupported("container"),
    }
}

/// What `container`, `depth` levels down, holds as JSON.
fn held(container: &Container, depth: usize) -> serde_json::Value {
    if depth > MAX_DEPTH {
        return unsupported(TOO_DEEP);
    }
    let entry = |entry: ValueOrContainer| match entry {
        ValueOrContainer::Value(value) => plain(&value, depth + 1),
        ValueOrContainer::Container(child) => held(&child, depth + 1),
    };
    match container {
        Container::Map(map) => {
            let keys: BTreeSet<String> = map.keys().map(|key| key.to_string()).collect();
            serde_json::Value::Object(
                keys.into_iter()
                    .filter_map(|key| {
                        let value = entry(map.get(&key)?);
                        Some((key, value))
                    })
                    .collect(),
            )
        }
        Container::List(list) => serde_json::Value::Array(
            (0..list.len())
                .filter_map(|at| list.get(at))
                .map(entry)
                .collect(),
        ),
        Container::MovableList(list) => serde_json::Value::Array(
            (0..list.len())
                .filter_map(|at| list.get(at))
                .map(entry)
                .collect(),
        ),
        Container::Text(text) => serde_json::Value::String(text.to_string()),
        Container::Tree(tree) => plain(&tree.get_value(), depth),
        _ => unsupported("container"),
    }
}

impl WorkspaceDoc {
    /// The document as sorted-key JSON, with one entry for every root it stores: `meta`,
    /// `people`, `peers`, `workflows`, `fields`, `views`, `dependencies` and `tree`, which the schema defines
    /// and which are always present, and any other root, such as one a newer client wrote.
    #[must_use]
    pub fn canonical_export(&self) -> serde_json::Value {
        let stored = match self.doc.get_value() {
            LoroValue::Map(stored) => stored,
            _ => loro::LoroMapValue::default(),
        };
        let mut names: BTreeSet<&str> = [
            DEPENDENCIES,
            FIELDS,
            META,
            PEERS,
            PEOPLE,
            TREE,
            VIEWS,
            WORKFLOWS,
        ]
        .into_iter()
        .collect();
        names.extend(stored.keys().map(String::as_str));
        let mut export = serde_json::Map::new();
        for name in names {
            let value = match name {
                TREE => self.export_children(TreeParentId::Root),
                DEPENDENCIES | FIELDS | META | PEERS | PEOPLE | VIEWS | WORKFLOWS => {
                    held(&Container::Map(self.doc.get_map(name)), 1)
                }
                _ => match stored.get(name) {
                    Some(LoroValue::Container(id)) => self
                        .doc
                        .get_container(id.clone())
                        .map_or(serde_json::Value::Null, |root| held(&root, 1)),
                    Some(value) => plain(value, 1),
                    None => serde_json::Value::Null,
                },
            };
            export.insert(name.to_owned(), value);
        }
        serde_json::Value::Object(export)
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
                        .map_or(serde_json::Value::Null, |meta| {
                            held(&Container::Map(meta), 1)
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
                    let deep = outline.len() > MAX_DEPTH;
                    if let Some(siblings) = outline.last_mut() {
                        if deep {
                            siblings.push(serde_json::json!({ "meta": meta, "children": [] }));
                            siblings.extend(children);
                        } else {
                            siblings
                                .push(serde_json::json!({ "meta": meta, "children": children }));
                        }
                    }
                }
            }
        }
        serde_json::Value::Array(outline.pop().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use keel_domain::{FixedClock, IdSourceExt, SeededIdSource, Timestamp};
    use loro::LoroMap;
    use serde_json::json;

    use super::*;

    fn new_doc() -> WorkspaceDoc {
        let ids = SeededIdSource::new(5);
        let clock = FixedClock::new(Timestamp::from_millis(1));
        WorkspaceDoc::new(ids.next_id(), &ids, &clock).unwrap()
    }

    #[test]
    fn a_leaf_with_no_json_form_is_marked_and_its_neighbours_are_kept() {
        let doc = new_doc();
        let before = doc.canonical_export();
        let bag = doc
            .doc
            .get_map(META)
            .insert_container("bag", LoroMap::new())
            .unwrap();
        bag.insert("number", 7).unwrap();
        bag.insert("text", "kept").unwrap();
        bag.insert("not_finite", f64::NAN).unwrap();
        bag.insert("binary", vec![1_u8, 2, 3]).unwrap();
        let nested = bag.insert_container("nested", LoroMap::new()).unwrap();
        nested.insert("infinite", f64::INFINITY).unwrap();
        nested.insert("fine", true).unwrap();

        let export = doc.canonical_export();
        assert_eq!(
            export[META]["bag"],
            json!({
                "binary": {"$unsupported": "binary"},
                "nested": {"fine": true, "infinite": {"$unsupported": "non-finite number"}},
                "not_finite": {"$unsupported": "non-finite number"},
                "number": 7,
                "text": "kept",
            })
        );
        // The rest of the meta map is what it was.
        let mut meta = export[META].as_object().unwrap().clone();
        meta.remove("bag");
        assert_eq!(serde_json::Value::Object(meta), before[META]);
    }

    #[test]
    fn a_root_the_schema_does_not_know_is_exported_in_key_order() {
        let doc = new_doc();
        let known: Vec<String> = doc
            .canonical_export()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(
            known,
            [
                "dependencies",
                "fields",
                "meta",
                "peers",
                "people",
                "tree",
                "views",
                "workflows"
            ]
        );

        doc.doc.get_map("zz_future").insert("v", 1).unwrap();
        doc.doc.get_map("aa_future").insert("w", "x").unwrap();
        let export = doc.canonical_export();
        let names: Vec<&str> = export
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            names,
            [
                "aa_future",
                "dependencies",
                "fields",
                "meta",
                "peers",
                "people",
                "tree",
                "views",
                "workflows",
                "zz_future"
            ]
        );
        assert_eq!(export["zz_future"], json!({"v": 1}));
        assert_eq!(export["aa_future"], json!({"w": "x"}));
    }

    #[test]
    fn a_value_or_container_below_the_depth_limit_is_marked_where_it_sits() {
        let doc = new_doc();
        // `meta` is the first level, so what it holds under a key is the second.
        let meta = doc.doc.get_map(META);
        let number = |depth: usize| i64::try_from(depth).unwrap();

        // Lists and containers that both go on past the limit, each level naming the next one.
        let mut value = LoroValue::Null;
        for depth in (2..=MAX_DEPTH + 1).rev() {
            value = LoroValue::from(vec![LoroValue::from(number(depth)), value]);
        }
        meta.insert("value", value).unwrap();
        let mut map = meta.insert_container("container", LoroMap::new()).unwrap();
        for depth in 2..=MAX_DEPTH {
            map.insert("depth", number(depth)).unwrap();
            map = map.insert_container("child", LoroMap::new()).unwrap();
        }

        let too_deep = json!({"$unsupported": "nested too deep"});
        let mut list = json!([too_deep, too_deep]);
        let mut object = json!({"depth": too_deep, "child": too_deep});
        for depth in (2..MAX_DEPTH).rev() {
            list = json!([depth, list]);
            object = json!({"depth": depth, "child": object});
        }
        let export = doc.canonical_export();
        assert_eq!(export[META]["value"], list);
        assert_eq!(export[META]["container"], object);
    }

    #[test]
    fn nodes_below_the_depth_limit_are_listed_after_their_parent() {
        let doc = new_doc();
        // A chain of nodes, each under the one before; the first is at level 0.
        let count = MAX_DEPTH + 6;
        let mut parent = TreeParentId::Root;
        for level in 0..count {
            let node = doc.tree.create(parent).unwrap();
            let meta = doc.tree.get_meta(node).unwrap();
            meta.insert("level", i64::try_from(level).unwrap()).unwrap();
            parent = TreeParentId::Node(node);
        }

        let export = doc.canonical_export();
        let mut siblings = &export[TREE];
        for level in 0..MAX_DEPTH {
            assert_eq!(siblings.as_array().unwrap().len(), 1, "level {level}");
            assert_eq!(siblings[0]["meta"], json!({"level": level}));
            siblings = &siblings[0]["children"];
        }
        // The node at level `MAX_DEPTH` holds nothing; what is below it follows it, in order.
        let rest: Vec<serde_json::Value> = (MAX_DEPTH..count)
            .map(|level| json!({"meta": {"level": level}, "children": []}))
            .collect();
        assert_eq!(*siblings, serde_json::Value::Array(rest));
    }

    #[test]
    fn documents_that_differ_only_under_an_unknown_root_export_differently() {
        let one = new_doc();
        let other = new_doc();
        assert_eq!(one.canonical_export(), other.canonical_export());
        other.doc.get_map("zz_future").insert("v", 1).unwrap();
        assert_ne!(one.canonical_export(), other.canonical_export());
    }
}

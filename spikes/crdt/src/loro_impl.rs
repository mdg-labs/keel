//! Keel workspace on Loro: items are `LoroTree` nodes, fields live in the node's meta `LoroMap`,
//! descriptions are `LoroText` containers inside it.

use crate::model::*;
use crate::replica::{FieldChange, Replica};
use loro::{
    CommitOptions, Container, ContainerTrait, ExportMode, LoroDoc, LoroText, LoroTree, LoroValue,
    TreeID, TreeParentId, ValueOrContainer, VersionVector,
};
use std::collections::{BTreeMap, HashMap};

pub struct LoroReplica {
    doc: LoroDoc,
    tree: LoroTree,
    /// Keel item id -> tree node. Runtime cache; Keel's SQLite index would play this role.
    nodes: HashMap<String, TreeID>,
}

fn pid(p: Option<TreeID>) -> TreeParentId {
    p.map_or(TreeParentId::Root, TreeParentId::Node)
}

fn to_loro(v: &FieldValue) -> LoroValue {
    match v {
        FieldValue::Str(s) => LoroValue::from(s.as_str()),
        FieldValue::Int(i) => LoroValue::from(*i),
        FieldValue::Bool(b) => LoroValue::from(*b),
    }
}

fn from_loro(v: &LoroValue) -> Option<FieldValue> {
    match v {
        LoroValue::String(s) => Some(FieldValue::Str(s.to_string())),
        LoroValue::I64(i) => Some(FieldValue::Int(*i)),
        LoroValue::Bool(b) => Some(FieldValue::Bool(*b)),
        _ => None,
    }
}

/// Shallow or state-only snapshot at `doc`'s latest version, labelled with the head count and change
/// count before export and the change count and `shallow_since` of the document loaded back from it.
fn trimmed_snapshot_size(state_only: bool, when: &str, doc: &LoroDoc) -> Option<(String, usize)> {
    let frontiers = doc.oplog_frontiers();
    let (kind, mode) = if state_only {
        ("state-only", ExportMode::state_only(Some(&frontiers)))
    } else {
        ("shallow", ExportMode::shallow_snapshot(&frontiers))
    };
    let bytes = doc.export(mode).ok()?;
    let loaded = LoroDoc::from_snapshot(&bytes).ok()?;
    Some((
        format!(
            "{kind} snapshot {when} (heads = {}, changes = {}; loaded back: changes = {}, shallow_since = {:?})",
            frontiers.len(),
            doc.len_changes(),
            loaded.len_changes(),
            loaded.shallow_since_frontiers(),
        ),
        bytes.len(),
    ))
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl LoroReplica {
    fn configure(doc: LoroDoc, peer: u64) -> Result<Self, String> {
        doc.set_peer_id(peer).map_err(err)?;
        // Not persisted in snapshots: must be set again on every load (ADR-0003).
        doc.set_record_timestamp(true);
        let tree = doc.get_tree("items");
        tree.enable_fractional_index(0);
        Ok(LoroReplica {
            doc,
            tree,
            nodes: HashMap::new(),
        })
    }

    fn rescan(&mut self) {
        self.nodes.clear();
        for node in self.tree.nodes() {
            if let Some(id) = self.item_id_of(node) {
                self.nodes.insert(id, node);
            }
        }
    }

    fn item_id_of(&self, node: TreeID) -> Option<String> {
        let meta = self.tree.get_meta(node).ok()?;
        match meta.get("id")? {
            ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
            _ => None,
        }
    }

    fn node(&mut self, id: &str) -> Result<TreeID, String> {
        if let Some(n) = self.nodes.get(id) {
            return Ok(*n);
        }
        self.rescan();
        self.nodes
            .get(id)
            .copied()
            .ok_or_else(|| format!("unknown item {id}"))
    }

    fn commit(&self, meta: Option<&CmdMeta>) {
        match meta {
            Some(m) => self.doc.commit_with(
                CommitOptions::new()
                    .commit_msg(&m.to_message())
                    .timestamp(m.ts_secs()),
            ),
            None => self.doc.commit(),
        }
    }

    fn set_fields(&self, node: TreeID, fields: &Fields) -> Result<(), String> {
        let map = self.tree.get_meta(node).map_err(err)?;
        for (k, v) in fields {
            map.insert(k, to_loro(v)).map_err(err)?;
        }
        Ok(())
    }

    fn description(&self, node: TreeID) -> Result<LoroText, String> {
        let map = self.tree.get_meta(node).map_err(err)?;
        match map.get("description") {
            Some(ValueOrContainer::Container(Container::Text(t))) => Ok(t),
            _ => Err("item has no description".into()),
        }
    }

    fn apply_inner(&mut self, cmd: &Cmd) -> Result<(), String> {
        match cmd {
            Cmd::Create {
                id,
                parent,
                pos,
                fields,
                description,
            } => {
                let parent = parent.as_ref().map(|p| self.node(p)).transpose()?;
                let n = self.tree.children_num(pid(parent)).unwrap_or(0);
                let at = match pos {
                    Pos::End => n,
                    Pos::Index(i) => (*i).min(n),
                };
                let node = self.tree.create_at(pid(parent), at).map_err(err)?;
                self.set_fields(node, fields)?;
                if let Some(d) = description {
                    let map = self.tree.get_meta(node).map_err(err)?;
                    let text = map
                        .insert_container("description", LoroText::new())
                        .map_err(err)?;
                    text.insert(0, d).map_err(err)?;
                }
                self.nodes.insert(id.clone(), node);
            }
            Cmd::SetFields { id, fields } => {
                let node = self.node(id)?;
                self.set_fields(node, fields)?;
            }
            Cmd::SpliceDescription { id, pos, del, ins } => {
                let node = self.node(id)?;
                let text = self.description(node)?;
                let len = text.len_unicode();
                let pos = (*pos).min(len);
                text.splice(pos, (*del).min(len - pos), ins).map_err(err)?;
            }
            Cmd::Move { id, parent, pos } => {
                let node = self.node(id)?;
                let parent = parent.as_ref().map(|p| self.node(p)).transpose()?;
                let n = self.tree.children_num(pid(parent)).unwrap_or(0);
                let same_parent = self.tree.parent(node) == Some(pid(parent));
                let max = if same_parent { n.saturating_sub(1) } else { n };
                let at = match pos {
                    Pos::End => max,
                    Pos::Index(i) => (*i).min(max),
                };
                self.tree.mov_to(node, pid(parent), at).map_err(err)?;
            }
            Cmd::Delete { id, at_ms } => {
                let node = self.node(id)?;
                self.set_fields(node, &vec![("deleted_at", FieldValue::Int(*at_ms))])?;
            }
        }
        Ok(())
    }

    /// Hard-deletes the tree node (Loro's native delete; Keel itself uses tombstone fields).
    pub fn hard_delete(&mut self, id: &str, meta: Option<&CmdMeta>) -> Result<(), String> {
        let node = self.node(id)?;
        self.tree.delete(node).map_err(err)?;
        self.commit(meta);
        Ok(())
    }

    pub fn doc(&self) -> &LoroDoc {
        &self.doc
    }

    pub fn tree(&self) -> &LoroTree {
        &self.tree
    }

    pub fn tree_id(&mut self, id: &str) -> Result<TreeID, String> {
        self.node(id)
    }
}

impl Replica for LoroReplica {
    type Version = VersionVector;
    const NAME: &'static str = "loro";

    fn new(peer: u64) -> Self {
        Self::configure(LoroDoc::new(), peer).expect("peer id")
    }

    fn load(peer: u64, snapshot: &[u8]) -> Result<Self, String> {
        Self::configure(LoroDoc::from_snapshot(snapshot).map_err(err)?, peer)
    }

    fn init_schema(&mut self, version: i64, meta: Option<&CmdMeta>) {
        self.doc
            .get_map("meta")
            .insert("schema_version", version)
            .expect("insert");
        self.commit(meta);
    }

    fn schema_version(&mut self) -> Option<i64> {
        match self.doc.get_map("meta").get("schema_version")? {
            ValueOrContainer::Value(LoroValue::I64(v)) => Some(v),
            _ => None,
        }
    }

    fn apply(&mut self, cmd: &Cmd, meta: Option<&CmdMeta>) -> Result<(), String> {
        let result = self.apply_inner(cmd);
        // Commit even on error so a half-built command never leaks into the next one's commit.
        self.commit(meta);
        result
    }

    fn version(&mut self) -> VersionVector {
        self.doc.oplog_vv()
    }

    fn export_since(&mut self, since: &VersionVector) -> Result<Vec<u8>, String> {
        self.doc.export(ExportMode::updates(since)).map_err(err)
    }

    fn import(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.doc.import(bytes).map(|_| ()).map_err(err)
    }

    fn refresh(&mut self) {
        self.rescan();
    }

    fn snapshot(&mut self) -> Result<Vec<u8>, String> {
        self.doc.export(ExportMode::Snapshot).map_err(err)
    }

    fn read_title(&mut self, id: &str) -> Option<String> {
        let node = self.node(id).ok()?;
        match self.tree.get_meta(node).ok()?.get("title")? {
            ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
            _ => None,
        }
    }

    fn view(&mut self) -> View {
        let nodes = self.tree.get_nodes(false);
        let ids: HashMap<TreeID, String> = nodes
            .iter()
            .filter_map(|n| self.item_id_of(n.id).map(|id| (n.id, id)))
            .collect();
        let mut view = BTreeMap::new();
        for n in &nodes {
            let Some(id) = ids.get(&n.id) else { continue };
            let parent = match n.parent {
                TreeParentId::Node(p) => ids.get(&p).cloned(),
                _ => None,
            };
            let mut fields = BTreeMap::new();
            let mut description = None;
            if let LoroValue::Map(m) = self
                .tree
                .get_meta(n.id)
                .expect("node exists")
                .get_deep_value()
            {
                for (k, v) in m.iter() {
                    if k == "description" {
                        if let LoroValue::String(s) = v {
                            description = Some(s.to_string());
                        }
                    } else if let Some(fv) = from_loro(v) {
                        fields.insert(k.clone(), fv);
                    }
                }
            }
            view.insert(
                id.clone(),
                ItemView {
                    parent,
                    index: n.index,
                    fields,
                    description,
                },
            );
        }
        view
    }

    fn field_history(&mut self, id: &str, field: &str) -> Vec<FieldChange> {
        let node = self.node(id).expect("known item");
        let map_id = self.tree.get_meta(node).expect("meta").id().to_string();
        let end = self.doc.oplog_vv();
        let schema = self
            .doc
            .export_json_updates_without_peer_compression(&VersionVector::default(), &end)
            .expect("json export");
        let json = serde_json::to_value(&schema).expect("serializable");
        let mut found: Vec<(i64, FieldChange)> = Vec::new();
        for change in json["changes"].as_array().expect("changes") {
            for op in change["ops"].as_array().expect("ops") {
                let c = &op["content"];
                if op["container"].as_str() == Some(map_id.as_str())
                    && c["type"] == "insert"
                    && c["key"].as_str() == Some(field)
                {
                    let value = match &c["value"] {
                        serde_json::Value::String(s) => Some(FieldValue::Str(s.clone())),
                        serde_json::Value::Number(n) => n.as_i64().map(FieldValue::Int),
                        serde_json::Value::Bool(b) => Some(FieldValue::Bool(*b)),
                        _ => None,
                    };
                    found.push((
                        change["lamport"].as_i64().unwrap_or(0) * 1_000_000
                            + op["counter"].as_i64().unwrap_or(0),
                        FieldChange {
                            value,
                            meta: change["msg"].as_str().and_then(CmdMeta::from_message),
                            native_ts_secs: change["timestamp"].as_i64().unwrap_or(0),
                        },
                    ));
                }
            }
        }
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, c)| c).collect()
    }

    fn change_count(&mut self) -> usize {
        self.doc.len_changes()
    }

    fn extra_sizes(&mut self) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        // Loro starts shallow and state-only snapshots at the latest single-head version that no
        // retained change is concurrent with (`calc_shallow_doc_start` in loro-internal's
        // encoding/shallow_snapshot.rs), so both are measured at the end state as built and after
        // one further local commit, which depends on every head and leaves a single one.
        for state_only in [false, true] {
            out.extend(trimmed_snapshot_size(
                state_only,
                "at the end state",
                &self.doc,
            ));
        }
        let fork = self.doc.fork();
        if fork.set_peer_id(99).is_ok()
            && fork
                .get_map("compaction")
                .insert("marker", LoroValue::from(1))
                .is_ok()
        {
            fork.commit();
            for state_only in [false, true] {
                out.extend(trimmed_snapshot_size(
                    state_only,
                    "after one more local commit",
                    &fork,
                ));
            }
        }
        if let Ok(b) = self.doc.export(ExportMode::all_updates()) {
            out.push(("all updates (from empty)".to_string(), b.len()));
        }
        out
    }
}

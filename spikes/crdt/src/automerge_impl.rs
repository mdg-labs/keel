//! Keel workspace on Automerge: `items` is a map keyed by item id; the hierarchy is a `parent`
//! field plus a fractional `rank` field (Automerge has no move operation); descriptions are Text.

use crate::fractional::between;
use crate::model::*;
use crate::replica::{FieldChange, Replica};
use automerge::transaction::{CommitOptions, Transactable};
use automerge::{
    ActorId, AutoCommit, Change, ChangeHash, ObjType, ReadDoc, ScalarValue, Value, ROOT,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct AutomergeReplica {
    doc: AutoCommit,
    /// (parent id or "", rank, item id) of every item. Runtime cache; Keel's SQLite index would
    /// play this role.
    siblings: BTreeSet<(String, String, String)>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn to_scalar(v: &FieldValue) -> ScalarValue {
    match v {
        FieldValue::Str(s) => ScalarValue::Str(s.as_str().into()),
        FieldValue::Int(i) => ScalarValue::Int(*i),
        FieldValue::Bool(b) => ScalarValue::Boolean(*b),
    }
}

fn from_scalar(v: &ScalarValue) -> Option<FieldValue> {
    match v {
        ScalarValue::Str(s) => Some(FieldValue::Str(s.to_string())),
        ScalarValue::Int(i) => Some(FieldValue::Int(*i)),
        ScalarValue::Uint(u) => Some(FieldValue::Int(*u as i64)),
        ScalarValue::Boolean(b) => Some(FieldValue::Bool(*b)),
        _ => None,
    }
}

impl AutomergeReplica {
    fn configure(doc: AutoCommit, peer: u64) -> Self {
        let actor = ActorId::from(peer.to_be_bytes().as_slice());
        AutomergeReplica {
            doc: doc.with_actor(actor),
            siblings: BTreeSet::new(),
        }
    }

    fn items(&self) -> Result<automerge::ObjId, String> {
        match self.doc.get(ROOT, "items").map_err(err)? {
            Some((Value::Object(ObjType::Map), id)) => Ok(id),
            _ => Err("document has no items map".into()),
        }
    }

    fn item(&self, id: &str) -> Result<automerge::ObjId, String> {
        match self.doc.get(self.items()?, id).map_err(err)? {
            Some((Value::Object(ObjType::Map), obj)) => Ok(obj),
            _ => Err(format!("unknown item {id}")),
        }
    }

    fn get_str(&self, obj: &automerge::ObjId, key: &str) -> Option<String> {
        match self.doc.get(obj, key).ok()? {
            Some((Value::Scalar(s), _)) => match s.as_ref() {
                ScalarValue::Str(s) => Some(s.to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    fn rebuild_siblings(&mut self) {
        self.siblings.clear();
        let Ok(items) = self.items() else { return };
        let keys: Vec<String> = self.doc.keys(&items).collect();
        for id in keys {
            if let Ok(obj) = self.item(&id) {
                let parent = self.get_str(&obj, "parent").unwrap_or_default();
                let rank = self.get_str(&obj, "rank").unwrap_or_default();
                self.siblings.insert((parent, rank, id));
            }
        }
    }

    fn children_of(&self, parent: &str) -> Vec<(String, String)> {
        let lo = (parent.to_string(), String::new(), String::new());
        self.siblings
            .range(lo..)
            .take_while(|(p, _, _)| p == parent)
            .map(|(_, r, id)| (r.clone(), id.clone()))
            .collect()
    }

    /// A rank that places an item at `pos` among `parent`'s children, ignoring `exclude`.
    fn rank_for(&self, parent: &str, pos: Pos, exclude: Option<&str>) -> String {
        let kids: Vec<(String, String)> = self
            .children_of(parent)
            .into_iter()
            .filter(|(_, id)| Some(id.as_str()) != exclude)
            .collect();
        let at = match pos {
            Pos::End => kids.len(),
            Pos::Index(i) => i.min(kids.len()),
        };
        let lo = (at > 0).then(|| kids[at - 1].0.as_str());
        // Concurrent inserts can leave neighbours with the same rank; step over the tie.
        let hi = kids[at..]
            .iter()
            .map(|(r, _)| r.as_str())
            .find(|r| lo.is_none_or(|lo| *r > lo));
        between(lo, hi)
    }

    fn commit(&mut self, meta: Option<&CmdMeta>) {
        match meta {
            Some(m) => {
                self.doc.commit_with(
                    CommitOptions::default()
                        .with_message(m.to_message())
                        .with_time(m.ts_secs()),
                );
            }
            None => {
                self.doc.commit();
            }
        }
    }

    fn put_fields(&mut self, obj: &automerge::ObjId, fields: &Fields) -> Result<(), String> {
        for (k, v) in fields {
            self.doc.put(obj, *k, to_scalar(v)).map_err(err)?;
        }
        Ok(())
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
                let parent_key = parent.clone().unwrap_or_default();
                let rank = self.rank_for(&parent_key, *pos, None);
                let items = self.items()?;
                let obj = self
                    .doc
                    .put_object(&items, id.as_str(), ObjType::Map)
                    .map_err(err)?;
                self.put_fields(&obj, fields)?;
                self.doc
                    .put(&obj, "parent", parent_key.as_str())
                    .map_err(err)?;
                self.doc.put(&obj, "rank", rank.as_str()).map_err(err)?;
                if let Some(d) = description {
                    let text = self
                        .doc
                        .put_object(&obj, "description", ObjType::Text)
                        .map_err(err)?;
                    self.doc.splice_text(&text, 0, 0, d).map_err(err)?;
                }
                self.siblings.insert((parent_key, rank, id.clone()));
            }
            Cmd::SetFields { id, fields } => {
                let obj = self.item(id)?;
                self.put_fields(&obj, fields)?;
            }
            Cmd::SpliceDescription { id, pos, del, ins } => {
                let obj = self.item(id)?;
                let text = match self.doc.get(&obj, "description").map_err(err)? {
                    Some((Value::Object(ObjType::Text), t)) => t,
                    _ => return Err("item has no description".into()),
                };
                let len = self.doc.length(&text);
                let pos = (*pos).min(len);
                self.doc
                    .splice_text(&text, pos, (*del).min(len - pos) as isize, ins)
                    .map_err(err)?;
            }
            Cmd::Move { id, parent, pos } => {
                let obj = self.item(id)?;
                let old_parent = self.get_str(&obj, "parent").unwrap_or_default();
                let old_rank = self.get_str(&obj, "rank").unwrap_or_default();
                let parent_key = parent.clone().unwrap_or_default();
                let rank = self.rank_for(&parent_key, *pos, Some(id));
                self.doc
                    .put(&obj, "parent", parent_key.as_str())
                    .map_err(err)?;
                self.doc.put(&obj, "rank", rank.as_str()).map_err(err)?;
                self.siblings.remove(&(old_parent, old_rank, id.clone()));
                self.siblings.insert((parent_key, rank, id.clone()));
            }
            Cmd::Delete { id, at_ms } => {
                let obj = self.item(id)?;
                self.doc.put(&obj, "deleted_at", *at_ms).map_err(err)?;
            }
        }
        Ok(())
    }

    pub fn doc_ref(&self) -> &AutoCommit {
        &self.doc
    }

    /// The raw item map, for tests that need to bypass the command layer.
    pub fn item_obj(&self, id: &str) -> Result<automerge::ObjId, String> {
        self.item(id)
    }
}

impl Replica for AutomergeReplica {
    type Version = Vec<ChangeHash>;
    const NAME: &'static str = "automerge";

    fn new(peer: u64) -> Self {
        Self::configure(AutoCommit::new(), peer)
    }

    fn load(peer: u64, snapshot: &[u8]) -> Result<Self, String> {
        // `AutoCommit::load` treats an empty file as an empty document.
        if snapshot.is_empty() {
            return Err("empty snapshot".into());
        }
        Ok(Self::configure(
            AutoCommit::load(snapshot).map_err(err)?,
            peer,
        ))
    }

    fn init_schema(&mut self, version: i64, meta: Option<&CmdMeta>) {
        let m = self
            .doc
            .put_object(ROOT, "meta", ObjType::Map)
            .expect("meta");
        self.doc
            .put(&m, "schema_version", version)
            .expect("version");
        self.doc
            .put_object(ROOT, "items", ObjType::Map)
            .expect("items");
        self.commit(meta);
    }

    fn schema_version(&mut self) -> Option<i64> {
        let (_, m) = self.doc.get(ROOT, "meta").ok()??;
        match self.doc.get(&m, "schema_version").ok()?? {
            (Value::Scalar(s), _) => match s.as_ref() {
                ScalarValue::Int(i) => Some(*i),
                _ => None,
            },
            _ => None,
        }
    }

    fn apply(&mut self, cmd: &Cmd, meta: Option<&CmdMeta>) -> Result<(), String> {
        let result = self.apply_inner(cmd);
        self.commit(meta);
        result
    }

    fn version(&mut self) -> Vec<ChangeHash> {
        self.doc.get_heads()
    }

    fn export_since(&mut self, since: &Vec<ChangeHash>) -> Result<Vec<u8>, String> {
        Ok(self.doc.save_after(since))
    }

    /// `load_incremental` skips damaged chunks and still returns `Ok` (it only logs a warning), and
    /// a strict `load_with_options` rejects chunks whose dependencies are not in the scratch
    /// document. So the blob is split into change chunks, each is parsed and checked against its
    /// header checksum, and only then are the changes applied (missing dependencies are queued).
    fn import(&mut self, bytes: &[u8]) -> Result<(), String> {
        let changes = parse_update(bytes)?;
        self.doc.apply_changes(changes).map_err(err)
    }

    fn import_unchecked(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.doc.load_incremental(bytes).map(|_| ()).map_err(err)
    }

    fn refresh(&mut self) {
        self.rebuild_siblings();
    }

    fn snapshot(&mut self) -> Result<Vec<u8>, String> {
        Ok(self.doc.save())
    }

    fn read_title(&mut self, id: &str) -> Option<String> {
        let obj = self.item(id).ok()?;
        self.get_str(&obj, "title")
    }

    fn view(&mut self) -> View {
        self.rebuild_siblings();
        let mut view = BTreeMap::new();
        let mut index_in_parent: BTreeMap<String, usize> = BTreeMap::new();
        let order: Vec<(String, String, String)> = self.siblings.iter().cloned().collect();
        for (parent, _rank, id) in order {
            let Ok(obj) = self.item(&id) else { continue };
            let mut fields = BTreeMap::new();
            let mut description = None;
            for key in self.doc.keys(&obj).collect::<Vec<_>>() {
                match self.doc.get(&obj, &key) {
                    Ok(Some((Value::Scalar(s), _))) => {
                        if key != "parent" && key != "rank" {
                            if let Some(v) = from_scalar(s.as_ref()) {
                                fields.insert(key, v);
                            }
                        }
                    }
                    Ok(Some((Value::Object(ObjType::Text), t))) if key == "description" => {
                        description = self.doc.text(&t).ok();
                    }
                    _ => {}
                }
            }
            let counter = index_in_parent.entry(parent.clone()).or_insert(0);
            let index = *counter;
            *counter += 1;
            let parent = (!parent.is_empty()).then_some(parent);
            view.insert(
                id,
                ItemView {
                    parent,
                    index,
                    fields,
                    description,
                },
            );
        }
        view
    }

    fn field_history(&mut self, id: &str, field: &str) -> Vec<FieldChange> {
        let obj = self.item(id).expect("known item");
        let obj_str = obj.to_string();
        let mut out = Vec::new();
        for change in self.doc.get_changes(&[]) {
            let expanded = change.decode();
            for op in &expanded.operations {
                if op.obj.to_string() == obj_str
                    && matches!(&op.key, automerge::legacy::Key::Map(k) if k.as_str() == field)
                {
                    let value = match &op.action {
                        automerge::legacy::OpType::Put(s) => from_scalar(s),
                        _ => None,
                    };
                    out.push(FieldChange {
                        value,
                        meta: change.message().and_then(CmdMeta::from_message),
                        native_ts_secs: change.timestamp(),
                    });
                }
            }
        }
        out
    }

    fn change_count(&mut self) -> usize {
        self.doc.get_changes(&[]).len()
    }

    fn load_variants(snapshot: &[u8]) -> Vec<(String, std::time::Duration)> {
        use std::time::Instant;
        let mut out = Vec::new();
        let t = Instant::now();
        let unverified = AutoCommit::load_unverified_heads(snapshot);
        out.push((
            "load_unverified_heads (skips the head-hash check)".to_string(),
            t.elapsed(),
        ));
        drop(unverified);
        if let Ok(mut doc) = AutoCommit::load(snapshot) {
            let raw = doc.save_nocompress();
            let t = Instant::now();
            let reloaded = AutoCommit::load(&raw);
            out.push((
                format!("load of the save_nocompress output ({} bytes)", raw.len()),
                t.elapsed(),
            ));
            drop(reloaded);
        }
        out
    }

    fn extra_sizes(&mut self) -> Vec<(String, usize)> {
        vec![
            (
                "save_nocompress".to_string(),
                self.doc.save_nocompress().len(),
            ),
            (
                "save_after(&[]) (all changes)".to_string(),
                self.doc.save_after(&[]).len(),
            ),
        ]
    }

    fn diagnostics(&mut self) -> Vec<String> {
        self.rebuild_siblings();
        let all: Vec<_> = self.siblings.iter().collect();
        let ties = all
            .windows(2)
            .filter(|w| w[0].0 == w[1].0 && w[0].1 == w[1].1)
            .count();
        vec![format!(
            "sibling pairs with an identical rank (order falls back to item id) = {ties}"
        )]
    }
}

const CHUNK_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];

/// Splits an update blob (concatenated change chunks: magic, checksum, type, LEB128 length, data)
/// into changes, failing on any malformed, truncated or checksum-failing chunk.
fn parse_update(bytes: &[u8]) -> Result<Vec<Change>, String> {
    if bytes.is_empty() {
        return Err("empty update".into());
    }
    let mut changes = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let rest = &bytes[pos..];
        if rest.len() < 10 || rest[..4] != CHUNK_MAGIC {
            return Err("bad chunk header".into());
        }
        let (mut len, mut shift, mut n) = (0usize, 0u32, 0usize);
        loop {
            let b = *rest.get(9 + n).ok_or("truncated chunk length")?;
            len |= ((b & 0x7f) as usize)
                .checked_shl(shift)
                .ok_or("chunk length overflow")?;
            n += 1;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if n > 9 {
                return Err("chunk length overflow".into());
            }
        }
        let total = (9 + n).checked_add(len).ok_or("chunk length overflow")?;
        let chunk = rest.get(..total).ok_or("truncated chunk")?;
        let change = Change::try_from(chunk).map_err(err)?;
        if change.hash().0[..4] != chunk[4..8] {
            return Err("chunk checksum mismatch".into());
        }
        changes.push(change);
        pos += total;
    }
    Ok(changes)
}

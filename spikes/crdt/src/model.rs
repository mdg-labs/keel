//! Library-neutral description of a Keel workspace: items, fields, commands and their metadata.

use std::collections::BTreeMap;

pub type ItemId = String;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldValue {
    Str(String),
    Int(i64),
    Bool(bool),
}

pub type Fields = Vec<(&'static str, FieldValue)>;

/// Where a node goes among its siblings. `Index` is clamped to the sibling count by the executor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    End,
    Index(usize),
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Create {
        id: ItemId,
        parent: Option<ItemId>,
        pos: Pos,
        fields: Fields,
        description: Option<String>,
    },
    SetFields {
        id: ItemId,
        fields: Fields,
    },
    SpliceDescription {
        id: ItemId,
        pos: usize,
        del: usize,
        ins: String,
    },
    Move {
        id: ItemId,
        parent: Option<ItemId>,
        pos: Pos,
    },
    /// Soft delete: sets the `deleted_at` tombstone field.
    Delete {
        id: ItemId,
        at_ms: i64,
    },
}

impl Cmd {
    pub fn name(&self) -> &'static str {
        match self {
            Cmd::Create { .. } => "create_item",
            Cmd::SetFields { .. } => "set_fields",
            Cmd::SpliceDescription { .. } => "edit_description",
            Cmd::Move { .. } => "move_item",
            Cmd::Delete { .. } => "delete_item",
        }
    }

    /// Number of CRDT-level edits the command stands for (field set, tree op, text splice).
    pub fn edit_count(&self) -> usize {
        match self {
            Cmd::Create {
                fields,
                description,
                ..
            } => 1 + fields.len() + description.is_some() as usize,
            Cmd::SetFields { fields, .. } => fields.len(),
            Cmd::SpliceDescription { .. } | Cmd::Move { .. } | Cmd::Delete { .. } => 1,
        }
    }
}

/// Per-command metadata every Keel command records (ADR-0005, invariant 9).
#[derive(Clone, Debug)]
pub struct CmdMeta {
    pub author: String,
    pub client: String,
    pub cmd: String,
    pub cmd_id: String,
    pub ts_ms: i64,
}

impl CmdMeta {
    /// Compact JSON stored as the commit message; the `cmd_id` keeps two commands of one peer
    /// from ever sharing a message (Loro merges consecutive same-message commits into one Change).
    pub fn to_message(&self) -> String {
        serde_json::json!({
            "author": self.author,
            "client": self.client,
            "cmd": self.cmd,
            "cmd_id": self.cmd_id,
            "ts_ms": self.ts_ms,
        })
        .to_string()
    }

    pub fn from_message(msg: &str) -> Option<CmdMeta> {
        let v: serde_json::Value = serde_json::from_str(msg).ok()?;
        Some(CmdMeta {
            author: v["author"].as_str()?.to_string(),
            client: v["client"].as_str()?.to_string(),
            cmd: v["cmd"].as_str()?.to_string(),
            cmd_id: v["cmd_id"].as_str()?.to_string(),
            ts_ms: v["ts_ms"].as_i64()?,
        })
    }

    pub fn ts_secs(&self) -> i64 {
        self.ts_ms / 1000
    }
}

/// What a reader sees of one item, independent of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemView {
    pub parent: Option<ItemId>,
    /// Position among the siblings under `parent` (0-based).
    pub index: usize,
    pub fields: BTreeMap<String, FieldValue>,
    pub description: Option<String>,
}

pub type View = BTreeMap<ItemId, ItemView>;

/// True when following `parent` links from any item never ends (an item is its own ancestor).
pub fn has_cycle(view: &View) -> bool {
    view.keys().any(|start| {
        let mut cur = view.get(start).and_then(|v| v.parent.as_ref());
        for _ in 0..=view.len() {
            match cur {
                None => return false,
                Some(p) => cur = view.get(p).and_then(|v| v.parent.as_ref()),
            }
        }
        true
    })
}

pub fn digest(view: &View) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (id, item) in view {
        id.hash(&mut h);
        item.parent.hash(&mut h);
        item.index.hash(&mut h);
        item.fields.hash(&mut h);
        item.description.hash(&mut h);
    }
    h.finish()
}

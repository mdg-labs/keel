//! Concurrency scenarios from ADR-0003, written once against `Replica` and run on both libraries.

use crate::model::*;
use crate::replica::Replica;

/// Two replicas of one workspace that can make concurrent changes and then exchange them.
pub struct Pair<R: Replica> {
    pub a: R,
    pub b: R,
    va: R::Version,
    vb: R::Version,
}

pub fn meta(author: &str, client: &str, cmd: &str, n: i64) -> CmdMeta {
    CmdMeta {
        author: author.to_string(),
        client: client.to_string(),
        cmd: cmd.to_string(),
        cmd_id: format!("cmd-{author}-{n}"),
        ts_ms: 1_760_000_000_000 + n * 1500,
    }
}

pub fn create(id: &str, parent: Option<&str>, title: &str) -> Cmd {
    Cmd::Create {
        id: id.to_string(),
        parent: parent.map(str::to_string),
        pos: Pos::End,
        fields: vec![
            ("id", FieldValue::Str(id.to_string())),
            ("title", FieldValue::Str(title.to_string())),
            ("status", FieldValue::Str("todo".to_string())),
        ],
        description: Some("initial description".to_string()),
    }
}

pub fn set(id: &str, field: &'static str, value: &str) -> Cmd {
    Cmd::SetFields {
        id: id.to_string(),
        fields: vec![(field, FieldValue::Str(value.to_string()))],
    }
}

pub fn mv(id: &str, parent: &str) -> Cmd {
    Cmd::Move {
        id: id.to_string(),
        parent: Some(parent.to_string()),
        pos: Pos::End,
    }
}

impl<R: Replica> Pair<R> {
    pub fn new() -> Self {
        let mut a = R::new(1);
        let mut b = R::new(2);
        let v0 = a.version();
        a.init_schema(1, None);
        let blob = a.export_since(&v0).expect("export");
        b.import(&blob).expect("import");
        let (va, vb) = (a.version(), b.version());
        Pair { a, b, va, vb }
    }

    /// Runs `cmds` on A, then syncs both ways.
    pub fn seed(&mut self, cmds: &[Cmd]) {
        for (i, c) in cmds.iter().enumerate() {
            self.a
                .apply(c, Some(&meta("seed", "test", c.name(), i as i64)))
                .expect("seed command");
        }
        self.exchange();
    }

    /// Both replicas send what they produced since the last exchange to each other.
    pub fn exchange(&mut self) {
        let blob_a = self.a.export_since(&self.va).expect("export a");
        let blob_b = self.b.export_since(&self.vb).expect("export b");
        if !blob_a.is_empty() {
            self.b.import(&blob_a).expect("b imports a");
        }
        if !blob_b.is_empty() {
            self.a.import(&blob_b).expect("a imports b");
        }
        self.a.refresh();
        self.b.refresh();
        self.va = self.a.version();
        self.vb = self.b.version();
    }

    pub fn views(&mut self) -> (View, View) {
        (self.a.view(), self.b.view())
    }
}

impl<R: Replica> Default for Pair<R> {
    fn default() -> Self {
        Self::new()
    }
}

/// Project P with epics E1..E3 and a task T (with a description) under E1.
pub fn seed_tree<R: Replica>(pair: &mut Pair<R>) {
    pair.seed(&[
        create("P", None, "project"),
        create("E1", Some("P"), "epic 1"),
        create("E2", Some("P"), "epic 2"),
        create("E3", Some("P"), "epic 3"),
        create("T", Some("E1"), "task"),
    ]);
}

/// Two peers move the same node to different parents (and edit different fields of it).
pub fn same_node_two_parents<R: Replica>() -> (View, View) {
    let mut p = Pair::<R>::new();
    seed_tree(&mut p);
    p.a.apply(
        &mv("T", "E2"),
        Some(&meta("alice", "desktop", "move_item", 1)),
    )
    .unwrap();
    p.a.apply(
        &set("T", "title", "renamed by A"),
        Some(&meta("alice", "desktop", "set_fields", 2)),
    )
    .unwrap();
    p.b.apply(
        &mv("T", "E3"),
        Some(&meta("bob", "desktop", "move_item", 3)),
    )
    .unwrap();
    p.b.apply(
        &set("T", "status", "done"),
        Some(&meta("bob", "desktop", "set_fields", 4)),
    )
    .unwrap();
    p.exchange();
    p.views()
}

/// A moves X under Y while B moves Y under X.
pub fn swap_parents<R: Replica>() -> (View, View) {
    let mut p = Pair::<R>::new();
    p.seed(&[
        create("P", None, "project"),
        create("X", Some("P"), "x"),
        create("Y", Some("P"), "y"),
    ]);
    p.a.apply(
        &mv("X", "Y"),
        Some(&meta("alice", "desktop", "move_item", 1)),
    )
    .unwrap();
    p.b.apply(&mv("Y", "X"), Some(&meta("bob", "desktop", "move_item", 2)))
        .unwrap();
    p.exchange();
    p.views()
}

/// A soft-deletes task T while B edits its title and description.
pub fn delete_vs_edit<R: Replica>() -> (View, View) {
    let mut p = Pair::<R>::new();
    seed_tree(&mut p);
    p.a.apply(
        &Cmd::Delete {
            id: "T".into(),
            at_ms: 1_760_000_100_000,
        },
        Some(&meta("alice", "desktop", "delete_item", 1)),
    )
    .unwrap();
    p.b.apply(
        &set("T", "title", "edited by B"),
        Some(&meta("bob", "desktop", "set_fields", 2)),
    )
    .unwrap();
    p.b.apply(
        &Cmd::SpliceDescription {
            id: "T".into(),
            pos: 0,
            del: 0,
            ins: "B wrote this. ".into(),
        },
        Some(&meta("bob", "desktop", "edit_description", 3)),
    )
    .unwrap();
    p.exchange();
    p.views()
}

/// What happened when every truncation, and a bit flip at every byte position, was imported.
#[derive(Debug, Default)]
pub struct Corruption {
    pub tried: usize,
    pub rejected: usize,
    pub panicked: usize,
    /// Accepted, but nothing changed: the damaged data was silently ignored.
    pub accepted_ignored: usize,
    /// Accepted and only part of the content arrived.
    pub accepted_partial: usize,
    /// Accepted and the document ended up equal to the intact result.
    pub accepted_intact: usize,
    /// Rejected imports that nevertheless changed the receiver's visible state.
    pub rejected_but_changed: usize,
    /// Up to five descriptions of accepted variants.
    pub accepted_examples: Vec<String>,
}

impl Corruption {
    pub fn all_rejected(&self) -> bool {
        self.rejected == self.tried && self.panicked == 0
    }
}

fn corrupt_variants(blob: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = (0..blob.len())
        .map(|n| (format!("truncated to {n} bytes"), blob[..n].to_vec()))
        .collect();
    for i in 0..blob.len() {
        let mut flipped = blob.to_vec();
        flipped[i] ^= 1 << (i % 8);
        out.push((format!("bit {} of byte {i} flipped", i % 8), flipped));
    }
    // Every bit of the first bytes (magic, checksum, header fields).
    for i in 0..blob.len().min(32) {
        for bit in 0..8 {
            let mut flipped = blob.to_vec();
            flipped[i] ^= 1 << bit;
            out.push((format!("bit {bit} of byte {i} flipped"), flipped));
        }
    }
    out
}

fn small_workspace<R: Replica>() -> (R, Vec<u8>, R::Version) {
    let mut s = R::new(1);
    let v_empty = s.version();
    s.init_schema(1, Some(&meta("alice", "desktop", "init", 0)));
    s.apply(
        &create("P", None, "project"),
        Some(&meta("alice", "desktop", "create_item", 1)),
    )
    .unwrap();
    s.apply(
        &create("E", Some("P"), "epic"),
        Some(&meta("alice", "desktop", "create_item", 2)),
    )
    .unwrap();
    let v_base = s.version();
    let base_blob = s.export_since(&v_empty).unwrap();
    s.apply(
        &create("T", Some("E"), "task"),
        Some(&meta("alice", "desktop", "create_item", 3)),
    )
    .unwrap();
    s.apply(
        &set("T", "status", "done"),
        Some(&meta("claude", "mcp", "set_fields", 4)),
    )
    .unwrap();
    s.apply(
        &mv("T", "P"),
        Some(&meta("alice", "desktop", "move_item", 5)),
    )
    .unwrap();
    s.apply(
        &Cmd::SpliceDescription {
            id: "T".into(),
            pos: 3,
            del: 2,
            ins: "XYZ".into(),
        },
        Some(&meta("alice", "desktop", "edit_description", 6)),
    )
    .unwrap();
    (s, base_blob, v_base)
}

/// `attempt` returns the import result and the digest of the receiver afterwards.
fn run_variants(
    variants: Vec<(String, Vec<u8>)>,
    before: u64,
    intact: u64,
    mut attempt: impl FnMut(&[u8]) -> (Result<(), String>, u64),
) -> Corruption {
    let mut c = Corruption::default();
    for (what, bytes) in variants {
        c.tried += 1;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| attempt(&bytes))) {
            Err(_) => c.panicked += 1,
            Ok((Err(_), after)) => {
                c.rejected += 1;
                if after != before {
                    c.rejected_but_changed += 1;
                }
            }
            Ok((Ok(()), after)) => {
                if after == intact {
                    c.accepted_intact += 1;
                } else if after == before {
                    c.accepted_ignored += 1;
                } else {
                    c.accepted_partial += 1;
                }
                if c.accepted_examples.len() < 5 {
                    c.accepted_examples.push(what);
                }
            }
        }
    }
    c
}

/// Damaged incremental update blobs imported into a replica that already holds the base state.
pub fn corrupt_update_blobs<R: Replica>() -> Corruption {
    corrupt_update_blobs_with::<R>(|r, bytes| r.import(bytes))
}

/// Same, with a caller-chosen import function (to compare a library's plain and checked paths).
pub fn corrupt_update_blobs_with<R: Replica>(
    import: impl Fn(&mut R, &[u8]) -> Result<(), String>,
) -> Corruption {
    let (mut s, base_blob, v_base) = small_workspace::<R>();
    let blob = s.export_since(&v_base).unwrap();
    let intact = digest(&s.view());
    let mut reference = R::new(2);
    reference.import(&base_blob).unwrap();
    let before = digest(&reference.view());
    run_variants(corrupt_variants(&blob), before, intact, |bytes| {
        let mut r = R::new(2);
        r.import(&base_blob).unwrap();
        let res = import(&mut r, bytes);
        (res, digest(&r.view()))
    })
}

/// Damaged snapshots passed to the loader.
pub fn corrupt_snapshots<R: Replica>() -> Corruption {
    let (mut s, _, _) = small_workspace::<R>();
    let snapshot = s.snapshot().unwrap();
    let intact = digest(&s.view());
    run_variants(
        corrupt_variants(&snapshot),
        0,
        intact,
        |bytes| match R::load(2, bytes) {
            Ok(mut r) => (Ok(()), digest(&r.view())),
            Err(e) => (Err(e), 0),
        },
    )
}

/// One human and one agent command on the same peer, in sequence, read back through the history.
pub struct Attribution {
    pub status_history: Vec<crate::replica::FieldChange>,
    pub priority_history: Vec<crate::replica::FieldChange>,
    pub after_reload: Vec<crate::replica::FieldChange>,
}

pub fn attribution<R: Replica>() -> Attribution {
    let mut r = R::new(1);
    r.init_schema(1, Some(&meta("alice", "desktop", "init", 0)));
    r.apply(
        &create("T", None, "task"),
        Some(&meta("alice", "desktop", "create_item", 1)),
    )
    .unwrap();
    let human = |n: i64, cmd: &str| CmdMeta {
        ts_ms: 1_760_000_010_000 + n,
        ..meta("alice", "desktop", cmd, n)
    };
    let agent = |n: i64, cmd: &str| CmdMeta {
        ts_ms: 1_760_000_010_000 + n,
        ..meta("agent:claude", "mcp", cmd, n)
    };
    // Same peer, same second, alternating authors; two writes to `status`.
    r.apply(
        &set("T", "status", "in_progress"),
        Some(&agent(100, "set_fields")),
    )
    .unwrap();
    r.apply(&set("T", "status", "done"), Some(&human(300, "set_fields")))
        .unwrap();
    r.apply(
        &Cmd::SetFields {
            id: "T".into(),
            fields: vec![("priority", FieldValue::Int(1))],
        },
        Some(&agent(450, "set_fields")),
    )
    .unwrap();
    let status_history = r.field_history("T", "status");
    let priority_history = r.field_history("T", "priority");
    let snapshot = r.snapshot().unwrap();
    let mut reloaded = R::load(2, &snapshot).unwrap();
    let after_reload = reloaded.field_history("T", "status");
    Attribution {
        status_history,
        priority_history,
        after_reload,
    }
}

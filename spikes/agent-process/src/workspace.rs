//! A workspace folder opened by one process as one CRDT peer (option B of ADR-0012).
//!
//! ```text
//! <ws>/workspace.lock            shared lock held by every open process (exclusive = compaction)
//! <ws>/probe.txt                 id of the item the benchmarks read and write
//! <ws>/doc/snapshot.bin          base snapshot (fixture)
//! <ws>/doc/updates/<peer>/peer.lock   OS file lock held by the one process writing as <peer>
//! <ws>/doc/updates/<peer>/owner       client kind ("app", "cli", "mcp") and person owning this id
//! <ws>/doc/updates/<peer>/0.seg       append-only update log (see `log`)
//! ```

use crate::log::{self, LogCursor, LogWriter, OwnLog, Split, Tail};
use crate::winsec;
use keel_crdt_spike::fixture::{generate, Scale};
use keel_crdt_spike::loro_impl::LoroReplica;
use keel_crdt_spike::model::{digest, Cmd, CmdMeta, FieldValue};
use keel_crdt_spike::replica::{build_history, Replica};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SEGMENT: &str = "0.seg";

pub fn now_unix_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after 1970")
        .as_nanos()
}

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn io_err(what: &str, path: &Path, e: io::Error) -> String {
    format!("{what} {}: {e}", path.display())
}

pub fn updates_dir(ws: &Path) -> PathBuf {
    ws.join("doc").join("updates")
}

pub fn segment_path(ws: &Path, peer: u64) -> PathBuf {
    updates_dir(ws).join(peer.to_string()).join(SEGMENT)
}

/// Which peer id a process writes as.
#[derive(Clone, Debug)]
pub enum PeerChoice {
    /// Exactly this id; refuse to open when another process holds it.
    Fixed(u64),
    /// Any id owned by this client kind and the process's person (its author) that no running
    /// process holds, or a new one.
    Client(String),
}

#[derive(Debug)]
pub enum OpenError {
    /// Another process holds the peer id (or, for the workspace lock, a compaction runs).
    Locked(String),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Locked(m) => write!(f, "locked: {m}"),
            OpenError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl From<String> for OpenError {
    fn from(s: String) -> Self {
        OpenError::Other(s)
    }
}

/// Opens (creating if needed) `path` and takes an exclusive OS lock on it without waiting.
/// `Ok(None)`: another process holds it. The OS drops the lock when the handle closes or the
/// process dies, so a crashed holder never leaves it behind.
fn try_lock_exclusive(path: &Path) -> Result<Option<File>, String> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| io_err("open", path, e))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io_err("lock", path, e)),
    }
}

pub fn try_lock_workspace_exclusive(ws: &Path) -> Result<Option<File>, String> {
    try_lock_exclusive(&ws.join("workspace.lock"))
}

fn lock_workspace_shared(ws: &Path) -> Result<File, OpenError> {
    let path = ws.join("workspace.lock");
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| io_err("open", &path, e))?;
    match f.try_lock_shared() {
        Ok(()) => Ok(f),
        Err(TryLockError::WouldBlock) => Err(OpenError::Locked(
            "workspace is locked exclusively (compaction)".into(),
        )),
        Err(TryLockError::Error(e)) => Err(io_err("lock", &path, e).into()),
    }
}

struct PeerSlot {
    peer: u64,
    lock: File,
    valid_len: u64,
    torn_bytes: u64,
}

fn take_slot(ws: &Path, peer: u64) -> Result<Option<PeerSlot>, String> {
    let dir = updates_dir(ws).join(peer.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| io_err("create", &dir, e))?;
    let Some(lock) = try_lock_exclusive(&dir.join("peer.lock"))? else {
        return Ok(None);
    };
    let seg = dir.join(SEGMENT);
    match log::check_own(&seg).map_err(|e| io_err("read", &seg, e))? {
        OwnLog::Usable {
            valid_len,
            torn_bytes,
        } => Ok(Some(PeerSlot {
            peer,
            lock,
            valid_len,
            torn_bytes,
        })),
        OwnLog::Damaged(reason) => Err(format!(
            "log of peer {peer} is damaged ({reason}); refusing to write as this peer"
        )),
    }
}

fn peer_dirs(ws: &Path) -> Result<Vec<u64>, String> {
    let dir = updates_dir(ws);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err("list", &dir, e)),
    };
    let mut peers = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_err("list", &dir, e))?;
        if let Some(p) = entry.file_name().to_str().and_then(|s| s.parse().ok()) {
            peers.push(p);
        }
    }
    peers.sort_unstable();
    Ok(peers)
}

fn allocate(ws: &Path, choice: &PeerChoice, person: &str) -> Result<PeerSlot, OpenError> {
    match choice {
        PeerChoice::Fixed(peer) => take_slot(ws, *peer)?
            .ok_or_else(|| OpenError::Locked(format!("peer {peer} is held by another process"))),
        PeerChoice::Client(kind) => {
            // A slot belongs to one person and one client kind for its whole life: the document
            // maps each peer id to one person (ADR-0005). The closing newline keeps a partly
            // written owner file from matching.
            let me = format!("{kind}\n{person}\n");
            for peer in peer_dirs(ws)? {
                let owner = updates_dir(ws).join(peer.to_string()).join("owner");
                match std::fs::read_to_string(&owner) {
                    Ok(o) if o == me => {}
                    Ok(_) => continue,
                    // A slot another process is creating right now has no owner file yet.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(io_err("read", &owner, e).into()),
                }
                match take_slot(ws, peer) {
                    Ok(Some(slot)) => return Ok(slot),
                    Ok(None) => continue,
                    Err(e) => eprintln!("skipping peer {peer}: {e}"),
                }
            }
            let peer = winsec::random_peer_id().map_err(|e| e.to_string())?;
            let dir = updates_dir(ws).join(peer.to_string());
            std::fs::create_dir_all(updates_dir(ws)).map_err(|e| io_err("create", &dir, e))?;
            std::fs::create_dir(&dir).map_err(|e| io_err("create", &dir, e))?;
            let slot = take_slot(ws, peer)?
                .ok_or_else(|| OpenError::Other(format!("new peer {peer} already locked")))?;
            std::fs::write(dir.join("owner"), &me)
                .map_err(|e| io_err("write", &dir.join("owner"), e))?;
            Ok(slot)
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct OpenReport {
    pub locks: Duration,
    pub snapshot_read: Duration,
    pub decode: Duration,
    pub logs: Duration,
    pub records: usize,
    pub peers: usize,
    pub torn_bytes_dropped: u64,
}

/// Records one scan imported from one peer.
#[derive(Debug, Clone)]
pub struct Pickup {
    pub peer: u64,
    pub records: usize,
}

pub struct Workspace {
    pub dir: PathBuf,
    pub peer: u64,
    pub replica: LoroReplica,
    author: String,
    client: String,
    writer: LogWriter,
    cursors: BTreeMap<u64, LogCursor>,
    /// Set when an append failed: the document then holds a change that is not on disk, and any
    /// later change would depend on it, so this process must not acknowledge another write.
    poisoned: bool,
    _peer_lock: File,
    _workspace_lock: File,
}

impl Workspace {
    pub fn open(
        dir: &Path,
        choice: &PeerChoice,
        author: &str,
        client: &str,
    ) -> Result<(Workspace, OpenReport), OpenError> {
        let mut report = OpenReport::default();
        let t = Instant::now();
        let workspace_lock = lock_workspace_shared(dir)?;
        let slot = allocate(dir, choice, author)?;
        report.locks = t.elapsed();
        report.torn_bytes_dropped = slot.torn_bytes;

        let t = Instant::now();
        let snap_path = dir.join("doc").join("snapshot.bin");
        let snapshot = std::fs::read(&snap_path).map_err(|e| io_err("read", &snap_path, e))?;
        report.snapshot_read = t.elapsed();
        let t = Instant::now();
        let replica = LoroReplica::load(slot.peer, &snapshot)?;
        report.decode = t.elapsed();

        let seg = segment_path(dir, slot.peer);
        let writer = LogWriter::open(&seg, slot.valid_len).map_err(|e| io_err("open", &seg, e))?;
        let mut ws = Workspace {
            dir: dir.to_path_buf(),
            peer: slot.peer,
            replica,
            author: author.to_string(),
            client: client.to_string(),
            writer,
            cursors: BTreeMap::new(),
            poisoned: false,
            _peer_lock: slot.lock,
            _workspace_lock: workspace_lock,
        };
        let t = Instant::now();
        // The own log is imported like every other one: the next op of this peer id must continue
        // after every op it ever wrote, or it reuses op ids.
        let picked = ws.import_logs(true)?;
        report.logs = t.elapsed();
        report.records = picked.iter().map(|p| p.records).sum();
        report.peers = ws.cursors.len();
        Ok((ws, report))
    }

    /// Imports every complete record that appeared in other peers' logs since the last scan.
    pub fn scan(&mut self) -> Result<Vec<Pickup>, String> {
        self.import_logs(false)
    }

    fn import_logs(&mut self, include_own: bool) -> Result<Vec<Pickup>, String> {
        let mut picked = Vec::new();
        for peer in peer_dirs(&self.dir)? {
            if peer == self.peer && !include_own {
                continue;
            }
            let cursor = self
                .cursors
                .entry(peer)
                .or_insert_with(|| LogCursor::new(segment_path(&self.dir, peer)));
            let new = cursor
                .read_new()
                .map_err(|e| io_err("read", &cursor.path, e))?;
            let mut n = 0;
            for (blob, end) in &new.records {
                self.replica
                    .import(blob)
                    .map_err(|e| format!("import from peer {peer} at {}: {e}", cursor.offset))?;
                cursor.offset = *end;
                n += 1;
            }
            if peer == self.peer && new.tail != Tail::Clean {
                // `take_slot` cut the own log back to its last valid record before we got here.
                return Err(format!("own log changed while opening: {:?}", new.tail));
            }
            if n > 0 {
                picked.push(Pickup { peer, records: n });
            }
        }
        if include_own {
            self.cursors.remove(&self.peer);
        }
        Ok(picked)
    }

    pub fn read_title(&mut self, id: &str) -> Option<String> {
        self.replica.read_title(id)
    }

    fn meta(&self) -> Result<CmdMeta, String> {
        Ok(CmdMeta {
            author: self.author.clone(),
            client: self.client.clone(),
            cmd: "set_fields".into(),
            cmd_id: winsec::random_hex(16).map_err(|e| e.to_string())?,
            ts_ms: i64::try_from(now_unix_ns() / 1_000_000).expect("ms fit i64"),
        })
    }

    /// One command: commit, export the update, append it to this peer's log, flush. Returns once
    /// the record is on disk; only then may the caller acknowledge the command.
    pub fn set_title(&mut self, id: &str, value: &str) -> Result<(), String> {
        self.set_title_with(id, value, |w, blob| w.append(blob))
    }

    pub fn set_title_split(
        &mut self,
        id: &str,
        value: &str,
        split: Split,
        between: impl FnOnce(),
    ) -> Result<(), String> {
        self.set_title_with(id, value, |w, blob| w.append_split(blob, split, between))
    }

    fn set_title_with(
        &mut self,
        id: &str,
        value: &str,
        write: impl FnOnce(&mut LogWriter, &[u8]) -> io::Result<()>,
    ) -> Result<(), String> {
        if self.poisoned {
            return Err("an earlier append failed; reopen the workspace before writing".into());
        }
        let meta = self.meta()?;
        let before = self.replica.version();
        self.replica.apply(
            &Cmd::SetFields {
                id: id.to_string(),
                fields: vec![("title", FieldValue::Str(value.to_string()))],
            },
            Some(&meta),
        )?;
        let written = self
            .replica
            .export_since(&before)
            .and_then(|blob| write(&mut self.writer, &blob).map_err(|e| e.to_string()));
        if let Err(e) = written {
            self.poisoned = true;
            return Err(format!("append to own log: {e}"));
        }
        Ok(())
    }

    pub fn digest(&mut self) -> u64 {
        digest(&self.replica.view())
    }
}

pub struct FixtureInfo {
    pub probe: String,
    pub items: usize,
    pub changes: usize,
    pub snapshot_bytes: usize,
    pub build: Duration,
}

/// Builds the ADR-0003 fixture (`spikes/crdt`) and writes it as the workspace's base snapshot.
pub fn create_fixture(dir: &Path, scale: &Scale, seed: u64) -> Result<FixtureInfo, String> {
    let t = Instant::now();
    let plan = generate(scale, seed);
    let (mut replicas, _) = build_history::<LoroReplica>(&plan, true)?;
    let r0 = &mut replicas[0];
    let snapshot = r0.snapshot()?;
    let doc = dir.join("doc");
    std::fs::create_dir_all(&doc).map_err(|e| io_err("create", &doc, e))?;
    std::fs::write(doc.join("snapshot.bin"), &snapshot)
        .map_err(|e| io_err("write", &doc.join("snapshot.bin"), e))?;
    std::fs::write(dir.join("probe.txt"), &plan.probe_id)
        .map_err(|e| io_err("write", &dir.join("probe.txt"), e))?;
    Ok(FixtureInfo {
        probe: plan.probe_id.clone(),
        items: r0.view().len(),
        changes: r0.change_count(),
        snapshot_bytes: snapshot.len(),
        build: t.elapsed(),
    })
}

pub fn probe(dir: &Path) -> Result<String, String> {
    std::fs::read_to_string(dir.join("probe.txt"))
        .map_err(|e| io_err("read", &dir.join("probe.txt"), e))
}

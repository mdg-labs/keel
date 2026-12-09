//! The interface both libraries implement, and the library-neutral history builder.

use crate::fixture::Plan;
use crate::model::*;
use std::time::{Duration, Instant};

/// One write to a field, as read back from the document's history.
#[derive(Debug, Clone)]
pub struct FieldChange {
    pub value: Option<FieldValue>,
    /// Keel's own metadata, decoded from the commit message.
    pub meta: Option<CmdMeta>,
    /// Timestamp the library itself stored with the change, in seconds.
    pub native_ts_secs: i64,
}

pub trait Replica: Sized {
    type Version: Clone;
    const NAME: &'static str;

    fn new(peer: u64) -> Self;
    fn load(peer: u64, snapshot: &[u8]) -> Result<Self, String>;
    fn init_schema(&mut self, version: i64, meta: Option<&CmdMeta>);
    fn schema_version(&mut self) -> Option<i64>;
    /// One Keel command is one commit.
    fn apply(&mut self, cmd: &Cmd, meta: Option<&CmdMeta>) -> Result<(), String>;
    fn version(&mut self) -> Self::Version;
    fn export_since(&mut self, since: &Self::Version) -> Result<Vec<u8>, String>;
    fn import(&mut self, bytes: &[u8]) -> Result<(), String>;
    /// Rebuild runtime lookup caches (the role Keel's SQLite index plays) after imports.
    /// Import without any extra validation the wrapper adds on top of the library call.
    fn import_unchecked(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.import(bytes)
    }
    fn refresh(&mut self);
    fn snapshot(&mut self) -> Result<Vec<u8>, String>;
    fn read_title(&mut self, id: &str) -> Option<String>;
    fn view(&mut self) -> View;
    /// Every recorded write to `field` of item `id`, oldest first.
    fn field_history(&mut self, id: &str, field: &str) -> Vec<FieldChange>;
    /// Number of changes the document holds (library's own unit).
    fn change_count(&mut self) -> usize;
    /// Library-specific size figures worth reporting next to the snapshot (name, bytes).
    fn extra_sizes(&mut self) -> Vec<(String, usize)> {
        Vec::new()
    }
    /// Other library-specific observations worth reporting.
    fn diagnostics(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Alternative load paths worth timing next to the default one (name, elapsed).
    fn load_variants(_snapshot: &[u8]) -> Vec<(String, Duration)> {
        Vec::new()
    }
}

#[derive(Debug, Default, Clone)]
pub struct BuildStats {
    pub commands: usize,
    pub edits: usize,
    pub rounds: usize,
    pub update_blob_bytes: usize,
    pub update_blobs: usize,
    pub elapsed: Duration,
}

/// Replays a plan on `plan.peers` replicas: every round each peer runs its commands, then all
/// peers exchange what they produced. Fails when the replicas have not converged at the end.
pub fn build_history<R: Replica>(
    plan: &Plan,
    with_meta: bool,
) -> Result<(Vec<R>, BuildStats), String> {
    let start = Instant::now();
    let mut replicas: Vec<R> = (0..plan.peers).map(|p| R::new(p as u64 + 1)).collect();
    let mut stats = BuildStats::default();

    let v0 = replicas[0].version();
    replicas[0].init_schema(1, None);
    let blob = replicas[0].export_since(&v0)?;
    for r in replicas.iter_mut().skip(1) {
        r.import(&blob)?;
    }

    for round in &plan.rounds {
        let mut blobs: Vec<Vec<u8>> = Vec::new();
        for (p, cmds) in round.per_peer.iter().enumerate() {
            let before = replicas[p].version();
            for planned in cmds {
                let meta = with_meta.then_some(&planned.meta);
                replicas[p]
                    .apply(&planned.cmd, meta)
                    .map_err(|e| format!("peer {p} {}: {e}", planned.cmd.name()))?;
                stats.commands += 1;
                stats.edits += planned.cmd.edit_count();
            }
            let blob = replicas[p].export_since(&before)?;
            stats.update_blob_bytes += blob.len();
            stats.update_blobs += 1;
            blobs.push(blob);
        }
        for (q, replica) in replicas.iter_mut().enumerate() {
            for (p, blob) in blobs.iter().enumerate() {
                if p != q && !blob.is_empty() {
                    replica
                        .import(blob)
                        .map_err(|e| format!("peer {q} importing from {p}: {e}"))?;
                }
            }
            replica.refresh();
        }
        stats.rounds += 1;
    }

    let d0 = digest(&replicas[0].view());
    for (p, r) in replicas.iter_mut().enumerate().skip(1) {
        if digest(&r.view()) != d0 {
            return Err(format!(
                "peer {p} diverged from peer 0 after the last round"
            ));
        }
    }
    stats.elapsed = start.elapsed();
    Ok((replicas, stats))
}

pub fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx]
}

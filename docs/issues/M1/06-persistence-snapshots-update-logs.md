---
id: M1-06
title: Persist workspaces as snapshots and per-peer update logs
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-05, M0-10]
---

## Original report

From ADR-0014 (proposed):

> 3. **Durability:** a command is acknowledged only after its update is written and flushed
>    (`fsync`) to the peer's log. Snapshots are written to a temp file and renamed atomically.
> 4. **Compaction:** when the update log passes a size or count threshold, the core writes a new
>    snapshot and removes updates the snapshot contains.
> 5. **Per-peer logs** mean two processes never append to the same file.

## Summary

Stores a workspace on disk as the folder layout of ADR-0014: `workspace.json`, snapshots,
per-peer append-only update logs and an empty `attachments/` folder; loads it back, compacts it,
and allocates peer IDs so that no two processes write with the same one.

## Design references

ADR-0014 (layout, durability, compaction, OneDrive note); ADR-0012 and the process-model spike
report `docs/spikes/agent-process-model.md` (M0-10) for who writes concurrently; ADR-0003
consequences (peer IDs never shared); ARCHITECTURE.md §8.

## Current state

Nothing yet.

## Proposed approach

- `Store::create(dir, workspace_id)` / `Store::open(dir, peer_policy) -> (Store, OpenReport)`.
- Load = newest valid `doc/snapshot-<n>.bin` plus every update file not contained in it.
- `Store::append(update) -> Result<()>` writes `doc/updates/<peer>/<seq>.bin` (or a segment file),
  then `File::sync_all` before returning; on Windows there is no directory fsync, which the module
  documents.
- Peer ID allocation: a lock file per peer directory held with an OS file lock for the lifetime of
  the `Store`; a process that cannot take a peer's lock uses a fresh peer ID (policy per M0-10).
- `Store::compact()`: snapshot to a temp file, `sync_all`, rename to the next `snapshot-<n+1>.bin`,
  then delete update files the snapshot contains; keep the previous snapshot until the new one
  loads.
- `workspace.json` holds only `format_version`, `workspace_id`, `created_at`.

## Acceptance criteria

- [ ] Failure scenario reproduced: `cargo test -p keel-store persist::killed_after_ack` — a child
      process appends an update, receives `Ok`, then aborts (`std::process::abort`); the parent
      reopens the folder and the change is present. Repeated 20 times.
- [ ] `cargo test -p keel-store persist::crash_during_compaction` passes: a leftover temp snapshot
      and a missing rename (simulated) still open to the full state from the previous snapshot plus
      logs; the temp file is cleaned up on open.
- [ ] `cargo test -p keel-store persist::truncated_update_file` passes: a truncated last update file
      is skipped and reported in `OpenReport.skipped`, all earlier updates load, and nothing panics.
- [ ] `cargo test -p keel-store persist::peer_lock` passes: a second `Store` in another process
      refuses to write with a peer ID whose lock is held; it opens with a fresh peer ID instead
      (or the policy M0-10 decided), and both processes' updates are readable after reopen.
- [ ] `cargo test -p keel-store persist::compaction_keeps_state` passes: after 5,000 appends and
      `compact()`, the canonical export before and after reopening is equal and the update folder
      holds no file the snapshot already contains.
- [ ] `cargo test -p keel-store persist::newer_format_refused` passes: a `workspace.json` with a
      higher `format_version` is refused with a typed error, and no file in the folder changes.
- [ ] All tests use temporary directories; no test reads or writes `%APPDATA%\Keel`.
- [ ] Reachable via: `crates/keel-store/src/lib.rs` → `Store::create` / `Store::open` (called by
      `keel-core` from M1-08 on).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on
      Windows and Linux.

## Out of scope

- Document schema migrations on open (M1-07).
- The SQLite index file (M1-12) and the attachment blob store (M5, Q24).
- Watching other processes' logs for live updates (M3, the way ADR-0012 decides; the
  `Core::import_updates` entry point is M1-08). Logs of other peers are still loaded on open.
- Backup and export (M5); warning when the folder is inside OneDrive (M2 UI, Q22).

## Scope hint

`crates/keel-store/src/persist/`, `crates/keel-store/tests/persist.rs` · ~900 changed lines ·
Expected files: 7 reviewable (`crates/keel-store/src/persist/{mod,layout,log,snapshot,peer_lock}.rs`,
`crates/keel-store/src/lib.rs`, `crates/keel-store/tests/persist.rs`)

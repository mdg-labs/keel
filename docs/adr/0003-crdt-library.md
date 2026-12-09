# ADR-0003: CRDT library: Loro or Automerge

- Status: proposed
- Date: 2026-12-09
- Settled by: M0 spike "Choose the CRDT library: Loro vs Automerge" (`docs/issues/M0/07-spike-crdt-library.md`)

## Context

The CRDT document is Keel's source of truth ([ADR-0002](0002-local-first-crdt-source-of-truth.md)).
It must hold: a movable tree for the hierarchy, ordering, maps for entity fields, (rich) text for
descriptions, per-change authorship and history, incremental updates for a future relay, and a
document of about 10,000 tasks with acceptable load time and memory.

Two mature Rust CRDT libraries fit: **Loro** and **Automerge**. Research on 2026-12-09 (sources
below) found:

| Requirement | Loro 1.20.0 | Automerge 0.12.0 (Rust) / 3.5.0 (JS) |
|---|---|---|
| Movable tree | Native `LoroTree` (Kleppmann et al. move; a move that would form a cycle is recorded but ineffective); sibling order by fractional index | None. Re-parenting = delete + re-insert, which can duplicate a node or lose concurrent edits; a move op is unscheduled |
| Ordering | Built into the tree; `LoroMovableList` (≈80 % slower encode/decode, ≈50 % more memory than List) | Own fractional keys in map fields |
| Fields | `LoroMap` (LWW); tree node metadata is a map | Maps, conflicts visible via `get_all` |
| Rich text | `LoroText` with marks; ProseMirror/Tiptap binding | Peritext-style marks and blocks; ProseMirror binding |
| Authorship | Peer ID (u64) per change only; author must be mapped (peer → person map in the doc, or commit message) | First-class `Author` per actor (new in 0.12.0 / 3.5.0) |
| Commit metadata | Persisted commit message and timestamp; consecutive local commits merge into one Change unless the message differs | `CommitOptions { message, time }` |
| Incremental export | `ExportMode::Updates { from }`, `import`, `import_batch`, local-update callback; checksummed blobs, any order | `save_after(heads)`, `load_incremental`; hash-addressed chunks; sync protocol needs both ends to hold the doc |
| Compaction | Snapshot; shallow snapshot drops old history (all peers must be synced first) | Snapshot; no history truncation |
| Format stability | "Stable since 1.0" (binary); JSON-update encoding changed in 1.19 | File format unchanged since 2.0; spec is a draft; Rust crate is 0.x with breaking minors |
| Published load speed | Milliseconds for snapshot decode | Hundreds of ms for the same traces |
| Published size | Often larger on text traces, smaller on map-heavy ones | Often smaller |
| Rust ergonomics | No derive/mapping helper found | `autosurgeon` (`Reconcile` / `Hydrate`) |
| Maintenance | Very active; concentrated on one main contributor | Ink & Switch team; frequent breaking 0.x releases |
| License | MIT | MIT |

No published benchmark uses a project-management-shaped document of ~10,000 entities, so Keel
measures it itself.

## Decision (proposed)

**Loro is the leading candidate**, because the movable tree is a hard requirement
([ADR-0005](0005-sync-ready-data-model.md), rule 8) and Automerge has no move operation; emulating
re-parenting with delete + re-insert is exactly the duplication / lost-edit failure the convergence
tests exist to prevent. Automerge stays in the spike because of its first-class authorship, its
team and `autosurgeon`.

The spike decides, against these **pass/kill criteria** on the synthetic Keel document (10,000
tasks in a 4-level tree, 10–15 fields each, ~30 % with 1–5 KB descriptions, 100,000+ edits from 3–5
peers, including ~5,000 re-parents/reorders), measured in Rust on the maintainer's Windows machine:

- cold load from snapshot to first query ≤ 1 s, and resident memory after load ≤ 300 MB;
- single-command commit + incremental export ≤ 20 ms (p95);
- concurrent re-parent tests (same node to two parents; A-under-B vs B-under-A; delete vs edit)
  converge without duplicates or lost edits;
- per-command author, client and timestamp can be read back for a field's history, even when
  consecutive commits come from the same peer;
- corrupt or truncated update blobs return an error, never panic.

A library that fails a criterion is rejected; if both pass, Loro is chosen unless Automerge is
clearly better on memory and authorship with an acceptable tree emulation.

## Consequences (if Loro is accepted)

- Authorship needs Keel's own mapping: a `peers` map in the document (peer ID → person ID, client)
  plus the command's metadata (author, client, command name) in the commit message as compact JSON,
  with a distinct commit message per command so Loro never merges two commands into one Change.
- Timestamps: `set_record_timestamp(true)` must be set on every load (it is not persisted), or the
  core sets `set_next_commit_timestamp` explicitly per command.
- Peer IDs are allocated per process and must never be used by two processes at once
  ([ADR-0012](0012-agent-access-process-model.md)).
- Loro's `UndoManager` has open issues with trees; Keel implements undo as inverse commands and
  does not rely on it unless the spike shows it is solid.
- Loro releases often and has changed behaviour within 1.x (1.18, 1.19); the crate is pinned to an
  exact minor and upgraded deliberately with the convergence tests as the gate.

## References

- Loro: <https://github.com/loro-dev/loro>, docs source <https://github.com/loro-dev/loro-docs>,
  `LoroTree` <https://docs.rs/loro/latest/loro/struct.LoroTree.html>, `ExportMode`
  <https://docs.rs/loro/latest/loro/enum.ExportMode.html>
- Automerge: <https://github.com/automerge/automerge>, move issue
  <https://github.com/automerge/automerge/issues/352>, tree discussion
  <https://github.com/automerge/automerge/discussions/1574>, Automerge 3
  <https://automerge.org/blog/automerge-3/>, September 2026 release notes
  <https://automerge.org/blog/2026-september/>
- Benchmarks: <https://kizakicorp.github.io/crdt-benchmarks/>,
  <https://github.com/darkskygit/crdt-bench-native>

# ADR-0003: CRDT library: Loro

- Status: accepted (Loro 1.20.0, pinned `=1.20.0`)
- Date: 2026-12-09
- Settled by: M0 spike "Choose the CRDT library: Loro vs Automerge" (`docs/issues/M0/07-spike-crdt-library.md`);
  report in [`docs/spikes/crdt-library.md`](../spikes/crdt-library.md), code in `spikes/crdt/`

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
| Compaction | Snapshot; shallow snapshot drops old history up to the latest version that every change precedes or follows (all peers must be synced first) | Snapshot; no history truncation |
| Format stability | "Stable since 1.0" (binary); JSON-update encoding changed in 1.19 | File format unchanged since 2.0; spec is a draft; Rust crate is 0.x with breaking minors |
| Published load speed | Milliseconds for snapshot decode | Hundreds of ms for the same traces |
| Published size | Often larger on text traces, smaller on map-heavy ones | Often smaller |
| Rust ergonomics | No derive/mapping helper found | `autosurgeon` (`Reconcile` / `Hydrate`) |
| Maintenance | Very active; concentrated on one main contributor | Ink & Switch team; frequent breaking 0.x releases |
| License | MIT | MIT |

No published benchmark uses a project-management-shaped document of ~10,000 entities, so Keel
measures it itself.

## Decision

**Loro 1.20.0 is Keel's CRDT library.** The crate is pinned to the exact version (`loro = "=1.20.0"`)
and upgraded deliberately, with the convergence tests as the gate. The movable tree is a hard
requirement ([ADR-0005](0005-sync-ready-data-model.md), rule 8) and Automerge has no move operation:
re-parenting there is a `parent` field plus a fractional `rank`, which allows cycles after a merge,
rank ties and needs a hand-written strict import.

The spike measured both libraries on the synthetic Keel document (10,000 tasks in a 4-level tree,
13 fields each plus a 1 to 5 KB description on 30 %, 54,800 commands and 225,802 edits from 4 peers,
including 5,005 re-parents and reorders), release build, on the maintainer's Windows machine, against
these **pass/kill criteria**:

| Criterion | Limit | Loro 1.20.0 | Automerge 0.12.0 |
|---|---|---|---|
| Cold load, snapshot to first read of one task | 1 s | 122 ms. Pass | 3.3 to 5.4 s. **Fail** |
| Resident memory after load | 300 MB | 43 MB (74 MB after 1,000 commands). Pass | 47 MB (130 MB after 1,000 commands). Pass |
| Single-command commit + incremental export, p95 | 20 ms | 0.036 ms. Pass | 0.144 ms. Pass |
| Same node to two parents; A under B vs B under A; delete vs edit | converge, no duplicate, no lost edit | Pass (no cycle, one move ineffective) | Converges, but A under B vs B under A leaves a cycle |
| Author, client, timestamp per command on one peer | readable | Pass (commit message) | Pass (commit message; native `Author` opens a new actor per switch) |
| Truncated or bit-flipped blob | error, no panic | Pass, with one exception: no panic; 1,478 of 1,586 damaged update blobs rejected, the other 108 are flips in 12 header bytes Loro does not check and leave the result unchanged | Only with a strict wrapper; `load_incremental` returns `Ok` for damaged blobs |

A library that fails a criterion is rejected. Automerge fails the load criterion, so the tie-break
(Loro unless Automerge is clearly better on memory and authorship) was not needed. Automerge's
snapshot is smaller (5.8 MB against 18.0 MB); that costs disk, not latency, and does not outweigh
the load time and the missing tree.

## Consequences

- Authorship needs Keel's own mapping: a `peers` map in the document (peer ID to person ID, client)
  plus the command's metadata (author, client, command name, command id, millisecond timestamp) in
  the commit message as compact JSON (about 150 bytes, 3.0 MB of the 18.0 MB snapshot). Every command
  that writes at least one operation carries a distinct message (the command id) so Loro never
  merges two commands into one Change; confirmed by test
  (`identical_commit_messages_merge_into_one_change`). A command is one commit, not necessarily one
  Change: Loro stores a commit whose operations are too large for one block (about 4 KiB of encoded
  operations, as a batch of a few dozen items or a long description makes) as several consecutive
  Changes of one peer with the same message and timestamp
  (`splits_a_large_commit_into_parts` in `crates/keel-store/tests/history.rs`). A command is
  therefore identified by the command ID in its commit metadata, and history treats the commit as
  its unit. A command whose writes change nothing, such
  as `SetFields` with the value the field already holds, adds no operation in Loro 1.20.0, so its
  commit creates no Change and the command has no history entry (confirmed with the spike: the
  Change count and the field history were the same before and after, while a changed value added
  one Change). The core's command layer skips them: a valid command whose writes the document
  already holds succeeds without a commit (`Executed::change` is `None`), sends no event, and is
  recorded nowhere, so it has no history entry (`keel-core`, module docs of `core`).
- Timestamps: Loro stores whole seconds, and a loaded document records no wall-clock time until
  `set_record_timestamp(true)` is called again (confirmed by test). The store sets it whenever it
  creates or loads a document and passes the command's time in whole seconds with each commit
  (`CommitOptions::timestamp`); the millisecond time lives in the message.
  The fractional-index setting is persisted in the snapshot.
- Peer IDs are allocated per process and must never be used by two processes at once
  ([ADR-0012](0012-agent-access-process-model.md)). The store calls `set_peer_id` with the allocated
  ID every time it opens a workspace for writing (a read-only open takes no peer).
- Keel ids are not Loro tree ids: a runtime map from item id to `TreeID` is built by scanning the
  tree after load (74 to 90 ms at 10,000 items) and kept by the store (`WorkspaceDoc`), which scans
  again after an import.
- Deletion stays a tombstone field. Loro's native tree delete hides the whole subtree, including
  children created concurrently on another peer (confirmed by test); Keel does not use it
  (compaction writes a snapshot, [ADR-0014](0014-persistence-on-disk.md) point 4).
- A move that would form a cycle becomes ineffective on merge; the losing peer's move is dropped
  without an error, so clients refresh from the document after a sync.
- Loro's `UndoManager` has open issues with trees; Keel implements undo as inverse commands and does
  not rely on it. The spike did not evaluate it (Q8 is out of its scope).
- Loro releases often and has changed behaviour within 1.x (1.18, 1.19); the crate is pinned to an
  exact version and upgraded deliberately with the convergence tests as the gate.
- Snapshots are large for this document (18.0 MB, 11.5 MB with zstd level 3; about 59 % of it is
  history, which only a shallow snapshot at a single-head version drops, see ADR-0014) and memory
  is loaded lazily (43 MB after load, 52 MB after reading every item, 74 MB after 1,000 commands);
  both are re-measured when `keel-store` lands.

## Implementation notes

- **2026-12-11:** the consequences are worded for `keel-store` and `keel-core` as they landed. A
  command is one commit, which Loro may store as several Changes, so the command ID in the commit
  metadata identifies a command. The store, not the core, sets the library's timestamp recording and
  the peer ID, and holds the map from Keel IDs to tree IDs. A command that changes nothing is
  skipped by the core, which the consequences left to it. Loro's native tree delete is not used at
  all: compaction writes a snapshot and drops no history.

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
- Spike report with measurements, raw output and test results: [`docs/spikes/crdt-library.md`](../spikes/crdt-library.md)

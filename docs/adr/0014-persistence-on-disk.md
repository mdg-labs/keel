# ADR-0014: Persistence on disk: workspace folder, update log, snapshots

- Status: proposed (layout confirmed for the chosen library, Loro, by the CRDT library spike;
  history compaction is open; the process-model spike and the M1 persistence item settle the rest)
- Date: 2026-12-09
- Settled by: the CRDT library spike (M0, done: [report](../spikes/crdt-library.md)) and the
  process-model spike (M0); confirmed when the M1 persistence item lands

## Context

The CRDT document is the source of truth ([ADR-0002](0002-local-first-crdt-source-of-truth.md)).
It has to be stored so that a crash never loses an acknowledged change, loading stays fast as
history grows, and updates remain discrete units that a future relay can carry
([ADR-0007](0007-sync-via-dumb-relay.md)). Several processes on one machine may write
([ADR-0012](0012-agent-access-process-model.md)).

## Decision (proposed)

1. **One CRDT document per workspace.** The workspace is the unit of storage, sharing and sync.
2. **One folder per workspace** under the app's data directory (on Windows
   `%APPDATA%\Keel\workspaces\<workspace-id>\`). `keel-core` resolves it, so the app, the CLI and
   the MCP server agree; it is not Tauri's app data directory, which is named after the bundle
   identifier. `KEEL_DATA_DIR` overrides it for tests and development runs:

   ```text
   <workspace-id>/
     workspace.json          # format version, workspace id, created_at (no business data)
     doc/
       snapshot-<n>.bin      # latest full snapshot (older ones kept until the next succeeds)
       updates/
         <peer-id>/          # one append-only log per writing peer
           <seq>.bin         # one CRDT update per committed command, or batched segments
     attachments/
       sha256/ab/cdef…       # content-addressed blobs
     index.sqlite            # rebuildable index (ADR-0002); safe to delete
     index.sqlite-wal
   ```

3. **Durability:** a command is acknowledged only after its update is written and flushed
   (`fsync`) to the peer's log. Snapshots are written to a temp file and renamed atomically.
4. **Compaction:** when the update log passes a size or count threshold, the core writes a new
   snapshot and removes updates the snapshot contains. History is kept in the snapshot unless the
   user explicitly compacts history.
5. **Per-peer logs** mean two processes never append to the same file. Whether two processes may
   write at the same time at all depends on the process model chosen in ADR-0012.
6. The data folder must not be inside a OneDrive- or Dropbox-synced folder by default, because file
   sync tools can produce conflicting copies of log files. The app warns when the folder is moved
   into one.

## Consequences

- Load = newest snapshot + all updates not yet in it. The CRDT spike measured Loro at 10,000 tasks:
  the snapshot alone loads and answers a first read in 122 ms; importing 10,000 further single-field
  updates one by one took another 157 ms, so a log that is never compacted still loads in about
  0.3 s at that size.
- Backup (M5) is a copy of the `doc/` and `attachments/` folders, or an export of one snapshot.
- The snapshot and update formats and APIs are Loro's (ADR-0003); see "Loro 1.20.0 notes" below.

## Alternatives considered

- **Store CRDT updates as rows in SQLite:** one file and transactional, but it mixes the source of
  truth with the throwaway index, and the index is meant to be deletable.
- **A single document file rewritten on each change:** simple, but slow for large documents and
  unsafe against crashes without extra care.

## Loro 1.20.0 notes (from the CRDT library spike)

The spike ([report](../spikes/crdt-library.md)) confirms the layout above for Loro and adjusts two
details.

Confirmed:

- Snapshot = `LoroDoc::export(ExportMode::Snapshot)`, loaded with `LoroDoc::from_snapshot`. At 10,000
  tasks it is 18.0 MB (11.5 MB with zstd level 3) and loads in 38 ms; with the lookup map built for
  the first read, 122 ms.
- Update = `export(ExportMode::updates(&version_before_the_command))`, applied with `import` (or
  `import_batch`). A single-field command produces about 240 bytes; blobs can be applied in any
  order and more than once, and a change whose dependencies are missing waits until they arrive.
- Loro checks a blob before applying it, but not all of it. In the spike (every truncation length,
  a bit flip at every byte, every bit of the first 32 bytes) no variant panicked, 1,478 of 1,586
  damaged update blobs were rejected with an error, and a rejected import left the document
  unchanged. The other 108 were bit flips in blob bytes 4..16: Loro verifies only bytes 16..20 of
  its 16-byte header checksum field (an xxh32 over the bytes after the 20-byte header), so it
  accepted them, with a result identical to the undamaged import. Snapshots behaved the same
  (2,452 of 2,560 rejected, 108 accepted, each loading to the undamaged state). Loro's check
  therefore kept damaged content out of the document in every case tested, but it cannot tell Keel
  that the stored bytes are the bytes written, and it is one 32-bit hash that was tested with
  single-bit flips and truncations only.
- Settings that are not persisted must be applied on every open: `set_record_timestamp(true)` (tested),
  and `set_peer_id` so the document uses the peer ID the core allocated. The tree's fractional-index
  setting is persisted (tested).

Adjusted:

- **Update log records, not one file per command.** A command's update is about 240 bytes, so one
  file per command wastes a directory entry and an `fsync` target per record. Each peer's log is an
  append-only segment file of records (length, update blob, checksum over the whole blob); a record
  is acknowledged after `fsync` of its segment, and a torn last record is dropped on load. The
  record checksum is Keel's own because Loro's leaves 12 header bytes unchecked (above). The
  per-peer separation, the snapshot-plus-updates load and the atomic snapshot rename are unchanged.
- **Compaction:** the core writes a full snapshot and removes the updates it contains; history is
  kept, and dropping it stays an explicit user action, because dropping it is safe only under a
  precondition Keel cannot establish yet. It is not because history is small: at
  10,000 tasks it is about 59 % of the snapshot (18,818,621 B with all 54,020 changes, 7,627,567 B
  for a shallow snapshot that keeps one). A shallow snapshot (`ExportMode::shallow_snapshot`) drops
  history only up to the latest version that every change in the document precedes or follows
  (Loro's `calc_shallow_doc_start`). With concurrent writers that can be the document's first
  change: at the spike fixture's end state (4 peers, 4 heads) it was, and the shallow export kept
  all 54,020 changes. A local commit made after importing every other peer's changes creates such a
  version. The shallow document then rejects every update that depends on history before it,
  which includes every change concurrent with it, so dropping history is safe only when no peer
  still holds an undelivered concurrent change. In Keel the app, the CLI and the MCP server each
  write through their own peer, so whether that holds when the core compacts depends on the process
  model ([ADR-0012](0012-agent-access-process-model.md)), and once sync lands on every remote peer.
  **Open:** how the core establishes that precondition, for an explicit request as much as for any
  automatic compaction, and whether it ever drops history without the user asking; the CRDT spike
  cannot decide it, and the process-model spike and the sync design (M6) have to.

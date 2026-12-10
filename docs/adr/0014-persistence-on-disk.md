# ADR-0014: Persistence on disk: workspace folder, update log, snapshots

- Status: proposed (layout confirmed for the chosen library, Loro, by the CRDT library spike;
  per-peer logs, locks and record format confirmed by the process-model spike; dropping history is
  open for remote peers; telling a torn append from later damage is open for the M1 persistence
  item, which settles the rest)
- Date: 2026-12-09
- Settled by: the CRDT library spike (M0, done: [report](../spikes/crdt-library.md)) and the
  process-model spike (M0, done: [report](../spikes/agent-process-model.md)); confirmed when the M1
  persistence item lands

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
     workspace.lock          # held shared by every open process, exclusively by a compactor
     doc/
       snapshot-<n>.bin      # latest full snapshot (older ones kept until the next succeeds)
       updates/
         <peer-id>/          # one append-only log per writing peer
           peer.lock         # OS file lock held by the one process writing as <peer-id>
           owner             # client kind (app, cli or mcp) and person owning this peer id
           <n>.seg           # segment files of update records (see "Loro 1.20.0 notes")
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
5. **Per-peer logs** mean two processes never append to the same file. Under the process model of
   ADR-0012 (independent peers) the app, the CLI and the MCP server write at the same time, each to
   its own log, and each reads the others' logs. A process writes as a peer id only while it holds
   that id's `peer.lock` (an OS file lock, released by the system when the process ends), and only
   when the id's `owner` names its own client kind and person; before its first write it imports
   its own log, so its op counters continue after everything it wrote before.
   The process-model spike tested this with real processes: a second process with a held id refuses
   to write, a killed holder frees the id, a reused id continues its counters, and a free id is
   reused by a process of its own person and client kind but not by another person's.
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
- **Record format and readers (process-model spike).** A record is
  `len u32 LE | crc32(len bytes + blob) u32 LE | blob` with `len > 0`, so neither a torn tail nor a
  file extended with zeros parses as a record. A reader imports only records that are complete and
  check out, moves its offset only past records it imported, and never skips one; it treats an
  incomplete or invalid last record as an append in flight and looks again at the next scan; this
  is tested with real processes, including a reader stopped at five points inside one record. The
  owner, on taking a peer id, cuts the end of its log only when it is a strict prefix of one record
  with no complete, valid record inside it, which is what a writer that died mid-append leaves; no
  reader imported those bytes, because readers import only complete records. It refuses to write as
  that peer when any record fails its length or checksum check, the last one included, and when an
  incomplete record has a complete one inside it (unit tests in the spike, among them a bit flipped
  in a middle record's length field and in the last record's checksum).
  **Open for the M1 persistence item (#25):** with this framing the owner cannot tell a torn append
  from later damage that leaves the same bytes: bytes lost from the end of the file, or a bit flip
  that raises the last record's length past the end. It cuts both, and the cut can remove records
  other peers already imported; the owner then reuses their op ids, and a peer holding the old
  changes rejects the new ones with `UsedOpID`. A loss that ends at a record boundary is not
  visible at all. #25 decides how Keel tells them apart or avoids the cut: for example a durable
  committed length kept apart from the log, refusing instead of cutting (the process then takes a
  new peer id), or another mechanism.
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
  write through their own peer ([ADR-0012](0012-agent-access-process-model.md)).
  **Local peers (process-model spike):** every process that has the workspace open holds
  `workspace.lock` shared, so a compactor that takes it exclusively knows that no other local
  process is running and that every local change that was acknowledged is in a log on disk (it
  was flushed before it was acknowledged). Holding it, the compactor imports every log, commits
  once (a single head) and only then takes a shallow snapshot; no local peer can hold an
  undelivered concurrent change, and none can open the workspace until the lock is released. The spike tested the lock and that a
  shallow snapshot rejects a change concurrent with its start (`ImportUpdatesThatDependsOnOutdatedVersion`)
  but accepts it when it was imported before the commit; it did not prototype compaction itself.
  The app holds the shared lock while it runs, so it compacts only after releasing it and getting
  the exclusive lock, which another process opening in between makes fail until a later attempt.
  **Open:** remote peers. Once sync lands (M6), an offline device can hold a change concurrent with
  any local commit and no local lock covers it, so whether Keel ever drops history without the user
  asking, and what it must know about remote peers first, belongs to the sync design. Full-history
  compaction (point 4) has no such precondition; its crash safety is the M1 persistence item's.

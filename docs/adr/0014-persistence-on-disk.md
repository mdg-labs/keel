# ADR-0014: Persistence on disk: workspace folder, update log, snapshots

- Status: proposed
- Date: 2026-12-09
- Settled by: the CRDT library spike (M0) and the process-model spike (M0); confirmed when the
  M1 persistence item lands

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

- Load = newest snapshot + all updates not yet in it. Load time at ~10,000 tasks is measured in the
  CRDT spike, with and without a fresh snapshot.
- Backup (M5) is a copy of the `doc/` and `attachments/` folders, or an export of one snapshot.
- The exact snapshot/update formats and APIs depend on the library (ADR-0003).

## Alternatives considered

- **Store CRDT updates as rows in SQLite:** one file and transactional, but it mixes the source of
  truth with the throwaway index, and the index is meant to be deletable.
- **A single document file rewritten on each change:** simple, but slow for large documents and
  unsafe against crashes without extra care.

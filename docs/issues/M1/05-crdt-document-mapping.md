---
id: M1-05
title: Map the domain model to the CRDT document
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M0-07, M1-02, M1-03, M1-04]
---

## Original report

From the kickoff brief:

> 2. **Local-first data layer:** The source of truth is a CRDT document (Loro **or** Automerge;
>    decided by a spike in M0, ADR status "proposed"). SQLite is only an **index that can be rebuilt
>    at any time**, used for queries, filters and search.

> - The hierarchy (project > epic > task > subtask) is a movable tree.

## Summary

Implements `keel-store`'s in-memory workspace document: the container layout from ARCHITECTURE.md
§4, typed read/write of every domain entity, tree moves, rich-text descriptions, a canonical export
for tests, and incremental update export/import.

## Design references

ARCHITECTURE.md §4 (document root table, node fields) and §5; ADR-0002; ADR-0003 (library choice,
authorship mapping consequences); ADR-0005 rules 3, 4, 5, 8; the CRDT spike report
`docs/spikes/crdt-library.md` (M0-07).

## Current state

Nothing yet. The library and its exact version come from the accepted ADR-0003.

## Proposed approach

- Use the library chosen in ADR-0003 (Loro expected: `LoroTree` for the hierarchy with node
  metadata maps for node fields, `LoroMap` for `meta`, `people`, `peers`, `workflows`, `fields`,
  `views`, a text container per node for `description`). With Automerge the tree is a map of nodes
  with `parent` and `rank` fields; the public API stays the same either way.
- `WorkspaceDoc::new(workspace_id, ids, clock)` writes `meta.schema_version = 1`.
- Typed accessors: `get_node`, `put_node_fields`, `create_node`, `move_node(node, parent, rank)`,
  `set_tombstone`, people/peers/workflows/fields/views equivalents, `description_text(node)`.
- Soft deletion only: a "deleted" node stays in the tree with `deleted_at/by` set (ADR-0005 rule 4).
- `canonical_export() -> serde_json::Value` with sorted keys and resolved tree order, used by tests.
- `version()`, `export_updates_since(version) -> Vec<u8>`, `import(bytes) -> Result<ImportReport>`.
- The CRDT crate is pinned to an exact version with a justification comment in `Cargo.toml`.

## Acceptance criteria

- [ ] `cargo test -p keel-store doc::roundtrip` passes: every entity type written to a document,
      exported as a snapshot and imported into a fresh document gives an equal `canonical_export()`.
- [ ] `cargo test -p keel-store doc::schema_version` passes: a new document has
      `meta.schema_version == CURRENT_SCHEMA_VERSION` and the workspace ID.
- [ ] Failure scenario reproduced: `cargo test -p keel-store tree::concurrent_cycle_moves` — replica
      A moves X under Y while replica B moves Y under X; after exchanging updates both replicas have
      equal canonical exports, the tree has no cycle, and both X and Y are still present.
- [ ] `cargo test -p keel-store tree::concurrent_reparent_same_node` passes: the same node moved to
      two different parents concurrently ends under exactly one parent on both replicas, with no
      duplicate node and with edits made concurrently to its fields kept.
- [ ] `cargo test -p keel-store doc::concurrent_field_edits` passes: concurrent edits to different
      fields of one node are both kept; concurrent edits to the same field resolve to the same
      value on both replicas.
- [ ] `cargo test -p keel-store doc::description_merge` passes: concurrent text inserts into one
      description at different positions are both present after merge.
- [ ] `cargo test -p keel-store doc::import_order_and_duplicates` passes: importing the same set of
      update blobs in shuffled order, with duplicates, gives equal canonical exports.
- [ ] `cargo test -p keel-store doc::import_rejects_corrupt_update` passes: 1,000 randomly truncated
      or bit-flipped update blobs each return `Err`, never panic, and leave the document unchanged.
- [ ] `cargo tree` shows the CRDT crate only under `keel-store`, pinned to an exact version.
- [ ] Reachable via: `crates/keel-store/src/lib.rs` → `WorkspaceDoc` (the store API that `keel-core`
      calls from M1-08 on).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Files on disk, snapshots and update logs (M1-06); schema migrations (M1-07).
- Commands and authorship metadata on commits (M1-08).
- Domain-rule repair after merges (M1-16); the CRDT only guarantees convergence here.
- Attachment blobs (later milestone); dependencies container contents (M4).

## Scope hint

`crates/keel-store/`, `Cargo.toml` · ~1,100 changed lines · Expected files: 10 reviewable
(`crates/keel-store/src/{lib,doc,tree,entities,text,export}.rs`, `crates/keel-store/Cargo.toml`,
`crates/keel-store/tests/{doc,tree}.rs`, `Cargo.toml`)

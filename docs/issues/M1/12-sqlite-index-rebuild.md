---
id: M1-12
title: Build the SQLite index with full rebuild from the document
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-05]
---

## Original report

From the kickoff brief:

> SQLite is only an **index that can be rebuilt at any time**, used for queries, filters and search.

From ADR-0002: "The index records which document version (frontiers / heads) it reflects. On open,
an index that is missing, corrupt, from an older index schema version, or behind the document is
updated or rebuilt before it answers queries."

## Summary

Creates `keel-index`: the SQLite schema from ARCHITECTURE.md §4, an index schema version, and a
full rebuild from the document (read through `keel_domain::read::WorkspaceRead`) in one
transaction, with detection of a missing, corrupt or
outdated index file.

## Design references

ADR-0002 (all rules); ARCHITECTURE.md §2 (`keel-index` responsibility) and §4 ("Index schema
(sketch)"); ADR-0014 (`index.sqlite` in the workspace folder, safe to delete); open question Q12
(FTS5 tokenizer); CLAUDE.md implementation rule "an index schema change bumps the index version and
rebuilds instead of migrating".

## Current state

Nothing yet.

## Proposed approach

- `rusqlite` with the `bundled` feature (FTS5 is compiled in); WAL journal mode.
- Tables: `index_meta (index_schema_version, doc_version BLOB)`, `nodes` (common columns incl.
  `kind`, `parent_id`, `project_id`, `key`, `status_id`, `status_category`, dates, `priority`,
  `rank`, `deleted`), `field_values` (one typed column per value type), `assignees`, `people`,
  `statuses`, `nodes_fts` (FTS5, `unicode61 remove_diacritics 2`, over title and description
  text), `history` (filled from M1-15).
- `Index::open(path) -> (Index, IndexState::{Fresh, NeedsRebuild(reason), Behind(version)})`.
- `Index::rebuild_from(&dyn WorkspaceRead, doc_version)` in one transaction; writes `doc_version`
  last. `keel-index` depends on `keel-domain` only (ARCHITECTURE.md §2): it never sees
  `WorkspaceDoc`, and its tests build documents with `keel-store` as a dev-dependency.
- A corrupt file is moved aside and recreated; it never blocks opening the workspace.

## Acceptance criteria

- [ ] `cargo test -p keel-index rebuild::matches_document` passes: for a generated workspace (3
      projects, 500 items, all field types), every live and deleted node, field value and
      assignment in the document has exactly one matching row, and no row exists without a
      document counterpart.
- [ ] `cargo test -p keel-index rebuild::deterministic` passes: rebuilding twice from the same
      document gives equal canonical dumps (rows sorted by key) — nothing in the index depends on
      wall-clock time or order of insertion.
- [ ] Failure scenario reproduced: `cargo test -p keel-index open::corrupt_file` — an `index.sqlite`
      overwritten with random bytes opens as `NeedsRebuild(Corrupt)`, is replaced, and the rebuilt
      index matches the document.
- [ ] `cargo test -p keel-index open::schema_version_bump` passes: an index written with an older
      `index_schema_version` reports `NeedsRebuild(SchemaVersion)`; deleting the file reports
      `NeedsRebuild(Missing)`; an index at the document's version reports `Fresh`.
- [ ] `cargo test -p keel-index fts::tokenizer` passes: a title "Überprüfung der Größe" is found by
      `uberprufung` and by the prefix `grö*`.
- [ ] A `#[ignore]` benchmark `cargo test -p keel-index --release -- --ignored rebuild_10k` rebuilds
      a 10,000-item workspace and prints the duration; the number measured on the maintainer's
      machine is recorded in the PR (target ≤ 5 s).
- [ ] `rusqlite` appears only under `keel-index` in `cargo tree`; the dependency is justified in the
      PR; `keel-store` is a dev-dependency of `keel-index` only.
- [ ] Reachable via: `crates/keel-index/src/lib.rs` → `Index::open` and `Index::rebuild_from`
      (called by `keel-core` on open from M1-13).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Incremental updates after commands and catching up on open (M1-13).
- Filter and sort queries (M1-14); search queries (M1-20); history rows (M1-15).
- Saved views (M2).

## Scope hint

`crates/keel-index/` · ~900 changed lines · Expected files: 8 reviewable
(`crates/keel-index/src/{lib,schema,rebuild,open,fts}.rs`, `crates/keel-index/Cargo.toml`,
`crates/keel-index/tests/{rebuild,open}.rs`)

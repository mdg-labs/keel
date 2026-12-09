---
id: M1-13
title: Update the index incrementally after each command
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-08, M1-11, M1-12, M1-19]
---

## Original report

From ADR-0004: "then updates the SQLite index and emits a change event for subscribers (the UI)."

From ADR-0002, consequences: "Writes have two steps (document commit, then index update). A crash
between them is harmless, because the index catches up on the next open."

## Summary

Wires `keel-index` into `keel-core`: after every command and every import, the rows of the changed
entities are updated in one SQLite transaction together with the new document version; on open, a
missing, outdated or lagging index is rebuilt or caught up before any query is answered.

## Design references

ADR-0002 rule 3; ADR-0004 rule 2; ARCHITECTURE.md §3.1 (write sequence) and §3.3 (re-index changed
entities after import); ADR-0006 assertion "an index rebuilt from scratch equals the incrementally
updated index".

## Current state

Nothing yet. The pipeline from M1-08 has an after-commit hook; the index from M1-12 only rebuilds;
the commands the tests replay come from M1-09 to M1-11 and M1-19.

## Proposed approach

- Commands report the entity IDs they touched; `Index::apply_changes(doc, ids, version)` upserts
  those rows (and their descendants when tombstones or moves change visibility) in one transaction
  that also writes `doc_version`.
- Change events are emitted after the index update, so a query issued on an event sees the change.
- `Core::open`: index `Fresh` → use it; `Behind(version)` → catch up from the entities changed since
  that version (library diff), or rebuild when the diff is not available; `NeedsRebuild` → rebuild.
- `Core::import_updates` re-indexes the changed entities the same way.

## Acceptance criteria

- [ ] Failure scenario reproduced: `cargo test -p keel-core index::crash_between_commit_and_index` —
      a test hook aborts the process after the durable commit and before the index update; on
      reopen the index is caught up and a query returns the change.
- [ ] `cargo test -p keel-core index::incremental_equals_rebuild` (proptest, 256 cases, random
      command sequences from M1-09 to M1-11 and M1-19) passes: after each sequence, the canonical dump of the
      incrementally updated index equals a dump rebuilt from scratch.
- [ ] `cargo test -p keel-core index::events_after_index` passes: in a subscriber callback, a query
      for the entity named in the event already returns the new values.
- [ ] `cargo test -p keel-core index::import_reindexes` passes: updates imported from another
      replica appear in index queries without reopening.
- [ ] `cargo test -p keel-core index::visibility_cascade` passes: deleting a task removes its
      subtasks from default (non-deleted) query results; restoring brings them back.
- [ ] A command on a 10,000-item workspace, including the index update, completes in ≤ 20 ms p95 on
      the maintainer's machine (`#[ignore]` benchmark; number recorded in the PR).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Core::open` and `Core::execute` keep the index
      current.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Query API for filters and sorting (M1-14) and search (M1-20); history rows (M1-15).
- Normalization repairs on import (M1-16).
- Several processes sharing one index file (decided by M0-10 / ADR-0012).

## Scope hint

`crates/keel-core/src/{core,pipeline}.rs`, `crates/keel-index/src/incremental.rs` · ~600 changed
lines · Expected files: 6 reviewable (`crates/keel-core/src/{core,pipeline}.rs`,
`crates/keel-index/src/{lib,incremental}.rs`, `crates/keel-core/tests/index.rs`,
`crates/keel-core/tests/support/mod.rs`)

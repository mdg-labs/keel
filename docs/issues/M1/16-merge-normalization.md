---
id: M1-16
title: Normalize states produced by concurrent merges
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-09, M1-10, M1-11]
---

## Original report

From ADR-0006: "A CRDT guarantees that replicas converge on the same document state. It does not
guarantee that the converged state satisfies Keel's domain rules (a task in a deleted status, a
subtask whose parent was moved under it concurrently), or that the SQLite index built from it is
the same on every replica."

From ARCHITECTURE.md §4.1: "Normalization runs after every import of remote changes (and in the
convergence tests) and either **repairs** with a system-authored command or **tolerates** the state
with a defined read-time interpretation."

## Summary

Implements the merge-normalization table: an invariant checker over the document, read-time
interpretations for tolerated states, deterministic and idempotent system-authored repairs, run
after every import and on open.

## Design references

ARCHITECTURE.md §4.1 (the full table); ADR-0004 rule 5 (repairs are commands with the system
author); ADR-0005 rule 8; ADR-0006; open question Q6 (duplicate keys renumbered).

## Current state

Nothing yet. `Core::import_updates` exists from M1-08 without normalization.

## Proposed approach

- `check_invariants(&doc) -> Vec<Violation>` in `keel-core::normalize`, covering every row of the
  §4.1 table plus structural invariants (every live item has a project ancestor, keys unique per
  project, no live item references a missing workflow).
- Tolerated states (no write): deleted status → fallback status (M1-03); item under a deleted
  parent → shown under the nearest live ancestor; misplaced kind → `misplaced` marker in query
  results; wrong-type field value → empty.
- Repairs (write): duplicate display key → the later item by `(created_at, id)` gets the project's
  next free number, the old key is kept as an alias that still resolves.
- Repairs are computed only from document state, so every replica computes the same repair; if two
  replicas both repair and then merge, the result equals one repair (idempotence).
- Runs after `Core::import_updates` and in `Core::open`, before the index catches up.

## Acceptance criteria

- [ ] Failure scenario reproduced: `cargo test -p keel-core normalize::status_deleted_vs_set` —
      replica A deletes status S (moving its items) while replica B sets a task to S; after merge
      both replicas show the task in the fallback status and `check_invariants` reports no
      unhandled violation.
- [ ] `cargo test -p keel-core normalize::parent_deleted_vs_child_moved` passes: B moves a task under
      epic E while A deletes E; the task stays live, is listed under the project, and restoring E
      shows the task under E again.
- [ ] `cargo test -p keel-core normalize::misplaced_kind` passes: a merge that leaves a subtask
      directly under a project marks it `misplaced` in query results; no automatic move happens.
- [ ] Failure scenario reproduced: `cargo test -p keel-core normalize::duplicate_keys` — two replicas
      create an item in the same project offline (both `KEEL-7`); after merge exactly one keeps
      `KEEL-7`, the other gets the next free number on both replicas, and `KEEL-7`'s alias resolves.
- [ ] `cargo test -p keel-core normalize::repairs_idempotent` passes: both replicas run the repair
      before exchanging updates; after merge the document equals the single-repair result (no
      double renumbering).
- [ ] `cargo test -p keel-core normalize::type_change_vs_edit` passes: a field type change on A and
      a value edit on B merge into a document whose query results treat the stale value as empty.
- [ ] `cargo test -p keel-core normalize::delete_vs_edit` passes: an item edited on B and deleted on
      A stays deleted; restoring it shows B's edit.
- [ ] Repairs appear in history with `SYSTEM_PERSON` and client `system`.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Core::import_updates` and `Core::open` run
      normalization; `keel_core::normalize::check_invariants` is public for tests.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- The randomized convergence suite (M1-17); this item adds the hand-written scenarios.
- A UI for misplaced items and an offered fix (M2).
- Dependency cycles in the Gantt (M4).

## Scope hint

`crates/keel-core/src/normalize/`, `crates/keel-core/src/core.rs`, `crates/keel-index/src/query/`
· ~900 changed lines · Expected files: 7 reviewable (`crates/keel-core/src/normalize/{mod,check,repair}.rs`,
`crates/keel-core/src/core.rs`, `crates/keel-index/src/query/compile.rs`,
`crates/keel-core/tests/normalize.rs`, `crates/keel-core/tests/support/mod.rs`)

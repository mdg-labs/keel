---
id: M1-14
title: Query items with filters, sorting and pagination
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-13]
---

## Original report

From the kickoff brief:

> SQLite is only an **index that can be rebuilt at any time**, used for queries, filters and search.

> - **Must-have features:** … Plus custom fields, status workflows, filters and saved views, search,
>   keyboard-driven use, history.

## Summary

Adds the filter AST to the domain and the item query to the core: filters over built-in and
custom fields, multi-key sorting with a stable tie-break and pagination, compiled to parameterized
SQL against the index. Full-text search is M1-20.

## Design references

ARCHITECTURE.md §2 (`keel-domain`: filter AST; `keel-index`: queries compiled from the AST) and §3.2;
ARCHITECTURE.md §4.1 read-time rules (deleted or foreign status, invalid field values); ADR-0002
rule 4 (reads only, never used to decide a write).

## Current state

Nothing yet. The index and its incremental update come from M1-12 and M1-13.

## Proposed approach

- `keel-domain::filter`: `Filter::{And, Or, Not, Predicate}`; predicates for title/text, kind,
  project, parent, status, status category, assignee, priority, start/due date (before, after,
  between, empty), deleted, and custom fields by type (equals, in, contains, greater/less than,
  is empty). Serializable, so saved views (M2) can store it.
- `Sort` = list of `(key, direction)`, always ending in `rank`, then `id` as tie-breakers.
- `Query::Items { filter, sort, page }`.
- `keel-index::query` compiles the AST to SQL with bound parameters only.
- Two read-time rules from §4.1 are applied here, because filters depend on them: the status
  fallback and invalid field values read as empty. The markers (misplaced, duplicate, incomplete)
  and the nearest-live-ancestor rule are M1-16.

## Acceptance criteria

- [ ] `cargo test -p keel-core query::matches_reference` (proptest, 256 cases) passes: for random
      workspaces and random filters/sorts, `Query::Items` returns exactly the IDs, in exactly the
      order, of an in-memory reference evaluator over the document.
- [ ] Failure scenario reproduced: `cargo test -p keel-index query::hostile_input` — filter values
      containing `'`, `"`, `--`, `;`, `%`, `_` and SQL keywords return results or an empty list,
      never an SQL syntax error, and never match rows they should not.
- [ ] `cargo test -p keel-core query::custom_fields` passes: each custom field type supports its
      operators; a value of the wrong type after a type change is treated as empty.
- [ ] `cargo test -p keel-core query::deleted_status_fallback` passes: an item whose status was
      deleted is returned by a filter on the fallback status and its category.
- The search criteria this item used to carry (`query::search`, hostile search text, the search
  benchmark) moved to M1-20.
- [ ] `cargo test -p keel-core query::pagination_stable` passes: paging through 1,000 items with
      page size 50 returns every item exactly once.
- [ ] On a 10,000-item workspace, a filter + sort query returning 200 rows takes ≤ 50 ms on the
      maintainer's machine (`#[ignore]` benchmark; number in the PR).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Query::Items`; `ListProjects` and
      `ListChildren` now answer from the index.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Saved views and their commands, grouping for boards (M2).
- Full-text search (M1-20); history and activity queries (M1-15).

## Scope hint

`crates/keel-domain/src/filter.rs`, `crates/keel-index/src/query/`, `crates/keel-core/src/query.rs`
· ~850 changed lines · Expected files: 8 reviewable (`crates/keel-domain/src/filter.rs`,
`crates/keel-index/src/query/{mod,compile}.rs`, `crates/keel-core/src/{query,lib}.rs`,
`crates/keel-core/tests/query.rs`, `crates/keel-index/tests/query.rs`,
`crates/keel-core/tests/support/reference.rs`)

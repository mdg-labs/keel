# ADR-0002: CRDT document is the source of truth, SQLite is a rebuildable index

- Status: accepted
- Date: 2026-12-09

## Context

Keel is local-first: it must work completely without an account or server, and later sync between
a person's devices and then within teams, through a server that holds no business logic
([ADR-0007](0007-sync-via-dumb-relay.md)). Concurrent edits on different replicas (devices, and the
app, CLI and MCP server on one machine) must merge without a central authority and without losing
either side's work.

At the same time the UI needs fast queries: filters over custom fields, sorting, grouping,
full-text search, and views over thousands of tasks.

## Decision

1. **The source of truth is a CRDT document** held and written only by the Rust core. Which library
   (Loro or Automerge) is decided in [ADR-0003](0003-crdt-library.md).
2. **SQLite is only an index.** It is derived from the document, holds nothing that is not in the
   document, and can be deleted and rebuilt at any time without data loss. It serves queries,
   filters, sorting and full-text search.
3. The index records which document version (frontiers / heads) it reflects. On open, an index
   that is missing, corrupt, from an older index schema version, or behind the document is updated
   or rebuilt before it answers queries.
4. Nothing reads business data from SQLite to decide a write. Commands validate against the
   document state (see [ADR-0004](0004-single-write-path.md)).

## Consequences

- Index schema changes need no data migration: bump the index schema version and rebuild.
- Every query result is reproducible from the document alone, which the convergence tests use:
  two converged replicas must also produce equal query results ([ADR-0006](0006-convergence-tests.md)).
- Writes have two steps (document commit, then index update). A crash between them is harmless,
  because the index catches up on the next open.
- Memory and load time of the document at ~10,000 tasks must be acceptable; the CRDT spike measures
  it.
- Index rebuild time is a user-visible cost (first start, after an upgrade). It is measured in M1.

## Alternatives considered

- **SQLite as source of truth with a change log for sync:** simpler queries, but merge semantics
  would have to be hand-written per table, and that is the hardest part of sync to get right.
- **CRDT only, no index:** queries would scan the document in memory. Fine for hundreds of tasks,
  but full-text search, sorting by custom fields and saved views over ~10,000 tasks would have to be
  re-implemented on top of it.

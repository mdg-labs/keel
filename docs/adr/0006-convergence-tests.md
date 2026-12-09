# ADR-0006: Property-based convergence tests from M1

- Status: accepted
- Date: 2026-12-09

## Context

A CRDT guarantees that replicas converge on the same document state. It does not guarantee that the
converged state satisfies Keel's domain rules (a task in a deleted status, a subtask whose parent
was moved under it concurrently), or that the SQLite index built from it is the same on every
replica. Those bugs only show up under concurrency and are hard to find by hand.

## Decision

From M1, the core has property-based convergence tests (crate `proptest`):

1. Generate a random initial workspace and two or more replicas of it, each with its own peer ID.
2. Generate random sequences of **core commands** (not raw CRDT operations) per replica, including
   creates, edits, moves, reorders, status changes, deletes and restores, schema edits (statuses,
   custom fields), and concurrent edits to the same entities.
3. Exchange updates between replicas in random order, with duplicates and partial delivery, until
   all have everything.
4. Assert:
   - all replicas have the same document state (compared as a canonical export);
   - all replicas give the same results for a fixed set of index queries;
   - every domain invariant holds after merge normalization (see ARCHITECTURE.md);
   - an index rebuilt from scratch equals the incrementally updated index.
5. Failing cases are shrunk by proptest and stored as regression seeds in the repo.

These tests are a risk path: changes to them or to the code they cover are verified with Opus.

## Consequences

- The command layer must be deterministic given the document state and command input (no hidden
  reads of wall-clock time inside merge logic, no randomness outside ID generation).
- Test-time ID and clock sources must be injectable.
- CI time grows with the number of cases. CI runs a fixed case count; a nightly or manual job can
  run many more.

## Alternatives considered

- **Hand-written merge scenarios only:** kept as well, for known tricky cases, but they only cover
  the cases someone thought of.
- **Model checking:** more thorough, but too costly to maintain for this project's size.

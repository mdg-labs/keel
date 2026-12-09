---
id: M1-17
title: Add property-based convergence tests across replicas
type: chore
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-14, M1-15, M1-16, M1-20]
---

## Original report

From the kickoff brief:

> 5. **Convergence tests from M1:** Modify two or more replicas locally in parallel, merge them and
>    check that all end up in the same state (property-based tests).

From ADR-0006, Decision:

> 1. Generate a random initial workspace and two or more replicas of it, each with its own peer ID.
> 2. Generate random sequences of **core commands** (not raw CRDT operations) per replica, …
> 3. Exchange updates between replicas in random order, with duplicates and partial delivery, until
>    all have everything.
> 4. Assert: all replicas have the same document state (compared as a canonical export); all
>    replicas give the same results for a fixed set of index queries; every domain invariant holds
>    after merge normalization; an index rebuilt from scratch equals the incrementally updated index.
> 5. Failing cases are shrunk by proptest and stored as regression seeds in the repo.

## Summary

Adds the property-based convergence suite of ADR-0006 to `keel-core`: random command sequences on
2–4 replicas, randomized delivery with duplicates and partial delivery, and the four assertions,
with committed regression seeds and a configurable case count.

## Design references

ADR-0006 (all of it); ARCHITECTURE.md §3.3 and §4.1; CLAUDE.md Risk review item 3 ("adds
commands/cases to the generators when it adds a command or entity").

## Current state

Nothing yet. Hand-written merge scenarios exist from M1-10 and M1-16; the queries the suite
compares come from M1-14 (items), M1-20 (search) and M1-15 (history).

## Proposed approach

- `crates/keel-core/tests/convergence.rs` with generators in `crates/keel-core/tests/support/gen.rs`:
  an initial workspace strategy (people, 1–3 projects, workflows, fields, up to 50 items) and a
  command strategy covering every command from M1-09 to M1-11 and M1-19, biased towards the same entities so
  concurrent edits collide (same item, same parent, same status, same field).
- Replicas: 2–4 `Core` instances on temp dirs with distinct peers and seeded clock/ID sources.
- Delivery: per round, each replica receives a random subset of the others' update blobs in random
  order, some duplicated; a final round delivers everything.
- Assertions per ADR-0006 rule 4, using `canonical_export()`, a fixed list of `Query::Items` /
  `Query::Search` / `Query::History` queries, `normalize::check_invariants`, and an index dump vs a
  fresh rebuild.
- Case count: a fixed default for CI, overridable with `KEEL_PROPTEST_CASES`; regressions stored in
  `crates/keel-core/tests/convergence.proptest-regressions`.

## Acceptance criteria

- [ ] `cargo test -p keel-core --test convergence` passes with the CI default of 128 cases in under
      3 minutes on the Linux CI runner.
- [ ] `KEEL_PROPTEST_CASES=5000 cargo test -p keel-core --release --test convergence` runs 5,000
      cases (documented in CLAUDE.md "Commands") and passes on the maintainer's machine.
- [ ] Every command variant from M1-09 to M1-11 and M1-19 appears in the generator; a unit test in the suite
      fails when a new `Command` variant is added without a generator entry.
- [ ] Each assertion of ADR-0006 rule 4 is a separate, named check, so a failure names which
      property broke (document, queries, invariants or index).
- [ ] Failure scenario reproduced: the suite finds a deliberately injected bug and shrinks it to a
      minimal case; the report shows the shrunk output. The bug is a Cargo feature
      `inject-sort-bug` of `keel-core`, off by default and never enabled in a build that ships,
      which makes `Query::Items` drop the final `id` tie-break, so two replicas order items with
      equal `rank` differently.
- [ ] `crates/keel-core/tests/convergence.proptest-regressions` is committed (may be empty) and is
      read by the suite.
- [ ] The CI workflow from M0-03 runs the suite as part of `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Fixes for defects the suite finds: each becomes its own item, routed to the owning M1 item's area.
- A nightly high-case-count CI job (follow-up in M2 if the default count proves too low).
- Sync over a network transport (M6).

## Scope hint

`crates/keel-core/tests/convergence.rs`, `crates/keel-core/tests/support/`, `CLAUDE.md` ·
~900 changed lines · Expected files: 5 reviewable (`crates/keel-core/tests/convergence.rs`,
`crates/keel-core/tests/support/{gen,delivery,mod}.rs`, `CLAUDE.md`)

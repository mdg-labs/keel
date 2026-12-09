---
id: M0-07
title: Choose the CRDT library: Loro vs Automerge
type: spike
areas: [core]
risk: true
milestone: M0 – Foundation
parent: M0
blocked_by: []
---

## Original report

From the kickoff brief, fixed decision 2:

> **Local-first data layer:** The source of truth is a CRDT document (Loro **or** Automerge; decided
> by a spike in M0, ADR status "proposed"). SQLite is only an **index that can be rebuilt at any
> time**, used for queries, filters and search.

From `docs/roadmap.md`:

> CRDT library: Loro vs. Automerge, including performance at about 10,000 tasks (ADR-0003).

## Summary

Builds the same synthetic Keel workspace in Loro and Automerge, measures what ADR-0003's pass/kill
criteria name, tests concurrent re-parenting and attribution, and records the verdict, moving
ADR-0003 from `proposed` to `accepted`.

## Design references

ADR-0003 (requirements table, pass/kill criteria, consequences for Loro); ADR-0002; ADR-0005
(movable tree, authorship, ordering); ADR-0006; ADR-0014 (persistence, proposed);
ARCHITECTURE.md §4 (data model sketch, merge normalization).

## Current state

Nothing yet; ADR-0003 and ADR-0014 are `proposed`.

## Upstream / reference context

- Loro 1.20.0 (MIT): native `LoroTree` (Kleppmann move; cycle-forming moves become ineffective;
  fractional sibling index via `enable_fractional_index`), `LoroMovableList`, `LoroMap`,
  `LoroText`; authorship only through peer ID (u64) plus persisted commit message/timestamp;
  consecutive commits of one peer merge into one Change unless the message differs;
  `set_record_timestamp` is not persisted; `ExportMode::Updates { from }`, `import_batch`.
- Automerge 0.12.0 (MIT, Rust crate still 0.x): maps, lists, text, counters; no move operation
  (re-parent = delete + re-insert); first-class `Author` per actor; `save_after` /
  `load_incremental`; `autosurgeon` 0.14 for mapping.
- No published benchmark uses a ~10,000-entity project-management document.

## Acceptance criteria

- [ ] `spikes/crdt/` holds a standalone Cargo project (not a workspace member) with one binary per
      library generating the same fixture: 10,000 tasks in a 4-level tree (projects, epics, tasks,
      subtasks), 10–15 fields per item, ~30 % with 1–5 KB descriptions, a schema-version key, and a
      history of ≥ 100,000 edits from 3–5 peers including ~5,000 re-parents/reorders. Automerge
      models the tree as parent ID + fractional `rank` fields.
- [ ] Measured per library on the maintainer's Windows machine, release build, recorded with the
      exact command and raw output: snapshot size (raw and compressed), cold load from snapshot to
      first read of one task, resident memory after load, p50/p95 latency of a single-field command
      including commit and incremental export, incremental export/import for 1, 100 and 10,000 ops
      (out-of-order and duplicate delivery).
- [ ] Pass/kill criteria from ADR-0003 applied: load ≤ 1 s, memory ≤ 300 MB, single-command commit +
      export ≤ 20 ms p95.
- [ ] Failure scenarios reproduced as tests in `spikes/crdt/` (`cargo test` passes for the chosen
      library): two peers move the same node to different parents; peer A moves X under Y while
      peer B moves Y under X; peer A deletes a task while peer B edits it. Each test asserts both
      replicas converge with no duplicated node and no lost field edit (or documents exactly what
      is lost).
- [ ] Attribution test: commands from "Claude via MCP" and a human on the same peer in sequence
      produce separately readable author, client and timestamp for each field change.
- [ ] Robustness test: importing a truncated and a bit-flipped update blob returns an error and
      does not panic.
- [ ] `docs/spikes/crdt-library.md` reports measurements, test results, the verdict against the
      criteria, and the Rust mapping effort (lines of code per library).
- [ ] ADR-0003 status is `accepted` with the chosen library and pinned version (or stays
      `proposed` with "no verdict, missing X" stated); ADR-0014 is confirmed or adjusted for the
      chosen library's snapshot/update APIs; `docs/open-questions.md` Q1 records the answer.

## Out of scope

- Production code in `crates/keel-store` (M1-05, M1-06).
- The cross-process writer question (M0-10), beyond what the update APIs imply.
- Undo (Q8).

## Scope hint

`spikes/crdt/`, `docs/spikes/crdt-library.md`, `docs/adr/0003-crdt-library.md`,
`docs/adr/0014-persistence-on-disk.md`, `docs/open-questions.md` · ~1,200 changed lines (spike
code and report) · Expected files: 14 reviewable (`spikes/crdt/Cargo.toml`, `spikes/crdt/src/*`
(~8), report, two ADRs, open questions)

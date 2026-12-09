---
id: M1-03
title: Model status workflows with categories and transitions
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-01]
---

## Original report

From the kickoff brief:

> - **Must-have features:** a modern UI with Board, List, Gantt and Calendar views. Plus custom
>   fields, status workflows, filters and saved views, search, keyboard-driven use, history.

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

## Summary

Defines status workflows in the domain: ordered statuses with a category (to do, in progress,
done), optional allowed transitions, a default template, and the rules for deleting statuses and
switching a project to another workflow.

## Design references

ARCHITECTURE.md §4 (`workflows` root key) and §4.1 (status deleted concurrently → read fallback);
open question Q13 (switching workflows).

## Current state

Nothing yet.

## Proposed approach

- `Workflow { id, name, statuses: Vec<Status> (ordered by Rank), transitions: Option<Vec<(StatusId,
  StatusId)>>, audit, tombstone }`; `Status { id, name, category, color, rank, tombstone }`.
- Invariants: at least one live status in category `todo` and one in `done`; status names unique
  (case-insensitive) within a workflow.
- `initial_status(workflow)` = first live `todo` status by rank.
- `check_transition(workflow, from, to)`: no allow-list → any live → live transition; with an
  allow-list → only listed pairs.
- `fallback_status(workflow, status)` = first live status of the same category, for a status that
  was deleted or that belongs to another workflow (the project's previous one); used by M1-16 at
  read time.
- `validate_status_mapping(old, new, mapping, used_statuses)` for switching workflows (Q13).
- `default_workflow_template()` → "To do", "In progress", "Done".

## Acceptance criteria

- [ ] `cargo test -p keel-domain workflow::invariants` passes: refuses a workflow without a live
      `todo` status, without a live `done` status, or with duplicate names ("Done" vs "done");
      the default template validates.
- [ ] `cargo test -p keel-domain workflow::transitions` passes: with no allow-list every move
      between live statuses is allowed; with an allow-list `todo → in progress` only, `todo → done`
      is refused; moving to a deleted status is always refused.
- [ ] `cargo test -p keel-domain workflow::delete_status` passes: deleting the last live status of
      the `todo` or `done` category is refused; deleting one of two `done` statuses is allowed.
- [ ] Failure scenario reproduced: `cargo test -p keel-domain workflow::fallback_for_deleted_status`
      — an item whose status was deleted resolves to the first live status of the same category; if
      that category has none left, it resolves to `initial_status`; a status of another workflow
      resolves the same way by its category. No panic for any combination of
      deleted statuses (proptest over random workflows).
- [ ] `cargo test -p keel-domain workflow::status_mapping` passes: switching workflows refuses a
      mapping that leaves a used status unmapped or maps to a deleted status; a complete mapping is
      accepted.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → re-exports `Workflow`, `Status`,
      `StatusCategory` and the transition check.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Commands that create and edit workflows (M1-11) and that set an item's status (M1-10).
- Applying the fallback during queries and normalization (M1-14, M1-16).
- The workflow editor UI (M2).

## Scope hint

`crates/keel-domain/src/workflow.rs`, `crates/keel-domain/src/lib.rs`,
`crates/keel-core/src/lib.rs` · ~450 changed lines · Expected files: 3 reviewable (same paths)

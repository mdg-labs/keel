---
id: M1-11
title: Add workflow commands
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-08, M1-09, M1-10]
---

## Original report

From the kickoff brief:

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

> - **Must-have features:** … Plus custom fields, status workflows, filters and saved views, search,
>   keyboard-driven use, history.

## Summary

Adds the commands that edit status workflows and switch a project's workflow with an explicit
status mapping. Custom field commands are M1-19.

## Design references

Domain rules from M1-03 (workflows); ARCHITECTURE.md §4 (`workflows`, project `workflow_id`) and
§4.1; open question Q13.

## Current state

Nothing yet. Projects come from M1-09, items and `SetStatus` from M1-10.

## Proposed approach

- Workflows: `CreateWorkflow`, `RenameWorkflow`, `AddStatus`, `RenameStatus`, `ReorderStatus`,
  `SetStatusCategory`, `SetTransitions`, `DeleteStatus { status, move_items_to }` (moves every live
  item in that status in the same commit), `SetProjectWorkflow { project, workflow, mapping }`.

## Acceptance criteria

- [ ] `cargo test -p keel-core workflows::edit` passes: statuses can be added, renamed, reordered
      and recategorized; each refusal from M1-03 (last `todo`/`done` status, duplicate name) is
      surfaced as `Err(Validation)` and writes nothing.
- [ ] Failure scenario reproduced: `cargo test -p keel-core workflows::delete_status_moves_items` —
      deleting a status with 20 items in it moves all 20 to `move_items_to` in one commit; afterwards
      no live item references the deleted status.
- [ ] `cargo test -p keel-core workflows::switch_project_workflow` passes: a complete mapping moves
      every item to its mapped status in one commit; an incomplete mapping is refused.
- [ ] Every command records author and client in its commit.
- The field and value criteria this item used to carry (`fields::change_type_converts_values`,
  `fields::set_value`, `fields::delete_restore`) moved to M1-19.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → the workflow commands and
      `Query::ListWorkflows`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Concurrent status deletion or workflow switch vs status change (handled by read-time rules in
  M1-16).
- Custom field commands (M1-19).
- The workflow editor UI (M2).

## Scope hint

`crates/keel-core/src/commands/workflow.rs`, `crates/keel-core/src/lib.rs` · ~450 changed lines ·
Expected files: 4 reviewable (`crates/keel-core/src/commands/workflow.rs`,
`crates/keel-core/src/{lib,query}.rs`, `crates/keel-core/tests/workflows.rs`)

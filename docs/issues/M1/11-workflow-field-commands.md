---
id: M1-11
title: Add workflow and custom field commands
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-08]
---

## Original report

From the kickoff brief:

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

> - **Must-have features:** … Plus custom fields, status workflows, filters and saved views, search,
>   keyboard-driven use, history.

## Summary

Adds the commands that edit status workflows and custom field definitions, switch a project's
workflow with an explicit status mapping, change a field's type with the explicit conversion table,
and set or clear a custom field value on an item.

## Design references

Domain rules from M1-03 (workflows) and M1-04 (fields, conversion table); ARCHITECTURE.md §4
(`workflows`, `fields`, node `fields` map, project `enabled_fields`); open question Q13.

## Current state

Nothing yet.

## Proposed approach

- Workflows: `CreateWorkflow`, `RenameWorkflow`, `AddStatus`, `RenameStatus`, `ReorderStatus`,
  `SetStatusCategory`, `SetTransitions`, `DeleteStatus { status, move_items_to }` (moves every live
  item in that status in the same commit), `SetProjectWorkflow { project, workflow, mapping }`.
- Fields: `CreateField`, `RenameField`, `SetFieldRequired`, `AddFieldOption`, `RenameFieldOption`,
  `ReorderFieldOption`, `DeleteFieldOption`, `ChangeFieldType { field, new_type }` (converts or
  drops every stored value per the M1-04 table, one commit), `DeleteField`, `RestoreField`,
  `EnableFieldForProject`, `DisableFieldForProject`.
- Values: `SetFieldValue { item, field, value: Option<FieldValue> }` with full validation.

## Acceptance criteria

- [ ] `cargo test -p keel-core workflows::edit` passes: statuses can be added, renamed, reordered
      and recategorized; each refusal from M1-03 (last `todo`/`done` status, duplicate name) is
      surfaced as `Err(Validation)` and writes nothing.
- [ ] Failure scenario reproduced: `cargo test -p keel-core workflows::delete_status_moves_items` —
      deleting a status with 20 items in it moves all 20 to `move_items_to` in one commit; afterwards
      no live item references the deleted status.
- [ ] `cargo test -p keel-core workflows::switch_project_workflow` passes: a complete mapping moves
      every item to its mapped status in one commit; an incomplete mapping is refused.
- [ ] Failure scenario reproduced: `cargo test -p keel-core fields::change_type_converts_values` —
      changing a text field with values `"42"` and `"abc"` to number leaves `42` and no value for
      the second item (recorded as dropped in the command result); no item keeps a value of the
      old type.
- [ ] `cargo test -p keel-core fields::set_value` passes: refuses values that fail M1-04 validation,
      a field not enabled for the item's project, and clearing a required field; accepts valid
      values of every field type.
- [ ] `cargo test -p keel-core fields::delete_restore` passes: a deleted field disappears from the
      project's enabled fields and its values stay in the document; restoring shows them again.
- [ ] Every command records author and client in its commit.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → the workflow, field and `SetFieldValue`
      commands, plus `Query::{ListWorkflows, ListFields}`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Concurrent status deletion vs status change, and concurrent type change vs value edit (handled by
  read-time rules in M1-16).
- Indexing field values for filters (M1-12, M1-13) and filter operators (M1-14).
- The workflow and custom field editor UI (M2).

## Scope hint

`crates/keel-core/src/commands/{workflow,field}.rs`, `crates/keel-core/src/lib.rs` · ~900 changed
lines · Expected files: 6 reviewable (`crates/keel-core/src/commands/{workflow,field}.rs`,
`crates/keel-core/src/{lib,query}.rs`, `crates/keel-core/tests/{workflows,fields}.rs`)

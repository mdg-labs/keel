---
id: M1-19
title: Add custom field commands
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

Split from M1-11 ("Add workflow and custom field commands") to keep both under the size guide;
this item took over its field and value commands and their three acceptance criteria.

## Summary

Adds the commands that edit custom field definitions, enable them per project, change a field's
type with the explicit conversion table, and set or clear a custom field value on an item.

## Design references

Domain rules from M1-04 (fields, validation, conversion table, required semantics);
ARCHITECTURE.md §4 (`fields`, node `fields` map, project `field_ids`, "Custom field types") and
§4.1; ADR-0005 rule 4 (soft deletion).

## Current state

Nothing yet. Projects come from M1-09; items, and `CreateItem` with initial field values, from
M1-10.

## Proposed approach

- Fields: `CreateField`, `RenameField`, `SetFieldRequired`, `AddFieldOption`, `RenameFieldOption`,
  `ReorderFieldOption`, `DeleteFieldOption`, `ChangeFieldType { field, new_type }` (converts or
  drops every stored value per the M1-04 table, one commit), `DeleteField`, `RestoreField`,
  `EnableFieldForProject`, `DisableFieldForProject`.
- Values: `SetFieldValue { item, field, value: Option<FieldValue> }` with full validation.
- `SetFieldRequired` never rewrites items: existing items without a value read as incomplete
  (M1-04).

## Acceptance criteria

- [ ] Failure scenario reproduced: `cargo test -p keel-core fields::change_type_converts_values` —
      changing a text field with values `"42"` and `"abc"` to number leaves `42` and no value for
      the second item (recorded as dropped in the command result); no item keeps a value of the
      old type.
- [ ] `cargo test -p keel-core fields::set_value` passes: refuses values that fail M1-04 validation,
      a field not enabled for the item's project, and clearing a required field; accepts valid
      values of every field type.
- [ ] `cargo test -p keel-core fields::delete_restore` passes: a deleted field disappears from the
      project's enabled fields and its values stay in the document; restoring shows them again.
- [ ] `cargo test -p keel-core fields::required_later` passes: making a field required while items
      lack a value succeeds, writes no item, and those items read as incomplete.
- [ ] `cargo test -p keel-core fields::edit` passes: fields and options can be created, renamed and
      reordered; each refusal from M1-04 (duplicate live name, deleted option) is surfaced as
      `Err(Validation)` and writes nothing.
- [ ] Every command records author and client in its commit.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → the field commands, `SetFieldValue` and
      `Query::ListFields`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Concurrent type change vs value edit, and duplicate field names from a merge (read-time rules
  and markers in M1-16).
- Indexing field values for filters (M1-12, M1-13) and filter operators (M1-14).
- The custom field editor UI (M2).

## Scope hint

`crates/keel-core/src/commands/field.rs`, `crates/keel-core/src/lib.rs` · ~550 changed lines ·
Expected files: 4 reviewable (`crates/keel-core/src/commands/field.rs`,
`crates/keel-core/src/{lib,query}.rs`, `crates/keel-core/tests/fields.rs`)

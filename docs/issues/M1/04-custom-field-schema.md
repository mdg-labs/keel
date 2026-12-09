---
id: M1-04
title: Model custom field definitions and value validation
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-01]
---

## Original report

From the kickoff brief:

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

## Summary

Defines custom field definitions (types, options, required flag, soft deletion), typed values with
validation, and the explicit conversion table used when a field's type changes ("migrations" of
field values).

## Design references

ARCHITECTURE.md §4 ("Custom field types (M1)", `fields` root key, node `fields` map) and §4.1
(value of the wrong type after a concurrent type change is ignored at read time); ADR-0005 rule 4
(soft deletion).

## Current state

Nothing yet.

## Proposed approach

- `FieldDef { id, name, field_type, options: Vec<FieldOption> (ordered by Rank, soft-deletable),
  required, audit, tombstone }`.
- `FieldType::{Text, Number, Date, SingleSelect, MultiSelect, Person, Checkbox, Url}`.
- `FieldValue` enum mirroring the types; `validate(def, value, lookups)`.
- `convert_value(from_type, to_type, value) -> Conversion::{Kept(v), Converted(v), Dropped(reason)}`
  as one explicit table, documented in the module.
- `read_value(def, raw)`: a stored value whose shape does not match the current type reads as
  "invalid" (shown empty, kept in the document).

## Acceptance criteria

- [ ] `cargo test -p keel-domain fields::validate` passes per type: refuses NaN/infinite numbers, a
      date-time for a `Date`, an option ID that does not exist or is deleted, duplicate options in
      a `MultiSelect`, a person that is not live, a relative or non-http(s) URL, text over 10,000
      characters; accepts a valid value of each type and `None` for non-required fields.
- [ ] `cargo test -p keel-domain fields::required` passes: a required field enabled for the
      project refuses `None` at item creation; clearing an existing value of a required field is
      refused; an existing item that has no value for a field that became required later
      validates as "incomplete", not as an error.
- [ ] `cargo test -p keel-domain fields::names` passes: field names are unique among live fields,
      case-insensitive; a deleted field's name can be reused.
- [ ] `cargo test -p keel-domain fields::convert` passes as a full type × type table: e.g. text
      `"42"` → number `42`, text `"abc"` → number is `Dropped`, single select → multi select keeps
      the option, multi → single keeps the first option by option rank, checkbox → text `"true"`.
      Every pair has an explicit table entry (no default arm).
- [ ] Failure scenario reproduced: `cargo test -p keel-domain fields::stale_value_after_type_change`
      — a stored value of the old type read against the new definition yields "invalid", never
      panics, and is not silently reinterpreted (proptest over all type pairs).
- [ ] Deleting a select option keeps existing values readable as "deleted option" and refuses new
      values that use it.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → re-exports `FieldDef`, `FieldType`,
      `FieldValue` and validation.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Commands to create and edit fields or set values (M1-19).
- Document schema migrations (M1-07); this item only defines value conversion.
- Formula, relation and rollup fields (not planned for phase 1).
- The custom field editor UI (M2).

## Scope hint

`crates/keel-domain/src/fields/`, `crates/keel-domain/src/lib.rs`, `crates/keel-core/src/lib.rs` ·
~650 changed lines · Expected files: 5 reviewable (`crates/keel-domain/src/fields/{mod,validate,convert}.rs`,
`crates/keel-domain/src/lib.rs`, `crates/keel-core/src/lib.rs`)

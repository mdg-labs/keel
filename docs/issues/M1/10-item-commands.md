---
id: M1-10
title: Add item commands: create, edit, move, reorder, delete, restore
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

> - Ordering uses a movable list or fractional indexing, no integer positions.
> - Deletion is a tombstone or soft delete.
> - The hierarchy (project > epic > task > subtask) is a movable tree.

## Summary

Adds the commands that create and change epics, tasks and subtasks: create with a display key and
rank, edit title, description, status, assignees, dates and priority, move in the tree, reorder in
flat views, delete and restore.

## Design references

ARCHITECTURE.md §4 (node fields, hierarchy rules, `rank` vs tree sibling order) and §4.1;
ADR-0005 rules 3, 4, 8; domain rules from M1-02 and M1-03; open question Q6 (keys).

## Current state

Nothing yet.

## Proposed approach

- `CreateItem { kind, parent, title, after: Option<NodeId>, status, assignees, dates, priority }`:
  checks the parent kind, takes the next key from the project's counter, rank after `after` (or
  last), status defaults to the workflow's initial status.
- `UpdateItem { id, title?, start_date?, due_date?, priority? }`, `SetDescription { id, text }`
  applied as a minimal text diff so concurrent edits merge, `SetStatus { id, status }` (transition
  check), `SetAssignees { id, persons }`.
- `MoveItem { id, new_parent, after }`: hierarchy rule + local cycle check, then a tree move.
- `ReorderItem { id, between: (Option<NodeId>, Option<NodeId>) }`: new `rank` between neighbours.
- `DeleteItem { id }` / `RestoreItem { id }`: tombstone on the item; descendants are hidden with
  it and come back with it.
- Queries: `GetItem`, `ListChildren` from the document (full querying arrives in M1-14).

## Acceptance criteria

- [ ] `cargo test -p keel-core items::create` passes: creates an epic, a task under it and a
      subtask under the task with keys `KEEL-1`…`KEEL-3`, the initial status and increasing ranks;
      refuses a subtask under an epic and an item under a deleted project.
- [ ] `cargo test -p keel-core items::status_transitions` passes: `SetStatus` respects the project's
      workflow allow-list and refuses a deleted or foreign status.
- [ ] `cargo test -p keel-core items::move_local_cycle` passes: refuses moving a task under its own
      subtask or an epic under itself; moving a task to another epic in the same project is allowed.
- [ ] Failure scenario reproduced: `cargo test -p keel-core items::concurrent_cycle_moves` — two
      replicas move A under B and B under A at the same time; after exchanging updates both have
      equal canonical exports, no cycle, and both items still exist.
- [ ] `cargo test -p keel-core items::reorder_many` passes: 1,000 `ReorderItem` calls into the same
      gap keep a strictly ordered, duplicate-free sequence when listed by `rank`.
- [ ] `cargo test -p keel-core items::delete_restore` passes: deleting a task hides it and its
      subtasks from `ListChildren`; restoring brings them back with unchanged fields; deleting an
      already deleted item is refused.
- [ ] `cargo test -p keel-core items::description_merge` passes: two replicas edit different
      paragraphs of one description; both edits are present after merge.
- [ ] Every command records author and client in its commit.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Command::{CreateItem, UpdateItem,
      SetDescription, SetStatus, SetAssignees, MoveItem, ReorderItem, DeleteItem, RestoreItem}`,
      `Query::{GetItem, ListChildren}`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Setting custom field values (M1-11).
- Filtering, sorting and search across items (M1-14).
- Repairing duplicate keys or misplaced items after merges (M1-16).
- Dependencies between items (M4); attachments (later milestone); comments (Q10).
- Undo (Q8, M2).

## Scope hint

`crates/keel-core/src/commands/item.rs`, `crates/keel-core/src/lib.rs`,
`crates/keel-store/src/{tree,entities}.rs` · ~900 changed lines · Expected files: 6 reviewable
(`crates/keel-core/src/commands/item.rs`, `crates/keel-core/src/{lib,query}.rs`,
`crates/keel-store/src/tree.rs`, `crates/keel-core/tests/items.rs`, `crates/keel-core/tests/support/mod.rs`)

---
id: M1-02
title: Model workspaces, people, projects and the item hierarchy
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

> - People are their own entities (assignee = person), even in single-user mode.
> - The hierarchy (project > epic > task > subtask) is a movable tree.

## Summary

Defines the pure domain model for workspaces, people (human and agent), peer mappings, projects and
items (epic, task, subtask) with their fields and validation, and the hierarchy rules that commands
will enforce.

## Design references

ARCHITECTURE.md §4 (document root `meta`, `people`, `peers`; node fields; hierarchy rules);
ADR-0005 rules 2, 7, 8; open questions Q6 (display keys) and Q11 (dates).

## Current state

Nothing yet. Primitives come from M1-01.

## Proposed approach

- `Workspace { id, name, schema_version, audit }`.
- `Person { id, kind: Human | Agent, display_name, email, audit, tombstone }`.
- `PeerInfo { peer, person, client, device_label, first_seen }`.
- `Node { id, kind: Project | Epic | Task | Subtask, title, key, key_aliases, status, workflow,
  enabled_fields, assignees, start_date, due_date, priority, rank, field_values, attachments,
  audit, tombstone }` (the description is a Markdown text container in the document, not a field
  of this struct; `key_aliases` holds earlier keys of a renumbered item, Q6),
  with project-only and item-only fields checked by validation, not by separate stored types.
- `allowed_parent(child_kind, parent_kind)`: projects are roots; epics under projects; tasks under
  projects or epics; subtasks under tasks.
- `would_create_cycle(tree, node, new_parent)` over a read-only tree view trait.
- `ProjectKey` (prefix, 2–10 uppercase ASCII letters) and `ItemKey` (`KEEL-42`) parse/format; the
  per-project counter lives on the project node (Q6 default).
- Validation takes a lookup trait (live persons, live statuses) so it stays pure.

## Acceptance criteria

- [ ] `cargo test -p keel-domain hierarchy::allowed_parents` passes as a full table test: refuses a
      project under any node, an epic under an epic or task, a task under a subtask, a subtask under
      a project or epic; allows epic → project, task → project, task → epic, subtask → task.
- [ ] Failure scenario reproduced: `cargo test -p keel-domain hierarchy::move_into_own_subtree` —
      `would_create_cycle` refuses moving a node under itself or any of its descendants (depth up to
      4); moving it to a sibling branch stays allowed.
- [ ] `cargo test -p keel-domain node::validation` passes: refuses an empty or whitespace-only title,
      a title over 500 characters, `due_date` before `start_date`, a status on a project node, an
      assignee that is not a live person; accepts an item with no dates and no assignees.
- [ ] `cargo test -p keel-domain keys` passes: `ProjectKey` refuses `ke`, `KEEL1`, `TOOLONGPREFIX`;
      accepts `KEEL`; `ItemKey` round-trips `KEEL-42` and refuses `KEEL-0` and `KEEL-x`.
- [ ] `Person` validation refuses an empty display name; an agent person named "Claude via MCP"
      with `kind: Agent` validates.
- [ ] All types derive serde with stable field names; a snapshot test fixes the JSON shape of one
      `Node` of each kind.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → re-exports the workspace, person, peer and node
      types and the hierarchy rules.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Workflows and statuses (M1-03); custom field definitions and values (M1-04).
- Storing these types in the document (M1-05) and the commands that change them (M1-09, M1-10).
- Renumbering duplicate keys after a merge (M1-16).
- Dependencies between items (M4); comments (Q10, after M5); attachment storage (M5, Q24).

## Open questions

1. Keep human-readable keys although they are not globally unique across replicas? —
   **Recommended default:** yes, per-project counter plus deterministic renumbering on merge (Q6).

## Scope hint

`crates/keel-domain/`, `crates/keel-core/src/lib.rs` · ~700 changed lines · Expected files: 8
reviewable (`crates/keel-domain/src/{workspace,person,node,hierarchy,keys}.rs`, `lib.rs`,
snapshot file, `crates/keel-core/src/lib.rs`)

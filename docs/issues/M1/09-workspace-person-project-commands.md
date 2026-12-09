---
id: M1-09
title: Add workspace, person and project commands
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

> - People are their own entities (assignee = person), even in single-user mode.
> - Deletion is a tombstone or soft delete.

## Summary

Adds the commands and simple queries for workspaces, people and projects: create and open a
workspace, manage people (human and agent), and create, rename, delete and restore projects with a
default workflow and a display-key prefix.

## Design references

ARCHITECTURE.md §4 (document root, node fields, display key); ADR-0004; ADR-0005 rules 2, 4, 7;
domain types from M1-02 and M1-03; open question Q6.

## Current state

Nothing yet. `Core` and `RenameWorkspace` come from M1-08.

## Proposed approach

- Workspace: `Core::create(dir, name, first_person)` creates the workspace, the first human person
  and the default workflow; `RenameWorkspace` exists from M1-08.
- `keel_core::default_data_dir()`: `KEEL_DATA_DIR` when set, otherwise `%APPDATA%\Keel` on Windows
  (the platform data directory plus `Keel` elsewhere), so every client resolves the same folder
  (ADR-0014, Q22). It only computes a path; it creates and reads nothing.
- People: `CreatePerson { kind, display_name, email }`, `UpdatePerson`, `DeletePerson`,
  `RestorePerson`. `SYSTEM_PERSON` cannot be edited or deleted.
- Projects: `CreateProject { name, key_prefix, workflow }` (default workflow when omitted; rank
  after the last live project), `RenameProject`, `DeleteProject`, `RestoreProject`.
- Queries: `ListPeople`, `ListProjects`, `GetProject` (answered from the document until the index
  exists, then switched to the index in M1-14).

## Acceptance criteria

- [ ] `cargo test -p keel-core projects::create_and_list` passes: a new workspace lists one human
      person; creating three projects lists them in creation order with keys `ABC`, `DEF`, `GHI`.
- [ ] `cargo test -p keel-core projects::key_prefix_unique` passes: refuses a key prefix already
      used by a live project (case-insensitive); a deleted project's prefix stays reserved, because
      its item keys must remain resolvable.
- [ ] Failure scenario reproduced: `cargo test -p keel-core projects::delete_and_restore` — deleting
      a project hides it from `ListProjects`, keeps its node, prefix and counter in the document,
      and refuses a second delete; restoring brings it back unchanged. (The cascade to its items
      is tested in M1-10, which adds items.)
- [ ] `cargo test -p keel-core workspace::default_data_dir` passes: with `KEEL_DATA_DIR` set the
      function returns it; without it the path ends in `Keel`; the test creates no folder and
      never reads the real data folder.
- [ ] `cargo test -p keel-core people::rules` passes: refuses editing or deleting `SYSTEM_PERSON`;
      deleting a person who is assigned to items keeps the assignment and reads it as a deleted
      person; restoring the person shows it again.
- [ ] `cargo test -p keel-core people::agent_person` passes: an agent person "Claude via MCP" can be
      created and used as the author of a following command, and the commit records it.
- [ ] Every command in this item records the author and client in its commit (asserted in the tests
      above through the commit metadata).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Core::create`, `default_data_dir`,
      `Command::{CreatePerson, …,
      CreateProject, RenameProject, DeleteProject, RestoreProject}`, `Query::{ListPeople,
      ListProjects, GetProject}`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Item commands (M1-10); workflow commands, including switching a project's workflow (M1-11);
  custom field commands (M1-19).
- Concurrent duplicate keys and other merge repairs (M1-16).
- Agent identity creation on first CLI/MCP use (M3).
- Workspace switching and listing several workspaces in the app (M1-18 opens one default workspace).

## Scope hint

`crates/keel-core/src/commands/{workspace,person,project}.rs`, `crates/keel-core/src/lib.rs`,
`crates/keel-store/src/entities.rs` · ~700 changed lines · Expected files: 7 reviewable
(`crates/keel-core/src/commands/{mod,workspace,person,project}.rs`, `crates/keel-core/src/lib.rs`,
`crates/keel-core/tests/{projects,people}.rs`)

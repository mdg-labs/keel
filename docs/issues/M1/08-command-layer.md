---
id: M1-08
title: Add the command layer with one CRDT commit per command
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-06, M1-07]
---

## Original report

From the kickoff brief:

> 3. **Single write path:** Every change goes through the command layer in the core. The UI (via
>    Tauri commands), the CLI and MCP all call the same commands. Nothing writes to the database
>    directly from the UI, CLI or MCP.

From ADR-0004: "becomes **exactly one CRDT commit** carrying the author, client, command name and
timestamp as commit metadata; then updates the SQLite index and emits a change event for
subscribers (the UI)."

## Summary

Creates `keel-core`'s public API: `Core::create`/`Core::open`, typed `Command` and `Query` enums,
`execute(&AuthorContext, Command)` that validates, commits once with authorship metadata, persists
durably and emits a change event, plus batch commands and the read-only guard.

## Design references

ADR-0004 (all rules); ADR-0005 rule 2; ADR-0003 consequences (distinct commit message per command
so the library never merges two commands into one change; peers map); ADR-0006 (determinism);
ARCHITECTURE.md §2 and §3.1.

## Current state

Nothing yet. Store and persistence come from M1-05 to M1-07.

## Proposed approach

- `CoreConfig { clock, ids, peer_policy }` so tests inject deterministic sources.
- `Command` and `Query`: serde-tagged enums (`#[serde(tag = "type")]`), one variant family per
  entity; this item adds `RenameWorkspace` as the first real command; M1-09 to M1-11 and M1-19
  add the rest.
- `execute`: load state → domain validation → apply ops → commit through the store's commit
  primitive (M1-05) with `CommitMeta { command_id, author, client, command, ts }`, one commit per
  command → durable
  append → after-commit hooks (index update arrives in M1-13) → `ChangeEvent { command_id,
  entities, version }` to subscribers.
- `Command::Batch(Vec<Command>)`: validated as a whole, one commit, all-or-nothing.
- First commit from a peer records `peers[peer] = { person, client, … }`.
- `Core::export_updates_since(version)` and `Core::import_updates(bytes)`: the entry point for
  updates from other peers (other local processes now, the relay later). Import emits a change
  event; merge normalization hooks into it in M1-16.
- `KeelError` with typed variants (`Validation`, `NotFound`, `ReadOnly`, `Conflict`, `Storage`).

## Acceptance criteria

- [ ] `cargo test -p keel-core command::one_commit_per_command` passes: 50 consecutive commands from
      one peer and author produce 50 distinguishable commits, each with readable `command_id`,
      author, client, command name and timestamp.
- [ ] Failure scenario reproduced: `cargo test -p keel-core command::invalid_command_writes_nothing`
      — a command that fails validation returns `Err(Validation)`, the document version is
      unchanged and no update file was written.
- [ ] Failure scenario reproduced: `cargo test -p keel-core command::apply_failure_leaves_no_ops` —
      a test hook fails the apply step half-way; after reopening, none of that command's operations
      are visible.
- [ ] `cargo test -p keel-core command::batch_all_or_nothing` passes: a batch whose third command is
      invalid writes nothing; a valid batch is exactly one commit.
- [ ] `cargo test -p keel-core command::ack_is_durable` passes: after `execute` returns `Ok`, a
      reopen in a fresh process sees the change.
- [ ] `cargo test -p keel-core command::events_after_success_only` passes: subscribers receive one
      event per successful command (with changed entity IDs and new version) and none for failures.
- [ ] `cargo test -p keel-core command::deterministic` passes: the same seeded clock/ID sources and
      the same command list give byte-equal canonical exports in two runs.
- [ ] `cargo test -p keel-core command::exchange_updates` passes: two `Core` instances with
      different peers each execute commands, exchange `export_updates_since` / `import_updates`
      blobs in both directions, and end with equal canonical exports; importing the same blob twice
      changes nothing.
- [ ] Failure scenario reproduced: `cargo test -p keel-core command::newer_schema_is_read_only` —
      a workspace whose document schema version is newer than the client opens; queries work;
      every `execute` returns a read-only error and writes nothing.
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Core::open`, `Core::execute`, `Core::query`,
      `Core::subscribe`, `Core::export_updates_since`, `Core::import_updates`.
- [ ] `keel-core` does not re-export `keel-store` or `keel-index` types that allow writes (checked by
      a compile-fail doc test or a public-API test).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Workspace/person/project commands (M1-09), item commands (M1-10), workflow commands (M1-11) and
  custom field commands (M1-19).
- Index updates in the pipeline (M1-13); history queries (M1-15).
- Repairing domain invariants after an import (M1-16).
- Detecting a newer schema version and the migration framework itself (M1-07); this item only
  refuses writes through the command layer.
- Undo (Q8, M2).

## Scope hint

`crates/keel-core/` · ~900 changed lines · Expected files: 9 reviewable
(`crates/keel-core/src/{lib,core,command,query,event,error,config}.rs`, `crates/keel-core/Cargo.toml`,
`crates/keel-core/tests/command.rs`)

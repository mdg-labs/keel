---
id: M1-15
title: Derive per-entity history with authors from the CRDT log
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-08, M1-12, M1-13]
---

## Original report

From the kickoff brief:

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

> - Every change carries an author ID. Humans and agents have their own identities, e.g. "Claude via MCP".

From ARCHITECTURE.md §4: "**History** is not stored separately: it is derived from the CRDT change
log (who, when, which command, which entities) and materialized in the index's `history` table for
fast 'activity' views."

## Summary

Derives history from the CRDT change log and the command metadata on each commit: who changed which
entity, when, through which client and with which command, with field-level old → new values;
materializes it in the index and exposes per-entity and workspace activity queries.

## Design references

ARCHITECTURE.md §4 ("History"); ADR-0003 consequences (authorship via `peers` map and commit
metadata; Loro merges consecutive commits from one peer unless the message differs); ADR-0005
rule 2; ADR-0004 rule 5 (system-authored changes appear in history).

## Current state

Nothing yet. Commit metadata is written through the commit primitive (M1-05) by migrations
(M1-07) and commands (M1-08); the `history` table exists empty from M1-12; the incremental index
update is M1-13. The commands the tests use come from M1-10 and M1-19, which M1-13 already needs.

## Proposed approach

- `HistoryEntry { command_id, ts, author, author_kind, client, command, entity, changes:
  Vec<FieldChange { field, old, new }> }`; description changes summarized (characters added and
  removed), not stored as full text.
- Built by walking the changes of each commit and diffing against its parents with the library's
  diff API; commits without Keel metadata (should not exist) are attributed through the `peers` map.
- `HistoryEntry` is a `keel-domain` type: `keel-store` produces entries, `keel-core` hands them to
  `keel-index`, which never depends on `keel-store`.
- Written to `history` during rebuild (M1-12) and incremental updates (M1-13).
- `Query::History { entity, page }` (newest first) and `Query::Activity { since, page }`.

## Acceptance criteria

- [ ] `cargo test -p keel-core history::field_changes` passes: renaming a task, changing its status
      and setting a custom field produce three entries with the right old and new values, author,
      client and command name.
- [ ] Failure scenario reproduced: `cargo test -p keel-core history::consecutive_commits_keep_authors`
      — on one peer, a human (client `app`) and then an agent person (client `mcp`) edit the same
      task within one second; history shows two entries with the correct, different authors (no
      merged change blurs them).
- [ ] `cargo test -p keel-core history::remote_changes_attributed` passes: changes imported from
      another replica are attributed to that replica's person and client.
- [ ] `cargo test -p keel-core history::system_author` passes: a command executed with the system
      author context appears with `SYSTEM_PERSON` and client `system` (migrations from M1-07 and
      repairs from M1-16 use this same path).
- [ ] `cargo test -p keel-core history::rebuild_equals_incremental` passes: history rows after a
      full rebuild equal the rows written incrementally for the same command sequence.
- [ ] `Query::History` for one entity on a 10,000-item workspace with 100,000 commits returns its
      first page in ≤ 50 ms on the maintainer's machine (`#[ignore]` benchmark; number in the PR).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → `Query::History`, `Query::Activity`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- Undo built on history (Q8, M2); the history and activity UI (M2).
- Cryptographically signed authorship (M7).
- Restoring an entity to a past version (later milestone).

## Scope hint

`crates/keel-domain/src/history.rs`, `crates/keel-store/src/history.rs`,
`crates/keel-index/src/history.rs`, `crates/keel-core/src/query.rs` · ~800 changed lines ·
Expected files: 7 reviewable (`crates/keel-domain/src/history.rs`,
`crates/keel-store/src/history.rs`, `crates/keel-index/src/{history,rebuild,incremental}.rs`,
`crates/keel-core/src/query.rs`, `crates/keel-core/tests/history.rs`)

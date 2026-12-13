---
id: M1-01
title: Add IDs, clock and author context to the domain
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M0-01]
---

## Original report

From the kickoff brief, "Sync readiness from day one":

> - IDs are UUIDv7 or ULID, never autoincrement.
> - Every change carries an author ID. Humans and agents have their own identities, e.g. "Claude via MCP".
> - Ordering uses a movable list or fractional indexing, no integer positions.
> - Deletion is a tombstone or soft delete.

From ADR-0006: "The command layer must be deterministic given the document state and command input
(no hidden reads of wall-clock time inside merge logic, no randomness outside ID generation).
Test-time ID and clock sources must be injectable."

## Summary

Gives `keel-domain` the primitives every entity and command uses: typed UUIDv7 IDs, injectable
clock and ID sources, the author context (person + client), timestamps and date-only values,
fractional rank keys, and the audit/tombstone fields.

## Design references

ADR-0005 rules 1–4 and 6; ADR-0006 (determinism); ARCHITECTURE.md §2 (`keel-domain` is pure) and §4
(node fields `rank`, `created_at/by`, `deleted_at/by`, `attachments`); open question Q11 (dates and
time zones).

## Current state

Nothing yet: M0-01 scaffolds `crates/keel-domain` as an empty library crate.

## Proposed approach

- `ids.rs`: a newtype per entity (`WorkspaceId`, `PersonId`, `NodeId`, `WorkflowId`, `StatusId`,
  `FieldId`, `OptionId`, `ViewId`, `CommandId`) over a UUIDv7, serialized as the canonical
  hyphenated string; `PeerId` as a `u64` newtype (both candidate libraries take a peer or actor
  value that a `u64` can produce), so the domain needs no CRDT dependency.
- `IdSource` and `Clock` traits with system implementations and deterministic test implementations
  (`SeededIdSource`, `FixedClock` / `SteppingClock`).
- `AuthorContext { person: PersonId, client: Client }` with `Client::{App, Cli, Mcp, System}`; a
  well-known `SYSTEM_PERSON` ID for migrations and normalization.
- `Timestamp` (UTC milliseconds, `i64`) and `LocalDate` (ISO `YYYY-MM-DD`, date-only).
- `Rank`: fractional index keys (`before`, `after`, `between`), built on a maintained fractional
  index crate (`fractional_index` or Loro's fork; justify the choice in the PR).
- `Audit { created_at, created_by, updated_at, updated_by }` and
  `Tombstone { deleted_at, deleted_by }`.
- `AttachmentRef { sha256, file_name, size, media_type, added_by, added_at }` as a type only.

## Acceptance criteria

- [ ] `cargo test -p keel-domain ids::generated_ids_are_v7_and_time_ordered` passes: 10,000 IDs
      from the system source are UUID version 7 and strictly increasing per source.
- [ ] `cargo test -p keel-domain ids::parsing` passes: parsing refuses a v4 UUID, a ULID string and
      arbitrary text; a canonical v7 string round-trips through serde unchanged.
- [ ] `cargo test -p keel-domain ids::seeded_source_is_deterministic` passes: two `SeededIdSource`
      with the same seed produce the same sequence; different seeds differ.
- [ ] `AuthorContext` and `Client` exist; `SYSTEM_PERSON` is a constant valid v7 ID; a test shows
      an author context serializes as `{ "person": "<uuid>", "client": "mcp" }`.
- [ ] `cargo test -p keel-domain time::local_date` passes: refuses `2026-02-30`, `2026-1-5` and
      `2026-01-05T10:00:00Z`; accepts `2026-01-05`.
- [ ] Failure scenario reproduced: `cargo test -p keel-domain rank::repeated_inserts_same_gap`
      (proptest) inserts 1,000 keys repeatedly between the same two neighbours and at both ends;
      every key stays strictly between its neighbours and all keys are distinct. Key length after
      1,000 same-gap inserts is asserted below a documented bound.
- [ ] `AttachmentRef` validation refuses a `sha256` that is not 64 lowercase hex characters.
- [ ] `crates/keel-domain/Cargo.toml` has no dependency on the CRDT library, `rusqlite`, `tokio` or
      `tauri`; every new dependency is justified in the PR (license, maintenance).
- [ ] Reachable via: `crates/keel-core/src/lib.rs` → re-exports the ID, `AuthorContext`, `Client`,
      `Timestamp`, `LocalDate` and `Rank` types; a doc test in `keel-core` builds an
      `AuthorContext` through `keel_core::` paths only.
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
      `cargo test --workspace` pass.

## Out of scope

- Entity structs and their rules (M1-02, M1-03, M1-04).
- Storing anything in the CRDT document (M1-05).
- The attachment blob store and attachment commands (M5, Q24; only the reference type here).
- Display keys such as `KEEL-42` (M1-02).

## Scope hint

`crates/keel-domain/`, `crates/keel-core/src/lib.rs`, `Cargo.toml` · ~600 changed lines ·
Expected files: 9 reviewable (`crates/keel-domain/src/{lib,ids,time,rank,author,audit,attachment}.rs`,
`crates/keel-domain/Cargo.toml`, `crates/keel-core/src/lib.rs`)

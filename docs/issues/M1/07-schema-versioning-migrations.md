---
id: M1-07
title: Version the document schema and add explicit migrations
type: feat
areas: [core]
risk: true
milestone: M1 – Core
parent: M1
blocked_by: [M1-05]
---

## Original report

From the kickoff brief:

> - The schema version lives in the document; migrations are explicit.

> - Every schema change gets a migration and a test.

From ADR-0005, rule 5: "Migrations are explicit, versioned functions that run on open with the
system identity (ADR-0004, rule 5). A client that opens a document with a newer schema version than
it understands opens it read-only."

## Summary

Adds the migration framework to `keel-store`: an ordered registry of migrations keyed by schema
version, run on open, deterministic so that two replicas migrating concurrently converge, and a
read-only mode for documents newer than the client.

## Design references

ADR-0005 rule 5; ADR-0004 rule 5 (migrations run with the system identity); ARCHITECTURE.md §4
(`meta.schema_version`) and §5; CLAUDE.md invariant 6 and Risk review item 5.

## Current state

Nothing yet. `meta.schema_version` is written by M1-05.

## Proposed approach

- `CURRENT_SCHEMA_VERSION` constant; `Migration { from, to, name, apply(&mut WorkspaceDoc, ctx) }`;
  a registry checked at compile/test time to be contiguous.
- On open: version below current → run each pending migration as its own commit through the commit
  primitive from M1-05, with `CommitMeta { author: SYSTEM_PERSON, client: system, command:
  "migrate:<name>" }`; version above current → the store opens read-only and every mutating call
  returns `StoreError::ReadOnly { doc_version, supported }`.
- Determinism rule: a migration never uses the random ID source. An entity it creates gets a
  UUIDv7-shaped ID from `keel_domain::ids::derived_id(workspace_id, purpose)` (fixed timestamp
  field, hash-derived random bits; added to `keel-domain` by this item, ADR-0005 rule 1), so
  concurrent migrations on two replicas write the same entities and the ID still parses.
- Fixtures: `crates/keel-store/tests/fixtures/schema-v<N>.bin` plus a regeneration test marked
  `#[ignore]`. Because v1 is the first version, the framework is proven with a test-only migration
  v1 → v2 behind `cfg(test)`.

## Acceptance criteria

- [ ] `cargo test -p keel-store migrate::registry_is_contiguous` passes: the registry covers every
      step from 1 to `CURRENT_SCHEMA_VERSION` with no gap or duplicate.
- [ ] `cargo test -p keel-store migrate::fixture_upgrades` passes: the committed v1 fixture opened
      with the test-only v2 migration ends at version 2 with the expected canonical export, and the
      migration's commit metadata names `SYSTEM_PERSON`, client `system` and the migration.
- [ ] `cargo test -p keel-domain ids::derived` passes: `derived_id` gives the same ID for the same
      inputs, different IDs for different purposes, and every result parses as a valid v7 ID.
- [ ] Failure scenario reproduced: `cargo test -p keel-store migrate::newer_document_is_read_only`
      — a document with `schema_version = CURRENT + 1` opens, reads succeed, and every write API
      returns `ReadOnly`; the update logs are byte-identical before and after.
- [ ] Failure scenario reproduced: `cargo test -p keel-store migrate::concurrent_migrations_converge`
      — two replicas of the same v1 document migrate independently, exchange updates, and end with
      equal canonical exports and no duplicated entities.
- [ ] `cargo test -p keel-store migrate::idempotent` passes: opening an already migrated document
      runs no migration and writes nothing.
- [ ] CLAUDE.md's rule "every schema change gets a migration and a test" is backed by a test that
      fails when `CURRENT_SCHEMA_VERSION` increases without a fixture for the previous version.
- [ ] Reachable via: `crates/keel-store/src/lib.rs` → `Store::open` runs pending migrations (used by
      `keel-core` from M1-08 on).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass.

## Out of scope

- The SQLite index schema version, which triggers a rebuild instead of a migration (M1-12).
- Converting custom field values on a type change (M1-04 table, M1-19 command).
- Showing migrations in the history query (M1-15 reads the metadata this item writes).
- A UI notice for read-only documents (M2).

## Scope hint

`crates/keel-store/src/migrate/`, `crates/keel-store/tests/migrate.rs`,
`crates/keel-store/tests/fixtures/`, `crates/keel-domain/src/ids.rs` · ~600 changed lines ·
Expected files: 6 reviewable (`crates/keel-store/src/migrate/{mod,registry}.rs`,
`crates/keel-store/src/lib.rs`, `crates/keel-store/tests/migrate.rs`,
`crates/keel-domain/src/ids.rs`; fixtures are excluded from review counts)

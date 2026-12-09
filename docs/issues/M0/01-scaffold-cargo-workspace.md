---
id: M0-01
title: Scaffold the Cargo workspace and core crate skeletons
type: chore
areas: [core]
risk: true
milestone: M0 – Foundation
parent: M0
blocked_by: []
---

## Original report

From the kickoff brief:

> **M0 – Foundation:** repo structure, CI, documents, spikes (…).

From `CLAUDE.md`, "Repository layout":

> `Cargo.toml` Cargo workspace (members: crates/*, apps/desktop/src-tauri)
> `crates/keel-domain/` entities, IDs, validation, workflow and field rules (pure, no I/O)
> `crates/keel-store/` CRDT document, persistence, schema version, migrations, attachments
> `crates/keel-index/` SQLite index: schema, rebuild, incremental update, queries, FTS
> `crates/keel-core/` command and query layer: the only public API for data

## Summary

Creates the root Cargo workspace and empty library crates `keel-domain`, `keel-store`,
`keel-index` and `keel-core` with the dependency direction from ARCHITECTURE.md §2, so M1 items and
the Tauri scaffold have a place to land.

## Design references

`ARCHITECTURE.md` §2 (crate table and dependency rule); ADR-0001 (core crates have no Tauri
dependency); ADR-0004 (adapters depend on `keel-core` only); `CLAUDE.md` "Repository layout" and
"Windows development".

## Current state

No Rust code yet. `docs/`, `CLAUDE.md`, `ARCHITECTURE.md`, `README.md`, the vendored `.claude/`
and `.github/`, `LICENSE` (MIT), `.gitattributes` and a `.gitignore` (which already ignores `/target/`,
`node_modules/` and `apps/desktop/dist/`) exist.

## Constraints

- Edition 2024; `rust-toolchain.toml` pins the `stable` channel with `rustfmt` and `clippy`
  components (no exact version pin: Rust 1.100.1 is current, Tauri needs ≥ 1.92, specta ≥ 1.95).
- No third-party dependencies yet beyond what a skeleton test needs (none expected).
- `spikes/*` must stay outside the workspace so spike code never builds with the product.

## Acceptance criteria

- [ ] `Cargo.toml` at the repo root defines a workspace with `resolver = "3"`, members
      `crates/keel-domain`, `crates/keel-store`, `crates/keel-index`, `crates/keel-core`, and
      `exclude = ["spikes"]`; shared `[workspace.package]` (edition 2024, `license = "MIT"` per Q20, `publish = false`,
      repository URL) and `[workspace.lints]` (`unsafe_code = "forbid"`, clippy
      `pedantic` as warn) inherited by every crate.
- [ ] Crate dependencies follow ARCHITECTURE.md §2: `keel-store` and `keel-index` depend on
      `keel-domain`; `keel-core` depends on all three; `keel-domain` depends on no other keel crate.
- [ ] Each crate has a `src/lib.rs` with a crate-level doc comment stating its responsibility, and
      one unit test that passes.
- [ ] `rust-toolchain.toml` exists as described in Constraints.
- [ ] The existing `.gitignore` is extended so it also ignores `*.sqlite*` outside fixtures and
      `.env*`; it keeps its current entries and does not ignore `Cargo.lock`.
- [ ] Reachable via: `cargo test --workspace` from the repo root on Windows (Git Bash) builds all
      four crates and runs four passing tests.
- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- [ ] Failure scenario guarded: a core crate pulling in Tauri. `cargo tree -p keel-core -i tauri`
      reports no match (output recorded in the commit body); the automated CI check follows in
      M0-05.

## Out of scope

- The Tauri crate under `apps/desktop/src-tauri` and the frontend (M0-02).
- The gate script and CI (M0-03); the automated adapter dependency check (M0-05).
- `keel-cli` and `keel-mcp` crates (M3) and any domain code (M1-01 onward).

## Scope hint

`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.gitignore`, `crates/keel-domain/`,
`crates/keel-store/`, `crates/keel-index/`, `crates/keel-core/` · ~150 changed lines (excluding
`Cargo.lock`) · Expected files: 12 reviewable (`Cargo.toml`, `rust-toolchain.toml`, `.gitignore`,
`crates/*/Cargo.toml`, `crates/*/src/lib.rs`)

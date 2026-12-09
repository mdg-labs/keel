---
id: M0-09
title: Choose Rust-to-TypeScript binding generation
type: spike
areas: [app]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-02]
---

## Original report

From the kickoff brief, "Invariants for CLAUDE.md":

> TypeScript types for the Tauri commands are generated from Rust, not maintained by hand (pick the
> tool in a spike).

From ADR-0008:

> Prefer **tauri-specta** (pinned exactly, upgraded deliberately) because it generates the command
> layer itself (…). Fall back to **ts-rs** plus a small generated-or-checked wrapper if the spike
> finds tauri-specta's RC churn or its handling of Keel's command enums (…) unacceptable.

## Summary

Tries tauri-specta and ts-rs against representative Keel command and event types in the desktop
shell, picks one, generates `apps/desktop/src/lib/bindings.gen.ts`, and adds a CI check that fails
when the bindings are stale, moving ADR-0008 to `accepted`.

## Design references

ADR-0008 (options, required behaviour); ADR-0004 (typed commands, author context); `CLAUDE.md`
invariant 3 and "Implementation rules" (generated files never hand-edited).

## Current state

Nothing yet. The Tauri crate comes from M0-02. ADR-0008 is `proposed`.

## Upstream / reference context

- `tauri-specta` 2.0.0-rc.30 (with `specta` 2.0.0-rc.29, `specta-typescript` 0.0.16): typed command
  bindings and events; still a release candidate, exact `=` pin; needs Tauri ≥ 2.13; specta crates
  require Rust 1.95.
- `ts-rs` 12.0.1: type declarations only, exported during `cargo test`.
- `taurpc` 0.8.2 pins specta rc.25 and cannot be combined with current tauri-specta (not tried).

## Acceptance criteria

- [ ] `spikes/type-generation/` (or a throwaway branch of the shell crate) defines sample types
      mirroring the planned core API: a tagged `Command` enum with 3 variants, a `Query` with a
      filter struct, a `KeelError` enum, `Uuid` (v7) IDs, timestamps, `Option` fields, `u64`
      counters, and one event payload.
- [ ] For each tool tried, recorded: the generated TypeScript (excerpt), whether functions per
      command are generated, how `Result<T, KeelError>`, `Uuid`, timestamps and `u64` come out, any
      `any`/`unknown`, and build-time cost.
- [ ] The chosen tool is wired into `apps/desktop/src-tauri`: one real command (`app_info` returning
      name and version) and one event are exported, and `apps/desktop/src/lib/bindings.gen.ts` is
      generated and committed; the frontend calls `app_info` through the bindings, and a Vitest
      test with `mockIPC` covers it.
- [ ] Bindings regenerate with one documented command that works in Git Bash on Windows and on
      Linux CI; `CLAUDE.md` "Commands" names it.
- [ ] `scripts/check-bindings.sh` regenerates the bindings and fails if `git diff --exit-code
      apps/desktop/src/lib/bindings.gen.ts` shows a change; it is called by `scripts/gate.sh`.
- [ ] Failure scenario reproduced: changing a field of the `app_info` return type without
      regenerating makes `bash scripts/check-bindings.sh` exit non-zero (shown in the report).
- [ ] `docs/spikes/type-generation.md` records the comparison and verdict; ADR-0008 becomes
      `accepted` with the tool and exact version pin (or stays `proposed` with "no verdict,
      missing X"); Q3 records the answer.
- [ ] Reachable via: `pnpm --dir apps/desktop tauri dev` shows the app name and version obtained
      through the generated `app_info` binding.

## Out of scope

- The real core command catalog (M1-08) and its wiring into the app (M1-18).
- Typed bindings for the CLI or MCP server (M3).

## Scope hint

`apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/src-tauri/src/lib.rs`,
`apps/desktop/src/lib/bindings.gen.ts`, `apps/desktop/src/App.tsx`, `scripts/check-bindings.sh`,
`scripts/gate.sh`, `CLAUDE.md`, `spikes/type-generation/`, `docs/spikes/type-generation.md`,
`docs/adr/0008-rust-to-typescript-types.md`, `docs/open-questions.md` · ~500 changed lines ·
Expected files: 14 reviewable (paths above, spike sources ~4; `bindings.gen.ts` is path-filtered)

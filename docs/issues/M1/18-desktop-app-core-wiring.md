---
id: M1-18
title: Open a workspace in the desktop app through generated commands
type: feat
areas: [app, ui]
risk: false
milestone: M1 – Core
parent: M1
blocked_by: [M1-14, M0-04, M0-09]
---

## Original report

From the kickoff brief:

> 3. **Single write path:** Every change goes through the command layer in the core. The UI (via
>    Tauri commands), the CLI and MCP all call the same commands.

> - TypeScript types for the Tauri commands are generated from Rust, not maintained by hand (pick
>   the tool in a spike).

## Summary

Makes the core reachable from the desktop app: the Tauri shell opens (or creates) the default
workspace, exposes a first set of core commands and queries as Tauri commands with generated
TypeScript bindings, forwards change events, and shows a minimal screen that lists projects and
items and can create them.

## Design references

ADR-0004 rule 3 (adapters are thin); ADR-0008 and the type-generation spike report (M0-09);
ADR-0014 (workspace folder under `%APPDATA%\Keel\workspaces\`); ARCHITECTURE.md §2 and §3.2;
CLAUDE.md invariants 1–3 and Hazards (tests never touch the real data folder).

## Current state

Nothing yet. M0-02 scaffolds the Tauri app; M0-09 picks the binding generator and proves it on a
sample command; M0-04 adds the Windows E2E smoke test this item extends.

## Proposed approach

- `apps/desktop/src-tauri/src/lib.rs`: on startup resolve the data directory with
  `keel_core::default_data_dir()` (M1-09; not Tauri's identifier-based path API), open the first
  workspace in `workspaces/` or create one ("My workspace", one human person
  "Me"), hold `Core` in managed state, and register the commands.
- Tauri commands (thin): `workspace_info`, `projects_list`, `project_create`, `items_query`,
  `item_create`, `item_update`; each builds the `keel-core` command/query with the app's author
  context (the human person, client `app`).
- Core change events are forwarded as one typed Tauri event (`core-changed`).
- Bindings in `apps/desktop/src/lib/bindings.gen.ts` from the ADR-0008 generator; the freshness
  check from M0-09 runs in CI.
- A minimal, unstyled screen in `apps/desktop/src/`: project list with a create form, item list of
  the selected project with a create form, refreshed on `core-changed`. The real UI is M2.
- `KEEL_DATA_DIR` overrides the data directory for tests, E2E runs and every development run an
  agent starts: an agent never launches the app against the real `%APPDATA%\Keel\` (CLAUDE.md
  "Hazards").

## Acceptance criteria

- [ ] Reachable via: `apps/desktop/src-tauri/src/lib.rs` → registered Tauri commands, and
      `apps/desktop/src/main.tsx` → the screen that lists and creates projects and items.
- [ ] `cargo test -p keel-desktop` passes a test that calls each Tauri command handler against a
      temp-dir workspace and checks the result (no real `%APPDATA%` access).
- [ ] `apps/desktop/src/lib/bindings.gen.ts` is generated, committed, and the bindings freshness
      check fails when a command signature changes without regeneration (shown in the PR).
- [ ] A Vitest component test renders the screen with `mockIPC`, creates a project and shows it in
      the list; the loading, empty and error states each render.
- [ ] The Windows E2E smoke test (M0-04) is extended: the app starts with `KEEL_DATA_DIR` set to a
      temp folder, a project is created through the UI and appears in the list.
- [ ] `apps/desktop/src-tauri` depends on `keel-core` only, not on `keel-store` or `keel-index`
      (the M0-05 dependency check passes).
- [ ] `pnpm --dir apps/desktop run check`, `cargo clippy --workspace --all-targets -- -D warnings`
      and `cargo test --workspace` pass.

## Out of scope

- List, board and detail views, coss styling, keyboard navigation (M2).
- Multiple workspaces and a workspace switcher (M2).
- CLI and MCP adapters (M3).
- Commands beyond the six above; the rest are exposed as M2 needs them.

## Scope hint

`apps/desktop/src-tauri/src/`, `apps/desktop/src/`, `apps/desktop/src/lib/bindings.gen.ts`,
`.github/workflows/ci.yml` · ~700 changed lines (excluding generated bindings) · Expected files: 10
reviewable (`apps/desktop/src-tauri/src/{lib,commands,state}.rs`, `apps/desktop/src-tauri/Cargo.toml`,
`apps/desktop/src/{main,App}.tsx`, `apps/desktop/src/features/workspace/*.tsx`,
`apps/desktop/src/features/workspace/workspace.test.tsx`, E2E spec)

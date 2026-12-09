---
id: M0-02
title: Scaffold the Tauri 2 desktop app with React and TypeScript
type: chore
areas: [app, ui]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-01]
---

## Original report

From the kickoff brief, fixed decision 1:

> **App shell:** Tauri 2. Rust core crate(s) for domain, storage and commands. Frontend in React
> and TypeScript. The primary target is Windows (WebView2); Linux and macOS are nice-to-have.

From ADR-0001:

> The **frontend is React + TypeScript**, built with Vite (Tauri's React/TypeScript template).

## Summary

Adds the desktop app under `apps/desktop/`: the Tauri 2 crate in the Cargo workspace and a
Vite + React + TypeScript frontend with a `check` script, so the app starts on Windows and later
items have a UI and a shell to extend.

## Design references

ADR-0001 (Tauri 2.x pinned, thin shell); ADR-0013 (Vitest); `docs/open-questions.md` Q16
(TypeScript 6.0.x) and Q21 (pnpm, Node via fnm, `packageManager` and `.node-version`);
`CLAUDE.md` "Repository layout", "Commands", "Windows development".

## Current state

Nothing yet. The Cargo workspace comes from M0-01. `.claude/workflow.json` has
`"bootstrap": null` and a `checks` entry calling `pnpm --dir apps/desktop run check`.

## Proposed approach

Generate the official template (`pnpm create tauri-app`, template React, flavor TypeScript) in a
temp directory and move it into `apps/desktop/`: `src-tauri/` becomes the workspace member crate
`keel-desktop`, the frontend files sit directly in `apps/desktop/`. The template's prompts are
interactive; the exact non-interactive flags are unverified, so record the command used.

## Constraints

- Tauri crates and `@tauri-apps/*` packages pinned to the 2.x line (2.13.x on 2026-12-09); Tauri 3
  alpha is not used.
- The shell crate depends on `keel-core` only (ADR-0004); no business logic in it.
- TypeScript 6.0.x, not 7.x (Q16). No UI component library yet (coss arrives in M0-06).
- The bundle identifier does not decide where workspace data lives: `keel-core` resolves
  `%APPDATA%\Keel\` itself (ADR-0014, Q22), so this item uses no Tauri path API for data.
- Vitest runs this item's test in jsdom; browser mode and screenshot tests (ADR-0013) arrive
  in M2.

## Acceptance criteria

- [ ] `apps/desktop/` contains the Vite + React + TypeScript frontend (`package.json`,
      `index.html`, `vite.config.ts`, `tsconfig*.json`, `src/main.tsx`, `src/App.tsx`) and
      `apps/desktop/src-tauri/` with `Cargo.toml` (package `keel-desktop`), `tauri.conf.json`
      (product name "Keel", identifier `dev.mdg-labs.keel`), `capabilities/default.json`,
      `src/lib.rs`, `src/main.rs`.
- [ ] The root `Cargo.toml` lists `apps/desktop/src-tauri` as a workspace member, and
      `keel-desktop` depends on `keel-core`.
- [ ] `apps/desktop/package.json` sets `"private": true`, `"license": "MIT"` and
      `"packageManager": "pnpm@<version>"`, and
      `apps/desktop/.node-version` names the Node LTS major; `apps/desktop/pnpm-lock.yaml` is
      committed.
- [ ] `pnpm --dir apps/desktop run check` runs `tsc --noEmit`, ESLint and `vitest run` and passes
      on Windows, with at least one Vitest test (e.g. `src/App.test.tsx` renders the app title).
- [ ] On a fresh clone, with nothing but the bootstrap command run, `cargo clippy --workspace
      --all-targets -- -D warnings` and `cargo test --workspace` pass. Tauri's context macro is
      expected to refuse a `frontendDist` folder that does not exist (unverified; check it): if it
      does, the bootstrap command also builds the frontend, and the report says so.
- [ ] `.claude/workflow.json` `bootstrap` is `pnpm --dir apps/desktop install --frozen-lockfile`,
      followed by `pnpm --dir apps/desktop build` when the criterion above needs it, and
      `jq empty .claude/workflow.json` passes.
- [ ] Reachable via: `pnpm --dir apps/desktop tauri dev` on Windows opens a window titled "Keel"
      showing the app title (the report records how it was observed: a screenshot file under
      `docs/spikes/` is not needed, the window title read from the running process is enough).
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` still
      pass with the new member.

## Out of scope

- The gate script and CI workflows (M0-03, M0-04).
- coss ui, Tailwind and design tokens (M0-06); Rust-to-TS bindings (M0-09).
- Any core command wiring (M1-18).

## Scope hint

`apps/desktop/`, `apps/desktop/src-tauri/`, `Cargo.toml`, `.claude/workflow.json` · ~400 changed
lines (excluding lockfiles and icons) · Expected files: 22 reviewable (`apps/desktop/package.json`,
`apps/desktop/vite.config.ts`, `apps/desktop/tsconfig*.json`, `apps/desktop/eslint.config.js`,
`apps/desktop/src/*`, `apps/desktop/src-tauri/{Cargo.toml,tauri.conf.json,build.rs,src/*,
capabilities/*}`, `Cargo.toml`, `.claude/workflow.json`)

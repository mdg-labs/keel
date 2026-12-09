---
id: M0-04
title: Add the Windows CI job with build, E2E smoke test and installer
type: chore
areas: [ci]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-03]
---

## Original report

From the kickoff brief, "Development & CI":

> Build, E2E tests and the installer on a Windows runner, because the real WebView2 runs there.
> E2E tests against the real app with Tauri WebDriver, as far as it is supported on Windows
> (verify).

From ADR-0013:

> The M0 Windows CI item proves one of them on `windows-latest` with a smoke test; any app-side
> WebDriver plugin is enabled in test builds only.

## Summary

Adds a `windows` job to `.github/workflows/ci.yml` that builds the Tauri app, runs one WebDriver
E2E smoke test against the real app in WebView2, and uploads the NSIS installer as an artifact.
Settles open question Q5 (which E2E driver).

## Design references

ADR-0013 (test layers, Windows job, triggers); ADR-0001; `docs/open-questions.md` Q5 and Q17.

## Current state

Nothing yet. The Linux job and `scripts/gate.sh` come from M0-03; the app from M0-02.

## Upstream / reference context

- Tauri WebDriver docs: `tauri-driver` (crate 2.2.0) supports Windows and Linux only and needs
  `msedgedriver` matching the installed Edge; a mismatch hangs the run. Tauri's CI example installs
  it with `msedgedriver-tool` on `windows-latest`.
- WebdriverIO `@wdio/tauri-service` (1.5.x) with the Rust crates `tauri-plugin-wdio-webdriver` /
  `tauri-plugin-wdio` (1.5.x) embeds the driver in the app and keeps Edge WebDriver in sync.
- `windows-latest` is Windows Server 2025 with Edge and Edge Driver preinstalled; WebView2 is not
  listed in the image README (unverified).

## Proposed approach

Try `@wdio/tauri-service` first (Q5 default); fall back to `tauri-driver` + `msedgedriver` if it
adds friction. Any WebDriver plugin is behind a Cargo feature (`e2e`) that release builds never
enable.

## Acceptance criteria

- [ ] `.github/workflows/ci.yml` has a `windows` job on `windows-latest`, triggered on pull requests
      to `main`, pushes to `dev`, and `workflow_dispatch` (or the triggers the maintainer set in
      Q17 by the time this item starts), that installs Rust stable, Node and
      pnpm, and runs `pnpm --dir apps/desktop tauri build`.
- [ ] One E2E test (`apps/desktop/e2e/smoke.e2e.ts` or the equivalent path for the chosen runner)
      launches the built app, waits for the main window, and asserts the window title is "Keel"
      and the app title text is visible; it passes in the `windows` job.
- [ ] The E2E test also passes locally on Windows with one documented command
      (`pnpm --dir apps/desktop run e2e`).
- [ ] The WebDriver plugin, if any, is only compiled with the `e2e` feature;
      `cargo tree -p keel-desktop -e normal` without the feature does not list it.
- [ ] The NSIS installer (`*-setup.exe`) is uploaded as a workflow artifact with 14-day retention.
- [ ] The job's log shows the WebView2 runtime version found on the runner (a step prints it), so
      ADR-0013's unverified point is settled.
- [ ] `docs/open-questions.md` Q5 records the chosen driver and the date; ADR-0013's E2E paragraph
      names it.
- [ ] `actionlint` passes; third-party actions are pinned to full SHAs.
- [ ] Reachable via: the `windows` job is green on the first run after this item lands on `dev`
      (proves after landing; run URL in the report).

## Out of scope

- Code signing, updater artifacts and releases (M5; Q14, Q15).
- E2E tests for real features (M2 onward).
- Linux E2E (not planned; Linux builds only compile and unit-test).

## Scope hint

`.github/workflows/ci.yml`, `apps/desktop/package.json`, `apps/desktop/e2e/`,
`apps/desktop/wdio.conf.ts`, `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/src-tauri/src/lib.rs`,
`docs/open-questions.md`, `docs/adr/0013-testing-and-ci.md` · ~220 changed lines · Expected files:
8 reviewable (`ci.yml`, `package.json`, `wdio.conf.ts`, `e2e/smoke.e2e.ts`, `src-tauri/Cargo.toml`,
`src-tauri/src/lib.rs`, `open-questions.md`, `0013-testing-and-ci.md`)

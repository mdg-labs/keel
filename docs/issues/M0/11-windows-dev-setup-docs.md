---
id: M0-11
title: Document the Windows development setup
type: docs
areas: [docs]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-03, M0-05]
---

## Original report

From the kickoff brief, "Development & CI":

> Development happens natively on Windows. The repo does **not** live in OneDrive.

From `README.md`, "Development":

> Developed natively on Windows 11. Prerequisites: Rust stable (MSVC) via rustup, Visual Studio
> Build Tools with the C++ workload, Node (LTS, via fnm) and pnpm, WebView2 (preinstalled on
> Windows 11). Build and test commands arrive with the M0 scaffold; see CLAUDE.md.

## Summary

Adds `docs/development.md`: how to set up a Windows machine for Keel from scratch, run the app, the
gate and the tests, and use the vendored agent workflow, and links it from the README.

## Design references

`CLAUDE.md` "Windows development" and "Commands"; ADR-0001; ADR-0013; `docs/open-questions.md`
Q21 and Q22.

## Current state

Only the prerequisite list in `README.md` and `CLAUDE.md` "Windows development". The commands to
document come from M0-01 to M0-03 and M0-05.

## Acceptance criteria

- [ ] `docs/development.md` lists the prerequisites with the exact `winget` package IDs used on the
      maintainer's machine — `Rustlang.Rustup`, `Microsoft.VisualStudio.BuildTools` with
      `--override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools
      --includeRecommended"`, `Schniz.fnm`, `pnpm.pnpm`, `jqlang.jq`, `rhysd.actionlint`,
      `koalaman.shellcheck` — plus `cargo install cargo-deny --locked` (not on winget), `fnm install` /
      `fnm use` for the Node version in `apps/desktop/.node-version`, and how to check WebView2 is
      present.
- [ ] It states that Windows Smart App Control must be off on a development machine: while it
      enforces, Windows refuses to run locally compiled, unsigned binaries, so every Cargo build
      script and test fails with "os error 4551". It names where the setting is and that turning
      it off is the maintainer's decision.
- [ ] It explains the Git Bash setup the agent workflow needs: `fnm env` in `~/.bashrc`, and a
      `~/bin/jq` wrapper calling `jq.exe --binary` because Windows `jq` prints CRLF, which breaks
      the vendored `.claude/scripts/*.sh` (file names with a trailing carriage return).
- [ ] It documents the everyday commands from `CLAUDE.md` "Commands" (`bash scripts/gate.sh`,
      `pnpm --dir apps/desktop tauri dev`, `cargo test --workspace`,
      `pnpm --dir apps/desktop run check`) and where workspace data lives (`%APPDATA%\Keel\`), with
      the warning not to place the repo or data in OneDrive.
- [ ] Every command in the document that does not install software was run on Windows and works
      as written. Install commands are not run (CLAUDE.md "Hazards"): each `winget` ID is checked
      with `winget show <id>`, and the report lists them for the maintainer to confirm.
- [ ] `README.md` "Development" links to `docs/development.md`.

## Out of scope

- Release, signing and updater-key procedures (M5).
- CI runner setup (M0-03, M0-04).

## Scope hint

`docs/development.md`, `README.md` · ~150 changed lines · Expected files: 2 reviewable
(`docs/development.md`, `README.md`)

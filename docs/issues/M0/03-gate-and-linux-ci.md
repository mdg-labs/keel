---
id: M0-03
title: Add the gate script and the Linux CI workflow
type: chore
areas: [ci]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-01, M0-02]
---

## Original report

From the kickoff brief, "Development & CI":

> CI: core tests, Clippy and frontend tests on Linux (fast). Build, E2E tests and the installer on
> a Windows runner, because the real WebView2 runs there.

From ADR-0013:

> **Linux job** (fast, every push and PR): `cargo fmt --check`, `cargo clippy -D warnings`,
> `cargo test --workspace`, frontend typecheck, lint and Vitest (incl. browser mode), bindings
> freshness check, `actionlint`, license check. Runs on GitHub-hosted `ubuntu-latest`; the job
> installs Tauri's Linux build dependencies (`libwebkit2gtk-4.1-dev` etc.). The repository is
> public, so GitHub-hosted runners are free, and no self-hosted runner runs pull-request code.

## Summary

Adds `scripts/gate.sh`, the single local gate that `.claude/workflow.json` names, and the Linux job
of `.github/workflows/ci.yml` that runs the same checks on every push and pull request.

## Design references

ADR-0013 (CI layout); `.claude/workflow.json` (`gate`, `checks`); `CLAUDE.md` "Commands" and
"Windows development" (scripts run in Git Bash and Linux bash).

## Current state

Nothing yet. `.claude/workflow.json` already names `bash scripts/gate.sh` as the gate; only the
vendored `.github/workflows/issue-status*.yml` exist.

## Constraints

- `scripts/gate.sh` uses `set -euo pipefail`, portable bash only, and runs identically in Git Bash
  on Windows and bash on Ubuntu; it is LF-encoded (`.gitattributes`).
- Linux system packages per Tauri's prerequisites: `libwebkit2gtk-4.1-dev build-essential curl
  wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`.
- Bindings freshness and license checks are added by M0-09 and M0-05, not here.

## Acceptance criteria

- [ ] `scripts/gate.sh` runs, in order, the bootstrap command from `.claude/workflow.json`
      (frontend install, plus the frontend build if M0-02 found the Rust build needs it),
      `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
      `cargo test --workspace` and `pnpm --dir apps/desktop run check`, stops at the first failure
      and prints which step failed.
- [ ] `bash scripts/gate.sh` passes on Windows in Git Bash from a fresh clone.
- [ ] `shellcheck scripts/gate.sh` reports nothing.
- [ ] `.github/workflows/ci.yml` has a `linux` job on `ubuntu-latest` with `permissions:
      contents: read`, triggered on push
      to `dev` and `main` and on pull requests, that installs the Tauri Linux packages, Rust
      stable, Node (from `apps/desktop/.node-version`) and pnpm, caches Cargo and pnpm, and runs
      `bash scripts/gate.sh`, then `actionlint` and `shellcheck` over the repo's workflows and
      scripts (ADR-0013 lists `actionlint` in the Linux job).
- [ ] Every third-party action is pinned to a full commit SHA with the version in a comment.
- [ ] `actionlint` passes on `.github/workflows/ci.yml` (with the vendored
      `.github/actionlint.yaml`).
- [ ] Reachable via: a push of the branch to `dev` shows the `linux` job green in the Actions tab
      (run URL recorded in the report).

## Out of scope

- The Windows job, E2E and installer artifact (M0-04).
- Adapter dependency rule and license checks (M0-05); bindings freshness check (M0-09).

## Scope hint

`scripts/gate.sh`, `.github/workflows/ci.yml` · ~140 changed lines · Expected files: 2 reviewable
(`scripts/gate.sh`, `.github/workflows/ci.yml`)

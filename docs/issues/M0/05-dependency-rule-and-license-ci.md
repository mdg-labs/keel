---
id: M0-05
title: Enforce the adapter dependency rule and the license policy in CI
type: chore
areas: [ci]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-03]
---

## Original report

From ARCHITECTURE.md §2:

> The dependency rule ("adapters depend on `keel-core` only") is checked in CI by inspecting
> `cargo metadata`, so a stray `keel-store` dependency in an adapter fails the build.

From CLAUDE.md, invariant 5:

> **No new dependency without a justification in the PR** (…). Licenses must be compatible with MIT
> distribution: no GPL or AGPL code in the shipped app.

## Summary

Adds two CI checks to the gate: adapter crates may depend on `keel-core` but never on `keel-store`
or `keel-index`, and no Rust or npm dependency of the shipped app carries a GPL or AGPL license.

## Design references

ADR-0004 (single write path, crate boundaries); ADR-0010 (license hygiene: pinned Gantt versions,
CI license check); `CLAUDE.md` invariants 1, 2 and 5; `docs/open-questions.md` Q20.

## Current state

Nothing yet. The gate and Linux job come from M0-03. Adapter crates today: `keel-desktop`
(`apps/desktop/src-tauri`); `keel-cli` and `keel-mcp` arrive in M3 and the check must cover them
once they exist without changing the script.

## Proposed approach

- Dependency rule: `scripts/check-deps.sh` reads `cargo metadata --format-version 1 --no-deps`
  with `jq`, and fails if any of `keel-desktop`, `keel-cli`, `keel-mcp` lists `keel-store` or
  `keel-index` as a dependency.
- Rust licenses: `cargo-deny` (`deny.toml` with an allow-list of permissive licenses). Justification
  to record in the PR: maintained, widely used, single tool for licenses and advisories.
- `cargo-deny` is a prerequisite on a development machine (installed with
  `cargo install cargo-deny --locked`; M0-11 documents it). The gate names it when it is missing
  instead of failing obscurely.
- npm licenses: a script over `pnpm licenses list --json --prod` that fails on `GPL-*`, `AGPL-*`,
  `LGPL-*` (unless explicitly allow-listed with a reason).

## Acceptance criteria

- [ ] `scripts/check-deps.sh` exists, passes on the current tree, and is called by
      `scripts/gate.sh`.
- [ ] Failure scenario reproduced: a test fixture or a documented manual run that adds
      `keel-store` as a dependency of `keel-desktop` makes `bash scripts/check-deps.sh` exit
      non-zero with a message naming both crates (shown in the report).
- [ ] `deny.toml` exists with a license allow-list (MIT, Apache-2.0, BSD-2/3-Clause, ISC,
      Unicode-3.0, Zlib, MPL-2.0 and others only with a comment) and `cargo deny check licenses`
      passes.
- [ ] `scripts/check-npm-licenses.sh` fails on GPL/AGPL/LGPL production dependencies of
      `apps/desktop` and passes on the current tree; it is called by `scripts/gate.sh`.
- [ ] The Linux CI job installs `cargo-deny` (pinned version) and runs the gate, which now includes
      both checks; `actionlint` passes.
- [ ] `shellcheck` passes on both new scripts; both run in Git Bash on Windows.
- [ ] Reachable via: `bash scripts/gate.sh` on Windows runs the dependency and license checks and
      passes.

## Out of scope

- Security advisory scanning beyond what `cargo-deny` gives for free (later, with Dependabot).
- The bindings freshness check (M0-09).

## Scope hint

`scripts/check-deps.sh`, `scripts/check-npm-licenses.sh`, `scripts/gate.sh`, `deny.toml`,
`.github/workflows/ci.yml` · ~160 changed lines · Expected files: 5 reviewable (the paths listed)

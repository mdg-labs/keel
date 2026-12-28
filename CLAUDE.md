# CLAUDE.md

Guidance for Claude Code and every agent working in this repository. Read
[ARCHITECTURE.md](ARCHITECTURE.md) before changing code, and the ADR an item cites before
implementing it. Everything in this repo (code, comments, docs, issues, commits) is written in
**English**.

## What Keel is

A local-first project management desktop app (Board, List, Gantt and Calendar views, custom fields,
status workflows, saved views, search, keyboard-driven use, history) for Windows, built with
Tauri 2, a Rust core and a React + TypeScript frontend. No account, no server; sync comes later
through a dumb relay. Agents (Claude, Claude Code) access it through a CLI and an MCP server on the
same core.

## Invariants (binding)

These hold for every change. A change that cannot keep one is not made; it becomes an open question
for the maintainer.

1. **Every change goes through core commands.** Nothing writes around `keel-core`
   ([ADR-0004](docs/adr/0004-single-write-path.md)).
2. **The UI never accesses storage or the database directly.** It calls typed Tauri commands only.
3. **TypeScript types for Tauri commands are generated from Rust**, never maintained by hand
   ([ADR-0008](docs/adr/0008-rust-to-typescript-types.md)). The generated file
   `apps/desktop/src/lib/bindings.gen.ts` is never edited by hand; CI fails when it is stale.
4. **Only coss ui / Base UI primitives.** Before building a new component, check the coss catalog
   (the `coss` skill, or <https://coss.com/ui/llms.txt>). No Radix, no second component library
   ([ADR-0009](docs/adr/0009-ui-stack.md)).
5. **No new dependency without a justification in the PR** (what it does, why an existing one is not
   enough, license, maintenance status). Licenses must be compatible with MIT distribution: no GPL
   or AGPL code in the shipped app.
6. **Every schema change gets a migration and a test** (document schema: `keel-store` migrations;
   index schema: a version bump that triggers a rebuild).
7. **Code from Kaneo or any other source gets a provenance and license notice**
   ([ADR-0011](docs/adr/0011-kaneo-visual-reference.md)).
8. **Risk paths need core-level tests and are verified with Opus** (see "Risk paths").
9. **Sync readiness:** UUIDv7 IDs, author on every change, fractional/movable ordering, soft
   deletion, schema version in the document, content-addressed attachments, people as entities,
   hierarchy as a movable tree ([ADR-0005](docs/adr/0005-sync-ready-data-model.md)).

## Repository layout

```text
Cargo.toml                    Cargo workspace (members: crates/*, apps/desktop/src-tauri)
crates/
  keel-domain/                entities, IDs, validation, workflow and field rules (pure, no I/O)
  keel-store/                 CRDT document, persistence, schema version, migrations, attachments
  keel-index/                 SQLite index: schema, rebuild, incremental update, queries, FTS
  keel-core/                  command and query layer: the only public API for data
  keel-cli/                   `keel` CLI: the read commands, the project and task write commands, `import csv`, `query`, `exec`, `workspace restore`
  keel-mcp/                   `keel-mcp` stdio MCP server: the read tools and the project and task write tools
apps/desktop/
  src-tauri/                  Tauri shell crate: thin adapters from Tauri commands to keel-core
  src/                        React + TypeScript frontend
  src/lib/bindings.gen.ts     generated command bindings (do not edit)
spikes/<name>/                spike experiment code; not part of the workspace build
scripts/                      gate.sh and other dev scripts (bash, run in Git Bash on Windows)
docs/
  adr/                        Architecture Decision Records
  issues/M0, docs/issues/M1   item drafts mirrored to GitHub issues
  roadmap.md, open-questions.md
```

Everything in the layout exists.

## Commands

All commands run from the repo root, in Git Bash or PowerShell on Windows.

| Purpose | Command |
|---------|---------|
| Full gate (before any push) | `bash scripts/gate.sh` |
| Rust format check | `cargo fmt --all --check` |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Rust tests | `cargo test --workspace` |
| Convergence suite, 5,000 cases | `KEEL_PROPTEST_CASES=5000 cargo test -p keel-core --release --test convergence` |
| Frontend typecheck, lint, unit/component tests | `pnpm --dir apps/desktop run check` |
| Run the app in dev mode | `pnpm --dir apps/desktop tauri dev` |
| Run the CLI | `KEEL_DATA_DIR="$(mktemp -d)" cargo run -p keel-cli -- --help` |
| Run the MCP server (reads the stdio protocol until stdin closes) | `KEEL_DATA_DIR="$(mktemp -d)" cargo run -p keel-mcp -- --help` |
| CLI cold-start benchmark (ignored test, 10,000 items) | `cargo test -p keel-cli --release --test bench -- --ignored --nocapture` |
| Regenerate TS bindings | `bash scripts/check-bindings.sh` (rewrites `bindings.gen.ts`; fails until the change is staged) |
| Workflow lint | `actionlint` |

Every run of the desktop app (`pnpm --dir apps/desktop tauri dev` and the built executable alike)
opens the workspace remembered in `last-workspace.json` in the data directory when it starts, else
the first one under `workspaces/` by folder name, and creates one
("My workspace") when there is none. The data directory is `KEEL_DATA_DIR` when that is set and not
empty, `%APPDATA%\Keel` otherwise. An agent sets `KEEL_DATA_DIR` to a temporary folder for every run
it starts, for example `KEEL_DATA_DIR="$(mktemp -d)" pnpm --dir apps/desktop tauri dev` in Git Bash.
The e2e script (`pnpm --dir apps/desktop run e2e`) sets its own, `target/e2e/data`
(`apps/desktop/wdio.conf.ts`).

The `keel` and `keel-mcp` binaries take their data directory the same way, so every run of them by
an agent, by hand or from a test, sets `KEEL_DATA_DIR` to a temporary folder as well (the tests of
`keel-cli` start it in one helper, `tests/common/mod.rs`, which also clears `KEEL_WORKSPACE` and
`KEEL_AGENT`; the tests of `keel-mcp` do the same in `tests/common/mod.rs`).

`scripts/gate.sh` runs its steps in order and stops at the first failure; the `linux` CI job runs
it. The `check` script is defined in `apps/desktop/package.json`. The convergence suite
(`crates/keel-core/tests/convergence.rs`) runs 128 cases in `cargo test --workspace`;
`KEEL_PROPTEST_CASES` sets another count, and failing cases are recorded in
`crates/keel-core/tests/convergence.proptest-regressions`, which is committed.

## Windows development

Keel is a Windows app and is developed natively on Windows 11 (not WSL).

- Toolchain: Rust stable (MSVC target) via rustup, Visual Studio Build Tools with the C++ workload,
  Node (via fnm) and pnpm, WebView2 (preinstalled on Windows 11). `jq`, `actionlint` and
  `shellcheck` for the agent workflow and CI checks.
- Shell scripts must run in **Git Bash on Windows** and in bash on the Linux CI runners. Use
  forward slashes, quote paths, avoid GNU-only flags where a portable form exists.
- Line endings are fixed by `.gitattributes` (LF for sources and scripts). Never commit CRLF churn.
- Symlinks are not available by default on Windows: never rely on them in the repo.
- Never put the repo or a workspace data folder in OneDrive.

## Risk paths

Changes here are verified by Opus, carry the `risk-path` label, need core-level tests and are never
bundled with other work:

- core domain (`crates/keel-domain`)
- storage: CRDT document and SQLite index (`crates/keel-store`, `crates/keel-index`)
- schema migrations
- convergence / merge logic and merge normalization
- the command layer (`crates/keel-core`)
- CLI and MCP write tools (`crates/keel-cli`, `crates/keel-mcp`)
- later: the sync protocol, crypto and permissions

UI components without data logic are verified by Sonnet.

## UI work

- Components come from the coss ui registry (`@coss/<name>` through the shadcn CLI, run as
  `pnpm --dir apps/desktop dlx shadcn@latest add @coss/<name>`; `apps/desktop/components.json` maps
  `@coss`) and are copied into `apps/desktop/src/components/ui/`.
- Before writing UI, read the installed coss skills: `.claude/skills/coss/` (primitives, composition
  and styling rules) and `.claude/skills/coss-particles/` (composed examples). The docs map for
  agents is <https://coss.com/ui/llms.txt>. Their rules (Base UI `render` instead of Radix
  `asChild`, Drawer instead of Sheet for new edge panels) apply. The skills are pinned in
  `skills-lock.json`; how they were installed is in `docs/spikes/coss-setup.md`.
- Theme tokens are CSS variables in the coss naming scheme, with light and dark sets, in
  `apps/desktop/src/styles/globals.css`; dark mode is class-based (`.dark` on `<html>`, set by
  `ThemeProvider` in `apps/desktop/src/components/theme-provider.tsx`).
- Every UI change follows [`docs/design.md`](docs/design.md). A surface that cannot follow it says
  so in its item, and the guide is changed first, not worked around.
- Every view handles its loading, empty and error states.

## Commits and branches

The vendored rules in `.claude/rules/` apply (Conventional Commits, explicit staging, no
attribution lines, never push `main`). Work lands on `dev`; `main` moves only through the
promotion PR.

## Agent workflow

<!-- Read by the vendored skills (orchestrate, triage, pr-review, security-audit).
     Keep these headings exactly; a subsection a repo doesn't need can be removed,
     and orchestrate then omits it from dispatches. Machine-read settings live in
     .claude/workflow.json, not here. -->

### Project

Keel is a local-first project management desktop app for Windows (Board, List, Gantt and Calendar
views, custom fields, status workflows, saved views, search, history), used by one person in phase 1
and by teams after sync lands. It is a Tauri 2 app: a Rust core (Cargo workspace under `crates/`)
holds a CRDT document as the source of truth and a rebuildable SQLite index, and exposes the only
write path as typed commands; a React + TypeScript frontend (Vite, Tailwind v4, coss ui on Base UI)
under `apps/desktop/src/` calls those commands through generated bindings; a CLI and a stdio MCP
server give agents the same commands. Development is native on Windows; scripts run in Git Bash.

### Design docs

- `ARCHITECTURE.md`: layers, data flow, data model, sync readiness, agent access.
- `docs/adr/NNNN-*.md`: one decision each. `accepted` ADRs are binding; `proposed` ones name the
  spike that settles them. An accepted ADR wins over ARCHITECTURE.md on conflict; a newer ADR that
  supersedes an older one wins over it.
- `docs/open-questions.md`: open questions numbered `Q1…`, each with a recommended default that
  applies until the maintainer decides.
- `docs/roadmap.md`: milestones M0–M7.
- `docs/design.md`: the design guide for every UI surface (colour, type, size, marks, patterns).
- `docs/agent-access.md`: using Keel from Claude Code: install, register, tools, CLI, `query` and
  `exec`.
- `docs/spikes/<name>.md`: spike reports (measurements, commands, verdict).
- `CLAUDE.md` (this file): invariants that bind every change.

### Area → paths

| Label | Paths |
|-------|-------|
| `area:core` | `crates/keel-domain/`, `crates/keel-store/`, `crates/keel-index/`, `crates/keel-core/` |
| `area:app` | `apps/desktop/src-tauri/` |
| `area:ui` | `apps/desktop/src/`, `apps/desktop/index.html`, `apps/desktop/vite.config.ts` |
| `area:agent` | `crates/keel-cli/`, `crates/keel-mcp/` |
| `area:ci` | `.github/`, `scripts/` |
| `area:docs` | `docs/`, `ARCHITECTURE.md`, `README.md` |

Spike code lives in `spikes/<name>/` and its report in `docs/spikes/<name>.md`.

### Always-shared files

`CLAUDE.md`, `Cargo.toml`, `Cargo.lock`, `apps/desktop/package.json`,
`apps/desktop/pnpm-lock.yaml`, `apps/desktop/src-tauri/tauri.conf.json`,
`apps/desktop/src-tauri/capabilities/`, `apps/desktop/src/lib/bindings.gen.ts`,
`.github/workflows/ci.yml`, `scripts/gate.sh`, `.claude/workflow.json`, `docs/adr/README.md`,
`docs/open-questions.md`.

### Entry points

- Core API: `crates/keel-core/src/lib.rs` (commands and queries exported to every client).
- Desktop app: `apps/desktop/src-tauri/src/lib.rs` (Tauri builder, command registration, binding
  export) and `apps/desktop/src/main.tsx` plus the router's route files under
  `apps/desktop/src/routes/` (UI routes).
- CLI: `crates/keel-cli/src/main.rs` (`keel workspace|project|task|search|workflow|field|person|view|history|export|import|query|exec`).
- MCP server: `crates/keel-mcp/src/main.rs` (read tools: `read.rs`; write tools: `write.rs`; the
  server, its session and the order calls run in: `server.rs`).
- CI: `.github/workflows/ci.yml`; gate: `scripts/gate.sh`.

### Hazards

- Never read, write or delete the real Keel data folder (`%APPDATA%\Keel\`) or any workspace the
  maintainer uses. Tests and spikes use temporary directories only. The desktop app opens or
  creates a workspace under the data directory when it starts, so every run of it an agent starts
  has `KEEL_DATA_DIR` set to a temporary folder (see "Commands").
- Never read, print or use signing keys or updater keys (`TAURI_SIGNING_PRIVATE_KEY`, certificates),
  and never run a release, signing or publishing step.
- Never change global machine state: no global `git config`, no `gh auth switch`, no system PATH or
  registry edits, no installing or uninstalling software. Report a missing tool instead.
- Development is on Windows: scripts run in Git Bash, so avoid POSIX-only process tools (`ps -u`,
  `pkill`) in repo scripts and never assume symlinks or case-sensitive paths.

### Implementation rules

- Single write path: UI, CLI and MCP call `keel-core` commands; only `keel-store` and `keel-index`
  touch the CRDT document and SQLite. Adapter crates never depend on `keel-store` or `keel-index`.
- One command = one CRDT commit carrying author, client and command name; commands are
  deterministic given document state and input (inject clock and ID sources in tests).
- IDs are UUIDv7; ordering is fractional/movable; deletion is a tombstone; the schema version lives
  in the document; attachments are content-addressed; assignees are persons; the hierarchy is a
  movable tree.
- The SQLite index stores nothing that is not derivable from the document; an index schema change
  bumps the index version and rebuilds instead of migrating.
- Generated files (`apps/desktop/src/lib/bindings.gen.ts`, router trees) are regenerated, never
  edited; CI checks they are current.
- UI uses coss ui / Base UI primitives only; check the coss catalog first; no Radix.
- Every new dependency is justified in the PR, with license and maintenance status; no GPL/AGPL in
  the shipped app.
- Code adapted from Kaneo or elsewhere carries a provenance header (source repo, commit, path,
  license) and the license is listed in `THIRD_PARTY_NOTICES.md`.
- Every document schema change adds a migration and a test that migrates a fixture from the
  previous version.
- Scripts and commands must work in Git Bash on Windows and in bash on Linux CI.

### Risk review

For a risk-flagged change the verifier checks, and the change proves with tests:

1. **No data loss:** every acknowledged command is durable (flushed before success); a crash
   between document write and index update leaves a state the next open repairs; no code path
   deletes document data except explicit compaction.
2. **Single write path intact:** no new write path around `keel-core`; adapters do not reach
   storage crates.
3. **Convergence:** the change keeps the property tests green, and adds commands/cases to the
   generators when it adds a command or entity; merge normalization covers every new state a
   concurrent merge can produce.
4. **Authorship:** every new command records author and client; agent identities stay distinct
   from human ones.
5. **Migrations:** schema changes come with a forward migration, a fixture from the previous
   version, and the read-only behaviour for documents newer than the client.
6. **Index:** rebuild-from-scratch equals incremental update for the changed entities.
7. **Agent write tools:** inputs are validated by the same command validation as the UI; no tool
   accepts raw document or SQL access; destructive tools are soft deletes.

### Machine check

```bash
cargo --version; rustc --version; node --version; pnpm --version; jq --version; actionlint -version; shellcheck --version | head -2
```

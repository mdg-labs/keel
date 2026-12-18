# Roadmap

Keel is built in milestones. Phase 1 (M0–M5) delivers a complete, single-user, fully local
project management app. M6 and M7 add sync, first between one person's devices, then for teams.

Each milestone is a GitHub milestone with one epic issue; its work items are sub-issues of that
epic. Item drafts for M0 and M1 live in [`docs/issues/`](issues/). Later milestones are planned
when the previous one is close to done, so they can use what was learned.

| Milestone | Theme | Done when |
|-----------|-------|-----------|
| **M0** | Foundation | The repo builds and tests on Linux and Windows CI, the app shell starts with the coss UI theme, and every spike has an accepted ADR |
| **M1** | Core | The core can create, edit, move, delete and query workspaces, projects and tasks through commands, with history, a rebuildable index and passing convergence tests |
| **M2** | UI basics | One person can manage tasks day to day in the app with list, board, detail, filters, saved views, search and keyboard navigation |
| **M3** | Agent access | Claude Code can read, create and edit projects and tasks through the CLI and the MCP server, attributed to its own identity |
| **M4** | Calendar & Gantt | Tasks with dates show on a calendar and a Gantt chart with dependencies, editable by drag and drop |
| **M5** | Production readiness | A signed Windows installer with auto-update, backup/export and CSV import is released |
| **M6** | Personal sync | Two devices of the same person converge through a self-hosted relay server |
| **M7** | Multi-user | Several people share a workspace with membership, roles, invitations and revocation |

## M0 – Foundation

- Repository structure: Cargo workspace, Tauri app, frontend, docs.
- CI: Linux job (Rust fmt, Clippy, tests; frontend typecheck, lint, tests) and Windows job
  (build, E2E smoke test, installer artifact).
- Planning documents: README, ARCHITECTURE, CLAUDE.md, ADRs, this roadmap.
- Spikes, each ending in an ADR that moves from `proposed` to `accepted` (ADR-0009 is already
  accepted and gains its implementation notes):
  - CRDT library: Loro vs. Automerge, including performance at about 10,000 tasks ([ADR-0003](adr/0003-crdt-library.md)).
  - Gantt library: SVAR React Gantt vs. alternatives ([ADR-0010](adr/0010-gantt-library.md)).
  - Tauri + coss ui setup with design tokens and dark mode ([ADR-0009](adr/0009-ui-stack.md)).
  - Rust → TypeScript type generation for Tauri commands ([ADR-0008](adr/0008-rust-to-typescript-types.md)).
  - Process model for the CLI and MCP server ([ADR-0012](adr/0012-agent-access-process-model.md)).
- Agent workflow (`mdg-labs/skills`) vendored into `.claude/` so `/orchestrate` can run M1.

## M1 – Core

- Domain model: IDs, people and identities, workspace, project, item hierarchy (project > epic >
  task > subtask) as a movable tree, fractional ordering, soft deletion.
- Status workflows: statuses with categories, allowed transitions, per-project assignment.
- Custom field schema: field types, value validation, definition lifecycle.
- CRDT store: document layout, schema version in the document, persistence (update log and
  snapshots), explicit migrations.
- Command layer: the single write path, one CRDT commit per command, carrying the author.
- SQLite index: rebuild from the document, incremental updates, filter/sort/search queries.
- History: who changed what and when, derived from the CRDT change log.
- Merge normalization: defined behaviour for states only a merge can produce.
- Convergence property tests across replicas.
- Core reachable from the Tauri app through generated, typed commands.

## M2 – UI basics

List view, board view, task detail, custom field editor, status workflow editor, filters and saved
views, full-text search, command palette and keyboard navigation, light and dark theme. Screenshot
and component tests with mocked commands; E2E tests for the main flows.

Core work that M2 owns (risk path): saved views as document entities with their commands, and undo
as inverse commands (Q8). UI that M1 items left to M2: the workspace switcher, the notice for a
read-only (newer-schema) workspace, the warning when the data folder is in a synced folder (Q22),
and the markers and offered fixes for misplaced items, duplicate names and incomplete items.

## M3 – Agent access

`keel` CLI and `keel-mcp` stdio MCP server on the shared core, following the process model chosen
in ADR-0012. Agent identities (for example "Claude via MCP") are created on first use and appear
in history. Read tools, write tools and their tests (write tools are a risk path). The running app
picks up changes another local process wrote, the way ADR-0012 decides.

## M4 – Calendar & Gantt

Calendar view (month/week) and Gantt view with the library chosen in ADR-0010: start/due dates,
dependencies (finish-to-start first), drag to reschedule and resize, dark mode.

Done: tasks with dates show on a calendar and a Gantt chart with dependencies, editable by drag and
drop. The calendar is Keel's own month and week grid; the Gantt chart is DHTMLX Gantt Community in a
chunk of its own; dependencies are core commands (`AddDependency`, `RemoveDependency`), edited in
the detail panel, on the Gantt chart and from the CLI and the MCP server. One follow-up stays open:
the warning that [docs/design.md](design.md) 6.11 and 6.12 describe on the calendar chip and the
Gantt row of an item that starts before the item it depends on is due (#242).

## M5 – Production readiness

Backup and restore of a workspace, export (JSON, CSV), import (CSV, possibly Jira), attachments
(content-addressed blob store and commands, included in backups; Q24), signed Windows installer
that ships `keel` and `keel-mcp` next to the app (until then they are installed from the
repository, [docs/agent-access.md](agent-access.md)), auto-update, crash-safe upgrades of the
document schema, release process.

## M6 – Personal sync

Self-hostable relay server (Docker image) that stores and forwards CRDT updates as opaque blobs;
device pairing; optional end-to-end encryption; the app keeps working fully offline.

## M7 – Multi-user

Membership and roles per workspace, invitations, revocation (including key rotation when end-to-end
encryption is on), permission checks on the client and signature/membership checks on the relay.

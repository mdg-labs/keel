<img alt="Keel logo" height="64" src="assets/keel-logo-transparent.svg">

# Keel

A local-first project management app for Windows. Board, list, Gantt and calendar views, custom
fields, status workflows, saved views, search, keyboard-driven use and full history, all stored on
your machine, with no account and no server. Claude and Claude Code can work with your projects
through a CLI and an MCP server.

## Status

**M4 – Calendar & Gantt**, on top of M3 (agent access), M2 (UI basics) and M1 (core). The Rust
core holds a CRDT document per workspace with a rebuildable SQLite index, commands and queries,
history and merge normalization. The Tauri desktop app has the list, board, calendar and Gantt
views of a project (items with dates are rescheduled and resized by drag and drop on the calendar
and the Gantt chart), item details with the dependencies between items (finish to start, drawn as
links on the Gantt chart), filters, saved views, search, a command palette and keyboard shortcuts,
undo, trash, an activity page, and settings for workflows, custom fields and people. The `keel`
CLI and the `keel-mcp` stdio MCP server read projects and tasks, search, workflows, fields, people,
views and history, and create and change projects, tasks and their dependencies, under an agent
identity of their own; `keel query` and `keel exec` reach every other core query and command. The
running app shows what they write within a moment. Install and register them with
[docs/agent-access.md](docs/agent-access.md).

Not built yet: the installer, backup and import (M5) and sync (M6, M7). Until M5 you build Keel
from the repository. See the [roadmap](docs/roadmap.md).

## Vision

- **Phase 1 (M0–M5):** a solid project management tool for one person, 100 % local.
- **Agent access (M3):** a `keel` CLI and a `keel-mcp` server, so agents can read, create and edit
  projects and tasks under their own identity
  ([guide](docs/agent-access.md)).
- **Later (M6–M7):** sync between your own devices, then teams, through a self-hostable relay that
  only stores and forwards updates, optionally end-to-end encrypted. The data layer is built for this from day one.

## Stack

| Layer | Choice |
|---|---|
| App shell | Tauri 2 (WebView2 on Windows) |
| Core | Rust crates: domain, CRDT store, SQLite index, command layer |
| Source of truth | CRDT document per workspace (Loro 1.20.0, [ADR-0003](docs/adr/0003-crdt-library.md)) |
| Query index | SQLite with FTS5, rebuildable from the document |
| Frontend | React + TypeScript, Vite, Tailwind CSS v4, coss ui on Base UI |
| Agent access | CLI and stdio MCP server on the same core |

## Documents

- [ARCHITECTURE.md](ARCHITECTURE.md): layers, data flow, data model, sync readiness, agent access
- [docs/adr/](docs/adr/README.md): architecture decision records
- [docs/agent-access.md](docs/agent-access.md): using Keel from Claude Code (install, register, tools, CLI)
- [docs/roadmap.md](docs/roadmap.md): milestones M0–M7
- [docs/open-questions.md](docs/open-questions.md): open questions with recommended defaults
- [docs/issues/](docs/issues/): M0 and M1 work items
- [CLAUDE.md](CLAUDE.md): invariants and conventions for agents and contributors

## License

[MIT](LICENSE). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Development

Developed natively on Windows 11. Prerequisites: rustup with the Rust version that
`rust-toolchain.toml` pins (MSVC), Visual Studio Build Tools with the C++ workload, Node (via fnm)
and pnpm, WebView2 (preinstalled on Windows 11). The full setup (install commands, Git Bash
configuration, running the app, the gate and the tests) is in
[docs/development.md](docs/development.md); the rules that bind every change are in
[CLAUDE.md](CLAUDE.md).

The installer ships the license texts of the Rust standard library, the linked Rust crates and the
bundled npm packages (`THIRD_PARTY_LICENSES_RUST.txt`, `THIRD_PARTY_LICENSES_NPM.txt`).
`bash scripts/check-notices.sh` generates them with Cargo, Node and pnpm, so they need no tool of
their own; after a dependency change, run it and commit the result. The gate fails while they are
stale.

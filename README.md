<img alt="Keel logo" height="64" src="assets/keel-logo-transparent.svg">

# Keel

A local-first project management app for Windows. Board, list, Gantt and calendar views, custom
fields, status workflows, saved views, search, keyboard-driven use and full history, all stored on
your machine, with no account and no server. Claude and Claude Code can work with your projects
through a CLI and an MCP server.

## Status

**M0 – Foundation.** The repository holds the Cargo workspace with placeholder core crates, the
Tauri desktop app showing a themed sample screen, CI on Linux and Windows, and the M0 spikes with
their reports in [docs/spikes/](docs/spikes/) and their decisions in accepted ADRs. There are no
product features yet: no data model, storage, views, CLI or MCP server. See the
[roadmap](docs/roadmap.md).

## Vision

- **Phase 1 (M0–M5):** a solid project management tool for one person, 100 % local.
- **Agent access (M3):** a `keel` CLI and a `keel-mcp` server, so agents can read, create and edit
  projects and tasks under their own identity.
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
- [docs/roadmap.md](docs/roadmap.md): milestones M0–M7
- [docs/open-questions.md](docs/open-questions.md): open questions with recommended defaults
- [docs/issues/](docs/issues/): M0 and M1 work items
- [CLAUDE.md](CLAUDE.md): invariants and conventions for agents and contributors

## License

[MIT](LICENSE). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Development

Developed natively on Windows 11. Prerequisites: Rust stable (MSVC) via rustup, Visual Studio
Build Tools with the C++ workload, Node (via fnm) and pnpm, WebView2 (preinstalled on
Windows 11). The full setup (install commands, Git Bash configuration, running the app, the gate
and the tests) is in [docs/development.md](docs/development.md); the rules that bind every change
are in [CLAUDE.md](CLAUDE.md).

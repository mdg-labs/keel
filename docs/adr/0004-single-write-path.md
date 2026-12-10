# ADR-0004: Every change goes through the core command layer

- Status: accepted
- Date: 2026-12-09

## Context

Keel has three clients: the desktop UI (through Tauri commands), the `keel` CLI and the `keel-mcp`
MCP server ([ADR-0012](0012-agent-access-process-model.md)). If each wrote to storage its own way,
validation, authorship, history and index updates would drift apart, and agents could create states
the UI never could.

## Decision

1. The crate `keel-core` exposes **commands** (writes) and **queries** (reads). They are the only
   public way to change or read workspace data.
2. Every command:
   - is a typed value (a Rust enum variant with a serializable payload), so the UI, CLI and MCP
     server can build the same commands;
   - runs with an **author context**: the person (human or agent identity) and the client it came
     through (`app`, `cli`, `mcp`) ([ADR-0005](0005-sync-ready-data-model.md));
   - validates against the current document state and domain rules, and fails without side effects
     if they do not hold;
   - becomes **exactly one CRDT commit** carrying the author, client, command name and timestamp as
     commit metadata;
   - then updates the SQLite index and emits a change event for subscribers (the UI).
3. The Tauri shell, the CLI and the MCP server are thin adapters: they parse input, build a command
   or query, call the core, and format the result. They contain no business rules.
4. Nothing outside `keel-store` and `keel-index` touches the CRDT document or the SQLite database.
   The UI never touches storage directly. This is enforced by crate boundaries: the adapter crates
   depend on `keel-core` only, not on `keel-store` or `keel-index`.
5. Imports and merge normalization also run as commands, with a system identity as the author.
   Document schema migrations run inside `keel-store` when a workspace is opened, before any
   command can run, as one commit each with the system identity and the same commit metadata as a
   command. All of them appear in history like any other change.

## Consequences

- One place to test write behaviour: core-level tests cover the UI, CLI and MCP paths at once.
- A feature exists for agents once it exists as a command; the CLI and MCP server only need
  mappings.
- Bulk operations (multi-select edits, imports) need batch commands that still produce one commit,
  so that undo and history stay meaningful.
- The command catalog is an API and needs versioning discipline once the CLI and MCP server ship.

## Alternatives considered

- **UI writes through its own frontend store, synced to the core:** faster to prototype, but it
  creates a second write path and a second source of truth.
- **CLI and MCP server write to SQLite directly:** breaks [ADR-0002](0002-local-first-crdt-source-of-truth.md);
  the index is not a source of truth.

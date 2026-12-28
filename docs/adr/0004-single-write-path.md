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
5. Merge normalization runs as commits of a system identity, made by `keel-core` with the same
   commit metadata as a command. Changes of other replicas that `keel-core` takes in (a blob
   handed to `Core::import_updates`, the logs of other processes loaded at open, what a compaction
   takes in) are not commands: they keep the authors, clients and command metadata their writers
   recorded, and normalization runs after them.
   Document schema migrations run inside `keel-store` when a workspace is opened, before any
   command can run, as one commit each with the system identity and the same commit metadata as a
   command. All of them appear in history: the imported changes under their original authors, the
   repairs and migrations under the system identity. An open of an older document that an older
   build has open for writing runs no migration and is read-only (ADR-0014, point 7).

## Consequences

- One place to test write behaviour: core-level tests cover the UI, CLI and MCP paths at once.
- A feature exists for agents once it exists as a command; the CLI and MCP server only need
  mappings.
- Bulk operations (multi-select edits) need batch commands (`Command::Batch`) that still produce
  one commit, so that undo and history stay meaningful.
- The command catalog is an API and needs versioning discipline once the CLI and MCP server ship.

## Implementation notes

- **2026-12-11:** rule 5 and the consequence on bulk operations are worded for the single write
  path as `keel-core` implements it. `Core::import_updates` is the entry point for a blob another
  replica exported, and it is not a command. Nothing outside tests calls it yet: the relay will.
  The changes of other local processes reach a process through the store, when it opens the
  workspace (every peer's log is loaded), when a compaction takes in what other processes wrote
  and, while the workspace is open, when its caller asks `Core::take_in_local_changes` to look
  (see the note of 2026-12-16 below); they keep their original authors, and
  `keel-core` normalizes the document after them as after an import. For a blob, the store checks
  it before the document changes (an update, not another workspace's creation, no schema
  version above what this client understands, and one that applies whole), appends it as it arrived
  to this peer's log and flushes it, and `keel-core` then normalizes the document. The imported
  changes appear in history under their original authors, as ADR-0005 rule 2 asks of every change,
  where a system author would credit someone else's changes to the system; the repairs
  normalization makes after an import, at open, after a compaction that took in changes and after a
  call of `Core::take_in_local_changes` that did are
  system-authored commits named `normalize_keys` or `normalize_ranks`, which `Core::execute` cannot
  be asked for. The rule's purpose (nothing writes around `keel-core`, every change has an author
  and appears in history) holds, so this is a refinement and not a new decision. Whether an import
  should also be a command, and signed authorship for imported changes, are decisions not made
  here.
- **2026-12-16:** [ADR-0012](0012-agent-access-process-model.md) names `Core::import_updates` as the entry point
  for a running process to pick up other processes' logs. It is `Core::take_in_local_changes`, an
  entry point next to it (#209), and rule 5 holds for it as for the others: it is not a command, the
  changes keep the authors, clients and command metadata their writers recorded, normalization runs
  after them as commits of the system identity, and nothing writes around `keel-core`. It is not
  `import_updates` because that appends the blob it is given to this process's own log, which is
  right for a blob that is in no log on this machine and wrong for a record that is in another
  process's log already: every running process would store every record of every other one. The
  store imports such a record straight from the log it is in, and marks the document as logged up to
  what it then holds, so that this process's next commit exports its own changes only. The reasons
  and the rules of the scan are in the ADR-0012 note and the `keel-store` persistence docs.

## Alternatives considered

- **UI writes through its own frontend store, synced to the core:** faster to prototype, but it
  creates a second write path and a second source of truth.
- **CLI and MCP server write to SQLite directly:** breaks [ADR-0002](0002-local-first-crdt-source-of-truth.md);
  the index is not a source of truth.

# ADR-0012: Agent access: CLI and stdio MCP server, process model

- Status: proposed (CLI + MCP on the shared core is accepted; the process model is decided by the spike)
- Date: 2026-12-09
- Settled by: M0 spike "Decide the process model for the CLI and MCP server" (`docs/issues/M0/10-spike-agent-process-model.md`)

## Context

Claude and Claude Code must read, create and edit projects and tasks. Keel ships:

- **`keel`**, a CLI (crate `keel-cli`), for scripts and for Claude Code's shell;
- **`keel-mcp`**, a stdio MCP server (crate `keel-mcp`, using the official Rust SDK `rmcp` 3.x with
  the `server` and `transport-io` features; MCP spec 2026-07-28).

Both live in this repo and use `keel-core` commands and queries ([ADR-0004](0004-single-write-path.md)),
with agent identities as authors ([ADR-0005](0005-sync-ready-data-model.md)).

The open question: does the MCP server (and the CLI) talk to the **running app**, or is it a
**peer of its own** that merges through the CRDT?

## Options

### A. Client of the running app (local IPC)

The app process owns the workspace (single writer). The CLI and MCP server send commands to it over
a local channel: a Windows named pipe (`tokio::net::windows::named_pipe` or `interprocess` 2.4.x),
or localhost HTTP with a per-user token file. When the app is not running, the CLI/MCP either
start a headless core themselves (taking an exclusive workspace lock) or fail with a clear message.

- **Pros:** one process writes; no concurrent-writer edge cases on one machine; the UI updates
  immediately; the SQLite index has one writer; a simple mental model.
- **Cons:** two code paths (app running / not running) unless the app must always run; the pipe is
  an API surface that needs authentication (other local users, other processes); a headless
  fallback still needs locking and handover when the app starts later.

### B. Independent peer (CRDT merge)

The CLI and MCP server open the workspace themselves with their own CRDT peer ID, write their own
per-peer update log ([ADR-0014](0014-persistence-on-disk.md)), and every process imports the other
peers' logs (file watching or polling). Each process keeps its own index or shares the SQLite index
with WAL and a single "index owner".

- **Pros:** works the same whether or not the app runs; exercises the multi-peer merge path that
  sync needs later, on one machine and from day one; no IPC surface to secure.
- **Cons:** concurrent writers on one machine (file watching latency, partial-file reads, Windows
  file locking semantics); index ownership/rebuild coordination; each process loads the whole
  document (memory and startup time per CLI call); domain-invariant conflicts become visible
  locally and must be handled by merge normalization.

### C. Hybrid

Prefer A when the app runs (fast, single writer); fall back to B (own peer, own log) when it does
not, and let the app merge the log on next start.

## Decision (proposed)

Lean towards **B (independent peer)**, as long as it meets the cold-start targets: it is one code
path whether or not the app runs, it has no IPC surface to secure, and it uses the multi-peer merge
that sync needs anyway and the convergence tests already cover. **C (hybrid)** is the fallback when
B misses the targets: IPC to the app while it runs, an independent peer otherwise. The spike
prototypes the pipe round trip and a second-process peer writing while the app runs, and measures
CLI cold-start time against a 10,000-task workspace (target: a read command under 1 s, a write
command under 1.5 s on the maintainer's machine).

## Consequences

- Peer IDs are allocated per process and never shared concurrently (a lock file per peer ID, or a
  fresh peer ID per process with a mapping to the same person).
- The local IPC channel, if used, is restricted to the current user (named-pipe ACL or token file
  readable only by the user).
- MCP tool definitions map 1:1 to core commands and queries; write tools are a risk path.

## References

- rmcp: <https://github.com/modelcontextprotocol/rust-sdk>, <https://crates.io/crates/rmcp>
- MCP specification: <https://modelcontextprotocol.io/specification/>
- tokio named pipes: <https://docs.rs/tokio/latest/tokio/net/windows/named_pipe/index.html>
- interprocess: <https://crates.io/crates/interprocess>
- tauri-plugin-single-instance: <https://v2.tauri.app/plugin/single-instance/>

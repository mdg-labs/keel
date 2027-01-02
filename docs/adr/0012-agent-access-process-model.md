# ADR-0012: Agent access: CLI and stdio MCP server, process model

- Status: accepted
- Date: 2026-12-09
- Settled by: M0 spike "Decide the process model for the CLI and MCP server"
  ([report](../spikes/agent-process-model.md), code in `spikes/agent-process/`)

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

## Decision

**B, independent peer.** The app, the CLI and the MCP server each open the workspace folder
themselves as their own CRDT peer, write their own per-peer update log
([ADR-0014](0014-persistence-on-disk.md)) and import the other peers' logs. There is no IPC channel
between them.

The spike measured B against the 10,000-item workspace on the maintainer's machine, in fresh
processes, two runs of 30 each: cold start to first read p50 110 to 222 ms, max 292.7 ms (target
1 s); cold start to a flushed write p50 143 to 223 ms, max 448.3 ms (target 1.5 s); with 10,000 more
logged updates, max 247.8 ms and 285.6 ms. The three failure scenarios pass as tests: a second
process with a held peer id refuses to write, a concurrent edit of one field converges after the
host imports the peer's log, and a half-written log record is not imported until it is complete.
That meets this ADR's rule for B, so C (hybrid) is not needed. A was faster per command (a client
process over a named pipe took 7 to 17 ms) but brings an IPC surface to secure and a second code path
for "app not running"; both A and B are far inside the targets.

- **Peer id allocation:** a peer id slot belongs to one person and one client kind (`app`, `cli`,
  `mcp`) for its whole life, and one running process holds it at a time. Each slot is a peer
  directory that records its owner (client kind and person, the person being the author of every
  command the process commits) and has an OS file lock held for the process's lifetime. A process
  takes the first free slot whose client kind and person are its own, and creates a new one with a
  random 64-bit peer id when none is free; it never takes another person's slot or a slot of
  another client kind. So the document's `peers` map (ARCHITECTURE.md §4, written at a peer's first
  commit by #27) keeps one person per peer id, as ADR-0005 requires, and an agent's changes are
  never attributed to a human through it. Before its first write a process imports its own log, so
  its op counters continue after everything it wrote before. A process that cannot take a lock, or
  gets an error taking it, does not write as that peer.
- **Picking up other processes' writes:** the running app polls the other peers' logs (100 ms gave
  a median pickup of 61 to 88 ms at 0.1 ms per idle scan); every process reads all logs when it
  opens the workspace. The M3 epic (#4) makes the running app do this, through an entry point of
  the command layer next to `Core::import_updates` (#27): `Core::take_in_local_changes` (see the
  note of 2026-12-16 on why it is not `import_updates`).
- **IPC security measure:** none needed, because there is no IPC channel. If one is added later, it
  starts from what the spike prototyped and tested for a named pipe (a protected DACL granting the
  current user only, `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, a token in the
  first frame) and closes the gaps the report lists (other logon sessions of the same user, the
  client checking the server's owner, the `unsafe` Windows calls).

## Consequences

- Each CLI or MCP call loads the snapshot and the logs (32 to 56 ms to decode the 18.8 MB snapshot,
  54 to 122 ms to import 11,180 log records) and takes the item lookup from the index.
- Concurrent writers on one machine are normal: domain-invariant conflicts become visible locally and
  are handled by merge normalization (#35); the multi-peer merge path that sync needs is exercised
  from the start.
- Every open process holds the workspace lock shared, except one that stands aside because it cannot
  write the document for its schema version (held back by an older writer, or read-only on a newer
  document): it holds no share of `workspace.lock` between calls, holds `held-back.lock` and writes
  nothing. So a compactor that holds the workspace lock exclusively knows that no other local
  process that could write has the workspace open
  ([ADR-0014](0014-persistence-on-disk.md), point 7).
- Peer ids are never shared by two running processes, and never by two persons (ADR-0005). A
  workspace accumulates one peer id per person, per client kind and per process of that pair that
  ran at the same time; the count grows with how many processes of one pair overlapped, not with
  the number of calls.
- MCP tool definitions map 1:1 to core commands and queries; write tools are a risk path.

## Note (2026-12-16): the local processes share one index file

The context left open whether each process keeps its own index or they share one. They share one:
every process of a workspace that has the same index schema uses one file, `index-v<N>.sqlite`
(ADR-0014), and the document version the file records, written in the same SQLite transaction as
the rows it describes, decides who may use or write it. A process uses the file only when it records the version of its own document; it brings the file forward from
the version it records when that is an earlier version of its document (the history records of the
commits since name the entities to write again); a file another process already brought to its
version is used as it is, also when it holds a handle on the file from before; and it does not
write to a file that records a version its document has not reached, answering from its document
instead until it has taken in the changes. When neither document holds what the other has, or the
catch-up cannot be done safely, the file is rebuilt in full from the process's own document. The
rule holds when the write happens and not only when it was decided: every write, a catch-up and a
rebuild alike, checks inside its own SQLite transaction that the file still records what the
decision was made on, and a file that moved is read again and decided on again (at most four times
for one sync, then it stays unwritten and the document answers).
ARCHITECTURE.md sections 3.1 and 3.3 and the module docs of `crates/keel-core/src/pipeline.rs` have
the details (#54).

## Note (2026-12-16): picking up other processes' writes is an entry point next to `import_updates`

The decision above names `Core::import_updates` as the entry point for picking up the other
processes' logs. It is built as `Core::take_in_local_changes`, next to it (#209). `import_updates`
takes a blob that is in no log on this machine, so it appends the blob to this process's own log;
a record of another local process is in that process's log already, and sending it through
`import_updates` would store every record a second time, in the log of every running process. The
two share everything after the document changed (normalization, one index update, one change event
without a command ID, one event per repair). The caller decides when to look, so `keel-core` starts
no thread; the app polls and the MCP server looks before each tool call (#215, #213).

What the scan does follows the spike's rules and the persistence rules of ADR-0014. The store keeps
an offset per log segment, opens only the segments whose length changed (and the ones that end in a
record that does not check out, below), imports complete records whose checksum matches and never
skips one. A file that ends inside a record, or a record that does not check out and reaches exactly
to the end of the file (a file whose size grew before its data landed, which the spike's
"zero-filled" case shows), is an append in flight: nothing is imported and nothing is reported. A
file that ends inside a record is read again when it has grown (a search for a complete record
inside it that runs out of its budget, as one over a large append does, shows no damage), and is not
opened while its length is what it was. A record that is all there but does not check out is read
again at every call, whatever the length, until it is whole or bytes follow it. Damage, with bytes
after the record that does not check out, is reported once and stops the reading of that segment
only (ADR-0014: a log is never cut and never read past a bad record). Segments imported from are
flushed before the process's next append. A process that went read-only holds no slot, so it reads
the segments of its own peer too: a newer build of the same person and client may take that slot and
write there. A call that finds nothing new sends no event and writes nothing. The idle call lists
the peer directories and the segments and compares lengths: about 0.3 ms on the development machine
(Windows 11) with five peer directories, against the 0.1 ms the spike's scan took
(`the_cost_of_an_idle_call` in `crates/keel-core/tests/local_changes.rs`, an ignored test), which at
100 ms of polling is 0.3% of one core.

## Note (2027-01-02): saving a document that only `keel-mcp` holds

A running core keeps its document, read-only, when the workspace folder no longer gives it back
([ADR-0014](0014-persistence-on-disk.md), point 7), and the way back is a backup of that core.
`keel workspace backup` is another process, which has only what the folder gives, and there is no
channel between the two. So the server offers it itself, as the tool `back_up_workspace` (#321).

- **One core call.** The tool runs `Core::backup`. It is no command of the core and writes nothing
  in the workspace, so it works on a read-only one.
- **No argument.** The server names the file, `backups/<workspace id>/mcp-<milliseconds>.keelbackup`
  in the data folder, where the core puts its backups before a migration, and no file is replaced.
  A client may let a server's tools run without asking each time, and a destination argument would
  let a tool call create a file anywhere the user can write.
- **It runs even when the look for other processes' changes fails,** which every other tool does
  not: the core keeps the document in the very look that finds the loss, and the backup reads the
  folder itself.
- **The notice.** Every answer on a workspace with a damaged-snapshot notice carries the core's
  message and a sentence of the server: a workspace kept in memory only is saved with
  `back_up_workspace` before `keel-mcp` ends, and restored with
  `keel workspace restore <path> --set-aside-existing`.
- **Not chosen:** a backup the server takes by itself, when it finds the loss (a write no call
  asked for, of the size of the workspace with its attachments) or when it ends (Claude Code ends
  the process shortly after closing its input); a channel for `keel` to ask the server (the
  decision above has none).
- **Limits.** Nothing is saved until the tool is called. It needs the folder's `workspace.json`,
  and it does not back up a workspace opened past a damaged snapshot (ADR-0014, point 10).

The tests are in `crates/keel-mcp/tests/backup.rs`.

## References

- rmcp: <https://github.com/modelcontextprotocol/rust-sdk>, <https://crates.io/crates/rmcp>
- MCP specification: <https://modelcontextprotocol.io/specification/>
- tokio named pipes: <https://docs.rs/tokio/latest/tokio/net/windows/named_pipe/index.html>
- interprocess: <https://crates.io/crates/interprocess>
- tauri-plugin-single-instance: <https://v2.tauri.app/plugin/single-instance/>

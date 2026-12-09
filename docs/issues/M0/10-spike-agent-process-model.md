---
id: M0-10
title: Decide the process model for the CLI and MCP server
type: spike
areas: [agent, core]
risk: true
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-07]
---

## Original report

From the kickoff brief, fixed decision 10:

> **Agent access:** A CLI and a stdio MCP server in the same repo, both on the same core. Open
> question for an ADR: does the MCP server talk to the running app (local API, named pipe), or is it
> a peer of its own that merges via the CRDT? Lay out both options with pros and cons.

From ADR-0012:

> Lean towards **B (independent peer)**, as long as it meets the cold-start targets (…). **C
> (hybrid)** is the fallback when B misses the targets (…). The spike prototypes the pipe round trip
> and a second-process peer writing while the app runs, and measures CLI cold-start time against a
> 10,000-task workspace (target: a read command under 1 s, a write command under 1.5 s on the
> maintainer's machine).

## Summary

Prototypes both process models on Windows with the CRDT library chosen in M0-07: a named-pipe
client of a running "app" process, and an independent peer writing its own update log while the
app runs. Measures cold start and merge behaviour, and settles ADR-0012 and the per-peer log layout
of ADR-0014.

## Design references

ADR-0012 (options A, B, C; consequences); ADR-0014 (per-peer update logs, proposed); ADR-0005
(peer IDs never shared by two processes); ADR-0003 (chosen library, from M0-07);
ARCHITECTURE.md §3.3 and §6.

## Current state

Nothing yet. ADR-0012 and ADR-0014 are `proposed`. The CRDT fixture generator comes from
`spikes/crdt/` (M0-07).

## Upstream / reference context

- Named pipes: `tokio::net::windows::named_pipe` (tokio 1.54.x) or `interprocess` 2.4.x; pipe ACL
  options are unverified and must be checked.
- `tauri-plugin-single-instance` 2.5.x forwards argv/cwd to a running app (open/focus only, not
  request/response).
- rmcp 3.12.x: stdio server via `server` + `transport-io` features.

## Acceptance criteria

- [ ] `spikes/agent-process/` (standalone Cargo project) contains: a "host" process that owns a
      10,000-task workspace (fixture from `spikes/crdt/`), a named-pipe server accepting
      length-prefixed JSON commands, and a "client" binary that sends a read and a write over the
      pipe; plus a "peer" binary that opens the workspace folder with its own peer ID, writes to
      its own update log, and exits.
- [ ] Measured on Windows, release build, raw output recorded: pipe round trip p50/p95 for a read
      and a write; peer-mode cold start to first read and to a committed write against the
      10,000-task workspace; time for the host to pick up a peer's log (file watcher or polling).
      Targets from ADR-0012: read < 1 s, write < 1.5 s cold.
- [ ] Failure scenarios reproduced as tests in `spikes/agent-process/`: (1) two processes started
      with the same peer ID — the second refuses to write (lock), so no `ConcurrentOpsWithSamePeerID`
      corruption is possible; (2) host and peer edit the same task field concurrently — after the
      host imports the peer log both converge to the same value; (3) the host reads a peer log file
      while it is being appended — a partially written update is not imported and is picked up
      complete on the next scan.
- [ ] Pipe security checked and recorded: the pipe is created so only the current user can connect
      (`reject_remote_clients`, ACL or token handshake), with a test that a connection without the
      token is refused.
- [ ] `docs/spikes/agent-process-model.md` lays out A, B and C with the measured numbers and a
      verdict (B when peer mode meets both cold-start targets and the three failure scenarios pass;
      otherwise C), and says which item makes the running app pick up another process's log; ADR-0012 becomes `accepted` naming the model, peer ID allocation and the IPC
      security measure (or stays `proposed` with "no verdict, missing X"); ADR-0014 is confirmed or
      adjusted (per-peer log layout, locking); Q2 records the answer.

## Out of scope

- The real `keel-cli` and `keel-mcp` crates and their commands (M3).
- Production persistence code (M1-06) and merge normalization (M1-16).

## Scope hint

`spikes/agent-process/`, `docs/spikes/agent-process-model.md`,
`docs/adr/0012-agent-access-process-model.md`, `docs/adr/0014-persistence-on-disk.md`,
`docs/open-questions.md` · ~1,000 changed lines (spike code and report) · Expected files: 13
reviewable (`spikes/agent-process/Cargo.toml`, `spikes/agent-process/src/*` (~7), report, two ADRs,
open questions)

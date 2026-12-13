# Spike: process model for the CLI and MCP server

- ADR: [ADR-0012](../adr/0012-agent-access-process-model.md) (settled by this spike),
  [ADR-0014](../adr/0014-persistence-on-disk.md) (per-peer log layout and locking adjusted, history
  compaction narrowed), Q2 in [open questions](../open-questions.md)
- Code: `spikes/agent-process/` (standalone Cargo project, not a workspace member; Windows only)
- Date: 2026-12-09

## Verdict

**B, independent peer.** Every CLI or MCP process opens the workspace folder itself as its own Loro
peer and writes its own update log; the running app picks other peers' logs up by polling. Peer
mode meets both cold-start targets of ADR-0012 on the 10,000-item workspace with a margin of more
than 3x, and the three failure scenarios pass as tests:

| Criterion (ADR-0012, item) | Target | Measured (2 runs, 30 processes per row and run) | Result |
|---|---|---|---|
| Peer-mode cold start to first read | < 1 s | p50 110 to 222 ms, max 292.7 ms; with 10,000 more logged updates max 247.8 ms | Pass |
| Peer-mode cold start to a committed (flushed) write | < 1.5 s | p50 143 to 223 ms, max 448.3 ms; with 10,000 more logged updates max 285.6 ms | Pass |
| (1) Two processes with the same peer id | second refuses | exit code 3, nothing appended (`second_process_with_the_same_peer_id_refuses_to_write`) | Pass |
| (2) Host and peer set one field concurrently | converge | host and a fresh load read the same winner, both orders (`concurrent_edits_converge_when_*`) | Pass |
| (3) Host scans a half-written record | not imported, then imported complete | five split points (`a_half_written_record_is_imported_only_when_complete`) | Pass |
| Pipe restricted to the current user, token required | refused without token | DACL read back, token test (`tests/pipe_security.rs`) | Pass |

ADR-0012's rule was "B when peer mode meets both cold-start targets and the three failure scenarios
pass; otherwise C". Both conditions hold, so C is not needed. Option A is faster per command (a
client process reading over the pipe took 7.1 to 16.1 ms, a peer process 89.3 to 292.7 ms), but
both are far inside the targets, and A brings an IPC surface and a second code path for "app not
running" that B does not have.

**Which item makes the running app pick up another process's log:** the M3 epic, #4 ("The running app
picks up changes another local process wrote, the way ADR-0012 decides"), through the
`Core::import_updates` entry point of the command-layer item #27. #4 has no sub-item for it yet; it
is filed when M3 is planned. Until then #25 loads every peer's log when a workspace is opened, so
another process's writes appear in the app at its next start.

## The three options, with the measurements

### A. Client of the running app over a named pipe

Prototype: `host` loads the workspace as its own peer and serves `\\.\pipe\<name>` with
length-prefixed JSON frames (`len u32 LE | JSON`, `src/pipe.rs`); `client` connects, presents the
token and sends `read` / `write` requests. A write on the host takes the same path as a peer write:
commit, export the update, append it to the host's own log, flush, then answer.

- Round trip on one open connection, 1,000 requests each: read p50 0.035 / 0.046 ms, p95 0.055 /
  0.078 ms; write (including the host's flush) p50 1.975 / 3.525 ms, p95 3.583 / 3.729 ms (run 2 /
  run 1). The read maximum (77 and 94 ms, one request in 1,000 per run) was not investigated.
- A new client process per command (what a CLI call would be under A): read 7.1 to 16.1 ms, write
  9.3 to 17.1 ms from spawn to exit.
- Security as prototyped and tested: see "Pipe security".
- Not prototyped: what the CLI does when the app is not running. Under A it either starts a headless
  core, which then needs the same locking and log handling as B, or fails.

### B. Independent peer

Prototype: `peer` takes the workspace lock shared, takes its peer id's lock, loads the snapshot,
imports every peer's log (its own included), reads and/or writes, appends its update to its own log,
flushes and exits (`src/workspace.rs`, `src/log.rs`). `host` polls the other peers' logs every
`--poll-ms` and imports new complete records.

- Cold start to first read, host not running: p50 109.8 / 138.0 ms, max 206.4 / 155.4 ms (run 1 /
  run 2). Host running: p50 221.5 / 136.3 ms, max 292.7 / 149.6 ms.
- Cold start to a flushed write, host not running: p50 143.4 / 146.8 ms, max 253.9 / 160.0 ms. Host
  running: p50 222.8 / 142.9 ms, max 448.3 / 166.5 ms.
- With 10,000 more single-field updates in one peer's log (11,180 log records loaded per start):
  read p50 182.3 / 233.2 ms, max 220.5 / 247.8 ms; write p50 195.7 / 262.2 ms, max 223.8 / 285.6 ms.
  Importing the records took 54 to 122 ms of that (`logs_ms` of the last runs).
- Inside one process (the last runs of run 2): reading the 18.8 MB snapshot file 4 to 6 ms, decoding
  it 32 to 38 ms, the first lookup of an item by Keel id 61 to 77 ms (a scan of the tree, which
  Keel's SQLite index replaces), a write's commit + append + flush 50 to 66 ms including that lookup.
- Pickup by the running host, from the peer's `sync_all` returning to the host's import finishing,
  30 writes per interval and run: poll every 25 ms p50 12.9 / 12.5 ms, max 27.6 / 28.2 ms; every
  100 ms p50 60.9 / 88.3 ms, max 83.2 / 101.9 ms; every 250 ms p50 123.0 / 132.7 ms, max 157.5 /
  153.9 ms. An idle scan of three peer logs costs 0.1 ms (p95 0.2 ms, 1,000 scans). A file watcher
  was not measured.
- 10,000 commands committed, appended and flushed one after another: 21.2 / 20.2 s, about 2 ms per
  command, the same order as the pipe write round trip above.

The gap between "host running" and "host not running" in run 1 does not repeat in run 2 (p50 136 vs
138 ms); the machine was shared with other agents' builds (see Environment), so it is noise, not a
cost of the running host.

### C. Hybrid

A when the app runs, B otherwise. Not needed: B meets the targets on its own. C would carry both
the pipe surface of A and the multi-writer handling of B.

## Failure scenarios and what Keel must do

> **Superseded by the implementation (#25).** What the spike describes here as the owner cutting a
> torn tail, and as the owner's cut-or-refuse rule, is not what Keel does: `keel-store` never cuts
> a log and writes under a fresh peer id instead, and at open time it reports an invalid record
> as `Damaged` rather than treating it as an append in flight. The passages affected are marked
> below; the measurements and test results stay as recorded. The rules Keel implements are in
> [ADR-0014](../adr/0014-persistence-on-disk.md).

All in `spikes/agent-process/tests/failure_scenarios.rs`; peers and the host are the spike's own
binaries, started as child processes. Each child is killed and waited for when its guard drops, also
when an assertion fails.

1. **Same peer id in two processes.** Each process holds an OS file lock on
   `doc/updates/<peer>/peer.lock` for its whole life (`File::try_lock`, which the std documentation
   describes as `LockFileEx` with `LOCKFILE_EXCLUSIVE_LOCK` and `LOCKFILE_FAIL_IMMEDIATELY` on
   Windows). A second process started with the same id gets `WouldBlock`, exits with code 3 and
   appends nothing. What the lock prevents is shown by
   `same_peer_id_in_two_writers_makes_their_changes_unmergeable`: two Loro documents with peer 7 each
   commit a different change, and each rejects the other's with `UsedOpID` (Loro 1.20.0 compares
   imported changes with local ones of the same ids, `loro-internal-1.20.0/src/oplog/known_history.rs:122`
   and `:417`), so the two never merge. A lock that cannot be taken, or an error while taking it,
   means "do not write"; the prototype never falls back to writing.
2. **Concurrent edit of one field.** The peer loads the workspace and waits; the host writes the
   title over the pipe; the peer then writes its own title without having seen the host's. After the
   host imports the peer's record, the host and a fresh process that loads every log read the same
   value. Both writes were made on the same loaded state, so they carry the same Lamport timestamp
   and the larger peer id wins (Loro's map order is `(lamport, peer)`,
   `loro-internal-1.20.0/src/delta/map_delta.rs:26`); the test runs both orders (peer 200 over host
   100, host 300 over peer 150) and gets that winner each time.
3. **Half-written record.** A log record is `len u32 LE | crc32(len bytes + blob) u32 LE | blob`
   with `len > 0`. A reader imports only records whose bytes are all there and whose checksum
   matches, moves its offset only past records it imported, and never skips a record. The test stops
   a real peer process between two writes of one record at five points (inside the length, after the
   header, mid-blob, before the last byte, and a file first extended with zeros to the record's size)
   and scans three times: nothing is imported and the reader's state is unchanged; after the peer
   finishes, the next scan imports exactly that record. *Superseded by the
   implementation: this scan rule is the spike's live scan of the host. Keel does not import other
   processes' new records while a workspace is open yet (M3). At open time an invalid record is
   reported as `Damaged`, and only a file that ends inside a record, with no complete record inside
   it, is an `IncompleteTail` (see [ADR-0014](../adr/0014-persistence-on-disk.md), "Loading and
   damage").*

Related cases, also tested:

- **A writer that dies in the middle of an append**
  (`a_torn_tail_left_by_a_dead_writer_is_cut_by_the_next_owner`): the torn record is never imported;
  the next process that takes that peer id cuts it off before appending (`torn_bytes_dropped` > 0),
  and the reader then imports the new record. A writer process that dies mid-append while the OS
  keeps running leaves a prefix of the record it was writing (the test's writer dies after half a
  record), and no reader imports a record that is not all there, so cutting that prefix removes
  nothing anyone imported. *Superseded by the implementation: Keel's `keel-store` never cuts a log;
  the next process of that person and client kind writes under a fresh peer id and the log stays as
  it is (see [ADR-0014](../adr/0014-persistence-on-disk.md), "A log is never cut").*
- **What the owner cuts and what it refuses** (`classify_own` in `src/log.rs`, unit tests in the
  same file). The owner cuts the end of its log only when it is a strict prefix of one record
  (fewer than 8 bytes, or a header with a length from 1 byte to 64 MiB followed by fewer bytes than
  that length) and no complete, valid record starts anywhere inside it
  (`every_torn_append_after_complete_records_is_cut`). It refuses to write as that peer
  (`OwnLog::Damaged`) when any record, the last one included, fails its length or checksum check,
  and when an incomplete record has a complete one inside it. Tested: a bit flipped in a middle
  record's length field, for each of its 32 bits, in a log of three records
  (`a_flipped_bit_in_a_middle_record_s_length_is_refused_not_cut`); a bit flipped in the checksum or
  the blob of the last record (`a_flipped_bit_in_the_last_record_is_refused_unless_its_length_points_past_the_end`);
  a tail of zeros, which is what a file extended before its data lands shows
  (`a_zero_filled_tail_is_refused_by_the_owner`). A process choosing its slot by person and client
  kind skips a refused slot and creates a new one (`allocate` in `src/workspace.rs`; not tested).
  *Superseded by the implementation: the cut and the distinction between a cuttable tail and a
  refused one do not exist in Keel; every log that does not end cleanly is refused for writing
  (see [ADR-0014](../adr/0014-persistence-on-disk.md), point 5).*
- **What the bytes cannot tell apart.** With this record framing, some later damage to records that
  readers already imported leaves exactly the bytes a torn append leaves, and the owner cuts it:
  bytes lost from the end of the file (if the loss ends inside a record; at a record boundary it is
  not visible at all), and a bit flip in the last record's length field that raises it past the
  end of the file (the last unit test above checks that this case is cut). Such a cut removes
  records other peers imported; the owner then writes new changes with their op ids, and a peer
  that holds the old changes rejects the new ones with `UsedOpID`
  (`same_peer_id_in_two_writers_makes_their_changes_unmergeable` shows that rejection). Telling
  these cases apart needs something the log records do not carry; #25 decides what, for example a
  durable committed length kept apart from the log, refusing instead of cutting (the process then
  takes a new peer id), or another mechanism. *Settled by #25: refusing instead of cutting. A log
  is never cut, and a slot whose log does not end cleanly is not written as (see
  [ADR-0014](../adr/0014-persistence-on-disk.md), "A log is never cut").*
- **A lock held by a process that crashed** (`a_killed_holder_releases_the_peer_id`): after the
  holder is killed, the next process takes the peer id at once. Microsoft documents that the system
  releases the locks of a terminated process, but that the time this takes "depends upon available
  system resources" ([LockFileEx](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex)),
  so a process that finds an id still locked takes another one (below) instead of waiting.
- **Appends while scanning** (`scans_during_continuous_appends_import_every_record_once`): a reader
  scanning in a loop while a peer appends 300 flushed records never errors and ends with all 300,
  each imported once.
- **Peer id reuse** (`client_peer_ids_are_reused_one_process_at_a_time`): two CLI processes of one
  person running at once get two ids; later CLI processes of that person reuse a free one and
  continue its counters, because each imports its own log before its first write. Without that
  import the reused id repeats op ids and a reader's import fails with `UsedOpID` (mutation M2b
  below).
- **Peer ids per person** (`a_free_peer_id_is_reused_only_by_the_same_person_and_client_kind`): a
  CLI process for the maintainer, a CLI process for Claude Code and an MCP process for the
  maintainer, run one after another, get three different ids; a later CLI process of each of the
  first two persons gets that person's id back.
- **Exclusive workspace lock** (`the_exclusive_workspace_lock_excludes_every_open_process`): every
  open process holds `workspace.lock` shared; the exclusive lock cannot be taken while one is open,
  and a process cannot open while it is held (exit code 3).
- **Shallow snapshot** (`a_shallow_snapshot_rejects_a_change_concurrent_with_its_start`): a shallow
  snapshot taken while another peer holds a concurrent change rejects that change later with
  `ImportUpdatesThatDependsOnOutdatedVersion`; one taken after importing the change and committing
  once holds one change and accepts the same blob again (it is already contained).

On a failed append the prototype's `Workspace` marks itself poisoned (when exporting or appending the
update fails) and refuses every later write. The in-memory document then holds a change that is not
on disk and any later change would depend on it, so Keel must not acknowledge another command until
the process reloads from disk. This path has no test in the spike (it needs a disk that fails on
demand); #25 owns it.

### Mutation checks

Each mutation was applied to a throwaway copy of the spike, and the named tests were run against it.

| Mutation | Test run | Result |
|---|---|---|
| M1: `try_lock` returning `WouldBlock` treated as success (no peer lock) | `second_process_with_the_same_peer_id_refuses_to_write` | fails: the second process exits 0 and commits |
| M1b: OS lock replaced by a marker file created with `create_new`, deleted on clean exit | `a_killed_holder_releases_the_peer_id` | fails: `refused: locked` after the holder was killed |
| M2: the host's `scan()` imports nothing (skips the peer logs) | both `concurrent_edits_converge_*` | fail: no `imported peer=…` line within 10 s |
| M2b: a process does not import its own log on open | `client_peer_ids_are_reused_one_process_at_a_time` | fails: the reader's import ends in `UsedOpID` |
| M3a: record length check removed (blob = the bytes available) | unit `every_prefix_of_a_record_is_incomplete_and_the_whole_record_parses` | fails: a prefix is classed invalid, not incomplete |
| M3a | `a_half_written_record_is_imported_only_when_complete` | passes: the checksum still rejects the partial record |
| M3b: checksum check removed | unit `zero_filled_tail_and_flipped_bits_are_invalid` | fails: a bit flip is accepted |
| M3b | `a_half_written_record_is_imported_only_when_complete` | passes: the length and `len > 0` checks still hold |
| M3c: length, `len > 0` and checksum checks all removed (no partial-record check) | `a_half_written_record_is_imported_only_when_complete` | fails: `Decode error` importing the partial record |
| M4: every pipe connection treated as authorized | `a_connection_without_the_token_is_refused` | fails |
| M5: the owner does not cut a torn tail | `a_torn_tail_left_by_a_dead_writer_is_cut_by_the_next_owner` | fails: the open refuses (`own log changed while opening: Incomplete`) |
| M6: the slot choice compares only the client kind, not the person | `a_free_peer_id_is_reused_only_by_the_same_person_and_client_kind` | fails: `another person took the human's slot` |
| M6 | `client_peer_ids_are_reused_one_process_at_a_time` | passes: all its processes act for one person |
| M7a: the owner cuts an incomplete tail without looking for a record inside it | unit `a_flipped_bit_in_a_middle_record_s_length_is_refused_not_cut` | fails: bit 5 gives `Usable { valid_len: 11, torn_bytes: 41 }` |
| M7b: the owner also cuts an invalid last record | unit `a_flipped_bit_in_the_last_record_is_refused_unless_its_length_points_past_the_end` | fails: bit 32 (the checksum's first bit) gives `Usable { valid_len: 13, torn_bytes: 19 }` |
| M7b | unit `a_zero_filled_tail_is_refused_by_the_owner` | fails |
| M7c: the owner refuses every incomplete tail | unit `every_torn_append_after_complete_records_is_cut` | fails: a 1-byte tail gives `Damaged` |
| M7c | `a_torn_tail_left_by_a_dead_writer_is_cut_by_the_next_owner` | fails: the next process refuses (`log of peer 710 is damaged`) |

The record framing has three independent checks, so removing one alone is caught by its unit test
and not by the end-to-end scenario; removing all three is caught by the scenario.

M5 and M7a to M7c mutate the spike's owner cut rule, which Keel's implementation does not have
(superseded, see the note under "Failure scenarios").

## Pipe security (option A)

Prototyped in `src/pipe.rs` and `src/winsec.rs`, tested in `tests/pipe_security.rs`:

- **DACL:** every pipe instance is created with the security descriptor `D:P(A;;GA;;;<user SID>)`,
  a protected DACL with one entry: full access for the user the host runs as. Without a descriptor a
  pipe gets the default one, which also grants read access to Everyone and the anonymous account
  ([Named Pipe Security and Access Rights](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)).
  `every_pipe_instance_grants_the_current_user_only` reads the DACL of the first and of a second
  instance back (`GetSecurityInfo`) and gets exactly `D:P(A;;FA;;;<user SID>)`. No pipe with a wider
  DACL was created in this spike.
- **Remote clients:** `reject_remote_clients(true)`, which sets `PIPE_REJECT_REMOTE_CLIENTS` (tokio's
  default, set explicitly; `tokio-1.54.1/src/net/windows/named_pipe.rs:1779` and `:2170`). Not
  tested: that needs a second machine.
- **Name squatting:** the first instance uses `first_pipe_instance(true)`
  (`FILE_FLAG_FIRST_PIPE_INSTANCE`, `named_pipe.rs:2057`), so the host does not start when another
  process already serves the name (`the_host_does_not_start_on_a_pipe_name_already_in_use`).
- **Token:** the host writes 32 random bytes (`BCryptGenRandom`, as hex) to
  `<workspace>/pipe.token`; a connection's first frame must carry it (compared in constant time)
  within 2 s, otherwise the host answers `unauthorized` and closes the connection without passing
  anything to the command handler. `a_connection_without_the_token_is_refused`: a write sent without
  the token is refused, the connection is then closed, a wrong token is refused, and the item's
  title read with the token is unchanged; with the token, reads and writes work.

Not covered, and needed by any future IPC channel: the same user in another logon session
(Microsoft's page above recommends the logon SID in the DACL against that), a client checking that
the server process runs as the same user before it sends the token (a squatter running as another
user could otherwise collect it), and the `unsafe` Windows calls (`create_with_security_attributes_raw`,
the SDDL and token functions), which the Keel workspace's `unsafe_code = "forbid"` lint does not
allow in product crates. Under B none of this applies, because there is no channel.

## Decisions for Keel

1. **Process model: B.** The app, the CLI and the MCP server each open the workspace folder as their
   own peer. The running app polls the other peers' logs; at 100 ms the median pickup was 61 to 88 ms
   and the maximum 102 ms, at 0.1 ms per idle scan of three logs. A file watcher is an optimisation
   this spike did not measure.
2. **Peer id allocation: a slot belongs to one person and one client kind, and one running process
   holds it at a time.** A peer directory records who owns it (`owner`: the client kind, `app`,
   `cli` or `mcp`, and the person, which is the author of every command the process commits). A
   process takes the first slot with its own client kind and person whose lock it can take and
   whose log is usable, and creates a slot with a random 64-bit id when none is free. A slot never
   changes person, so the document's `peers` map (ARCHITECTURE.md §4, `PeerId → { person_id,
   client, … }`, written at a peer's first commit by #27) keeps one person per peer id, as ADR-0005
   requires, and an agent's changes are never credited to a human through it. A workspace
   accumulates one peer id per person, per client kind and per process of that pair that ran at
   the same time: the maintainer's CLI and Claude Code's CLI each get their own, and the count grows
   with how many processes of one pair overlapped, not with the number of calls. Before its first
   write a process imports its own log, to continue its counters, after the owner's tail rule
   ("What the owner cuts and what it refuses" above; superseded, see the note under "Failure
   scenarios"). Each command's author is also in its commit
   message. The spike's `--peer <id>` option, which the tests use to put two processes on one id,
   bypasses the slot choice.
3. **Workspace lock.** Every open process holds `<workspace>/workspace.lock` shared; an exclusive
   holder knows that no other process has the workspace open and that none can open it. Compaction
   uses it (ADR-0014).
4. **IPC security measure: none, because B has no IPC channel.** If one is added later, it starts
   from the measures prototyped here and closes the gaps listed under "Pipe security".
5. **Log layout (ADR-0014):** `doc/updates/<peer>/` holds `peer.lock`, `owner` and the segment
   files; a record is `len u32 LE | crc32(len bytes + blob) u32 LE | blob` with `len > 0`; readers
   never skip a record; the owner cuts only a strict prefix of one record at the end and refuses on
   any other damage. Telling a torn append from damage that leaves the same bytes is open for #25.
   *Superseded by the implementation: no cut; see [ADR-0014](../adr/0014-persistence-on-disk.md).*

### History compaction (ADR-0014's open point)

What the spike establishes for one machine under B:

- Every process that has the workspace open holds the shared workspace lock (tested), so a process
  holding it exclusively knows that no local process is running and that every change a local
  process acknowledged is in a log on disk, because it was flushed before it was acknowledged.
- Holding it, a compactor can import every log, commit once (that commit depends on every head, so
  the document has a single head) and take a shallow snapshot there. No local peer then holds an
  undelivered concurrent change: every local change is in the logs it imported, and no process can
  open the workspace until it releases the lock. The shallow-snapshot test shows the hazard this
  excludes and that a shallow snapshot taken after importing the change accepts it again.
- A local process that was not running has nothing undelivered: its whole log is on disk. A process
  that loaded the workspace before the compaction and still runs holds the shared lock, so the
  compaction does not start.
- The app itself holds the shared lock while it runs. To compact it releases it and tries the
  exclusive lock; that is not atomic, so another process can open in between, and the compaction
  then waits for a later attempt.

What stays open: remote peers. Once sync lands (M6), an offline device can hold a change concurrent
with any local commit and no local lock covers it, so whether Keel ever drops history without the
user asking, and what it must first know about remote peers, stays with the sync design (M6).
Full-history compaction (a new full snapshot, then removing the log records it contains) needs no
such precondition; its crash safety (temp file, rename, removing segments only after the new
snapshot loads) belongs to #25. Neither compaction was prototyped here.

## Environment and method

- Host: Windows 11 Pro 10.0.26300, the maintainer's machine (AMD Ryzen 9 7900X, 63 GB RAM, as
  recorded in the CRDT spike report). Other agents were building and testing on it at the same time
  (including release Tauri builds and a WebDriver run), so every timing carries noise; each process
  measurement was taken 30 times per run in two complete runs, and both runs are quoted.
- Toolchain: rustc 1.100.1, cargo 1.100.1, release profile (`cargo build --release`, no LTO).
- Fixture: the ADR-0003 fixture of `spikes/crdt` (path dependency; seed 1, `Scale::full`): 10,000
  items, 54,020 changes, snapshot 18,818,620 bytes, built in-process by `bench` into the run
  directory. The tests use `Scale::small` (48 items) with seed 7.
- "Cold start" is the wall time from spawning the process to its exit, measured by `bench` with a
  1 ms polling wait, so it includes process creation, the whole command and exit. The OS file cache
  was warm in every run (the snapshot had just been written), so "cold" means a new process, not a
  cold disk.
- "Committed write" means `File::sync_all` on the record returned before the process printed
  `committed`. The 2 ms per flushed command is consistent with a real flush to the SSD; the std
  documentation of `sync_all` does not name the Windows call, and the spike did not read std's
  source to check it.
- Pickup latency is the host's clock at the end of the import minus the peer's clock when
  `sync_all` returned, both `SystemTime::now` on the same machine. `bench` counts imports that
  finished before the flush returned (0 of 180) and, after the last write of each interval, checks
  over the pipe that the host shows the value the peer wrote.
- Each run's workspace grows as it goes (the pipe rounds add 1,000 host records, the pickups 90 CLI
  records); the `records=` field of each "last run" line shows how many log records that process
  loaded.

Commands (from the repository root, Git Bash; `<dir>` is a new temporary directory):

```text
cd spikes/agent-process
cargo build --release
./target/release/bench.exe --dir <dir>            # fixture, then every measurement below
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
# single binaries: host   --ws <dir> --pipe <name> [--peer <id>] [--poll-ms <n>]
#                  client --ws <dir> --pipe <name> [--read] [--write <value>] [--rounds <n>]
#                  peer   --ws <dir> [--peer <id> | --client <kind>] [--author <person>] [--read]
#                         [--write <value>] [--hold]
```

Tests put their workspaces under `KEEL_SPIKE_TMP` when it is set, else under the system temp
directory, and remove them afterwards.

In the raw output below, the account's SID in the host's `sddl=` field is replaced with
`<user SID>`; nothing else is changed.

### Raw output: run 1 (`bench.exe --dir run1 > bench1.txt 2>&1; echo "bench exit $?" >> bench1.txt`)

```text
== fixture ==
items = 10000, changes = 54020, snapshot = 18818620 bytes, built in 6.1 s, probe item = adefaf3d-3953-7082-b45c-43b251b80cdc

== option B: peer process per command, host not running (30 runs each; wall time spawn to exit) ==
peer read (cold process): n=30 min=89.3 p50=109.8 mean=112.9 p95=130.8 max=206.4 ms
last run: ["opened peer=6326775345165659212 locks_ms=0.66 snapshot_read_ms=3.88 decode_ms=42.31 logs_ms=0.17 records=0 peers=0 torn_bytes_dropped=0", "read first_read_ms=58.68 value=migration status release client due field task calendar", "total_ms=106.86"]
peer write (cold process, record flushed): n=30 min=120.5 p50=143.4 mean=156.0 p95=233.3 max=253.9 ms
last run: ["opened peer=6326775345165659212 locks_ms=9.47 snapshot_read_ms=5.52 decode_ms=46.33 logs_ms=0.73 records=29 peers=0 torn_bytes_dropped=0", "committed peer=6326775345165659212 unix_ns=1796832736697515200 write_ms=92.01", "total_ms=155.39"]
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-24572-84b7cfcd00f83450 sddl=D:P(A;;GA;;;<user SID>)
host spawn to ready: 208.9 ms

== option B: peer process per command while the host runs (30 runs each) ==
peer read (cold process): n=30 min=130.8 p50=221.5 mean=216.5 p95=284.8 max=292.7 ms
last run: ["opened peer=6326775345165659212 locks_ms=2.37 snapshot_read_ms=4.88 decode_ms=56.23 logs_ms=1.02 records=30 peers=1 torn_bytes_dropped=0", "read first_read_ms=131.21 value=written by a peer", "total_ms=197.17"]
peer write (cold process, record flushed): n=30 min=145.8 p50=222.8 mean=218.7 p95=361.8 max=448.3 ms
last run: ["opened peer=6326775345165659212 locks_ms=5.78 snapshot_read_ms=4.09 decode_ms=44.50 logs_ms=0.76 records=59 peers=1 torn_bytes_dropped=0", "committed peer=6326775345165659212 unix_ns=1796832749976323200 write_ms=85.32", "total_ms=141.72"]

== option A: pipe round trip on one connection ==
connected connect_and_handshake_ms=0.302
read round trip: n=1000 p50=0.046 ms p95=0.078 ms p99=0.108 ms max=93.835 ms
write round trip (commit + append + fsync on the host): n=1000 p50=3.525 ms p95=3.729 ms p99=4.425 ms max=7.660 ms
read after the writes: "pipe write 999"
total_ms=3326.18

== option A: client process per command (30 runs each; wall time spawn to exit) ==
client read (cold process, connect + handshake + read): n=30 min=8.2 p50=9.3 mean=9.5 p95=12.7 max=14.0 ms
last run: ["connected connect_and_handshake_ms=0.226", "read value=pipe write 999", "total_ms=0.63"]
client write (cold process, host flushed the record): n=30 min=10.6 p50=12.6 mean=12.6 p95=14.8 max=17.1 ms
last run: ["connected connect_and_handshake_ms=0.189", "written", "total_ms=2.57"]

== host pickup of a peer's record: host import time minus the peer's flush return ==
host (poll every 25 ms): ready pipe=\\.\pipe\keel-spike-bench-24572-eef0d70fff2b4603 sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 25 ms: n=30 min=3.5 p50=12.9 mean=14.3 p95=26.8 max=27.6 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 25 29
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-24572-1aeb864ac34502fa sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 100 ms: n=30 min=15.5 p50=60.9 mean=57.3 p95=80.4 max=83.2 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 100 29
host (poll every 250 ms): ready pipe=\\.\pipe\keel-spike-bench-24572-65b1ceb18a2d3189 sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 250 ms: n=30 min=89.7 p50=123.0 mean=121.9 p95=141.5 max=157.5 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 250 29

== idle scan cost (in-process, nothing new to import) ==
peer logs in the workspace: 3
idle scan: n=1000 min=0.1 p50=0.1 mean=0.1 p95=0.2 max=0.3 ms

== option B with 10,000 more logged single-field updates (one peer log) ==
10,000 commands, each committed, appended and flushed: 21.2 s
peer read (cold process): n=30 min=154.0 p50=182.3 mean=183.5 p95=203.9 max=220.5 ms
last run: ["opened peer=6326775345165659212 locks_ms=0.64 snapshot_read_ms=4.40 decode_ms=39.20 logs_ms=58.39 records=11180 peers=3 torn_bytes_dropped=0", "read first_read_ms=63.68 value=bulk 9999", "total_ms=167.63"]
peer write (cold process, record flushed): n=30 min=180.1 p50=195.7 mean=197.7 p95=219.4 max=223.8 ms
last run: ["opened peer=6326775345165659212 locks_ms=5.10 snapshot_read_ms=4.76 decode_ms=33.51 logs_ms=54.87 records=11209 peers=3 torn_bytes_dropped=0", "committed peer=6326775345165659212 unix_ns=1796832806417932000 write_ms=100.98", "total_ms=200.37"]
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-24572-4ff319bae24786af sddl=D:P(A;;GA;;;<user SID>)
host spawn to ready: 122.6 ms

finished at unix_ns=1796832806557400700
bench exit 0
```

### Raw output: run 2 (the same command with `--dir run2`)

```text
== fixture ==
items = 10000, changes = 54020, snapshot = 18818620 bytes, built in 6.3 s, probe item = adefaf3d-3953-7082-b45c-43b251b80cdc

== option B: peer process per command, host not running (30 runs each; wall time spawn to exit) ==
peer read (cold process): n=30 min=121.8 p50=138.0 mean=139.5 p95=153.5 max=155.4 ms
last run: ["opened peer=9502191183372271234 locks_ms=0.49 snapshot_read_ms=5.82 decode_ms=35.80 logs_ms=0.18 records=0 peers=0 torn_bytes_dropped=0", "read first_read_ms=77.19 value=migration status release client due field task calendar", "total_ms=120.58"]
peer write (cold process, record flushed): n=30 min=131.2 p50=146.8 mean=145.1 p95=158.5 max=160.0 ms
last run: ["opened peer=9502191183372271234 locks_ms=5.02 snapshot_read_ms=4.51 decode_ms=37.54 logs_ms=0.65 records=29 peers=0 torn_bytes_dropped=0", "committed peer=9502191183372271234 unix_ns=1796832827909050400 write_ms=65.56", "total_ms=114.71"]
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-52340-3494a23300708c65 sddl=D:P(A;;GA;;;<user SID>)
host spawn to ready: 67.5 ms

== option B: peer process per command while the host runs (30 runs each) ==
peer read (cold process): n=30 min=118.5 p50=136.3 mean=136.0 p95=148.5 max=149.6 ms
last run: ["opened peer=9502191183372271234 locks_ms=0.80 snapshot_read_ms=6.08 decode_ms=33.41 logs_ms=0.68 records=30 peers=1 torn_bytes_dropped=0", "read first_read_ms=61.30 value=written by a peer", "total_ms=103.69"]
peer write (cold process, record flushed): n=30 min=115.5 p50=142.9 mean=141.6 p95=160.9 max=166.5 ms
last run: ["opened peer=9502191183372271234 locks_ms=4.69 snapshot_read_ms=4.29 decode_ms=34.58 logs_ms=0.65 records=59 peers=1 torn_bytes_dropped=0", "committed peer=9502191183372271234 unix_ns=1796832836311739100 write_ms=50.41", "total_ms=95.76"]

== option A: pipe round trip on one connection ==
connected connect_and_handshake_ms=0.428
read round trip: n=1000 p50=0.035 ms p95=0.055 ms p99=0.072 ms max=77.102 ms
write round trip (commit + append + fsync on the host): n=1000 p50=1.975 ms p95=3.583 ms p99=3.704 ms max=5.946 ms
read after the writes: "pipe write 999"
total_ms=2314.66

== option A: client process per command (30 runs each; wall time spawn to exit) ==
client read (cold process, connect + handshake + read): n=30 min=7.1 p50=8.5 mean=8.8 p95=10.5 max=16.1 ms
last run: ["connected connect_and_handshake_ms=0.147", "read value=pipe write 999", "total_ms=0.47"]
client write (cold process, host flushed the record): n=30 min=9.3 p50=10.5 mean=11.0 p95=12.7 max=14.1 ms
last run: ["connected connect_and_handshake_ms=0.120", "written", "total_ms=2.37"]

== host pickup of a peer's record: host import time minus the peer's flush return ==
host (poll every 25 ms): ready pipe=\\.\pipe\keel-spike-bench-52340-12224d960953f5b1 sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 25 ms: n=30 min=3.0 p50=12.5 mean=13.2 p95=27.7 max=28.2 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 25 29
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-52340-329973881f07032b sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 100 ms: n=30 min=8.9 p50=88.3 mean=86.0 p95=101.3 max=101.9 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 100 29
host (poll every 250 ms): ready pipe=\\.\pipe\keel-spike-bench-52340-f176e4ce4dabd8a0 sddl=D:P(A;;GA;;;<user SID>)
pickup latency, poll 250 ms: n=30 min=107.9 p50=132.7 mean=133.9 p95=151.7 max=153.9 ms
imports that completed before the writer's flush returned: 0
host read over the pipe after the last pickup: read value=pickup 250 29

== idle scan cost (in-process, nothing new to import) ==
peer logs in the workspace: 3
idle scan: n=1000 min=0.1 p50=0.1 mean=0.1 p95=0.2 max=0.3 ms

== option B with 10,000 more logged single-field updates (one peer log) ==
10,000 commands, each committed, appended and flushed: 20.2 s
peer read (cold process): n=30 min=209.3 p50=233.2 mean=232.3 p95=247.0 max=247.8 ms
last run: ["opened peer=9502191183372271234 locks_ms=0.65 snapshot_read_ms=4.41 decode_ms=34.95 logs_ms=106.23 records=11180 peers=3 torn_bytes_dropped=0", "read first_read_ms=65.97 value=bulk 9999", "total_ms=213.29"]
peer write (cold process, record flushed): n=30 min=244.2 p50=262.2 mean=263.2 p95=282.2 max=285.6 ms
last run: ["opened peer=9502191183372271234 locks_ms=5.01 snapshot_read_ms=4.59 decode_ms=31.81 logs_ms=121.75 records=11209 peers=3 torn_bytes_dropped=0", "committed peer=9502191183372271234 unix_ns=1796832893042180600 write_ms=60.50", "total_ms=224.85"]
host (poll every 100 ms): ready pipe=\\.\pipe\keel-spike-bench-52340-170d6cc5f436f8db sddl=D:P(A;;GA;;;<user SID>)
host spawn to ready: 186.5 ms

finished at unix_ns=1796832893242759600
bench exit 0
```

### Raw output: `cargo test` (debug profile; `grep -E "^(test |test result|     Running)"`)

```text
     Running unittests src\lib.rs (target\debug\build\keel-agent-process-spike/9c7da6e6e6a369b6\out\keel_agent_process_spike-9c7da6e6e6a369b6.exe)
test log::tests::every_prefix_of_a_record_is_incomplete_and_the_whole_record_parses ... ok
test log::tests::a_zero_filled_tail_is_refused_by_the_owner ... ok
test log::tests::damage_followed_by_more_records_is_not_a_torn_tail ... ok
test log::tests::zero_filled_tail_and_flipped_bits_are_invalid ... ok
test log::tests::every_torn_append_after_complete_records_is_cut ... ok
test log::tests::a_flipped_bit_in_a_middle_record_s_length_is_refused_not_cut ... ok
test log::tests::a_flipped_bit_in_the_last_record_is_refused_unless_its_length_points_past_the_end ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running unittests src\bin\bench.rs (target\debug\build\keel-agent-process-spike/ef40b025c4e8d8e5\out\bench-ef40b025c4e8d8e5.exe)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running unittests src\bin\client.rs (target\debug\build\keel-agent-process-spike/dcc083de7afd000c\out\client-dcc083de7afd000c.exe)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running unittests src\bin\host.rs (target\debug\build\keel-agent-process-spike/f31b5801e60fcb31\out\host-f31b5801e60fcb31.exe)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running unittests src\bin\peer.rs (target\debug\build\keel-agent-process-spike/493301b9c92bcfe7\out\peer-493301b9c92bcfe7.exe)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running tests\failure_scenarios.rs (target\debug\build\keel-agent-process-spike/091b309ead788de0\out\failure_scenarios-091b309ead788de0.exe)
test same_peer_id_in_two_writers_makes_their_changes_unmergeable ... ok
test a_shallow_snapshot_rejects_a_change_concurrent_with_its_start ... ok
test a_killed_holder_releases_the_peer_id ... ok
test a_torn_tail_left_by_a_dead_writer_is_cut_by_the_next_owner ... ok
test the_exclusive_workspace_lock_excludes_every_open_process ... ok
test concurrent_edits_converge_when_the_host_wins ... ok
test second_process_with_the_same_peer_id_refuses_to_write ... ok
test concurrent_edits_converge_when_the_peer_wins ... ok
test client_peer_ids_are_reused_one_process_at_a_time ... ok
test a_free_peer_id_is_reused_only_by_the_same_person_and_client_kind ... ok
test a_half_written_record_is_imported_only_when_complete ... ok
test scans_during_continuous_appends_import_every_record_once ... ok
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.06s
     Running tests\pipe_security.rs (target\debug\build\keel-agent-process-spike/dd3dcff03ad241a9\out\pipe_security-dd3dcff03ad241a9.exe)
test every_pipe_instance_grants_the_current_user_only ... ok
test the_host_does_not_start_on_a_pipe_name_already_in_use ... ok
test a_connection_without_the_token_is_refused ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.19s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## Dependencies

Resolved (`cargo tree --depth 1`): `loro` 1.20.0, `tokio` 1.54.1 (features `rt`, `net`, `io-util`,
`time`, `macros`, `sync`), `windows-sys` 0.61.2, `crc32fast` 1.5.6, `serde_json` 1.0.157 and
`keel-crdt-spike` (path). Licenses, and the newest release on crates.io on 2026-12-09:

| Crate | License | Newest release | Used for | For the product |
|---|---|---|---|---|
| `loro` =1.20.0 | MIT | 1.20.0, 2026-12-04 | the document | already chosen (ADR-0003) |
| `crc32fast` 1.5.6 | MIT OR Apache-2.0 | 1.5.6, 2026-11-24 | log record checksum | recommended for `keel-store`'s log records |
| `tokio` 1.54.1 | MIT | 1.54.1, 2026-10-21 | named pipe server and client | not needed for B by this spike; `rmcp` brings it to the MCP server anyway |
| `windows-sys` 0.61.2 | MIT OR Apache-2.0 | 0.101.0, 2026-11-30 | SID, DACL and RNG for the pipe | not recommended: B needs none of it (std has the file locks); 0.61.2 is the version tokio already pulls in |
| `serde_json` 1.0.157 | MIT OR Apache-2.0 | 1.0.157, 2026-12-07 | pipe frames | no change (already used) |

All licenses are on the `deny.toml` allow list. `interprocess` (2.4.11, `0BSD OR Apache-2.0`) and
`tauri-plugin-single-instance` were not evaluated: B needs neither.

## Design documents: confirmed, changed

- **ADR-0012:** `accepted`, model B, with the peer id allocation and "no IPC channel" above.
- **ADR-0014:** stays `proposed` until #25 lands; the per-peer layout is confirmed and adjusted (lock
  and owner files, record framing, workspace lock, the reader rule and the owner's cut-or-refuse
  rule), the cases the owner cannot tell from a torn append are left open for #25, and the
  compaction question is narrowed to remote peers. (#25 settled those cases by never cutting a log
  and implemented the persistence layer; the ADR now describes it, and the maintainer accepted it
  on 2026-12-11.)
- **open-questions.md Q2:** answered, B.
- **Not updated (outside this item's scope):** the status column of `docs/adr/README.md` and the
  "Process model" line of ARCHITECTURE.md §6 still describe the decision as open.

## Limits of this spike

- One machine, shared with other jobs; warm OS file cache; one fixture.
- No file watcher; no compaction code; no failing-disk test of the poisoned-workspace path.
- The owner cuts some damage to records that readers already imported, because its bytes are
  those of a torn append ("What the bytes cannot tell apart" above); what Keel does instead is open
  for #25. *Settled by #25: a log is never cut (see
  [ADR-0014](../adr/0014-persistence-on-disk.md)).*
- The prototype's `scan` returns at the first peer whose record fails to import, so one log that
  Loro rejects also holds up the peers listed after it. No test produced such a record. Keel's
  reader must keep importing the other peers' logs and report the one that fails.
- A reader can read a record that is complete in the OS cache before its writer's flush returns.
  The two recorded runs saw no import finish before the flush (0 of 180), but it can happen,
  because nothing orders a reader's read after the writer's flush, and after an OS crash or power
  loss such a record could be missing from disk while another process has imported it and written
  changes that depend on it. A process crash does not lose it, because the
  data is already in the OS cache. Whether Keel needs a guard for this is open for #25. *Settled by
  #25: a store that imported records from another peer's segment flushes that segment before its
  own next append (see [ADR-0014](../adr/0014-persistence-on-disk.md), "Foreign segments are
  flushed before the own append").*
- The item lookup by Keel id in the prototype is a scan of the Loro tree (59 to 131 ms in the last
  runs); Keel's index replaces it, so that part of the measured cold starts is an upper bound.

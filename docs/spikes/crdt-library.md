# Spike: CRDT library, Loro or Automerge

- ADR: [ADR-0003](../adr/0003-crdt-library.md) (settled by this spike), [ADR-0014](../adr/0014-persistence-on-disk.md)
  (layout confirmed for the chosen library, history compaction left open), Q1 in [open questions](../open-questions.md)
- Code: `spikes/crdt/` (standalone Cargo project, not a workspace member)
- Date: 2026-12-09

## Verdict

**Loro 1.20.0 (pinned `=1.20.0`).** Automerge 0.12.0 is rejected because it fails the cold-load
criterion on the 10,000-item document (3.3 to 5.4 s against a limit of 1 s, in 18 measured loads),
and because it has no move operation, so the hierarchy has to be emulated with `parent` and `rank`
fields, which brings a cycle hazard, rank ties and a hand-written strict import. Loro passes every
criterion, with margins of 8x on load time, 7x on memory and more than 500x on commit + export; on
robustness it rejects every damaged blob except bit flips in 12 header bytes it does not check, which
leave the imported result unchanged (see Robustness).

| Criterion (ADR-0003) | Limit | Loro 1.20.0 | Automerge 0.12.0 |
|---|---|---|---|
| Cold load, snapshot to first read of one task | 1 s | **122 ms** (decode 38 ms + first read by id 85 ms); 5 repeats 113 to 166 ms. Pass | **3.6 s** (3,343 to 5,353 ms over 18 loads). **Fail** |
| Resident memory after load | 300 MB | **42.7 MB** working set (+38 MB); 52 MB after reading every item; 74 MB after 1,000 commands. Pass | 47.0 MB (+43 MB); 49 MB after reading every item; 130 MB after 1,000 commands. Pass |
| Single-field commit + incremental export, p95 | 20 ms | **0.036 ms** (p50 0.019, p99 0.064, max 0.53). Pass | 0.144 ms (p50 0.068, p99 0.36, max 3.04). Pass |
| Concurrent re-parent tests converge without duplicates or lost edits | all three | Pass: three scenarios plus native tree delete | Same node to two parents: pass. A under B vs B under A: converges **to a cycle** (documented, needs merge normalization). Delete vs edit: pass |
| Per-command author, client, timestamp readable, same peer in sequence | readable | Pass (commit message JSON; native timestamp is whole seconds only) | Pass (commit message JSON; native `Author` allocates a new actor on every switch) |
| Truncated or bit-flipped blob returns an error, never panics | no panic, error | Pass, with one exception: 0 panics; 1,478 of 1,586 damaged update blobs rejected; the other 108 are flips in header bytes 4..16, which Loro does not check, and are accepted with a result identical to the undamaged import | Pass **only** with a strict wrapper. Plain `load_incremental` accepted 2,164 of 2,164 damaged blobs and returned `Ok`; a cut exactly between two changes is undetectable even with the wrapper |

The tie-break rule of the ADR ("if both pass, Loro unless Automerge is clearly better on memory and
authorship") was not needed: Automerge does not pass.

## Environment and method

- Host: Windows 11 Pro 10.0.26300, AMD Ryzen 9 7900X (12 cores, 24 threads), 63 GB RAM. This is the
  machine the orchestrator ran on. Other agents may have run jobs on it at the same time, so every
  timing below carries noise; the spread of repeated runs is given where it was measured.
- Toolchain: rustc 1.100.1, cargo 1.100.1, release profile (`cargo build --release`, default
  optimization level 3, no LTO).
- Resolved versions: `loro` 1.20.0 (MIT), `automerge` 0.12.0 (MIT). Spike-only helpers: `serde`
  1.0.230 and `serde_json` 1.0.157 (MIT OR Apache-2.0), `memory-stats` 1.2.0 (MIT OR Apache-2.0,
  working set via the Windows API), `zstd` 0.14.5 (BSD-3-Clause, for the compressed sizes). No GPL or
  AGPL; one transitive crate offers `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, which is an option, not a
  requirement. None of these is a dependency of the Keel workspace; `autosurgeon` was not evaluated.
- Fixture (`spikes/crdt/src/fixture.rs`, seed 1, identical for both libraries): 10 projects, 100
  epics, 1,890 tasks, 8,000 subtasks (4 levels, 10,000 items); 13 scalar fields per item (`id`,
  `key`, `title`, `kind`, `status`, `priority`, `assignee`, `created_at`, `updated_at`, `start`,
  `due`, `estimate`, `labels`); a 1 to 5 KB `description` text on 3,044 items (30.4 %, 9.2 MB of
  text); a `schema_version` key; Automerge items additionally carry `parent` and a base-62
  fractional `rank`. History: 4 peers, 48 rounds (8 creation rounds, 40 edit rounds). In every round
  each peer runs its commands on its own replica, then all peers exchange the update blobs they
  produced; after the last round all four replicas must have an identical view (id, parent, sibling
  index, every field, description), which `build_history` checks. 54,800 commands (one commit each,
  with a JSON commit message carrying author, client, command name, command id and a millisecond
  timestamp), 225,802 CRDT-level edits, of which 5,005 are moves (1,521 re-parents, 3,484
  reorders), 75,967 field sets in the edit rounds and 1,786 description splices. About 5 % of the
  edit commands target a 100-item hot set so that concurrent writes to one field happen. About 10 %
  of commands are attributed to `agent:claude` via client `mcp`.
- Both libraries implement one `Replica` trait (`src/replica.rs`), so the generator, the history
  builder, the benchmarks and the scenario tests are shared; only `src/loro_impl.rs` and
  `src/automerge_impl.rs` differ.
- Every measurement step runs in a fresh process (`<bin> all` spawns itself per step), so memory
  starts from a clean heap. Memory is the working set reported by `memory-stats`.
- "Cold load to first read" is the time from having the snapshot bytes to having read the title of
  one task by its Keel id. Loro needs a scan of the tree to map Keel ids to tree node ids (85 ms
  here); that scan is included. "Full runtime index build" is that scan as a complete rebuild.
- Shallow and state-only snapshots: Loro starts both at the latest *single-head critical version*,
  the newest change that every other change in the document either precedes or follows
  (`calc_shallow_doc_start`, `loro-internal-1.20.0/src/encoding/shallow_snapshot.rs:953`, and the
  definition above `latest_single_head_critical_version`, `src/dag.rs:672`). `build` therefore
  exports each of them twice: at the end state as built, and on a fork of it after one more local
  commit (peer 99, one map key), which depends on every head. Each export is loaded back and its
  change count and `shallow_since` are printed with it.
- Latency is 1,000 single-field commands on a freshly loaded and indexed 10,000-item document:
  `apply` (which commits with message and timestamp), then `export_since(previous version)`, then
  reading the new version, all inside the timer.
- Incremental sync is measured on a loaded replica that makes N single-field commands (N = 1, 100,
  10,000): export as one blob, import of that blob, import of the N per-command blobs in order, and
  delivery of the N blobs in reverse order, each twice, then all N again in order; after each the
  receiver must equal the sender.

Commands (from the repository root, Git Bash; `<dir>` is any empty temporary directory):

```text
cd spikes/crdt
cargo build --release
./target/release/loro_spike.exe all --dir <dir>          # build, load, commands, sync
./target/release/automerge_spike.exe build --dir <dir>
./target/release/automerge_spike.exe load --dir <dir>
./target/release/automerge_spike.exe commands --dir <dir>
./target/release/automerge_spike.exe sync --dir <dir>    # several minutes: the 10,000-op reversed pass alone takes ~110 s
./target/release/<bin> sync --only-batch --dir <dir>     # skips the per-command passes
./target/release/<bin> build --no-meta --dir <dir>       # without the per-command commit message
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Measurements

### Summary

| | Loro 1.20.0 | Automerge 0.12.0 |
|---|---|---|
| Snapshot as the library writes it | 18,818,621 B (17.95 MB) | 6,036,548 B (5.76 MB) |
| Snapshot, zstd level 3 / level 19 | 12,100,090 B / 10,611,196 B | 6,036,695 B / 6,036,129 B (already deflated) |
| Snapshot, uncompressed form | n/a | `save_nocompress` 24,421,735 B (23.29 MB) |
| Snapshot without per-command commit messages | 15,694,557 B (14.97 MB) | 4,563,827 B (4.35 MB) |
| Shallow snapshot at the end state (4 heads) | 18,818,735 B; loaded back it holds all 54,020 changes (`shallow_since` = `0@1`, peer 1's first change): no history dropped | n/a (no history truncation) |
| Shallow snapshot after one more local commit (1 head) | 7,627,567 B; loaded back it holds 1 change. The same 7,627,567 B without commit messages | n/a |
| Changes in the document | 54,020 (3,388 without messages) | 53,639 |
| Cold load (decode) | 38 ms | 3,648 ms |
| Cold load to first read by id | 122 ms | 3,648 ms |
| Load repeated 5 times, min / median / max | 113 / 131 / 166 ms | 3,343 / 3,462 / 3,659 ms |
| Other Automerge load paths | | `load_unverified_heads` 3,618 ms; loading the uncompressed form 3,478 ms |
| Working set after load + first read | 42.7 MB (+38.2) | 47.0 MB (+43.1) |
| Working set after reading every item | 51.9 MB | 48.7 MB |
| Working set after 1,000 commands | 74.2 MB | 129.8 MB |
| Full runtime index build | 74 ms | 169 ms |
| Commit + export p50 / p95 / p99 / max | 0.019 / 0.036 / 0.064 / 0.53 ms | 0.068 / 0.144 / 0.36 / 3.04 ms |
| Average update blob for one single-field command | 240 B | 261 B |
| Build of the whole history (4 replicas, 54,800 commands, includes sync) | 7.5 s | 129 s |

Run-to-run spread seen on this host: Automerge cold load 3,343 to 5,353 ms over all 18 loads
(three runs of one cold load plus five repeats: a first run, the final run, the no-metadata run);
Loro load + first read 113 to 166 ms over the 12 loads in the two recorded runs below. The verdict
does not depend on this noise.

The history is the larger part of Loro's snapshot: a shallow snapshot that keeps one change is
7,627,567 B, so the 54,020 changes account for about 11,191,054 of the 18,818,621 B (59 %), and
the 3,388 merged changes without commit messages for about 8,066,990 of 15,694,557 B (51 %). A
shallow snapshot taken at the fixture's end state drops none of it: the four peers wrote
concurrently in every round, so the latest change that every other change follows is peer 1's
first one (`0@1`). The state-only export behaves the same way (18,941,574 B at the end state,
7,627,566 B after the extra commit, with the same change counts).

### Incremental export and import, 10,000-item base

| Ops | Library | One blob: size / export / import | N blobs in order: import | N blobs reversed, each twice, then again in order |
|---|---|---|---|---|
| 1 | Loro | 283 B / 0.34 ms / 0.51 ms | 0.24 ms | 0.27 ms |
| 1 | Automerge | 363 B / 0.12 ms / 4.45 ms | 5.86 ms | 4.24 ms |
| 100 | Loro | 15,030 B / 0.53 ms / 1.53 ms | 1.63 ms | 3.77 ms |
| 100 | Automerge | 26,555 B / 1.59 ms / 225.68 ms | 40.20 ms | 281.31 ms |
| 10,000 | Loro | 1,528,745 B / 10.95 ms / 113.84 ms | 157.13 ms | 230.34 ms |
| 10,000 | Automerge | 2,685,988 B / 80.06 ms / 22,311 ms | 1,052 ms | **109,947 ms** |

Every cell ended with the receiver equal to the sender. The Automerge rows use the spike's strict
import (`parse_update` + `apply_changes`, see Robustness); the per-command rows were not repeated through
the unchecked path. Automerge's import of one 10,000-change
blob costs 18 to 22 s (and 39.7 s through the unchecked `load_incremental`), and delivering
10,000 blobs in reverse order, each twice, took 110 s, so a relay that delivers out of order would
stall an Automerge client. Loro buffers changes whose dependencies are missing
and applies them when they arrive.

### Raw output: Loro (`loro_spike.exe all --dir run-loro > final-loro.txt 2>&1; echo "loro exit $?" >> final-loro.txt`)

```text
== build (loro) ==
plan generated in 128 ms
peers = 4, rounds = 48, seed = 1, per-command metadata = true
items = 10000, items with description = 3044 (9198 KB of text)
commands = 54800, edits = 225802 (field sets in edit rounds = 75967, description splices = 1786, moves = 5005 [re-parents 1521, reorders 3484])
history built in 7.5 s; all 4 replicas converged to the same state
update blobs exchanged = 192 (21.48 MB total)
items in document = 10000, schema_version = Some(1), changes = 54020
snapshot = 18818621 bytes (17.95 MB)
snapshot + zstd-3 = 12100090 bytes (11.54 MB)
snapshot + zstd-19 = 10611196 bytes (10.12 MB)
shallow snapshot at the end state (heads = 4, changes = 54020; loaded back: changes = 54020, shallow_since = Frontiers([0@1])) = 18818735 bytes (17.95 MB)
state-only snapshot at the end state (heads = 4, changes = 54020; loaded back: changes = 54020, shallow_since = Frontiers([0@1])) = 18941574 bytes (18.06 MB)
shallow snapshot after one more local commit (heads = 1, changes = 54021; loaded back: changes = 1, shallow_since = Frontiers([0@99])) = 7627567 bytes (7.27 MB)
state-only snapshot after one more local commit (heads = 1, changes = 54021; loaded back: changes = 1, shallow_since = Frontiers([0@99])) = 7627566 bytes (7.27 MB)
all updates (from empty) = 22486180 bytes (21.44 MB)
wrote run-loro\snapshot.bin

== load (loro) ==
read snapshot file (17.95 MB): 19.0 ms
cold load (decode snapshot): 37.6 ms
first read of one task by id (includes any lazy id lookup build): 84.8 ms (title "migration status release client due field task calendar")
cold load to first read: 122.4 ms
resident memory (working set): before 4.6 MB, after load + first read 42.7 MB, delta 38.2 MB; private/commit 0.9 -> 38.0 MB
full runtime index build (refresh): 74.0 ms; working set afterwards 43.3 MB
reading every item (full view of 10000 items): 262.3 ms; working set afterwards 51.9 MB (private/commit 49.9 MB)
repeated load + first read x5: min 112.8 ms, median 130.5 ms, max 166.3 ms

== single-field command latency (loro) ==
commands measured = 1000, average update blob = 240 bytes
working set after the run 74.2 MB (private/commit 71.5 MB)
commit (apply): p50 0.015 ms, p95 0.030 ms, p99 0.044 ms, max 0.259 ms
incremental export: p50 0.004 ms, p95 0.006 ms, p99 0.017 ms, max 0.275 ms
commit + export: p50 0.019 ms, p95 0.036 ms, p99 0.064 ms, max 0.534 ms

== incremental export / import (loro) ==
-- 1 ops (one single-field command each) --
one blob: 283 bytes; export 0.34 ms; import 0.51 ms; state equals sender: true
same blob through the library's own unchecked import: 0.22 ms; state equals sender: true
1 per-command blobs (283 bytes total) in order: import 0.24 ms; state equals sender: true
1 per-command blobs reversed, each delivered twice, then all again in order (3 deliveries): import 0.27 ms; state equals sender: true
-- 100 ops (one single-field command each) --
one blob: 15030 bytes; export 0.53 ms; import 1.53 ms; state equals sender: true
same blob through the library's own unchecked import: 2.60 ms; state equals sender: true
100 per-command blobs (24393 bytes total) in order: import 1.63 ms; state equals sender: true
100 per-command blobs reversed, each delivered twice, then all again in order (300 deliveries): import 3.77 ms; state equals sender: true
-- 10000 ops (one single-field command each) --
one blob: 1528745 bytes; export 10.95 ms; import 113.84 ms; state equals sender: true
same blob through the library's own unchecked import: 103.12 ms; state equals sender: true
10000 per-command blobs (2484326 bytes total) in order: import 157.13 ms; state equals sender: true
10000 per-command blobs reversed, each delivered twice, then all again in order (30000 deliveries): import 230.34 ms; state equals sender: true

loro exit 0
```

### Raw output: Loro without per-command commit messages (`for s in "build --no-meta" load commands; do loro_spike.exe $s --dir nometa-loro; echo "[$s exit $?]"; done`)

```text
== build (loro) ==
plan generated in 146 ms
peers = 4, rounds = 48, seed = 1, per-command metadata = false
items = 10000, items with description = 3044 (9198 KB of text)
commands = 54800, edits = 225802 (field sets in edit rounds = 75967, description splices = 1786, moves = 5005 [re-parents 1521, reorders 3484])
history built in 7.4 s; all 4 replicas converged to the same state
update blobs exchanged = 192 (13.35 MB total)
items in document = 10000, schema_version = Some(1), changes = 3388
snapshot = 15694557 bytes (14.97 MB)
snapshot + zstd-3 = 10051982 bytes (9.59 MB)
snapshot + zstd-19 = 8410312 bytes (8.02 MB)
shallow snapshot at the end state (heads = 4, changes = 3388; loaded back: changes = 3388, shallow_since = Frontiers([0@1])) = 15694671 bytes (14.97 MB)
state-only snapshot at the end state (heads = 4, changes = 3388; loaded back: changes = 3388, shallow_since = Frontiers([0@1])) = 15817510 bytes (15.08 MB)
shallow snapshot after one more local commit (heads = 1, changes = 3389; loaded back: changes = 1, shallow_since = Frontiers([0@99])) = 7627567 bytes (7.27 MB)
state-only snapshot after one more local commit (heads = 1, changes = 3389; loaded back: changes = 1, shallow_since = Frontiers([0@99])) = 7627566 bytes (7.27 MB)
all updates (from empty) = 13961399 bytes (13.31 MB)
wrote nometa-loro\snapshot.bin
[build --no-meta exit 0]
== load (loro) ==
read snapshot file (14.97 MB): 13.4 ms
cold load (decode snapshot): 48.0 ms
first read of one task by id (includes any lazy id lookup build): 90.1 ms (title "migration status release client due field task calendar")
cold load to first read: 138.1 ms
resident memory (working set): before 4.5 MB, after load + first read 39.7 MB, delta 35.2 MB; private/commit 0.9 -> 35.2 MB
full runtime index build (refresh): 88.9 ms; working set afterwards 40.1 MB
reading every item (full view of 10000 items): 284.0 ms; working set afterwards 49.1 MB (private/commit 46.2 MB)
repeated load + first read x5: min 114.2 ms, median 128.6 ms, max 146.4 ms
[load exit 0]
== single-field command latency (loro) ==
commands measured = 1000, average update blob = 240 bytes
working set after the run 68.6 MB (private/commit 65.6 MB)
commit (apply): p50 0.018 ms, p95 0.036 ms, p99 0.051 ms, max 0.194 ms
incremental export: p50 0.005 ms, p95 0.008 ms, p99 0.010 ms, max 0.167 ms
commit + export: p50 0.024 ms, p95 0.044 ms, p99 0.060 ms, max 0.361 ms
[commands exit 0]
```

### Raw output: Automerge (`build`, `load`, `commands`, each in its own process)

```text
== build (automerge) ==
plan generated in 122 ms
peers = 4, rounds = 48, seed = 1, per-command metadata = true
items = 10000, items with description = 3044 (9198 KB of text)
commands = 54800, edits = 225802 (field sets in edit rounds = 75967, description splices = 1786, moves = 5005 [re-parents 1521, reorders 3484])
history built in 129.3 s; all 4 replicas converged to the same state
update blobs exchanged = 192 (28.36 MB total)
items in document = 10000, schema_version = Some(1), changes = 53639
snapshot = 6036548 bytes (5.76 MB)
snapshot + zstd-3 = 6036695 bytes (5.76 MB)
snapshot + zstd-19 = 6036129 bytes (5.76 MB)
save_nocompress = 24421735 bytes (23.29 MB)
save_after(&[]) (all changes) = 29741926 bytes (28.36 MB)
sibling pairs with an identical rank (order falls back to item id) = 1369
wrote run-am\snapshot.bin

== load (automerge) ==
read snapshot file (5.76 MB): 14.6 ms
cold load (decode snapshot): 3648.3 ms
first read of one task by id (includes any lazy id lookup build): 0.1 ms (title "migration status release client due field task calendar")
cold load to first read: 3648.4 ms
resident memory (working set): before 3.9 MB, after load + first read 47.0 MB, delta 43.1 MB; private/commit 0.7 -> 44.3 MB
full runtime index build (refresh): 168.5 ms; working set afterwards 49.0 MB
reading every item (full view of 10000 items): 1247.3 ms; working set afterwards 48.7 MB (private/commit 46.0 MB)
repeated load + first read x5: min 3343.1 ms, median 3462.2 ms, max 3658.6 ms
load variant: load_unverified_heads (skips the head-hash check): 3618.3 ms
load variant: load of the save_nocompress output (24421735 bytes): 3477.5 ms

== single-field command latency (automerge) ==
commands measured = 1000, average update blob = 261 bytes
working set after the run 129.8 MB (private/commit 127.5 MB)
commit (apply): p50 0.057 ms, p95 0.131 ms, p99 0.337 ms, max 3.006 ms
incremental export: p50 0.010 ms, p95 0.018 ms, p99 0.022 ms, max 0.051 ms
commit + export: p50 0.068 ms, p95 0.144 ms, p99 0.355 ms, max 3.040 ms

am exit
```

### Raw output: Automerge without per-command commit messages

```text
== build (automerge) ==
plan generated in 89 ms
peers = 4, rounds = 48, seed = 1, per-command metadata = false
items = 10000, items with description = 3044 (9198 KB of text)
commands = 54800, edits = 225802 (field sets in edit rounds = 75967, description splices = 1786, moves = 5005 [re-parents 1521, reorders 3484])
history built in 111.8 s; all 4 replicas converged to the same state
update blobs exchanged = 192 (20.19 MB total)
items in document = 10000, schema_version = Some(1), changes = 53639
snapshot = 4563827 bytes (4.35 MB)
snapshot + zstd-3 = 4563938 bytes (4.35 MB)
snapshot + zstd-19 = 4563423 bytes (4.35 MB)
save_nocompress = 15983342 bytes (15.24 MB)
save_after(&[]) (all changes) = 21171785 bytes (20.19 MB)
sibling pairs with an identical rank (order falls back to item id) = 1369
wrote nometa-am\snapshot.bin

== load (automerge) ==
read snapshot file (4.35 MB): 14.5 ms
cold load (decode snapshot): 4537.7 ms
first read of one task by id (includes any lazy id lookup build): 0.1 ms (title "migration status release client due field task calendar")
cold load to first read: 4537.9 ms
resident memory (working set): before 3.9 MB, after load + first read 38.0 MB, delta 34.1 MB; private/commit 0.7 -> 34.7 MB
full runtime index build (refresh): 223.3 ms; working set afterwards 39.8 MB
reading every item (full view of 10000 items): 1717.0 ms; working set afterwards 40.2 MB (private/commit 37.6 MB)
repeated load + first read x5: min 3935.4 ms, median 5014.6 ms, max 5259.4 ms
load variant: load_unverified_heads (skips the head-hash check): 3751.0 ms
load variant: load of the save_nocompress output (15983342 bytes): 3989.9 ms

== single-field command latency (automerge) ==
commands measured = 1000, average update blob = 261 bytes
working set after the run 119.4 MB (private/commit 117.0 MB)
commit (apply): p50 0.092 ms, p95 0.200 ms, p99 0.481 ms, max 4.268 ms
incremental export: p50 0.018 ms, p95 0.022 ms, p99 0.040 ms, max 0.101 ms
commit + export: p50 0.110 ms, p95 0.220 ms, p99 0.505 ms, max 4.347 ms

```

### Raw output: Automerge `sync` (full run; binary built before `--only-batch` existed, same import path)

```text
== incremental export / import (automerge) ==
-- 1 ops (one single-field command each) --
one blob: 363 bytes; export 0.12 ms; import 4.45 ms; state equals sender: true
1 per-command blobs (363 bytes total) in order: import 5.86 ms; state equals sender: true
1 per-command blobs reversed, each delivered twice, then all again in order (3 deliveries): import 4.24 ms; state equals sender: true
-- 100 ops (one single-field command each) --
one blob: 26555 bytes; export 1.59 ms; import 225.68 ms; state equals sender: true
100 per-command blobs (26555 bytes total) in order: import 40.20 ms; state equals sender: true
100 per-command blobs reversed, each delivered twice, then all again in order (300 deliveries): import 281.31 ms; state equals sender: true
-- 10000 ops (one single-field command each) --
one blob: 2685988 bytes; export 80.06 ms; import 22311.13 ms; state equals sender: true
10000 per-command blobs (2685988 bytes total) in order: import 1052.52 ms; state equals sender: true
10000 per-command blobs reversed, each delivered twice, then all again in order (30000 deliveries): import 109947.12 ms; state equals sender: true
exit 0
```

### Raw output: `sync --only-batch`, both libraries (adds the unchecked import of the same blob)

```text
== incremental export / import (loro) ==
-- 1 ops (one single-field command each) --
one blob: 283 bytes; export 0.16 ms; import 0.43 ms; state equals sender: true
same blob through the library's own unchecked import: 0.44 ms; state equals sender: true
-- 100 ops (one single-field command each) --
one blob: 15030 bytes; export 0.49 ms; import 2.76 ms; state equals sender: true
same blob through the library's own unchecked import: 2.52 ms; state equals sender: true
-- 10000 ops (one single-field command each) --
one blob: 1528745 bytes; export 12.18 ms; import 111.84 ms; state equals sender: true
same blob through the library's own unchecked import: 108.42 ms; state equals sender: true
```

```text
== incremental export / import (automerge) ==
-- 1 ops (one single-field command each) --
one blob: 363 bytes; export 0.16 ms; import 5.53 ms; state equals sender: true
same blob through the library's own unchecked import: 4.28 ms; state equals sender: true
-- 100 ops (one single-field command each) --
one blob: 26555 bytes; export 1.68 ms; import 245.83 ms; state equals sender: true
same blob through the library's own unchecked import: 258.42 ms; state equals sender: true
-- 10000 ops (one single-field command each) --
one blob: 2685988 bytes; export 89.92 ms; import 18300.72 ms; state equals sender: true
same blob through the library's own unchecked import: 39711.50 ms; state equals sender: true
```

## Failure scenarios (tests in `spikes/crdt/tests/`)

The scenarios are written once against the `Replica` trait (`src/scenarios.rs`) and run on both
libraries. `cargo test` in `spikes/crdt/` passes: 4 unit tests, 11 Automerge tests, 11 Loro tests.

| Scenario | Loro | Automerge (items are map entries, tree = `parent` + `rank`) |
|---|---|---|
| Two peers move task T to different parents (and edit its title / status) | Converges; T exists once; parent is one of the two targets; both field edits kept; no cycle | Converges; T exists once; parent is last-writer-wins; both field edits kept |
| A moves X under Y, B moves Y under X | Converges; exactly one move takes effect, the other is ineffective; no cycle; nothing lost except the losing move | Converges **to a cycle**: X.parent = Y and Y.parent = X, both unreachable from the project. Nothing is lost, but the state is invalid until merge normalization breaks the cycle (ARCHITECTURE.md section 4) |
| A soft-deletes T (`deleted_at` field) while B edits title and description | Converges; tombstone, title and description edit all kept | Same |
| A hard-deletes T (native tree delete) while B edits it and creates a child under it | Converges; T is hidden, B's title edit survives inside the deleted node; the child is hidden (deleted subtree), not lost | not applicable (no tree delete) |
| Two peers append a first child concurrently | Not run as a separate test; the 10,000-item history contains concurrent appends and converges | Converges; both compute the same rank, so order falls back to the item id. 1,369 sibling pairs with an identical rank exist in the 10,000-item history |
| Children-list emulation of a move (delete from list, insert into another), rather than `parent` + `rank` | not needed | The node ends up in two lists (E1, E2, E3 hold 0, 1, 1 entries). This is why the Automerge model uses fields, and why it then has no tree invariant |

## Attribution

Test `attribution_is_readable_per_field_write` (both libraries): on one peer, in sequence, a human
creates an item, "Claude via MCP" sets `status`, the human sets `status` again, Claude sets
`priority`, all within one second. Each write to a field is read back with its author, client and
millisecond timestamp, in order, and the same after a snapshot round trip.

- **Loro:** `export_json_updates_without_peer_compression` yields every change with its commit
  message and every map write with its container; mapping a field write to its change is a filter
  over that JSON. The library's own timestamp is a whole number of seconds (so two commands in one
  second share it), and a commit made after loading a snapshot gets no wall-clock time unless
  `set_record_timestamp(true)` is called again (the new change inherits the previous timestamp;
  test `record_timestamp_is_not_persisted_and_timestamps_are_seconds`). Keel therefore stores
  `ts_ms` in the commit message and passes the second as the explicit commit timestamp. The
  fractional-index setting, in contrast, is persisted in the snapshot.
- **Loro merging:** consecutive commits of one peer with an identical message merge into one
  `Change`; a distinct message per command keeps one `Change` per command (test
  `identical_commit_messages_merge_into_one_change`). The `cmd_id` in the message provides that.
- **Automerge:** the commit message and `with_time` (seconds) work the same way. The native
  `Author` is per document handle: `set_author` allocates a fresh random actor id whenever the
  author changes (the source carries a "re-use old actors" TODO), so alternating human and agent
  commands on one peer create one actor per switch (test
  `native_authors_open_a_new_actor_on_every_switch`: 6 switches, 6 actors). The spike therefore
  uses the commit message for both libraries.
- **Cost of per-command metadata:** the JSON message is about 150 bytes per command. It adds 3.0 MB
  (20 %) to the Loro snapshot (14.97 to 17.95 MB) and 1.4 MB (32 %) to the Automerge snapshot
  (4.35 to 5.76 MB), and turns Loro's 3,388 merged changes into 54,020. Load time and latency did
  not move beyond the run-to-run spread (Loro 138 ms without vs 122 ms with messages, p95 0.044 vs
  0.036 ms).

## Robustness

Tests `truncated_and_bit_flipped_update_blobs_return_errors_and_never_panic` and
`truncated_and_bit_flipped_snapshots_return_errors_and_never_panic`: every truncation of the blob
(all lengths from 0) and a bit flip at every byte position, plus every bit of the first 32 bytes,
are imported inside `catch_unwind`, into a receiver that already holds the base state. For each
accepted variant the test compares the resulting document with the intact result and with the state
before the import.

| Case | Variants | Panics | Rejected | Accepted | Rejected but state changed |
|---|---|---|---|---|---|
| Loro, update blob | 1,586 (665 truncations, 921 bit flips) | 0 | 1,478 | 108, all identical to the undamaged import (bit flips in blob bytes 4..16, which Loro does not check) | 0 |
| Loro, snapshot | 2,560 | 0 | 2,452 | 108, same | n/a |
| Automerge, update blob, plain `load_incremental` | 2,164 | 0 | **0** | **2,164**: 860 silently ignored, 1,304 partially applied | 0 |
| Automerge, update blob, strict wrapper (`parse_update`) | 2,164 | 0 | 2,161 | 3, all truncations exactly between two changes (a well-formed shorter blob) | 0 |
| Automerge, snapshot (`AutoCommit::load` + empty-file check) | 1,798 | 0 | 1,798 | 0 | n/a |

Plain `AutoCommit::load_incremental` logs a warning and returns `Ok` after skipping chunks it cannot
parse, and a zero-length input is accepted as an empty document. A strict
`load_with_options(OnPartialLoad::Error)` rejects chunks whose dependencies are not in the scratch
document, so it cannot validate an update blob. The spike's wrapper splits the blob into chunks
(magic, checksum, type, LEB128 length), parses each with `Change::try_from`, compares the header
checksum with the change hash, and applies the changes with `apply_changes` (which queues missing
dependencies). Automerge update blobs have no outer length or checksum, so a truncation at a chunk
boundary cannot be told from a shorter blob; storage or the relay would need its own framing.

A Loro blob starts with 4 magic bytes, a 16-byte checksum field and 2 mode bytes. For its current
formats Loro computes an xxh32 checksum over everything from byte 20 to the end and compares it with
the last 4 bytes of the checksum field (`checksum[12..16]`, blob bytes 16..20;
`verify_checksum`, `loro-internal-1.20.0/src/encoding.rs:383`). Blob bytes 4..16 are read by no
check, which is where the 108 accepted variants are: 12 bytes, each flipped once in the per-byte
pass and once per bit in the first-32-bytes pass (12 x 9 = 108). Every truncation and every other
flip was rejected, and no accepted variant changed the result. (Listing every accepted variant,
by lifting the limit of five examples in `run_variants` for one run of
`cargo test --test loro truncated -- --nocapture`, showed byte positions 4 to 15 only and no
truncation, for both the update blob and the snapshot.) "Accepted" therefore means: the
receiver ends up exactly where the undamaged blob would have put it, and the damage goes unnoticed.
Loro's check is thus not a byte-level integrity check of a stored record, and it is one 32-bit hash
that the test exercised only with single-bit flips and truncations. A stored record needs its own
checksum over the whole blob if Keel wants to know that the bytes on disk are the bytes it wrote
(ADR-0014).

## Rust mapping effort

Lines of code in the two implementations of the same trait, after `cargo fmt`:

| | Loro | Automerge |
|---|---|---|
| Whole implementation file | 397 lines (`loro_impl.rs`) | 459 lines (`automerge_impl.rs`) |
| Command application (`apply_inner`) | 56 | 66 |
| Reading the whole state (`view`) | 43 | 40 |
| Field history (`field_history`) | 38 | 24 |
| Tree emulation: sibling index (`rebuild_siblings`, `children_of`, `rank_for`) | 0 (native tree) | 38 |
| Fractional keys (`fractional.rs`, without tests) | 0 (native) | 46 |
| Strict update import (`parse_update`) | 0 (checksummed blobs) | 37 |
| Cycle normalization after merge | 0 (native) | not written; needed |
| Benchmark-only helpers (size figures, diagnostics, load variants) | 56 | about 40 |

Automerge needs roughly 120 lines of tree and import machinery that Loro gets from the library, plus
a merge-normalization pass that was not written. `autosurgeon` was not used: it maps Rust structs to
maps and lists, which does not help with the tree or rank logic.

## Findings Keel must design for

Loro (the chosen library):

1. **Snapshots are large for this fixture, and most of that is history:** 17.95 MB (14.97 MB
   without commit messages), three times Automerge's, and they compress only to 11.5 MB with zstd-3.
   A shallow snapshot that keeps one change is 7.27 MB, so the history is about 59 % of the snapshot
   (51 % without commit messages). A shallow snapshot drops history only up to the latest version
   that every change in the document either precedes or follows. With concurrent writers that
   version can be the first change of the document: at this fixture's end state (4 heads) it was,
   and the shallow export kept all 54,020 changes. One local commit made after importing every
   other peer's changes creates such a version; a shallow export right after it kept 1 change.
   A shallow document rejects any later update that depends on history before its start
   (`ImportUpdatesThatDependsOnOutdatedVersion`, `loro-internal-1.20.0/src/loro.rs:1360`,
   `loro-common-1.20.0/src/error.rs:92`; not exercised by a test here), and a change concurrent
   with the start version depends on such history by definition, so compacting this way is safe
   only when no peer still holds an undelivered change concurrent with that commit. Load is still
   122 ms, so the size is a disk and backup cost, not a latency cost.
2. **Memory is lazy and grows with use:** 42.7 MB after load, 51.9 MB after reading every item,
   74.2 MB after 1,000 commands. Well under 300 MB, but a long-running app should be re-measured.
3. **The Keel id to tree node lookup needs a runtime map:** building it is a scan (74 to 90 ms at
   10,000 items across the two recorded runs); `keel-index` or `keel-store` holds it.
4. **Timestamps are whole seconds and not recorded after load** unless `set_record_timestamp(true)`
   is called on every load and open. Keep `ts_ms` in the message.
5. **A distinct commit message per command** is required, or consecutive commands merge.
6. **A cycle-forming move is silently ineffective** on the losing replica; the user's move is lost
   without an error, so the UI should refresh from the document after a sync.
7. **Native tree delete hides the whole subtree**, including children created concurrently; Keel's
   soft deletion (tombstone field) avoids this, so keep using it and do not call `tree.delete` except
   for explicit compaction.
8. **Loro's own blob check does not cover the whole blob:** it compares only the last 4 of the 16
   checksum bytes in its header (`checksum[12..16]`, `encoding.rs:383`, xxh32) with a hash of
   everything after the 20th byte, so flips in blob bytes 4..16 are accepted without notice. In
   the test they left the result unchanged (108 of 1,586 damaged update blobs; the other 1,478 were
   rejected), but Keel cannot rely on Loro to tell it that a stored record is intact: the update-log
   record carries its own checksum over the whole blob (ADR-0014).

Automerge (not chosen), kept for the record: load time 3.3 to 5.4 s at 10,000 items regardless of
head verification or snapshot compression; import of one 10,000-change blob 18 to 22 s; reverse-order
delivery of 10,000 blobs 110 s; no move operation (cycles, rank ties); silent acceptance of damaged
update blobs through `load_incremental`.

## Design documents: confirmed, changed

- **ADR-0003:** moves from `proposed` to `accepted` with Loro 1.20.0 pinned to the exact version.
  The consequences are confirmed with measured detail (timestamps, message merging, peer IDs); the
  `UndoManager` point is left as is because undo is out of scope (Q8).
- **ADR-0014:** layout confirmed for Loro. Snapshot = `ExportMode::Snapshot`, update = `ExportMode::updates(&version)`
  per command, load = snapshot + `import` of the logged updates. Adjusted: update blobs for one
  command are about 240 bytes, so the one-file-per-command layout is replaced by append-only segment
  files with a length and a checksum over the whole blob per record, because Loro's own check leaves
  12 header bytes unchecked; zstd on the snapshot is optional. Compaction writes a full snapshot
  and keeps the history: history is about 59 % of the snapshot, but a shallow snapshot drops it
  only up to a single-head version, and is safe only when no peer holds undelivered concurrent
  changes. When Keel can establish that is left open (see Open points); ADR-0014 stays
  `proposed`.
- **open-questions.md Q1:** answered, Loro 1.20.0.
- **ARCHITECTURE.md section 4** already assumes Loro (tree + maps); confirmed, no change.
- **Not updated (outside this item's scope):** the status column of `docs/adr/README.md` still says
  `proposed` for ADR-0003.

## Open points

- **History compaction.** Dropping history would shrink the snapshot from 17.95 MB to 7.27 MB
  (7,627,567 B) at this size. It needs a version that every change in the document precedes or
  follows, and no peer holding an undelivered change concurrent with it. On one machine the
  compacting process can create such a version itself (import every peer's log, then commit), but
  the app, the CLI and the MCP server write concurrently through their own peers, so whether every
  other process has flushed and stopped writing at that moment depends on the process model
  (ADR-0012, #18); once sync lands (M6), any offline peer can hold such a change. This spike cannot
  decide when, or whether, Keel compacts history; ADR-0014 records the question.

## Limits of this spike

- One machine, one seed, one synthetic fixture; the host was not isolated from other jobs.
- Memory is the process working set, measured after load, after a full read and after 1,000 commands,
  not over a long session.
- The tree emulation for Automerge is one design (`parent` + `rank`); a different emulation would move
  the numbers for tree work but not the load time, which is in the library's document load.
- Not covered: multi-process writers (#18), rich-text marks, undo, the relay protocol, importing a
  late concurrent update into a shallow document, `autosurgeon`.

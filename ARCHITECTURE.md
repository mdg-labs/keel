# Keel architecture

This document describes how Keel is built: its layers, how data flows, the data model, how it is
prepared for sync, and how agents access it. Individual decisions and their reasons are in
[`docs/adr/`](docs/adr/README.md); where an accepted ADR and this document disagree, the ADR wins.
Open questions are collected in [`docs/open-questions.md`](docs/open-questions.md).

Status: M4 (Calendar and Gantt) on top of M3 (agent access), M2 (UI basics) and M1 (core). The core crates (`keel-domain`,
`keel-store`, `keel-index`, `keel-core`) implement the data model, persistence
([ADR-0014](docs/adr/0014-persistence-on-disk.md), accepted),
commands, queries, the index, history and merge normalization described below. The randomized
convergence tests of [ADR-0006](docs/adr/0006-convergence-tests.md) are in
`crates/keel-core/tests/convergence.rs`: replicas run random commands and exchange updates in a
random order, and the suite checks that they end with equal documents and equal query answers, that
the document keeps the domain invariants, and that the incrementally updated index equals a
rebuild. The Tauri shell opens the workspace remembered in `last-workspace.json` in the data
directory when the app starts, else the first one by folder name (and creates one when there is
none) and exposes the whole core to the UI through generated bindings: `core_execute` takes the
workspace a call is meant for and any core `Command`, and `core_query` the workspace and any `Query`
(a call for a workspace that is no longer the open one is refused as `workspace_changed` and runs
nothing), next to `workspace_info` (which opens the workspace again after a failed start and names
the person the app acts as) and `app_info`, with a `core-changed` event that carries the core's
change event. The window is a sidebar and a page, routed by `apps/desktop/src/routes/`: the home
page, which goes to the project and view that were open last (`home.tsx`); the list, the board, the
calendar and the Gantt chart of a project, with filters (`project.tsx`, `features/list/`,
`features/board/`, `features/calendar/`, `features/gantt/`; section 7); the settings of a
project (`settings/project.tsx`); search (`search.tsx`); the activity page (`activity.tsx`); the
trash, where deleted projects, items and views are restored (`trash.tsx`); and the settings of the
workspace: appearance, workflows, custom fields and people (`settings/`). The detail panel of the
open item is part of every route (`features/item-detail/`). The command palette and the keyboard
shortcuts (`features/commands/`), undo and redo (`features/undo/`) and the switch between workspaces
(`features/workspaces/`) are in the shell. The running app shows the changes other local processes
make to its workspace within a moment (section 3.3). The document also holds saved views, written by the
commands `CreateView`, `RenameView`, `UpdateView`, `ReorderView`, `DeleteView` and `RestoreView` and
read through `ListViews` and `GetView`; the sidebar lists the views of a project and the app saves,
renames, reorders, deletes and restores them (`features/views/`); a saved view of any of the four
kinds opens its page. It also holds dependencies between items, written by the commands
`AddDependency` and `RemoveDependency` and read through `ListDependencies`; the detail panel of an
item lists and edits its dependencies (`features/item-detail/dependencies/`) and the Gantt chart
draws them as links. Files can be attached to projects and items (commands `AddAttachment` and
`RemoveAttachment`, section 4); the detail panel of an item lists, adds, opens, saves and removes
its attachments (`features/item-detail/attachments/`), and the app does not show the attachments of
projects. The `keel` CLI
(`crates/keel-cli`) reads: workspaces, projects, tasks, search, workflows, fields, people, views
and history, creates and changes projects and tasks, and runs any other query or command of the
core given as JSON (`keel query`, `keel exec`), as text or as JSON (section 6). The `keel-mcp`
server (`crates/keel-mcp`) reads the same over stdio, as MCP tools, and creates and changes
projects and tasks (section 6). How to install and register them is in
[docs/agent-access.md](docs/agent-access.md). Workflows, fields, people and views have no write
subcommand of the CLI and no write tool of the MCP server (`keel exec` reaches them).

## 1. Goals and constraints

- **Local-first, single user first:** fully functional offline, no account, no server (M0–M5).
- **Windows first:** Tauri 2 on WebView2; developed natively on Windows ([ADR-0001](docs/adr/0001-app-shell-tauri.md)).
- **One source of truth:** a CRDT document per workspace; SQLite is a rebuildable index
  ([ADR-0002](docs/adr/0002-local-first-crdt-source-of-truth.md)).
- **One write path:** every change is a core command, whatever the client
  ([ADR-0004](docs/adr/0004-single-write-path.md)). Restoring a backup is not a change to a
  document but makes a workspace folder (section 8); it too exists only in the core.
- **Sync-ready from day one** ([ADR-0005](docs/adr/0005-sync-ready-data-model.md)), sync itself
  later through a dumb relay ([ADR-0007](docs/adr/0007-sync-via-dumb-relay.md)).
- **Agents are first-class clients:** a CLI and an MCP server on the same core, with their own
  identities ([ADR-0012](docs/adr/0012-agent-access-process-model.md)).

## 2. Layers

```mermaid
flowchart TB
  subgraph Clients
    UI["Desktop UI<br/>React + TS, coss ui<br/>apps/desktop/src"]
    CLI["keel CLI<br/>crates/keel-cli"]
    MCP["keel-mcp (stdio)<br/>crates/keel-mcp"]
  end
  subgraph Shell["Tauri shell (apps/desktop/src-tauri)"]
    TC["Tauri commands + events<br/>(generated TS bindings)"]
  end
  subgraph Core["keel-core: commands & queries"]
    CMD["Command handlers<br/>validate → commit → index → event"]
    QRY["Query handlers"]
    NORM["Merge normalization"]
  end
  DOM["keel-domain<br/>entities, IDs, rules (pure)"]
  STORE["keel-store<br/>CRDT document, persistence,<br/>migrations, attachments"]
  IDX["keel-index<br/>SQLite: schema, rebuild,<br/>queries, FTS5"]
  DISK[("Workspace folder<br/>snapshot + update logs<br/>attachments/ · index-vN.sqlite")]

  UI -->|invoke| TC --> CMD
  TC --> QRY
  CLI --> CMD
  CLI --> QRY
  MCP --> CMD
  MCP --> QRY
  CMD --> DOM
  CMD --> STORE
  CMD --> IDX
  QRY --> IDX
  QRY --> STORE
  NORM --> STORE
  STORE --> DISK
  IDX --> DISK
```

| Crate / package | Responsibility | May depend on |
|---|---|---|
| `keel-domain` | Entity types, IDs (UUIDv7), validation, status workflow and custom field rules, hierarchy rules, filter AST. Pure: no I/O, no clock, no randomness (injected). | – |
| `keel-store` | The CRDT document: mapping entities to containers, schema version, migrations, persistence (snapshot + per-peer update logs), peer ID allocation, attachment store, export of updates. | `keel-domain`, CRDT library |
| `keel-index` | SQLite index: schema and version, full rebuild from the document, incremental update from changed entity IDs, filter/sort queries compiled from the filter AST, FTS5 search, history table. It reads the document only through a read trait defined in `keel-domain`, which `keel-store` implements and `keel-core` passes in. | `keel-domain`, `rusqlite` (bundled, FTS5) |
| `keel-core` | The public API: `Core::open(workspace)`, `execute(AuthorContext, Command)`, `query(Query)`, `export_json(scope)`, `export_csv(project)`, `plan_csv_import(project, source, options)` and `apply_csv_import(author, plan)`, change subscription, `export_updates_since` / `import_updates`, and `restore(data_dir, file, options)`, which makes a workspace from a backup. Orchestrates domain validation, one CRDT commit per command, index update, events. Merge normalization. | `keel-domain`, `keel-store`, `keel-index` |
| `apps/desktop/src-tauri` | Tauri app: window, plugins, two generic Tauri commands (`core_execute` for every core `Command`, `core_query` for every `Query`), each naming the workspace the call is meant for, which the shell checks against the open one, and a start/retry command of its own, event forwarding, binding generation. No business rules. | `keel-core` only |
| `keel-cli` | `keel` binary: parses arguments, builds commands/queries, prints human or JSON output. | `keel-core` only |
| `keel-mcp` | `keel-mcp` binary: stdio MCP server; the read tools are core queries, the write tools core commands. | `keel-core` only |
| `apps/desktop/src` | React UI: routes, views, components (coss ui), TanStack Query over the generated bindings. Never touches storage. | generated bindings |

The dependency rule ("adapters depend on `keel-core` only") is checked in CI by inspecting
`cargo metadata`, so a stray `keel-store` dependency in an adapter fails the build.

## 3. Data flow

### 3.1 A write (any client)

```mermaid
sequenceDiagram
  participant C as Client (UI / CLI / MCP)
  participant K as keel-core
  participant D as keel-domain
  participant S as keel-store (CRDT)
  participant I as keel-index (SQLite)
  C->>K: execute(author, Command)
  K->>S: read current state
  K->>D: validate(command, state)
  alt invalid
    K-->>C: Err(validation error), nothing written
  else valid
    K->>S: apply ops, commit(meta: author, client, command, ts)
    S->>S: append update to peer log + fsync
    K->>I: update rows for changed entity IDs (one transaction)
    K-->>C: Ok(result, new version)
    K-->>C: change event (entity IDs, version) to subscribers
  end
```

- A command is acknowledged only after its CRDT update is durable
  ([ADR-0014](docs/adr/0014-persistence-on-disk.md)).
- The index is updated after the commit: the rows of the entities the command changed and the
  history rows of its commit, in one transaction together with the document version the index then
  reflects. That version is a version vector of the document (for each peer that has written, how
  much of its history the document holds, as bytes; not Loro's frontiers), compared byte for byte.
  If the process dies between the commit and the index update, the recorded version is one the
  document holds and has gone past, and the next open catches the index up from it (3.3).
- The local processes of a workspace (the app, the CLI, the MCP server) share one index file for
  each index schema version, `index-v<N>.sqlite`, and the version it records is the rule for who may use or write it: a process uses
  the file only when it records the version of its own document, brings it forward when it records
  an older version of that document, and leaves it alone when it records a version its document has
  not reached (it answers from its document, 3.2, until it has taken in the changes). A file another
  process already brought to this process's version is used as it is. The index is not per process:
  two processes that take in each other's changes do not rebuild it after one another. Every write
  checks in its own SQLite transaction that the file still records what the decision was made on,
  so a process that brought the file forward in between is not overwritten: the writer reads the
  record again and decides again (a bounded number of times, after which it leaves the file alone
  and answers from its document).
- An index update that fails never fails the command, which is durable. The core brings the index
  current at once (a catch-up from the recorded version, a full rebuild when that cannot be done);
  if that fails too, the index is unavailable and queries are answered from the document
  (see 3.2) until the next command that reaches the commit stage, import or open brings it current.
- Batch commands (multi-select edits) are still one commit.

### 3.2 A read

Queries are answered from the SQLite index or from the document. The index answers `Query::Items`
(filters, sorting and paging), `Query::Search`, `Query::ItemByKey`, `Query::ListProjects`,
`Query::ListChildren` without `include_deleted`, `Query::History` and `Query::Activity`; for the
lists and `ItemByKey` it decides which nodes are returned and in what order, and the nodes
themselves are read from the document. Every other query
(the workspace, peers, people, workflows, fields, one project or one item with its description,
`Query::Markers`, and `ListChildren` with `include_deleted`) reads the document.

When the index cannot answer for exactly the document version the core holds (it is unavailable, the
workspace is read-only, another process rewrote the file, or a read failed), the
answer is still the document's: `ListChildren`, `ListProjects` and `ItemByKey` read the document
directly (`ItemByKey` reads every node);
`Items` and `Search` run the same query on a temporary index built from the document in memory,
which costs a read of the whole document (and, for a search, the tokenizing of every title and
description); `History` and `Activity` run on a temporary in-memory index of the people and the
history, which walks the whole change log. The recorded version and the rows of one read are one
SQLite read transaction.

`Query::Items`, `Query::Search` and `Query::ListChildren` answer an `ItemPage`: the rows of the page
and `total`, the number of nodes the query matches whatever its page. A row is the node as stored
and the facts a client shows it by, so that the UI applies no rule of its own: `shown_status` (the
status of section 4.1 rows 1-2, which a filter on a status selects by), `shown_parent` (the parent,
or the nearest live ancestor when the parent is deleted; with `include_deleted` the parent in the
tree) and `project`. For `Items` and `Search` the page, the count and the facts of its rows are
statements of the one read transaction above, from the same expression the filters and sorts use
for the status; `ListChildren` and `GetItem` (which carries `shown_status` and `project` next to
its `parent`) take the same facts from the document.

**Tree order.** `SortKey::Tree` orders `Query::Items` depth-first through the tree: a node before what
is shown under it, the nodes under one node in their sibling order (which `MoveItem` sets and `rank`
does not follow), the projects in list order. A live node below a deleted one stands where
`ListChildren` lists it, after the own children of its nearest live ancestor; with `include_deleted`
every node stands where the tree keeps it. It is a sort key and not a query of its own, so that the
filter, the paging, the row facts and the document fallback are those of `Items`, and a client reads a
whole outline in as many reads as it has pages, whatever the number of parents (the Gantt chart does).
The order is computed when the query runs, by a recursive walk of the `parent_id` and `position`
columns that builds a sortable path for each node. No place in the tree is stored, so moving a subtree
writes no row for what is under it. A saved view cannot hold the key: the list, the one view that
applies a sort, offers no such order, so `CreateView` and `UpdateView` refuse it as they refuse a
sort by `deleted_at`. Every page of a tree-ordered query walks the whole tree. On 10,000 items under
1,000 parents (`benchmark_tree_order_with_10k_items` in `crates/keel-core/tests/query.rs`, release
build, Windows) the core took 480 to 590 ms for the outline in 10 pages, against 440 to 480 ms for
10 pages in rank order followed by one `ListChildren` for each of the 1,001 parents: the key does
not make the core faster, it takes the number of reads a client makes from one per parent to one per
page.

`Query::Search` is a full-text search over titles and descriptions (FTS5, tokenizer `unicode61` with
`remove_diacritics 2`, Q12). Each term of the text (a piece between whitespace or control
characters) is quoted and matched as a prefix: the tokens it is made of must follow one another in
the title or the description, and the last must begin a token. A node matches when every term is
found, the accents of Latin letters are ignored, nothing typed is query syntax, and text in a
script without spaces is not split into words. The best match comes first, then `rank`, then the
ID.

Each row of a search also carries `search`, where the text matched it, read from the index when the
query runs (FTS5 `highlight()`; nothing is stored for it, so the index version is unchanged): the
`title` ranges the tokenizer matched, and, when the description matched, an `excerpt` (about 140
UTF-16 code units of the description around the first match, its own `ranges`, and `cut_before` and
`cut_after` for the sides where the description goes on). A range is a start and an end in UTF-16
code units of the text it is about, the unit `String.prototype.slice` takes, not bytes or
characters; a word that the last term begins is marked whole. The rows of every other query have no
`search`.

`Query::ItemByKey` resolves a typed key to an item: the text is read as an item key after its ASCII
letters are upper-cased (anything else that is not an item key is "no item", not an error), and the
item is the one whose current key it is or, failing that, that held it earlier (`key_aliases`, which
`SetProjectKeyPrefix` fills when it changes a project's prefix and section 4.1 fills when it
renumbers the later of two items with the same key or gives an item the prefix its project holds,
Q6; an item's current key can be among its aliases). Items that are
deleted or shown nowhere are not candidates unless `include_deleted`, and the choice among the
candidates comes after: a current key before an alias, then the earlier by creation time and ID. It
answers `GetItem`'s `ItemDetail`.

`Query::Markers` lists the tolerated states of section 4.1 that a client shows with a marker
(misplaced, duplicate prefix, duplicate name, missing category, incomplete, dependency cycle). It is read from the
document on every call, never from the index.

The UI caches query results with TanStack Query and invalidates them on change events from the
core; an event that names no entity (a change another local process made, section 3.3) refetches
every mounted query and the workspace info.

### 3.3 Remote changes (other local processes through the store now, other devices later)

```mermaid
sequenceDiagram
  participant P as Other peer (CLI / device)
  participant K as keel-core
  participant S as keel-store
  participant N as Merge normalization
  participant I as keel-index
  participant U as UI
  P-->>K: update blob another replica exported (import_updates; the relay, later)
  K->>S: import (checked, idempotent, any order)
  S->>S: append the blob to this peer's log + fsync
  K->>N: normalize (reads the whole document)
  N->>S: repair commits if a domain rule broke (system author)
  K->>I: catch the index up from its recorded version
  K-->>U: change events (the import, then one per repair)
```

- The diagram is the path of a blob handed to `Core::import_updates`. Nothing outside tests calls
  it yet; the relay will. The changes of other local processes take the same path after the
  document changed, through `Core::take_in_local_changes` (below,
  [ADR-0012](docs/adr/0012-agent-access-process-model.md)).
- An import is not a command: the imported changes keep the authors, clients and command metadata
  their writers recorded, and the repairs that follow are system-authored commits
  ([ADR-0004](docs/adr/0004-single-write-path.md), implementation notes).
- Before the document changes, the blob is checked: it must be an update, must not hold another
  workspace's creation, must not raise the schema version beyond what this client understands
  (judged by the version the document would have, see section 4), and must apply whole. A blob that waits for changes the document lacks is refused.
- The changes of other local processes reach a process through the store, not through
  `import_updates`: when it opens the workspace (the store imports every peer's log), when a
  compaction takes in what other processes wrote, and when its caller asks it to look with
  `Core::take_in_local_changes`. They keep their original authors, and all three run the same
  normalization and index steps. The last is the one a running process uses to pick up the others'
  writes: the desktop app polls it (100 ms gave a median pickup of 61 to 88 ms at 0.1 ms per idle
  scan, ADR-0012) and the MCP server calls it before each tool call; the core starts no
  thread. It is an entry point of its own next to `import_updates` because another process's record
  is in that process's log already, so `import_updates` would store every record a second time, in
  the log of every running process. The store keeps how far it has read each log segment and reads
  only what was added; it imports complete records straight from the other peer's log without
  writing them to its own, so `Core::take_in_local_changes` appends nothing for them (repairs of
  normalization, and the rewrite of a schema version register that is low, are commits of this
  process as after an import). It flushes the segments it imported from before its next own append.
  A file that ends inside a record is an append that is not finished, whatever its size: nothing is
  imported from it and nothing is reported until it is whole. A read-only process holds no peer
  slot, so it reads the segments of its own peer as well. Damage stops the reading of that log only
  and is in the call's result; the reload of the logs that a compaction makes reports the damage it
  is the first to meet in the same way, through the next call that succeeds, also when the
  compaction then fails, and never repeats what an open, a scan or an earlier compaction reported.
  A call that finds nothing new sends no event and writes nothing.
  Records of a newer schema make the workspace read-only.
- The desktop shell looks about every 100 ms while a workspace is open (`look_for_changes` in
  `apps/desktop/src-tauri/src/state.rs`, started when a session opens and wired in
  `apps/desktop/src-tauri/src/lib.rs`): a thread of its own per open workspace calls
  `Core::take_in_local_changes`, and what the core announces reaches the UI as `core-changed`
  through the subscription that forwards every event of the workspace. A look never waits for the
  core: when a command or a query holds it, the look is skipped, not queued. The thread holds its
  session only while it looks, so a switch, a close or a retry ends it, and the session that
  replaces it starts one of its own. A look that fails leaves the workspace open, is reported once
  per cause and is repeated after a pause; a damaged foreign log is reported once, by the look
  that finds it. A core that a failure closed ends the thread without an event: the UI finds out
  with its next call, which is answered as `workspace_closed` and offers the retry that opens the
  workspace and starts the looking again.
- The event of changes taken in names no entity, so the UI refetches every mounted query
  (section 3.2) and reads the workspace info again, which is how a workspace that a newer Keel
  migrated becomes read-only on screen: the notice shows and the write controls are disabled
  without a restart. An editor that is open keeps what the user is typing, as for any change from
  elsewhere.
- An import that took in changes, a compaction that took in changes, and an open that finds the
  index recording another version than the document's bring it current once, after the repairs,
  from the version the file records: the history records of the commits the file lacks, and the
  entities whose state differs between the two versions as the merged document reads it (a write
  that wins against a concurrent one changes an entity that no record of its commit names), name
  the entities to write again, and the records are written themselves, in one transaction, so the
  cost grows with the commits taken in and not with the workspace (`Index::apply_changes`; the
  commits and entities are found by `WorkspaceDoc::history_since`). A file that records the document's version is used as it is, also
  when this process holds a handle on it from before, and one that records a version the document
  is behind is not written to. The index is rebuilt in full instead when the catch-up cannot be
  done safely: no completed rebuild, another index schema, a recorded version the document does
  not hold and is not behind, a change history cannot place, a commit that began before the recorded version, a
  commit that wrote the `peers` map while the index holds history rows of commits without
  metadata (it can change their author), a container the recorded version held that the commits
  took out of the document (a row another client wrote that a later write to the same key
  replaced), a tree node the recorded version held whose `id` the commits set again or that they
  bring back into the tree (a history record is placed by the container's path and the `id` of its
  node as the document holds them now, so the records of the commits that wrote to them belong
  elsewhere), or a failing step.

## 4. Data model sketch

One CRDT document per **workspace** ([ADR-0014](docs/adr/0014-persistence-on-disk.md)). The CRDT
library is Loro ([ADR-0003](docs/adr/0003-crdt-library.md)); the sketch below maps the document
onto Loro containers (tree + maps).

```mermaid
erDiagram
  WORKSPACE ||--o{ PERSON : has
  WORKSPACE ||--o{ PEER : "maps peer IDs"
  WORKSPACE ||--o{ WORKFLOW : defines
  WORKSPACE ||--o{ FIELD_DEF : defines
  WORKSPACE ||--o{ SAVED_VIEW : stores
  WORKSPACE ||--o{ NODE : "movable tree"
  NODE ||--o{ NODE : "parent of"
  WORKFLOW ||--o{ STATUS : "ordered statuses"
  NODE }o--|| STATUS : "status (items)"
  NODE }o--o{ PERSON : assignees
  NODE ||--o{ FIELD_VALUE : "custom values"
  FIELD_VALUE }o--|| FIELD_DEF : "typed by"
  NODE ||--o{ ATTACHMENT_REF : attachments
  NODE ||--o{ DEPENDENCY : "blocks / precedes"
```

**Document root**

| Key | Content |
|---|---|
| `meta` | `schema_version`, `schema_versions` (set, from version 4), `workspace_id`, `name`, `created_at/by`, `updated_at/by` |
| `people` | map `PersonId → { kind: human \| agent, display_name, email?, created_at/by, updated_at/by, deleted_at/by? }` |
| `peers` | map `PeerId` (decimal) `→ { person_id, client: app \| cli \| mcp, device_label, first_seen }` |
| `workflows` | map `WorkflowId → { name, statuses, transitions?, created_at/by, updated_at/by, deleted_at/by? }`; `statuses` is a map `StatusId → { name, category: todo \| in_progress \| done, color, rank, deleted_at/by? }`, read in `rank` order with ties broken by status ID; `transitions` is the optional allow-list, a list of `[from, to]` status ID pairs, absent when every move is allowed |
| `fields` | map `FieldId → { name, type, options, required, created_at/by, updated_at/by, deleted_at/by? }`; `options` is a map `OptionId → { name, rank, deleted_at/by? }`, read in `rank` order with ties broken by option ID |
| `tree` | movable tree of **nodes** (projects at the root, then epics, tasks, subtasks) |
| `views` | map `ViewId → { name, kind: list \| board \| gantt \| calendar, scope, filter, sort, group_by?, columns, rank, created_at/by, updated_at/by, deleted_at/by? }`; every property is a key of the row, so replicas that change different properties both keep their change; `scope`, `filter`, `sort`, `group_by` and `columns` are each one JSON text value: `scope` is `{"type":"workspace"}` or `{"type":"project","project":NodeId}`, `filter` the filter AST, `sort` a list of `{key, direction}`, `group_by` a tagged key (status, assignee, priority, kind, parent, custom field), absent for none, `columns` a list of tagged keys; two replicas that change the same one keep the later write whole. Read in `rank` order with ties broken by view ID; a row that cannot be read is reported beside the views, not dropped (one under a key that is not a view ID has no ID to report it by there, and is only in `Core::unreadable_rows`, section 4.1). Added by the migration from version 2 (`add-views`), which writes nothing but the version: a root map exists without being created |
| `dependencies` | map `DependencyId → { from, to, kind: finish_to_start, created_at, created_by, deleted_at/by? }`; `from` is the predecessor and `to` the successor, both node IDs, and `kind` is stored so that a later kind is an addition; every property is a key of the row. A command writes a dependency only between two items (epic, task or subtask, never a project) of one project, and never an item to itself (`keel_domain::check_ends`); a row read from the document is returned as stored even when it breaks that. `keel_domain::DependencyState` is computed from the two items' dates and never stored: `violated` when the successor's `start_date` is on or before the predecessor's `due_date`, `kept` when both are set and the start is after, `unscheduled` when either date is missing. The query `ListDependencies { project, include_deleted }` reads the document (not the index) and lists a project's dependencies by `(created_at, id)`, each with its two items and its state; a dependency belongs to the project its ends are in (one whose ends are in two projects belongs to neither); one that is deleted, or has an end that is deleted, shown nowhere (below a deleted project) or not an item the document holds, is left out unless `include_deleted`, and restoring the item brings it back without a write; of two live rows for one `(from, to)` pair (two replicas added it concurrently) the earlier by `(created_at, id)` is listed and the other is not; a row that cannot be read is reported beside the readable ones, in every answer (one under a key that is not a dependency ID only by `Core::unreadable_rows`, section 4.1). `AddDependency { from, to }` writes one new row and is refused for an end that is missing, deleted, shown nowhere or a project, for ends in two projects, for one item on itself, for a pair that has a live row, and for a dependency that would close a cycle among the live dependencies between shown items; `RemoveDependency { from, to }` writes the tombstone of every live row of the pair in one commit (two rows after a concurrent add) and makes no commit for a pair with no live row. Each is the other's inverse, so undo needs no restore command and a removed row stays in the document; a removal has no inverse when adding the pair back would be refused in the state it leaves (an end deleted since, or a cycle). Added by the migration from version 4 (`add-dependencies`), which writes nothing but the version: a root map exists without being created, so two replicas that migrate concurrently share one map |

**Node (tree item)** — stored as the tree node's metadata map:

| Field | Notes |
|---|---|
| `id` | UUIDv7; Loro's tree node IDs are not Keel IDs, so the store keeps a runtime map from this `id` to the tree node, rebuilt by scanning the tree after a load or an import (several nodes with one `id`: section 4.1) |
| `kind` | `project \| epic \| task \| subtask` |
| `title` | plain text |
| `description` | Markdown in a plain CRDT text container (task, epic, project); created on the first edit, absent while the description is empty; see Q9 |
| `key` | display key, e.g. `KEEL-42` (projects carry the prefix and counter; see Q6) |
| `next_item_number` | projects only: the number the project's next item gets (Q6) |
| `key_aliases` | earlier keys of an item, from a prefix change (`SetProjectKeyPrefix`) or a repair of section 4.1 (a duplicate key, a key under a stale prefix); they still resolve to it (Q6). An item's current key can be among them. A map from alias to `true`, merged as a set and read in key order |
| `status_id` | items only; must exist in the project's workflow (see normalization) |
| `workflow_id` | projects only: the workflow |
| `field_states`, `field_ids` | projects only: the enabled custom fields. `field_states` is a map from field ID to the field's rank (a fractional index) while it is enabled and `false` once it is disabled; an entry is never removed, so enabling and disabling different fields merge (section 4.1). `field_ids` is the list a project held them in up to schema version 5: nothing writes it from version 6, and it counts only for the fields `field_states` says nothing about. The enabled fields are, in display order, those, in list order, then the ones with a rank, by rank and then field ID; a field listed twice reads once |
| `assignee_ids` | set of person IDs: a map from person ID to `true` |
| `start_date`, `due_date` | ISO dates (date-only, no time zone) |
| `priority` | small enum |
| `rank` | fractional index string for manual order in lists and boards, independent of tree sibling order |
| `fields` | map `FieldId → { "type": <field type>, "value": <payload> }`, the type-tagged form `keel_domain::FieldValue::to_json` produces. One map entry per field, so concurrent edits to different fields both survive; a value written as another type than the field's current one is ignored when read (see 4.1) |
| `attachments` | list of `{ sha256, file_name, size, media_type, added_by, added_at }`; the bytes are in the attachment store (section 8), and a node names one content once, whatever the file name. `AddAttachment { node, sha256, file_name, media_type }` appends a reference to a live project or item, with the size of the stored content and the command's author and time; it is refused for a node that is missing, deleted or shown nowhere, a file name that is empty or holds a path separator, content the store does not hold, and content over 100 MiB (`MAX_ATTACHMENT_BYTES`), and it changes nothing for content the node has. `RemoveAttachment { node, sha256 }` deletes that content's entries and no other (an entry that is written again would bring back what another replica removed). Each is the other's inverse; a removal has none when the store does not hold the content. A reference whose content is missing reads like any other, and `Core::open_attachment` answers `Missing` for it |
| `created_at/by`, `updated_at/by`, `deleted_at/by` | authorship and tombstone |
| `deleted_with` | node ID of the ancestor whose deletion marked this node; absent when none |

An optional field (`status_id`, `priority`, a date, `deleted_at/by`, ...) is absent from the map
while it is unset. Nodes are never removed from the tree: a deleted node keeps its place and its
fields and carries `deleted_at/by` (ADR-0003 explains why Loro's own delete is not used).
Deleting an item also marks the live descendants it has at that moment with `deleted_with`, the ID
of the deleted item, in the same commit. A node is deleted when it has a tombstone of its own or a
mark. Restoring the item clears its tombstone and every mark in its project that names it, so
exactly the nodes it deleted come back and a descendant that was deleted on its own stays deleted.
Deleting a project marks nothing: a deleted project hides everything below it, and restoring it
shows that subtree again. The document schema version is 6; the migration from version 1
(`mark-descendants-of-deleted-nodes`) marks what hangs below a deleted item in a version-1
document, and leaves a node whose only deleted ancestor is a project unmarked; the migration from
version 2 (`add-views`) adds the `views` root map; the migration from version 3
(`record-schema-versions`) adds the `meta.schema_versions` set; the migration from version 4
(`add-dependencies`) adds the `dependencies` root map; the migration from version 5
(`add-field-states`) writes nothing but the version: the `field_states` map of a project is
created by the first command that needs it, and the `field_ids` list stays as it is.
The schema version of a document is the highest of the `meta.schema_version` register and the
members of the `meta.schema_versions` set, never the register alone. The register is one value
that the library resolves by last writer, so when two replicas migrate concurrently to different
versions it can read the lower of the two after they exchange commits; the set (a map from the
version to `true`, which each creation and each migration step writes in the commit that reaches
the version) merges as a union and its highest member never goes down. A document of version 3 or
below has no set, and its version is the register; a set that lacks the register's version does
not lower the version below the register. A client that opens a document whose version is above
what it understands opens it read-only. A writing open, an import and a compaction that find the
register below the version rewrite it in a commit of the system identity
(`repair:schema-register`), so that a client that reads only the register sees the version.

A pending migration does not run while an older build has the workspace open for writing: that
process would go on acknowledging edits it checked against a schema the document has left. Every
writing process holds, next to the lock of its peer slot, a lock file named after the schema version
its build writes (`writes-v<N>.lock`); a held slot without one for this build's version or a later
one belongs to an older build, which includes every build that records nothing. The open is then
read-only, writes nothing, indexes nothing, and refuses every change with a message that names the
older process; an open after that process has let go migrates, also while processes that were held
back are still open. No process is told anything.

An open that passes over a damaged snapshot, or one of another workspace, for an older one is
read-only in the same way, whether or not a migration is pending: the older snapshot can lack
acknowledged changes. It migrates and writes nothing, keeps the file it passed over, and every
client is told which file that is and that changes made after the older one may be missing. The app
does not open such a workspace when the older snapshot holds no person it could act as: its start
fails with that reason, while `keel` and `keel-mcp` still read it. Restoring a backup is the way
back to a workspace that can be written
([ADR-0014](docs/adr/0014-persistence-on-disk.md), point 7).

Nor can an older build start writing while a migration runs. Every build takes `workspace.lock`
shared before it reads the document, so an open with a migration pending holds it exclusively from
before it reads the document it migrates until the last step is flushed; `migration.lock` lets one
such open go at a time. A build that opens meanwhile waits and then finds the document migrated,
which is read-only for it, or is refused. A process that keeps its share of the lock and holds no
older writer's slot makes the migrating open fail, having written nothing, until it has let go.
Every other open takes the lock shared.

A process that cannot write the document for its schema version therefore stands aside: it keeps
no share of `workspace.lock` and takes one only while it reads the folder (taking in changes, a
backup), so a later build can migrate the workspace while it stays open. That is a process an
older build holds back, and one whose document is newer than its build, whether it opened the
workspace that way or met the newer schema while it was open. What keeps a restore from moving the
folder under it is a share of `held-back.lock`, which it holds while it is open and which only a
restore tries, exclusively (ADR-0014, point 7). A process that is read-only only because of a
damaged snapshot, or one of another workspace, keeps its share.

Before the first pending migration of a writing open runs, the store writes a backup of the
document as it was, so that a person can go back to the previous Keel version with a writable
workspace: `<data dir>/backups/<workspace id>/pre-schema-v<from>-<time>.keelbackup`, the backup
format of section 8 without attachments, records other processes wrote included. The step runs
only once that file is flushed; when it cannot be written, nothing is migrated and the open fails
with an error that names the reason. An open with no pending migration, and a read-only one,
writes none; a backup never replaces another and no code removes them
([ADR-0014](docs/adr/0014-persistence-on-disk.md), point 11).

Containers a map creates lazily (the description, and the collections above) are created as
mergeable children, so two peers that create one at the same time share a single container and
their later edits merge.

**Hierarchy rules** (domain, enforced by commands): projects are roots; epics live under projects;
tasks under projects or epics; subtasks under tasks. An item cannot move to another project in M1.
The tree's own sibling order is used for the outline (`SortKey::Tree`, section 3.2) and is set by
create and move commands; `rank` orders items in flat views and board columns and is set by the reorder command.

**Custom field types** (M1): text, number, date, single select, multi select, person, checkbox,
URL. Field definitions are soft-deleted; values of deleted fields stay in the document and are
hidden. A required field is enforced when an item is created and when a value is cleared; an
existing item without a value (the field became required later, or a merge produced it) is shown
as incomplete, never rejected. Changing a field's type is a migration-like command that converts or drops values
explicitly.

**History** is not stored separately: `keel-store` derives it from the CRDT change log and the
metadata each command's commit carries (command ID, author, client, command name, time), and the
index materializes it in its `history` table for the entity and activity views
(`Query::History`, `Query::Activity`, newest first).

- **The unit is a command's commit,** which Loro may store as several consecutive changes of one
  peer when it is large. A record is what one commit did to one entity (a command that changes a
  task and its project makes two) and is named by the peer and counter of the commit's first
  operation.
- **Field by field.** A record lists the fields the commit changed with their `old` and `new`
  values (the stored JSON, `null` for no value), taken from the CRDT's diff between the commit and
  the state its causal parents describe, so a record is the same on every replica and after a
  rebuild. The audit fields (`created_*`, `updated_*`, `deleted_*`) are not listed. A text (a
  description) or a list that changed has no values, only the number of characters or entries
  added and removed, so a description is never copied into history. A value whose JSON text is
  longer than 256 characters is cut to that length and ends in an ellipsis, and a record keeps at
  most 1,000 changes and ends in a change that counts the ones left out. A change to a project's
  `field_states` is listed field by field, as `field_ids.<field ID>` with `true` for enabled and
  `null` for not, and only for a field the commit enabled or disabled: each side of the commit
  reads as the field's entry there or, without one, as whether the `field_ids` list named the
  field there. A write of that list, which only an older version makes, is listed as `field_ids`
  with the stored old and new value. The commit that writes an entry need not hold the list, so
  history reads it only up to the size of one value (65,536, counted as the list, its entries and
  the bytes of its text: 1,771 field IDs). A change of `field_states` that would need a longer
  list is listed under `Unplaced`; reading the project has no such limit.
- **Attribution.** The author is the person the commit's metadata names, whichever peer wrote it,
  so imported changes keep their original authors and repairs and migrations show as the system
  person. A commit without readable metadata is attributed through the `peers` map, and one the
  `peers` map does not know either to the system person, marked unknown.
- **What history cannot place** (a container it does not know, a value of an unexpected shape or
  size, a commit that acts on a container nested deeper than it reads) is listed under an
  `Unplaced` record, not left out and not an error. A commit that removes or overwrites a very
  deeply nested structure written by another client can make the derivation cost time and memory
  that grow faster than the commit; Keel never writes such a structure, and an import refuses an
  update that holds one (section 4.1).

**Index schema** (`crates/keel-index/src/schema.rs`, index schema version 6):

- `index_meta`: one row with the index schema version and the document version the index reflects
  (bytes; absent until a rebuild has completed).
- `people`, `workflows`, `statuses`, `fields`, `field_options`: the entities items refer to. A
  status is keyed by its workflow and ID, and has an index on its ID alone.
- `nodes`: one row per node with its kind, key, title, parent, project, sibling position, workflow,
  status and the status's category, dates, priority, `rank`, a deleted flag with when and by whom
  (the node's own tombstone or a deletion mark), the node whose deletion mark it reads its tombstone
  from (`cascaded_from`, with a partial index on it: when that node's own deletion changes, the
  nodes it marked are written again), and its audit fields. `key_aliases`, `assignees`
  and `field_values` (one row per value that reads as a value of the field's current type; a multi
  select has a row per chosen option) belong to it.
  Indexes cover the parent and sibling position, the project and rank, the status, the key and
  the kind. The kind index serves the check that no row holds a kind outside the known ones: it
  seeks each gap between the known kinds, a few lookups instead of a scan of `nodes`.
  `key_aliases` has an index on the alias, `assignees` on the person and `field_values` on the
  field and the chosen option.
- `history`: one row per entity a commit changed, with the commit's peer (as text) and counter,
  Lamport time, command ID, time, author, client, attribution (`commit`, `peer` or `unknown`),
  command name, entity kind and ID, and the field changes as JSON. The author's kind is read from
  `people` when history is read. Two indexes serve it, one keyed on entity kind and ID and one on
  time; both end in the order history is read in, newest first, then by change and entity. A
  partial index on the attribution holds only the rows of commits without readable metadata, whose
  author the `peers` map names, so that asking whether there are any is a lookup.
- `nodes_fts`: FTS5 over title and description (tokenizer `unicode61 remove_diacritics 2`, prefix
  indexes for 2 to 4 characters). `search_rows` holds the rowid each node's entry is stored
  under, so an entry is found, replaced and deleted by rowid, not by a scan of the FTS table.

The index declares no foreign keys or uniqueness rules beyond a row's own identity: it mirrors the
document as it is, including states a command would refuse. What a deleted ancestor hides is found
when a query runs. A schema change bumps `INDEX_SCHEMA_VERSION`; the file is named after it, so the
next open finds none and builds one, and there are no index migrations. Builds of different versions
that have one workspace open therefore never replace each other's index. An open that may write
removes the files of earlier versions, and the `index.sqlite` of builds that did not name it by
version, once no other process holds a peer slot.

### 4.1 Merge normalization

The CRDT converges, but a merged state can violate domain rules that commands enforce locally.
Normalization (rules in `keel_domain::normalize`, the commits in `keel-core`) either **repairs**
with a system-authored commit or **tolerates** the state with a defined read-time interpretation.
Repairs must be deterministic so that every replica computes the same repair (or repairs are
idempotent when two replicas both apply them).

- **When it runs:** after every `Core::import_updates` that took in changes, in `Core::open`, and
  after a compaction that took in the changes of other processes; in each case before the index is
  brought current, so a repair costs no second index update. The two-replica scenarios in
  `crates/keel-core/tests/normalize.rs` exercise it; the randomized convergence tests of ADR-0006
  are #36. A workspace that opens read-only is never repaired: one written by a newer Keel, and one
  of an older schema version that an older build has open for writing. Ordinary commands do not run
  it.
- **How:** a pass reads the whole document, computes the repairs and commits them (`normalize_keys`
  and `normalize_ranks`, authored by the system person through the client `system`). Passes repeat
  until one finds nothing to repair, at most 4. A repair that fails never fails the import or open
  that triggered it, which is already durable: the reason is reported (`Core::normalization`) and
  the next open, import or compaction that takes in changes computes the repair again.

| Merged state | Handling |
|---|---|
| Item's `status_id` was deleted concurrently | Read as the first live status, by rank and then ID, of the deleted status's category in the project's workflow, or the workflow's first live `todo` status when that category has no live status; no write |
| Item's `status_id` belongs to another workflow than the project's (workflow switch concurrent with a status change), or to none | Read the same way; the category is the one the status has in the workflow that owns it (the lowest workflow ID when two hold the ID), and the first live `todo` status when no workflow holds it; no write |
| A live node under a deleted node (moved or created there by a replica that had not seen the deletion, or restored on its own while the node above it was still deleted) | The node stays where the tree keeps it; every query and command shows and treats it under its nearest live ancestor, whatever its kind, and restoring the deleted node puts it under that node again; no write. A node with no live ancestor (below a deleted project) is shown nowhere and refuses commands |
| Hierarchy rule broken (e.g. a subtask moved directly under a project concurrently with its parent being moved), judged against the node the node is shown under: a subtask below a deleted task is shown under the epic and is misplaced there | Shown as-is with a "misplaced" marker; the fix is a move, which nothing does automatically; no write |
| Two moves forming a cycle | Prevented by the CRDT tree (one move is ineffective) — verified in the spike |
| Item whose key is under another prefix than its project holds (the prefix was changed while another replica created the item, or two replicas changed it to two prefixes) | Repair (`normalize_keys`, before the duplicate-key repair): the item gets the project's prefix with the number it holds, and the key it had and the key it gets stay in `key_aliases` (Q6) |
| Duplicate display key | Repair: the earliest item by `(created_at, id)` keeps the key, every other item of the group gets the project's next free number in that order, and its old key stays in `key_aliases` (Q6) |
| Item counter (`next_item_number`) not past the numbers its project's items hold | Repair: the counter is set to the first number past all of them |
| Several items of a project with the same `rank` | Repair: the item with the highest ID keeps the rank, the others get ranks between the next smaller rank and it, in ID order, so no item changes place. `ReorderItem` re-spaces tied neighbours it meets by the same rule |
| Two live projects with the same key prefix | Shown as-is with a "duplicate prefix" marker on the later project by `(created_at, id)`; offered rename; no write |
| Two live statuses in one workflow, or two live fields, with the same name | Shown as-is with a "duplicate name" marker; offered rename; no write |
| A live workflow with no live `todo` status, or none of `done` (two replicas each deleted, or moved to another category, a different one of the last two) | Reported (`Violation::WorkflowWithoutCategory`) and shown with a "missing category" marker on the workflow; offered fix: add a status of the category or change a status's category; no write. A command on the workflow is refused for it only when the command takes the last live status of a category away, so rename, reorder and `SetTransitions` work and `AddStatus` or `SetStatusCategory` into the category clears the state. `CreateItem` without a status (which starts the item in the first live `todo` status) in a project that follows it is refused (`NoLiveTodoStatus`) while no live `todo` status exists, and with a live status given it succeeds, and an item whose status is gone reads with no status when the workflow has no live `todo` status to fall back to |
| Dependencies that form a cycle (two replicas each added one direction of a pair of items, or an item was restored whose dependencies close one) | Tolerated: every dependency of the cycle is kept and listed, `Violation::DependencyCycle` is reported and `Query::Markers` returns a `DependencyCycle` marker on each of them; offered fix: remove one dependency of the cycle (`RemoveDependency`); no write. Only a dependency that `ListDependencies` lists counts, so a dependency hidden by a deleted end closes no cycle until the end is restored; `AddDependency` is refused for a pair that would extend or close a cycle |
| Two live dependencies for one pair of items (two replicas added the same pair) | Read as one: `ListDependencies` lists the earlier row by `(created_at, id)`, no marker, no violation; `AddDependency` of the pair is refused and `RemoveDependency` writes the tombstone of both rows; no write |
| A dependency whose end was deleted concurrently (or whose end sits below a deleted project) | Hidden while the end is deleted, not removed: the row stays live, `ListDependencies` leaves it out unless `include_deleted`, and restoring the end brings it back; `RemoveDependency` of the pair still removes it; no write |
| Fields of one project enabled or disabled on two replicas, different fields | Every change holds, on a project with no enabled field too: each field has its own entry in `field_states`. A field both replicas had enabled before keeps its place, the newly enabled ones follow in rank order, and two that two replicas enabled at once share a rank and are ordered by field ID; no write |
| One field of one project enabled on one replica and disabled on another | A command that finds the field as it asks writes nothing, so a change on one side only holds. When both sides wrote the field's entry (one disabled and enabled it again while the other disabled it), one write is kept whole, the one with the higher Lamport time and, on a tie, the higher peer ID, the same on every replica; no write |
| A replica of schema version 5 or below enabled or disabled a field (its updates replace the whole `field_ids` list) | The list decides the fields `field_states` has no entry for, and an entry wins over the list; two such replicas replace each other's list; no write |
| Item without a value for a required field | Shown as incomplete; no write |
| One content attached to one node on two replicas (two entries of one `sha256` in the node's list) | Read as one attachment: every reader of the node gets the entry with the earliest `(added_at, added_by)`, the first in list order among equals; no marker, no violation; `RemoveAttachment` deletes every entry of the content; no write |
| Value for a field of the wrong type (type change concurrent with edit) | Ignored at read time; kept in the document |
| Node whose `deleted_with` names a node that is no longer above it (it was moved out of the subtree concurrently with the deletion) or that is not deleted now (it was restored concurrently) | The node is deleted, as its mark says, wherever it is; reported as a stale deletion mark; restoring the marking node, if it is deleted, or the node itself clears the mark; no write |

A state no sequence of Keel commands produces on any number of replicas (a project without a
usable workflow, ...) is unhandled: `check_invariants` and `Normalized::unhandled` report it and
nothing writes it away.

`Query::Markers` returns the markers of the tolerated states above that a client shows: misplaced,
duplicate prefix, duplicate name, missing category, incomplete and dependency cycle. They are read from the
document, not the index. Asked for named nodes, it reads those nodes, their ancestors up to the
project and, when a project is named, the project roots, rather than the whole workspace; the
markers on statuses, fields, workflows and dependencies (which belong to no node) are only in the answer
without a list of nodes.

**Stored collections under concurrent change.** What two replicas that each change one before
they have the other's change end up with:

- a project's enabled fields: every change to a different field holds (the rows above);
- `assignee_ids` and `key_aliases`: maps with one entry per member, so members added or removed
  on either side all hold;
- `attachments`: a list of which only single entries are added and deleted, so the additions and
  removals of both sides hold, and one content added on both reads once;
- statuses of a workflow, options of a field and the root maps: one row per ID, so different
  entries merge;
- a multi select value of an item: one value per field, so of an option added on each side one
  addition is lost;
- `scope`, `filter`, `sort`, `group_by` and `columns` of a saved view: one JSON text each, so the
  later write of one of them replaces it whole, and of a column added on each side one is lost;
- `transitions` of a workflow: one value, so the later `SetTransitions` replaces the list whole,
  and of a pair added on each side one is lost.

**Shapes Keel does not write.** The table above is about states Keel's commands can produce. An
update written by another client can also hold containers and values of any shape, and it stays in
the log for good. Two rules cover them. Both depend only on the updates, so every replica applies
them alike and two replicas that hold the same updates show the same state.

*Refused at import.* `Core::import_updates` refuses, with a validation error and before anything is
logged, an update that acts on or creates a container more than 16 levels down (a root is level 1;
Keel writes four), or that writes a value of lists and maps nested more than 16 levels deep
(`MAX_HISTORY_VALUE_DEPTH`; the value itself is one level), also when the same update removes the
structure again. The library diffs nested containers in time and memory that grow faster than
their depth, on every derivation of the history, so this cost cannot be left to the readers. A
container's depth is fixed when it is created, so the check does not depend on what else the
replica holds. An update that changes `meta.workspace_id`, or leaves it or the schema version
unreadable, is refused too.

Refused the same way is an update that could make a container hold itself, which the library
follows without end when it diffs. A tree move may name only a node that its own tree created, by
an operation the move builds on: the library holds a node's parent and the node a delete names to
that, but not the node a move names, and a move of another node puts that node's meta map into the
tree. The other operations that name a container or a node are refused by the library itself
(a parent or a delete target of another tree, a movable list element of another list, a value that
names a container already there). An update the library panics on while it takes it in, which a
mergeable container made below itself does, is refused as well.

*Everything else is taken in, and read by these rules:*

- **A row or node that is not of the shape above is left out of every read, as a whole, and
  reported.** That is an entry of a root map that is not a map or whose key is not its ID in
  canonical form, a property that is missing or of another type, a container where a value belongs
  or a value where a container belongs, and a tree node without the keys a node has. A workflow
  includes its statuses and a field its options. No property of such a row is read as absent: a
  container under `transitions` does not allow every transition, and one under `field_ids`, or a
  `field_states` that is not a map of canonical field IDs to ranks and `false`, does not leave a
  project without fields.
- **A node is read only where a read can place it.** A project is at the top of the tree, every
  other node is below another node, and no node lies more than 64 levels below its project
  (`MAX_NODE_LEVEL`; Keel writes three). An item at the top of the tree, a project below another
  node and a node deeper than that are left out like a row of the wrong shape. A command that
  would create a node at level 64, or move a node whose subtree reaches that level before or
  after the move, is refused, so no command changes which nodes are read.
- **A node that is left out takes what hangs below it with it** (a project its items), also from
  the index. A dependency with such an end is hidden as for a deleted end.
- **Of several nodes with one `id`** (Keel's ID sources cannot produce them), the reads and the
  index answer with the one with the lowest tree ID, peer then counter, among those that are of
  the shape above and are a project at the top of the tree or an item below another node; the
  others are left out like any other node, and so are all of them when that one hangs below a
  node that is left out or lies too deep. The history of all of them is listed under the `id`.
- **The workspace row cannot be left out.** A property of it that is not of its shape reads as
  empty: the name as `""`, a time as 0, a person as the system person. Renaming the workspace
  writes it again.
- **Reported:** `Core::unreadable_rows` lists every row and node that is left out (not what hangs
  below a node), and the JSON export lists them in `unreadable`.
- **Nothing is repaired or written over by reading.** A later change that restores the shape
  brings the row back. A command that names or needs a row that is left out fails (an item is not
  found; a row is an error): a new item in a project whose workflow is left out is such a command.
  A field that is left out asks nothing of a new item. Commands on everything else work. The
  commands of an agent identity whose own person row cannot be read run without writing it, and a
  process does not replace a `peers` row it cannot read.

A log or a backup can hold structure that an import would refuse (it was written by a build
without the check, or restored). No reader follows it further than it needs: values are read to 16
levels and nodes to 64 levels below their project, the JSON export nests items to 32 levels and
the canonical export containers, values and nodes to 64, and lists what lies below beside its
parent or as unsupported. Only the library's history diff keeps its cost.

The exception is a tree move that can close a loop, which nothing can follow. The library cannot
take a change out of a document again, so a document whose logs hold one is refused as a whole.
The open, a call that takes in what other processes logged and a backup refuse it with a storage
error that names the move, and a compaction fails and writes no snapshot. An import that brings a
logged change waiting for it into effect is refused with the validation error of a refused update,
which names the move too, and nothing of the blob is logged. Nothing is written over or removed.
A peek at a workspace reads the logs and does not refuse: it never diffs, and it returns. Only
moves in a tree that another container holds are looked for, since nothing leads back to a tree
at the root (Keel's is one), and the snapshot an open loads is not searched.

## 5. Sync readiness

| Rule ([ADR-0005](docs/adr/0005-sync-ready-data-model.md)) | Where it lives |
|---|---|
| UUIDv7 IDs | `keel-domain::ids` |
| Author on every change | `AuthorContext` on every command; commit metadata; `peers` map |
| Fractional / movable ordering | tree sibling order; `rank` fractional keys |
| Tombstones | `deleted_at/by` on every entity, plus `deleted_with` marks on what hangs below a deleted item; queries exclude by default |
| Schema version in the document | `meta.schema_version` and `meta.schema_versions` (currently 6); `keel-store::migrate` |
| Content-addressed attachments | `attachments/sha256/…`, refs in nodes |
| People as entities | `people` map; assignees are IDs |
| Hierarchy as a movable tree | `tree` container |
| Incremental updates as blobs | per-peer update logs ([ADR-0014](docs/adr/0014-persistence-on-disk.md)) |

What sync adds later (M6/M7): a relay transport that uploads and downloads update blobs and
attachments, device pairing, optional end-to-end encryption, signed changes and membership
([ADR-0007](docs/adr/0007-sync-via-dumb-relay.md)). Nothing in the data model changes for it.

## 6. Agent access

How to install the two programs, register the server in Claude Code and use them is in
[docs/agent-access.md](docs/agent-access.md); this section is the design.

- **CLI** `keel`: subcommands mirror core queries and commands (`keel task list --project KEEL
  --status "In progress" --json`, `keel task create …`, `keel task move …`). Human output by
  default, `--json` for machines. The read commands exist (`workspace list`, `project list|show`,
  `task list|show|children|attachments|attachment`, `search`, `workflow list`, `field list`, `person list`,
  `view list`, `history [<task or project>] [--since]`, `export json` and `export csv`, the
  documented formats of [docs/export-format.md](docs/export-format.md), and
  `workspace backup <file>`, section 8), `workspace restore <file>` (section 8) exists and
  so do the write commands for projects
  and tasks (`project create|rename|delete|restore`, `task create|edit|describe|status|assign|
  field|move|depend|undepend|attach|detach|delete|restore`), as does `import csv`, which creates the tasks of a
  CSV file as one batch after checking all of it
  ([docs/agent-access.md](docs/agent-access.md#import)); every other query and command of the core,
  workflows, fields, people, views and batches included, is reachable through `keel query` and
  `keel exec`.
  - *Options:* `--workspace <name or ID>` (`KEEL_WORKSPACE`; without it the only workspace of the
    data folder, and with several the command fails and lists them), `--agent <name>`
    (`KEEL_AGENT`, default `Claude`) and `--json`; the data folder is the core's
    (`KEEL_DATA_DIR`). An empty environment variable counts as not set; one that is not valid
    Unicode is wrong usage. Every argument that names an entity is a key, a name or an ID, resolved
    by the core's `resolve_*` functions; an unknown or ambiguous name prints the candidates.
  - *Output:* with `--json`, stdout is exactly one JSON value, the core's view types, and a page
    has `total`; an error is one `{"kind", "message"}` object on stderr (the kinds of `KeelError`,
    plus `usage` and `output`). A note that is no error (a workspace is read-only, written by a
    newer Keel, held back by an older one or opened past a damaged snapshot or one of another
    workspace; a repair made or failed while opening) is told as
    soon as the workspace is open, before the answer and also when the command then fails: one `{"kind": "note", ...}` object per
    line, so standard error holds the notes and, last, the error, whose kind is never `note`.
    Without `--json`
    the output is text, every piece of stored data written with its control characters, line
    breaks and direction marks as escapes, and a page that is not complete says how many there are.
    Outside both rules: `query`, `exec` and `export json` print JSON without `--json` too, with
    only JSON's own escaping, so DEL, the C1 controls, the line and paragraph separators and the
    direction marks are written as stored; `export csv` prints CSV with `--json` too, its cells
    holding stored text as it is (control characters, line breaks and direction marks included)
    apart from the `'` before a cell a spreadsheet would run as a formula; and an export with `-o`
    writes the file and prints nothing, with `--json` too.
    The exit code is 0 for success, 1 for a refusal or a failure (a reader that went away
    included) and 2 for wrong usage, documented in `keel --help`.
  - *Dates:* the due filters take a calendar date (`YYYY-MM-DD`, no time zone, as the core
    compares due dates). `--since` takes a date, which is the start of that day in UTC, or an
    RFC 3339 timestamp with a zone, and applies to the history of the whole workspace only.
  - *What reading does:* it opens the workspace as the agent's identity, which writes no person
    and makes no commit, and the process never compacts. Opening does what the app's open does: a
    document of an older version is backed up and migrated (section 4), the states a merge left
    are repaired by commits of
    the system author (the CLI reports a repair in a note) and a missing index is rebuilt, unless
    the workspace opens read-only (a newer Keel's, one an older build holds back from being
    migrated, or one whose newest snapshot is damaged or of another workspace, section 4), which
    changes none of this. A
    workspace another process has open is read; an open waits up to 2 s for a compaction,
    creation or migration in another process and then fails with a storage error. An open that has
    a migration to run fails with one too while another process keeps its share of the workspace
    lock (section 4).
  - *Query and exec:* `keel query` and `keel exec` read one core `Query` or `Command` as JSON from
    an argument, from `--file <path>` or from standard input (`-`; a UTF-8 byte order mark in
    front is ignored) and print the core's `QueryResult` or `Executed` as one JSON value, with or
    without `--json` (which then only makes the errors and notes on stderr JSON). The text goes
    to the core's strict reader, which refuses an unknown field at any depth and a repeated key,
    so there is nothing between the text and the core that could drop one; entities are named by
    ID, nothing is resolved by name. `exec` runs the command as the agent through
    `Core::execute`, exactly like the write commands: one commit (a `batch` is one commit of
    all its commands or none), the core's refusals with exit code 1, and the agent's person only
    for a command that changes something. JSON that is not a command (for `exec`) or a query (for
    `query`), including the other kind, is refused before the workspace is opened, with exit
    code 1 and the kind `validation`; a file or standard input that cannot be read is wrong
    usage. `exec --list` prints `Command::NAMES` and opens no workspace. Neither has an option for
    raw document updates, document export or SQL: only a `Query` or a `Command` reaches the core
    through them.
  - *What writing does:* every write opens the workspace as the agent (client `cli`), resolves
    each name through the core's `resolve_*` functions, builds one core command and runs it, so a
    command is one commit and what a value may be is the command's rule: a refusal is printed as
    the core words it, with exit code 1, and writes nothing, the agent's person included. An
    invocation that needs several commands on entities that exist (`task field` with several
    fields) is one `Command::Batch`. `task create` with a description is two commits, `create_item`
    and `set_description`, because a batch cannot name the item an earlier command of it creates;
    when the second fails the error names the key of the task that exists and says that its
    description is missing (exit code 1, and with `--json` the error object also holds `created`
    and `missing`). A description comes from an argument, a file or standard input (`-`) and keeps
    its line breaks as given. Deletes are the core's soft deletes and the output says which
    command restores, with the workspace and the entity named by ID (`keel --workspace <ID> task
    restore <ID>`); a removed dependency names its restore only when the core can add it again.
    A write prints the key and ID of what it changed and, with `--json`, one value that says
    whether anything changed; a command that changed nothing says so and exits with 0. A
    workspace written by a newer Keel, one an older build holds back from being migrated, and one
    whose newest snapshot is damaged or of another workspace, refuses every write with the core's
    read-only error.
- **MCP server** `keel-mcp` (stdio, `rmcp` 3.x): the tools are `list_projects`,
  `get_project`, `list_tasks` (filters, sort, page), `get_task` (by key or ID, with its
  description), `list_children`, `search`, `list_workflows`, `list_fields`, `list_people`,
  `list_views`, `get_history` and `get_activity`, and the tools that write: `create_project`,
  `rename_project`, `delete_project`, `restore_project`, `create_task`, `update_task`,
  `set_description`, `set_status`, `set_assignees`, `set_field_value`, `move_task`,
  `add_dependency`, `remove_dependency`, `delete_task` and `restore_task`, and
  `back_up_workspace`. Each read and write tool maps to one
  core query or command, with the same validation: the read tools are annotated read-only, the
  write tools are not, and the write tools that can remove something are marked destructive: the
  deletes and `remove_dependency` (the core's soft deletes, whose answer names the restore call,
  `remove_dependency`'s only when adding the dependency again would be accepted) and
  `set_description`, `set_assignees`, `set_field_value` and `update_task`, which can empty a
  value. `back_up_workspace` runs `Core::backup`, which is how a document that only the server
  holds is saved: it takes no argument, the server names a new file
  `backups/<workspace id>/mcp-<milliseconds>.keelbackup` in the data folder and replaces none, it
  writes nothing in the workspace, and it runs even when the look for other processes' changes
  fails ([ADR-0012](docs/adr/0012-agent-access-process-model.md)). Comments (Q10) and the tools
  for workflows, field definitions, views and people (`keel exec` covers them) are not offered,
  and no tool takes a raw command, raw document data or SQL.
  - *Process:* `--workspace` (`KEEL_WORKSPACE`) and `--agent` (`KEEL_AGENT`, default `Claude`; the
    identity is "<name> via MCP", client `mcp`) mean what they mean for `keel`. A workspace that
    cannot be chosen or opened ends the server with a message on standard error that says which
    workspaces there are; standard output carries protocol messages only. The server keeps the
    workspace open until its standard input is closed, as a peer of its own, and opens it with
    the core's default compaction policy: a long-lived process that writes would otherwise leave
    its log to the next one. Opening and reading write no person; the first command that changes
    the document does, as for `keel`. Like the app's, its open backs up and migrates a document of
    an older schema version, rewrites a schema version that a merge left low and repairs the states a merge
    left (commits of the system author), takes a peer slot with a log segment of its own and
    builds or catches up the index file; taking in other processes' changes repairs and rewrites
    the version the same way. An open that is read-only, of a newer Keel's workspace or of one an
    older build holds back from being migrated, or of one whose newest snapshot is damaged or of
    another workspace (section 4), does none of this. Only the repairs are
    reported. A compaction needs the workspace
    lock exclusively, which fails while another process has the workspace open (unless that one
    stands aside, section 4). Every call can
    make the attempt, a read too: the core checks whether the log is due after every command and
    after taking in other processes' changes, and counts the records it took in. An attempt waits
    up to 250 ms for the lock inside that call, and a refused one is repeated after the log has
    grown by a quarter of the record threshold.
  - *Writes:* a write tool resolves its names through the core's `resolve_*` functions and runs
    exactly one command as the agent, and the server checks nothing itself. The command is one
    commit; the first command of an agent whose person the document does not hold is preceded by
    a commit of its own that writes the person, which stays if the command's commit fails. The
    answer says whether the command changed anything (`changed`: `false` writes nothing and makes
    no history entry), what it did, the key and ID, the document version and the project or task
    as the read tools show it; a delete also names the call that undoes it. A call refused by
    the core, or whose arguments cannot be read, makes no commit of the agent's. When the command was committed
    and the answer could not be completed, the tool error says that the change was made, so that
    the client does not repeat it. `create_task` takes no description and
    `set_description` and `set_assignees` replace the whole text or set, so a client reads the
    task right before (refusing a text made from an old read would need a new argument of the
    command and is not made). A date or priority is taken away with a `clear_` argument, never
    with `null`; a top-level argument that is `null` counts as left out in every tool, except
    the value of `set_field_value`, where `null` clears the field. The module docs of
    `crates/keel-mcp/src/write.rs` have the rules.
  - *Arguments and answers:* an argument that names an entity takes a key, a name or an ID, as in
    the CLI. Every input schema describes each property and refuses unknown ones, at every depth.
    An answer is the core's view type as structured content; a list is one page, `{rows, total}`
    (`{entries, total}` for history), with a default limit of 100 and a largest of 1000, and the
    ones the core answers whole are cut here into the page asked for. A refusal of the core
    (unknown or ambiguous name, a limit) is a tool error whose structured content carries `kind`
    and `message`, a call whose arguments cannot be read is a tool error of kind `usage`, and the
    server goes on; only a tool name that does not exist is a protocol error.
  - *Looking for other processes' changes:* every call first runs `Core::take_in_local_changes`,
    so the next call answers with what the app or the CLI wrote meanwhile, and runs its tool in
    the same hold of the core. A call runs on tokio's blocking pool under one mutex: calls run on
    the core one at a time, in the order the transport read them (the transport numbers every
    `tools/call` as it reads it, since `rmcp` handles each request in a task of its own, and ends
    the number of a call that was cancelled before a handler began), so two
    writes sent one after the other without waiting are applied in that order and a read sent after
    a write sees it; a slow call does not stop the server from reading the next message. A look
    that fails is a tool error and the call runs nothing, a write included, unless the call is
    `back_up_workspace`, which runs all the same and notes the failure (a core that could not
    open the workspace again is closed for good, and the error says that `keel-mcp` has to be
    started again); damage in another process's log, a repair
    made after taking changes in and a workspace that became read-only are told in notes after
    the answer's JSON (text blocks starting with `note:`), damage and read-only on every answer
    from then on. The module docs of `crates/keel-mcp/src/server.rs` have the details.
- **Identity:** each agent client runs as a person of kind `agent` (e.g. "Claude via MCP"), created
  on first use, so history shows who did what. An identity is a name and a client (`cli` or `mcp`);
  its person is called "<name> via CLI" or "<name> via MCP" and has an ID derived from the workspace,
  the client and the trimmed, lower-cased name (ADR-0005, rule 1), so the process knows it before it
  opens the workspace, two processes that use it for the first time at once write one person, and
  renaming the person does not make the next call create another. `keel_core::choose_workspace`
  picks the workspace of the data folder by ID or name (the only one when no text is given) and
  `Core::open_as_agent` opens it as the identity. Opening and reading write no person: the first
  command that changes the document makes two commits, `create_person` (authored by the new person,
  which also records the peer's row) and the command; a command that is refused or changes nothing
  makes none, a later one makes one. A deleted person refuses every command of its identity, naming
  the person, until it is restored. A process that runs once can open with
  `CompactionPolicy::never()`, so that it never pays for a compaction that another open process
  makes fail.
- **Process model:** independent peers ([ADR-0012](docs/adr/0012-agent-access-process-model.md)).
  The app, the CLI and the MCP server each open the workspace folder themselves as their own CRDT
  peer, write their own per-peer update log and import the other peers' logs; there is no IPC
  channel between them. A peer id belongs to one person and one client kind (`app`, `cli`, `mcp`),
  and one running process holds it at a time.

## 7. Frontend

- Vite + React 19 + TypeScript, Tailwind v4, coss ui components on Base UI
  ([ADR-0009](docs/adr/0009-ui-stack.md)); TanStack Router for routes, TanStack Query for core
  query caching, TanStack Table v9 where coss table particles need it.
- Generated bindings in `apps/desktop/src/lib/bindings.gen.ts`
  ([ADR-0008](docs/adr/0008-rust-to-typescript-types.md)).
- The app's look and behaviour are specified in [docs/design.md](docs/design.md). Kaneo was an
  inspiration for its principles, not a template
  ([ADR-0011](docs/adr/0011-kaneo-visual-reference.md): Kaneo as visual inspiration, provenance
  for borrowed code).
- Keyboard first: command palette (coss `command`), shortcuts for navigation and editing; every
  action reachable without a mouse.
- Views: List and Board (M2), Calendar and Gantt (M4). Each is a route of a project
  (`/projects/$projectId/list`, `/board`, `/calendar`, `/gantt`, in `routes/project.tsx`), with its
  filter, and a saved view of its kind, in the URL.
  - **Calendar** (`features/calendar/`): a month or week grid built from Keel's own components, with
    no calendar library (Q19); an item with dates is a chip or a bar across its days. A chip is moved
    and a bar resized by dragging with `@dnd-kit/core`, the board's drag and drop, or by Alt with
    the arrow keys on a focused chip.
  - **Gantt** (`features/gantt/`): DHTMLX Gantt Community
    ([ADR-0010](docs/adr/0010-gantt-library.md)), whose official React wrapper is paid-only, so
    it is mounted imperatively into a `div` (`mount.ts`) and loaded as a chunk of its own by one
    dynamic import (`lazy-gantt.tsx`), which keeps it out of the chunks the project page starts
    with. Keel's tokens are mapped onto its CSS variables, and its own editors, confirms and undo
    are vetoed.
  - **Edits go through core commands.** The chart and the calendar grid only draw and report gestures;
    the chart vetoes its own change of data and the edit is sent as a command instead. A bar moved or resized, or a chip dropped, is one
    `UpdateItem` of the dates; a row dropped is one `MoveItem`; a link drawn between two bars is
    one `AddDependency` and a link removed (Delete on a selected link, or "Remove dependency" in its
    menu) one `RemoveDependency`. The chart is drawn again from what the core answers, a refusal puts
    the item back and shows the core's message, and an accepted edit's toast offers Undo
    (`features/undo/`). The dependencies the Gantt chart draws are read through `ListDependencies`;
    a link is drawn as violated when its `DependencyState` is `violated`.

## 8. Persistence and files

See [ADR-0014](docs/adr/0014-persistence-on-disk.md): one folder per workspace under
`%APPDATA%\Keel\workspaces\<id>\` (resolved by `keel-core`, so the app and the CLI agree) with snapshots, per-peer update logs, a content-addressed
attachment store and the rebuildable `index-v<N>.sqlite`. The folder is named by the workspace ID when
it is created, except that a creation resumed in a folder an interrupted one left keeps that
folder's name, and a restored one is named `<id>-restored` (ADR-0014, point 12): a workspace is
identified by the ID in its `workspace.json`, never by its folder's name.

The attachment store keeps each attached file once, as `attachments/sha256/<first two hex>/<the
rest>`. `Core::store_blob` copies a file into a temporary file in the workspace folder while it
hashes it, flushes it and renames it to that name, so a file under a hash name is a whole blob; a
blob that is there is not written again, and nothing deletes one. The blob is stored before the
command writes the reference, so a crash between the two leaves a blob nothing refers to and no
reference without its blob. Blobs are not part of the document, the logs or the index.

A backup is one zip file (`*.keelbackup`) written by `Core::backup` (`keel workspace backup`): a
manifest with the SHA-256 and size of every other entry, `workspace.json`, one snapshot of the
document with its history, and the attachments. Writing it changes nothing in the workspace
(ADR-0014, point 10).

Keel also writes one on its own, of the document only, before a migration of the document schema,
into `backups/<workspace id>/` of the data directory (section 4; ADR-0014, point 11).

A backup is restored by `keel_core::restore` (`keel workspace restore <file>`), which makes a
workspace folder in the data directory with the workspace's ID, document, history and whatever
attachments the backup holds; the first open builds the index. It is a write to the data directory
and not a command: it makes no commit and records no author. The whole backup is checked before
anything is written, and the folder comes into being as a new workspace's does, so a restore that
is killed leaves no half workspace. One that fails clears what it wrote and leaves its folder with
only `workspace.lock`, which is not a workspace; the lock file stays because a process that waits
for it has it open already. A workspace that is there already is refused; on request
(`--set-aside-existing`) its folder is moved to `replaced/` of the data directory first, only while
no process has it open: neither `workspace.lock` nor, for a process that stands aside (section 4),
`held-back.lock`, and no peer slot. No workspace folder is deleted (ADR-0014, point 12).

## 9. Quality: tests and CI

See [ADR-0013](docs/adr/0013-testing-and-ci.md) and [ADR-0006](docs/adr/0006-convergence-tests.md):
core unit, integration, migration and property-based convergence tests; Vitest component and
screenshot tests with mocked commands; WebDriver E2E on Windows. Linux CI for fast checks, Windows
CI for build, E2E and installers.

## 10. Repository layout

See CLAUDE.md, "Repository layout".

## 11. Open questions

Collected with recommended defaults in [`docs/open-questions.md`](docs/open-questions.md).

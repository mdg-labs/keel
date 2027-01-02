# ADR-0014: Persistence on disk: workspace folder, update log, snapshots

- Status: accepted, decided by the maintainer on 2026-12-11 (layout confirmed for the chosen
  library, Loro, by the CRDT library spike; per-peer logs, locks and record format confirmed by the
  process-model spike; torn tails, damage, slot retirement and compaction settled by the M1
  persistence item (#25), which implements them in `crates/keel-store/src/persist/`; crash-safe
  creation and the bounded lock waits implemented and verified against it; an open past a damaged
  snapshot is read-only (#277), as is one past a snapshot of another workspace (#295); no
  compaction goes past or removes either (#316); a running core keeps a document the folder no
  longer gives back (#320); dropping history is open for remote peers)
- Date: 2026-12-09
- Settled by: the CRDT library spike (M0, done: [report](../spikes/crdt-library.md)) and the
  process-model spike (M0, done: [report](../spikes/agent-process-model.md)); implemented by the M1
  persistence item (#25)

## Context

The CRDT document is the source of truth ([ADR-0002](0002-local-first-crdt-source-of-truth.md)).
It has to be stored so that a crash never loses an acknowledged change, loading stays fast as
history grows, and updates remain discrete units that a future relay can carry
([ADR-0007](0007-sync-via-dumb-relay.md)). Several processes on one machine may write
([ADR-0012](0012-agent-access-process-model.md)).

## Decision

1. **One CRDT document per workspace.** The workspace is the unit of storage, sharing and sync.
2. **One folder per workspace** under the app's data directory (on Windows
   `%APPDATA%\Keel\workspaces\<workspace-id>\`). `keel-core` resolves it, so the app, the CLI and
   the MCP server agree; it is not Tauri's app data directory, which is named after the bundle
   identifier. `KEEL_DATA_DIR` overrides it for tests and development runs. The folder is named
   by the workspace ID when the app creates it. A workspace is identified by the ID in its
   `workspace.json`, never by the name of its folder: a creation that is resumed in the folder an
   interrupted creation left (point 8) keeps that folder's name, and a restore names its folder
   otherwise (point 12), so the two can differ.

   ```text
   <workspace-id>/
     workspace.json          # format version, workspace id, created_at (no business data);
                             # the folder is a workspace once it exists (point 8)
     workspace.creating      # instead of workspace.json while a creation is unfinished (point 8)
     workspace.restoring     # beside it while a restore fills the folder (point 12)
     workspace.lock          # held shared by every open process (one that stands aside: only
                             # while it reads, point 7), exclusively by a compactor, by an
                             # open that migrates (point 7), by a restore that sets the folder
                             # aside (point 12) and by a creation until it has committed (point 8)
     migration.lock          # held by the one open that is about to migrate (point 7)
     held-back.lock          # held shared by every process that stands aside (point 7)
     doc/
       snapshot-<n>.bin      # whole-document snapshots; the newest that loads is the base of a load
       updates/
         <peer-id>/          # one append-only log per writing peer
           peer.lock         # OS file lock held by the one process writing as <peer-id>
           owner             # client kind (app, cli, mcp or system) and person owning this peer id
           writes-v<n>.lock  # OS file lock held with peer.lock; <n> is the schema the holder writes
           retired           # present when nobody may write as <peer-id> again (point 5)
           <n>.seg           # segments: 56-byte header, then update records (see "Loro notes")
     attachments/
       sha256/ab/cdef…       # content-addressed blobs
     index-v<n>.sqlite       # rebuildable index of index schema <n> (ADR-0002); safe to delete
     index-v<n>.sqlite-wal
   ```

   Next to `workspaces/`, the data directory holds the backups Keel writes on its own,
   `backups/<workspace-id>/` (point 11), and the workspace folders a restore replaced,
   `replaced/` (point 12).

3. **Durability:** a command is acknowledged only after its update is written to the peer's log and
   the segment is flushed (`sync_all`). A snapshot is written to a temporary file, flushed and
   renamed, so a file named `snapshot-<n>.bin` is whole or absent; the temporary files an
   interrupted write left in `doc/` are removed when the workspace is opened. After a file is
   created or renamed, Unix flushes the directory. Windows has no directory flush through the
   standard library, so there the file system's own journal orders the directory entries and
   nothing relies on more than that, with one exception: the rename that finishes a creation
   (point 8) is acknowledged right after it, with no later flush to carry it, so the renamed
   `workspace.json` is itself flushed (`sync_all` on a handle opened for writing, which on
   Windows is `FlushFileBuffers`) before the creation returns. That relies on the file system
   honouring `FlushFileBuffers`; a power loss cannot be simulated here, so no test shows the
   durability itself. A test shows that a flush that fails after the rename is returned as an
   error, with the workspace whole on disk
   (`a_flush_that_fails_after_the_rename_is_returned_and_leaves_a_whole_workspace`, a unit test in
   `crates/keel-store/src/persist/create.rs`). When a write fails after the document in memory
   changed, the store refuses every further command with `StoreError::Unusable`; opening the
   workspace again rebuilds the document from what is on disk.
4. **Compaction:** `Store::compact()` writes the whole document, history included, as the next
   snapshot and removes the log segments and older snapshots that snapshot makes redundant. It is
   explicit: `keel-store` has no size or count threshold. The automatic trigger lives in
   `keel-core`, which executes the commands: after an acknowledged command or import it compacts
   once the log holds `CompactionPolicy::max_records` records (1,000 by default) or `max_bytes`
   bytes of updates (8 MiB by default), as far as the process knows. A compaction that cannot run
   (another process holds a share of `workspace.lock`) or fails never fails the command that
   triggered it; it is tried again after the log has grown by a quarter of the record threshold.
   History is kept in the snapshot unless the user explicitly compacts history. The order is what
   keeps a crash harmless:
   - It takes `workspace.lock` exclusively. It lets go of its own shared hold first, then waits up
     to `EXCLUSIVE_WAIT` (250 ms) for the other shares to go (point 9). A process that has the
     workspace open holds a share for as long as it is open, unless it stands aside (point 7), so
     with another process running the usual outcome is `StoreError::CompactionBusy`, and a later
     attempt can succeed. It takes its own share back afterwards, waiting up to `RETAKE_WAIT`
     (5 s); if that fails the store is `Unusable` and the workspace has to be opened again. A
     compaction that met a newer schema takes no share back: the store stands aside.
   - It first imports every record of every log and every valid snapshot of this workspace that is
     newer than the one it loaded from (for example one written by a compaction that ran while
     this process had let go of the lock), because a snapshot written without their changes would
     shadow them. A newer snapshot that cannot be read, or is damaged, fails the compaction,
     since it may hold changes this process lacks: another process's compaction wrote it and
     removed the segments it holds. A newer snapshot of another workspace fails it too (#316):
     such a file may lie where one of those was, which nothing in the folder can tell. The failed
     compaction has written no snapshot and removed nothing, so an open that finds the file
     newest is read-only and says why (point 7)
     (`a_newer_snapshot_of_another_workspace_fails_the_compaction_and_changes_nothing`).
     `keel-core` does not fail the command whose acknowledgement triggered the compaction. It
     opens the workspace again, and with the file newest that open is how its caller is told
     (`a_command_whose_compaction_meets_another_workspaces_snapshot_leaves_it_and_tells` in
     `crates/keel-core/tests/damaged_snapshot.rs`). Where that open would not give the whole
     document back, the core keeps the one it holds (below).
   - It writes the next snapshot (the number above every snapshot file in the folder), reads it
     back and compares its version with the document's. Only then does it delete the segments
     whose records the snapshot holds, the snapshots up to the one it loaded from and the newer
     ones it merged. It never deletes a newer snapshot it did not merge
     (`a_damaged_newer_snapshot_fails_the_compaction_and_changes_nothing`). No compaction removes
     a snapshot that is damaged or of another workspace, so also not one that was damaged, or
     replaced by another workspace's file, after a store loaded it
     (`a_compaction_keeps_the_snapshot_it_loaded_that_was_damaged_afterwards`,
     `a_compaction_keeps_the_snapshot_it_loaded_that_another_workspaces_file_replaced`). That
     store holds what the snapshot held, writes the next one from it and tells nobody, and no
     later open says anything of a file that lies below the snapshot it loads.
   - A segment stays when it holds an orphaned or unimportable record (point 7), or ends in
     anything but a clean end or an interrupted append with no record inside.
   - A crash at any point leaves either the previous snapshot with every segment, or the new
     snapshot with some segments that the next compaction removes
     (`crash_during_compaction` in `crates/keel-store/tests/persist.rs`).
   - Compaction is the only path that removes the segments and older snapshots of a workspace.
     Clearing an unfinished creation (point 8) removes files only from a folder that is not a
     workspace yet. A store that is an unfinished creation does not compact: `Store::compact`
     returns `StoreError::CompactionBusy` for it
     (`a_finished_creation_has_what_its_command_wrote`).
5. **Per-peer logs** mean two processes never append to the same file. Under the process model of
   ADR-0012 (independent peers) the app, the CLI and the MCP server write at the same time, each to
   its own log, and each reads the others' logs. A process writes as a peer id only while it holds
   that id's `peer.lock` (an OS file lock, released by the system when the process ends), and only
   when the id's `owner` names its own client kind and person; before its first write it imports
   its own log, so its op counters continue after everything it wrote before.
   The process-model spike tested this with real processes: a second process with a held id refuses
   to write, a killed holder frees the id, a reused id continues its counters, and a free id is
   reused by a process of its own person and client kind but not by another person's.
   A process takes the first slot (`doc/updates/<peer-id>/`) of its own person and client kind
   whose lock is free, whose log ends cleanly and that has no `retired` file, and otherwise creates
   a slot with a random peer id. A slot whose log does not end cleanly is not taken for as long as
   that log is there, and a slot with a `retired` file is never taken again, not even after a
   compaction removed its segments. A slot is retired after the logs are read when a record that
   waits for missing predecessors (point 7) holds operations of its peer id or depends on
   operations of it beyond what the document holds: its owner would reuse operation IDs of that
   record and could never write again. Its owner continues under a fresh peer id.
6. The data folder must not be inside a OneDrive- or Dropbox-synced folder by default, because file
   sync tools can produce conflicting copies of log files. The app warns when the folder is moved
   into one.
7. **Loading and damage.** A load starts from the newest snapshot that loads and belongs to this
   workspace, then imports every record of every peer's log. Importing is idempotent and
   order-independent, so records a snapshot already holds do no harm. Damage never stops the open,
   except where noted: everything a load does not accept is named in the `OpenReport`, with the
   peer, segment and byte offset for a log.
   - **Snapshots.** A snapshot that is damaged, or belongs to another workspace, is passed over for
     an older one and reported. A snapshot that exists but cannot be read (an I/O error) fails the
     open with `StoreError::Io`: a compaction deletes the segments a snapshot holds before the older
     snapshots, so opening from an older one could open the workspace without acknowledged
     changes (`an_unreadable_newest_snapshot_fails_the_open_and_loses_nothing`). When no snapshot
     loads, the open fails with `StoreError::NoSnapshot` instead of starting from an empty
     document.
   - **After a passed-over snapshot the workspace opens read-only (#277, #295).** The compaction
     that wrote a damaged file removed the segments it holds, so the older snapshot with the logs
     can lack acknowledged changes. The same holds for a newer snapshot of another workspace: the
     newest state on disk is not the one loaded, and such a file may lie where a snapshot of this
     workspace was, which nothing in the folder can tell; a write on the older state would bury
     that. The open names the file that was passed over (the newest damaged one, and without one
     the newest of another workspace) and the one it started from and says that changes made after
     the older one may be missing: the app shows it as its notice (or as
     the reason it does not open the workspace, below), `keel` and `keel-mcp` print it as a note,
     and a command is refused with it
     (`KeelError::DamagedSnapshot`, kind `read_only`). The open writes nothing, like that of a
     newer document. The rule holds with a migration pending too: none runs and no backup is
     written, whether or not an older build has the workspace open
     (`a_damaged_newer_snapshot_opens_read_only_and_migrates_nothing`,
     `crates/keel-core/tests/damaged_snapshot.rs`).
     - **The app does not open such a workspace when the older snapshot holds no person.** The
       snapshot a creation writes holds neither a person nor the workspace row (one commit adds
       both), so this is the state after a damaged first compaction whose log segments are gone.
       The app acts as a person of the workspace and there is none: its start fails with the
       notice, the folder and how to restore a backup, "Restore from a backup…" or
       `keel workspace restore <file> --set-aside-existing`
       (`a_start_past_a_damaged_first_compaction_says_so_and_how_to_restore`,
       `apps/desktop/src-tauri/src/commands.rs`), and so does a switch to the workspace, which
       opens it the same way. `keel` and `keel-mcp` act as agents, so they open it read-only as
       any other and print the note.
     - **Why not writable.** A write would be made on a state the person does not know to be
       older. It takes a free peer slot and continues the operation counters from what the
       document holds, so for a peer whose later operations are only in the damaged file the new
       changes would get the IDs of lost ones ("A log is never cut", below), and the two could not
       be brought together again if the file were recovered. Reading and exporting work.
     - **The damaged file is never deleted or overwritten**, nor is one of another workspace. A
       read-only open writes nothing, a new snapshot takes a number above every file, a
       compaction fails on a newer snapshot that is damaged or of another workspace, and no
       compaction removes either: a store that loaded a snapshot before the file became one holds
       its content, writes the next snapshot from it and keeps the file (point 4).
     - **The way back** is the restore of a backup (point 12), which sets the folder aside with
       the passed-over file in it. A backup of a workspace that fell back past a damaged snapshot
       fails (point 10). One past a snapshot of another workspace succeeds and holds the state
       that was loaded, so restoring it with the folder set aside gives a writable workspace of
       that state (`a_newest_snapshot_of_another_workspace_is_told_like_a_damaged_one`).
     - **The listing of workspaces says it too.** The look at a folder that opens nothing
       (`peek_workspace`) passes over the same snapshots by the same rule, so `keel workspace
       list`, the workspaces `keel` and `keel-mcp` name when one cannot be chosen, and the app's
       list mark the workspace read-only and carry the same text. Its name is the older state's
       and is missing after a damaged first compaction. So while such a workspace is listed, a
       name that no workspace has is refused with `ValidationError::WorkspaceNameUnknown`, not as
       no match: the name may be among what is missing, and the ID chooses the workspace. An app
       that is already running and reads the folder again, onto an older state without the
       workspace or the person it acts as, answers with the reason as a failed start does, and a
       retry opens the workspace again
       (`a_running_app_that_reads_back_an_empty_older_state_answers_with_the_damaged_snapshot`).
   - **A newer schema opens read-only and writes nothing.** The schema version in the document
     (the highest of the `meta.schema_version` register and the `meta.schema_versions` set, see
     ADR-0005) decides what the rest of the open does: a document newer than this client understands is
     opened read-only, without a peer slot, a log segment, a removed temporary file or a
     compaction. The one file it can add is the empty `held-back.lock` (below). That is why the
     logs are read once before a slot is taken. The workspace lock is
     shared, so another process can write a newer schema between that read and the second read a
     writing open makes with its slot held (point 7 keeps a migration of this build out); the open
     checks the version again after the second read and opens read-only, creating no segment and
     running no migration, but the temporary file removal and the slot allocation it did before are not undone: the slot is a peer
     directory with no segment, and its lock is let go
     (`a_newer_schema_that_appears_after_the_slot_is_taken_opens_read_only`, a unit test in
     `crates/keel-store/src/persist/mod.rs`). A read-only open never rewrites a register that a
     merge left below the version (`the_version_after_concurrent_migrations_is_the_higher_whichever_wrote_last`).
   - **An older build at work holds back the migration (#247).** A document older than this build
     is not migrated while a peer slot is held by a process that does not hold
     `writes-v<n>.lock` with `<n>` at least this build's schema version in it: that is an older
     build, which would go on writing against the schema the document has left. The number is in the
     file's name because Windows lets no other process read a locked file, and a lock file nobody
     holds says nothing. The open is read-only and writes nothing, like that of a newer document,
     and its message names the older process. The slots are looked at before a slot is taken and
     once more before the migrations. A held slot is given `RECORD_WAIT` (250 ms) to show its version, for a holder that has
     taken `peer.lock` and not yet the other. An open after the older process has let go migrates,
     also while processes that were held back are still open
     (`crates/keel-core/tests/mixed_versions.rs`).
   - **No build opens the workspace for writing during a migration (#274).** A slot shows an older
     build that already writes, not one that is still opening. What every build does, the released
     ones included, is take `workspace.lock` shared before it reads anything of the document. So an
     open with a migration pending holds that lock exclusively from before it reads the document it
     migrates until the last step is flushed, and takes its share back before it returns. A build
     that opens meanwhile waits for the lock (`SHARED_WAIT`, 2 s, from the builds that wait; an
     earlier one tries once) and then reads the migrated document, which is read-only for it, or is
     refused with `StoreError::WorkspaceLocked`. The operating system releases the lock of a
     process that dies, and the next open finds whole migration steps. An open with no migration
     pending takes the lock shared and no other.
     - Migrating opens go one at a time, by `migration.lock`, which only they take. Each first lets
       go of its share, so that opens that all found the migration pending do not keep each other
       from the exclusive hold, waits up to `MIGRATION_WAIT` (10 s) for the turn, and reads the
       document again once it has it.
     - The exclusive hold is waited for up to `SHARED_WAIT`. A process that keeps the workspace
       open past that keeps it from being migrated: with a held slot of an older build by then, the
       open is read-only as above; otherwise it fails with `StoreError::Io` naming
       `workspace.lock`, and nothing is written. That process may be an older build that has not
       taken its slot, or a process that keeps its share while it is read-only: a build without
       the next rule, or an open past a passed-over snapshot.
   - **A process that cannot write the document for its schema version stands aside: it keeps no
     share of `workspace.lock` (#274, #294).** That is a process an older build holds back, and
     one whose document is newer than its build understands, whether it opened the workspace that
     way or met the newer schema while it was open, by taking in other processes' changes or in a
     compaction. It stays open, and read-only, for as long as it runs, and a share would keep
     every later open from migrating: after the older build has ended, or when a build newer than
     the document's arrives. What a build does here is fixed when it is built, so one without this
     rule holds that migration up for as long as it runs read-only. A process that stands aside
     takes a share for a call that reads the folder. Taking in changes does not wait
     for it: with the workspace held exclusively, as a migrating open holds it, the call takes in
     nothing and the next one looks. A backup waits `SHARED_WAIT`, holds it while the document is
     copied, so that no compaction removes a segment meanwhile, and fails with
     `StoreError::WorkspaceLocked` after the wait. What another process migrated, wrote and
     compacted is taken in like any other change; the process never writes. A process that is
     read-only only because it was opened past a passed-over snapshot keeps its share.
     - A restore must still not move the folder under it, so it holds `held-back.lock` shared for
       as long as it is open, taken before it lets go of `workspace.lock`. A restore tries that
       lock exclusively while it holds `workspace.lock` and is refused when it cannot. No open and
       no compaction looks at it, so it neither lets an older build in during a migration nor
       delays an open with nothing to migrate. The operating system releases it when a process
       ends or dies; the empty file stays and means nothing.
     - A build that knows no `held-back.lock` neither takes it nor looks at it: its restore moves
       the folder under a process of this build that stands aside (which Windows refuses while
       that process has the file open), and that process still writes nothing.
     - The tests are `crates/keel-store/tests/migration_exclusion.rs`, where the older builds are
       this code with the migrations of schema version 4 and 3, and
       `crates/keel-core/tests/mixed_versions.rs`.
   - **A log is read up to its first record that does not check out.** Nothing after it is read,
     because no trusted length says where the next record starts. A file that merely ends inside a
     record is an `IncompleteTail`; anything else, including damage in the middle of the log, is
     `Damaged` (`damaged_foreign_log_is_reported`).
   - **Other workspaces.** A segment or snapshot whose workspace id differs is reported as
     `WrongWorkspace` and never merged, because the library cannot undo an import
     (`another_workspaces_files_are_never_merged`).
   - **Orphaned records.** A record whose predecessors are in no log and no snapshot stays pending
     in the library and is not part of the document. The load reports it as orphaned, the
     workspace opens without it, and compaction keeps its segment, so the only copy is not
     destroyed (`dependent_update_without_prerequisite`).
   - **A running core does not give up a document the folder no longer gives back (#320).** The
     snapshot it loaded can be removed or damaged from outside, and a newer one that does not
     load then leaves the folder with no copy, or with an older one, while the core holds the
     whole document. So a core that opens the workspace again after a failure which left its
     document usable (a compaction that refused or failed, taking in other processes' changes)
     replaces the document only with one that holds every change the document in memory holds
     (`Store::open_again`), also the changes a compaction took in before it found them newer
     than this build. Otherwise it keeps the one it holds, read-only: it lets its peer slot
     go, keeps its share of `workspace.lock` (of `held-back.lock` where it stands aside),
     answers queries from the document and refuses commands with `KeelError::DamagedSnapshot`,
     whose message says why the folder does not give the document back and to back the
     workspace up before closing Keel. The command whose compaction failed stays
     acknowledged.
     - **The way back** is a backup of the running core (from `keel-mcp`, the tool
       `back_up_workspace`, [ADR-0012](0012-agent-access-process-model.md)), which for this
       document passes over the newer snapshots that do not load (point 10), and a restore of it
       with the folder set aside (point 12), which keeps those files.
     - **Why not a new snapshot.** One numbered above the file that does not load would bury it
       (point 4), and the damaged or foreign file is not written over either. The kept document
       is in memory only: a process that ends without a backup leaves what the folder holds.
     - **A write that failed half-way is another case:** its document holds what was never
       acknowledged, so it is dropped, and the core is closed when the workspace does not open
       again.
     - Damage that open found in a log is reported to the caller either way
       (`the_damage_of_a_log_that_an_open_gives_back_less_for_is_reported`).
     - The tests are
       `a_refused_compaction_keeps_the_document_its_folder_no_longer_holds`,
       `a_folder_that_gives_back_less_than_the_core_holds_does_not_replace_its_document`,
       `a_folder_that_lost_what_a_compaction_took_in_does_not_replace_the_document` and
       `a_look_for_changes_that_fails_keeps_the_document_its_folder_no_longer_holds` in
       `crates/keel-core/tests/damaged_snapshot.rs`.
8. **Creating a workspace is all or nothing across a crash (#45).** `workspace.json` is what makes
   a folder a workspace, and a creation brings it into being last. Until then the folder holds
   `workspace.creating`, which has the content `workspace.json` will have. The sequence is in the
   module docs of `crates/keel-store/src/persist/create.rs`:
   - **Lock.** The creation makes the folder, and any ancestors that are missing, and on Unix
     flushes the parent of each directory it made, so that the folder is found again after a
     power loss (no test can observe the flush; `the_directories_a_creation_makes_are_the_missing_ones_deepest_first` tests which
     directories are made). It takes `workspace.lock` exclusively, waiting up
     to `EXCLUSIVE_WAIT` (250 ms) for a hold that is let go late (point 9), and holds it until it
     has committed. Another process that creates the folder meanwhile is refused with
     `StoreError::CreationBusy` once its own wait has passed, and one that opens it is refused
     with `StoreError::NotAWorkspace`, because the folder has no `workspace.json` until the
     commit point and an open reads that before it takes the lock
     (`a_creation_holds_the_folder_until_it_is_over`).
   - **Check.** A folder with `workspace.json` is refused with `StoreError::AlreadyExists` and
     left as it is, before anything is written or locked. The check is repeated under the lock,
     because another creation may have finished in between. A folder with no marker that holds
     anything but `workspace.lock` and `workspace.creating.tmp`, the two files a creation writes
     before its marker, is refused with `StoreError::UnrecognisedFolder`, also before the lock
     file is made and again under the lock. Otherwise the leftovers of an unfinished creation
     are cleared (below).
   - **Write.** `workspace.creating` is written through a temporary file
     (`workspace.creating.tmp`, flushed and renamed), then `doc/`, `doc/updates/`, `attachments/`
     and the first snapshot. The caller runs the creation command against the store opened on
     that folder (`Store::begin_create`), and the command is flushed like any other.
     `Core::create` does this, so one commit names the workspace and writes its first person and
     default workflow; `Store::create` is the same sequence without a command.
   - **Commit point.** `Store::finish_create` renames `workspace.creating` to `workspace.json`
     and flushes the renamed file (point 3), and the creation is acknowledged only then. A folder
     with `workspace.json` has everything the creation command wrote. If the flush fails after
     the rename, the error is returned although the folder is a whole workspace that opens and
     that creating again refuses with `AlreadyExists`.
   - **Before the commit point** the folder is not a workspace: `Store::open` refuses it with
     `StoreError::NotAWorkspace`, whether the creating process was killed or the creation failed
     without a crash, and creating again at the same place makes it whole
     (`an_unfinished_creation_is_not_a_workspace_and_is_created_again` in
     `crates/keel-store/tests/persist.rs`; `killed_during_creation` and
     `an_acknowledged_creation_survives_a_kill` in `crates/keel-core/tests/workspace.rs`, which
     kill a real process at each stage).
   - **Clearing an unfinished creation** removes only what is positively recognised as the
     leftovers of one: it runs only when `workspace.creating` is present and reads as a marker of
     a format this Keel understands, and `workspace.json` is absent. It then removes `doc/`
     (the snapshot, the logs and the peer slots the creation made), an empty `attachments/`, the
     marker's temporary file and, last, the marker, so that a clearing that is interrupted is
     recognised again. A restore (point 12) copies files into `attachments/` and says so with
     `workspace.restoring` before it does; where that file is, `attachments/` is removed with
     everything in it, and the file before the marker. What the creation command wrote goes with
     it, because a creation is
     acknowledged only after the rename. Everything else is refused, and neither `doc/`,
     `attachments/` nor the marker is removed: a folder without a marker that holds anything
     beyond the files a creation writes before it (`doc/`, `attachments/` or any other entry;
     `StoreError::UnrecognisedFolder`), a marker that is unreadable
     (`StoreError::BadWorkspaceFile`) or of a newer format (`StoreError::NewerFormat`), and a
     non-empty `attachments/` (`StoreError::Io`). Files this code does not know are not touched,
     and neither is anything outside the folder
     (`creating_removes_only_what_it_recognises_as_its_own`). `workspace.creating.tmp` lies in
     the folder's root, not in `doc/`, so opening a workspace does not remove it; the next
     creation does.
9. **Waiting for `workspace.lock`.** A lock that is released a moment late is waited for, within a
   bound, and refused after it: on Unix a child process forked while a lock is held keeps it
   until it execs, so the lock can outlive the handle that took it by a few milliseconds. The
   waits are in `crates/keel-store/src/persist/peer_lock.rs`:
   - **An open** (shared) waits up to `SHARED_WAIT` (2 s) for a creation, compaction or migration
     in another process to end, then returns `StoreError::WorkspaceLocked`.
   - **A migrating open** (exclusive) waits up to `SHARED_WAIT` for the other shares to go
     (point 7).
   - **A process that stands aside** (shared) waits up to `SHARED_WAIT` before a backup and not at
     all before it takes in changes (point 7).
   - **A compaction and a creation** (exclusive) wait up to `EXCLUSIVE_WAIT` (250 ms) for the
     other holds to go, then return `StoreError::CompactionBusy` / `StoreError::CreationBusy`. The
     wait is short because the usual holder is a process that has the workspace open for as long
     as it runs, so a refusal is the common answer, and the wait is spent inside the command that
     triggered the compaction.
   - **The share a compaction or a finished creation takes back** waits up to `RETAKE_WAIT` (5 s).
   - **The open after a failure** waits up to `RELEASED_WAIT` (250 ms) for the lock of the
     peer slot (`peer.lock`) the core held until it dropped its store. The core opens the store
     again after a failed command, import or compaction, and after a failed repair commit,
     whether that commit followed an import or a compaction or was made while the workspace was
     first opened; the wait applies to each of these and to no other open. A first open that held
     no slot, and a read-only one, makes no repair commit and names none. The wait is for that
     slot because its release can be late, and writing as a new peer instead would leave an empty
     peer directory behind. The core names the slot (`PeerPolicy::after_release_of`); the open
     tries it first, with the owner, retirement and clean-log checks of any slot, and when the wait runs
     out, or the slot does not qualify, falls back to the scan and a new slot without an error.
   - Every wait makes at least one attempt. No other peer slot is waited for: on any other open a
     busy slot is skipped, as one held by a live process is, and the next is tried. Nothing is
     written before a refusal, and no wait changes which lock is taken when.

10. **A backup is one file (#251).** `Core::backup` (`keel workspace backup <file>`) writes a zip
    archive, by convention `*.keelbackup`, format version 1, with its entries stored uncompressed:

    ```text
    manifest.json       format_version, workspace_id, workspace_name, schema_version, created_at,
                        keel_version, attachments, and entries (path, size, sha256) for every
                        other entry
    workspace.json      the folder's file, byte for byte
    doc/snapshot.bin    one snapshot of the whole document, history included
    attachments/…       every file under attachments/
    ```

    - **What it holds.** The snapshot is exported from a copy of the document in memory into which
      every peer's log, and any newer snapshot, on disk was read, so it holds what other processes
      wrote since this one last looked. A snapshot newer than the one the document is based on
      that cannot be read or is damaged fails the backup, as it fails a compaction (point 4), also
      when the open passed it over for an older one: it may hold changes whose segments are gone
      (`a_damaged_snapshot_newer_than_the_one_the_open_fell_back_to_fails_the_backup`). One of
      another workspace is left out instead: a backup writes nothing in the folder, so it buries
      nothing. A running core that keeps a document the folder no longer gives back (point 7)
      leaves out every newer snapshot that does not load, a damaged one included, since that
      document may be the only complete copy. Where a log on disk cannot be read
      (damage) or a record is orphaned (point 7), the report of the backup names it: what only that
      log holds from there on is not in the backup
      (`a_backup_says_what_of_a_damaged_log_it_does_not_hold`). The index, the lock files and the
      peer slots are not part of it.
    - **It writes nothing in the workspace folder** and does not compact, so it works on a
      read-only workspace, both a newer one and one an older build holds (point 7). A destination
      inside the folder is refused.
    - **Attachments** are plain files in plain folders. A link or anything else under
      `attachments/` fails the backup rather than being followed or left out, and so does a name an
      archive entry cannot carry. A file whose content does not match its
      `sha256/<first two characters>/<the rest>` path is included and reported.
      `attachments` in the manifest is `false` for a backup of the document only.
    - **Durability.** The archive is written to `<destination>.<process id>.tmp`, flushed and moved
      to the destination, which is then flushed as in point 3. A write that fails before the move is
      done puts nothing under the destination's name. Where the flush after the move fails, the
      error is returned with the whole archive at the destination, not confirmed durable, so a
      further backup to that name finds a file there. A destination that exists is not replaced
      unless asked for. Without that request the move is a hard link, which fails on a name that was
      taken meanwhile; a file system without hard links is looked at once more and renamed on.
    - **Reading.** `BackupArchive::open` checks a backup whole before anything of it is used: a
      format newer than this Keel reads is refused, the archive has to hold exactly the entries the
      manifest lists, no listed name can leave the folder it is unpacked into, and every size and
      checksum has to match.

11. **A backup before a migration (#254).** A migrated document is read-only for every older
    build, so a writing open with a pending migration first writes a backup of the document as it
    was: the way back to the previous Keel version with a writable workspace.

    - **Where.** `<data dir>/backups/<workspace-id>/pre-schema-v<from>-<time>.keelbackup`, next to
      `workspaces/` and outside every workspace folder. `<from>` is the schema version of the
      document in the file and `<time>` the time of the open in milliseconds since 1970.
      `keel-store` derives the data directory from the folder it opens:
      `<data dir>/workspaces/<folder>` (point 2) belongs to `<data dir>`, and for a workspace
      folder that is not in a folder named `workspaces`, the folder it is in stands for the data
      directory.
    - **What.** The format of point 10, for the document only (`attachments` is `false`):
      migrations never touch attachments. It holds what is on disk before the first step, records
      other processes wrote included.
    - **Order.** The first step runs only once the file is flushed (point 10, durability; the
      folders made for it are made durable as those of a creation are, point 8).
    - **When it cannot be written** (a full disk, a folder that cannot be made, a damaged newer
      snapshot; one the load already passed over makes the open read-only before, point 7), no
      step runs, the document on disk is as it was and the open fails with
      `StoreError::MigrationBackup` (`KeelError::MigrationBackup`), which names the reason. A
      migration without a way back is what this point exists to prevent.
    - **When none is written.** An open with no pending migration, and a read-only one, the open
      an older build holds back (point 7) included.
    - **None is replaced or removed.** A name that is taken gets `-2`, `-3` and so on before the
      extension, so an open that is tried again after a step failed writes a further file, and no
      code in Keel removes these backups.
    - **Another process migrating at the same time.** A process that finds the workspace migrated
      on disk when it comes to write its backup names the file after the version it then holds. A
      build that writes these backups wrote its own before its first step, and that one holds the
      document from before.

12. **Restoring a backup (#252).** `keel_core::restore` (`keel workspace restore <file>
    [--set-aside-existing]`) makes a workspace folder of the data directory from a backup (points
    10 and 11). The workspace keeps its ID: it is the same workspace, which sync relies on. A
    restore does not go back in time: the document is a CRDT, so an older backup merged into a
    newer copy changes nothing. It is a write to the data directory and not a command
    ([ADR-0004](0004-single-write-path.md)): it makes no commit, no change has it as its author,
    and it takes no peer slot and builds no index, which the first open does.

    - **Checked first.** Nothing is written before the whole archive is read once: the manifest,
      the size and SHA-256 of every entry (point 10, reading), and that `workspace.json` and the
      snapshot load and name the manifest's workspace. On Windows a name ending in a period or a
      space is refused too, since the file system would keep another one. A refused file leaves
      the data directory as it was. Each entry is checked again while it is copied; a file that
      changed in between fails the restore like any failed step, before the commit point.
    - **A workspace that is there.** It is every folder of `workspaces/` whose `workspace.json`
      names the ID, and a folder named by the ID, or as a restore names it, that is damaged (no
      readable `workspace.json`, and not an unfinished creation). The restore is refused and
      names the workspace and its folders, unless it is asked to set them aside. Then each must be free of processes, or the
      restore is refused before anything of the backup is written: its `workspace.lock` is taken
      exclusively, which every open of any build holds shared, and held until the folder is
      moved; its `held-back.lock`, which a process that stands aside keeps instead (point 7), must
      be free to take exclusively; and no `peer.lock` of it may be held. A lock that cannot be
      asked about counts as held.
    - **Order.** The new folder is made by the sequence of point 8, with the backup's
      `workspace.json` as the marker's content, and every file is written and flushed. It is
      named `<id>-restored`, or `<id>-restored-2` and so on while that name is taken, for
      instance by the folder about to be replaced, and never by the bare ID: a client that
      finishes an unfinished folder (point 8) may take the workspace ID from a name that is one,
      as the app does, and would then make a second workspace under the backup's ID. Once its
      lock is held the folders that hold the workspace are looked for again, so that one another
      restore made meanwhile refuses this one. Then each replaced folder is moved to
      `<data dir>/replaced/<workspace-id>-<time>/` (`<time>` in milliseconds since 1970; a name
      that is taken gets `-2` and so on). The rename of `workspace.creating` to `workspace.json`
      is the commit point. Nothing in a replaced folder is changed, and no code removes it.
    - **A restore that fails** before the commit point moves back what it had moved and clears
      what it wrote into its own folder, under that folder's lock. The folder stays, with only
      `workspace.lock` in it. That file is never removed: a process that waits for it has it open
      already, and would be granted a lock on a removed file while another locks a new one at the
      same path, so two would hold the folder. Without a marker the folder is not a workspace and
      not an unfinished one: it is not listed, the app does not finish it, it does not count as
      the workspace being there, and the next restore takes it. What cannot be cleared stays as
      an unfinished folder. When only the flush after the commit point fails, the workspace is
      restored and the error says so.
    - **A restore that is killed** leaves the new folder unfinished, which is not a workspace; the
      next restore or creation at that place clears it. Killed before the move, what was there is
      untouched. Killed between the move and the commit point, no workspace in `workspaces/` has
      this ID and the replaced folder is whole in `replaced/`: restoring again, or moving that
      folder back into `workspaces/`, gets the workspace back. An app started in between, with no
      other workspace, creates its default workspace in the unfinished folder under an ID of its
      own, so the backup restores again without setting anything aside.
    - **Document only.** A backup with `attachments: false` restores the document with an empty
      `attachments/`, and the report says so. The attachments of a replaced folder are not copied
      over; they stay in `replaced/`.
    - **Newer documents** restore as they are and open read-only (point 7). `last-workspace.json`
      is not touched: it names a workspace by ID, which the restored one keeps.
    - **Tests.** `crates/keel-core/tests/restore.rs` kills real processes at each stage of a
      restore and shows the refusals leaving the data directory unchanged.

## Consequences

- Load = newest snapshot + all updates not yet in it. The CRDT spike measured Loro at 10,000 tasks:
  the snapshot alone loads and answers a first read in 122 ms; importing 10,000 further single-field
  updates one by one took another 157 ms, so a log that is never compacted still loads in about
  0.3 s at that size.
- A backup (point 10) is an export of one snapshot with the attachments, not a copy of `doc/`,
  whose logs other processes append to while it would be read.
- The snapshot and update formats and APIs are Loro's (ADR-0003); see "Loro 1.20.0 notes" below.

## Alternatives considered

- **Store CRDT updates as rows in SQLite:** one file and transactional, but it mixes the source of
  truth with the throwaway index, and the index is meant to be deletable.
- **A single document file rewritten on each change:** simple, but slow for large documents and
  unsafe against crashes without extra care.

## Loro 1.20.0 notes (from the CRDT library spike)

The spike ([report](../spikes/crdt-library.md)) confirms the layout above for Loro and adjusts two
details.

Confirmed:

- Snapshot = `LoroDoc::export(ExportMode::Snapshot)`, loaded with `LoroDoc::from_snapshot`. At 10,000
  tasks it is 18.0 MB (11.5 MB with zstd level 3) and loads in 38 ms; with the lookup map built for
  the first read, 122 ms.
- Update = `export(ExportMode::updates(&version_before_the_command))`, applied with `import` (or
  `import_batch`). A single-field command produces about 240 bytes; blobs can be applied in any
  order and more than once, and a change whose dependencies are missing waits until they arrive.
- Loro checks a blob before applying it, but not all of it. In the spike (every truncation length,
  a bit flip at every byte, every bit of the first 32 bytes) no variant panicked, 1,478 of 1,586
  damaged update blobs were rejected with an error, and a rejected import left the document
  unchanged. The other 108 were bit flips in blob bytes 4..16: Loro verifies only bytes 16..20 of
  its 16-byte header checksum field (an xxh32 over the bytes after the 20-byte header), so it
  accepted them, with a result identical to the undamaged import. Snapshots behaved the same
  (2,452 of 2,560 rejected, 108 accepted, each loading to the undamaged state). Loro's check
  therefore kept damaged content out of the document in every case tested, but it cannot tell Keel
  that the stored bytes are the bytes written, and it is one 32-bit hash that was tested with
  single-bit flips and truncations only.
- Settings that are not persisted must be applied on every open: `set_record_timestamp(true)` (tested),
  and `set_peer_id` so the document uses the peer ID the core allocated. The tree's fractional-index
  setting is persisted (tested).

Adjusted:

- **Update log records, not one file per command.** A command's update is about 240 bytes, so one
  file per command wastes a directory entry and an `fsync` target per record. Each peer's log is an
  append-only sequence of segment files of records (length, checksum over the length and the update
  blob, update blob); a record is acknowledged after `fsync` of its segment, and a torn last record
  is not loaded: the records before it are, and the tail is reported (point 7). The record checksum
  is Keel's own because Loro's leaves 12 header bytes unchecked (above). The per-peer separation,
  the snapshot-plus-updates load and the atomic snapshot rename are unchanged.
- **Segment header and record format (process-model spike, implemented in `persist/log.rs`).** A
  segment starts with a 56-byte header: `KEELSEG1`, the workspace id (36 ASCII bytes), the peer id
  (`u64 LE`) and a crc32 of those 52 bytes (`u32 LE`). It ties the file to its workspace and its
  peer, so a segment copied in from another workspace, or moved into another peer's directory, is
  recognised before any record is read. A record is
  `len u32 LE | crc32(len bytes + blob) u32 LE | blob` with `len > 0`, so neither a torn tail nor a
  file extended with zeros parses as a record. A reader imports only records that are complete and
  check out and never skips one; the spike tested this with real processes, including a reader
  stopped at five points inside one record.
- **A log is never cut (decided by #25).** When a log ends in anything but a clean end, the bytes
  after its last record are either an append that never finished or damage to records other
  processes may already have imported, and the log cannot tell which: bytes lost from the end of
  the file and a bit flip that raises the last record's length past the end leave exactly the bytes
  of a torn append, and a loss that ends at a record boundary is not visible at all. Cutting those
  bytes could remove records another process imported; the owner would then reuse their operation
  ids, and a process holding the old changes would reject the new ones with `UsedOpID`. So no code
  cuts a log. The owner of a slot whose log does not end cleanly writes under a fresh peer id
  instead (point 5), at the cost of one slot per writer that died mid-append
  (`truncated_update_file`, `torn_own_log_is_retired_and_later_removed_by_compaction`). At open time
  a reader does not treat an invalid record as an append in flight: it classifies the tail
  (`IncompleteTail` when the file only ends inside a record with no complete record inside it,
  `Damaged` for an invalid record, a record that fails its checksum, or an incomplete record that
  has a complete one inside it) and reports it. The search for a complete record inside an
  incomplete tail checksums at most 64 MiB in all; a tail that uses it up without a verdict is
  classified like one that has a record inside, so the segment is kept. A segment whose only
  unread bytes are an interrupted append can be removed by a compaction once its records are in a
  snapshot, because no record is lost with those bytes.
- **Foreign segments are flushed before the own append (decided by #25).** A record that is
  complete and passes its checksum is not necessarily durable: its writer's flush may not have
  returned, and a power loss could remove it while a record of the importer that depends on it
  survives. So a store that imported records from another peer's segment, at open or in a
  compaction, flushes that segment before it appends a record of its own, and a command whose flush
  fails is refused before it writes anything (`foreign_records_are_flushed_before_an_append`). The
  same holds for the segments of a retired slot, whose records are another peer's from then on.
  `Store::take_in_local_changes` (#209) imports another process's new records while the workspace
  is open and keeps this order.
- **Orphaned updates are reported and kept (decided by #25).** Damage, a deleted file or a lost
  record can leave a record whose predecessors are in no log and no snapshot. The library keeps it
  pending; the load compares every record's end version with the document's, reports each record
  that did not apply and keeps its segment through compaction, because dropping it would destroy
  the only copy. The peers whose operations such a record holds, or depends on beyond what the
  document holds, lose their slots (point 5), so their owners never reuse an operation id of it
  (`an_orphan_does_not_stop_the_owners_of_its_peers_from_writing`).
- **Compaction:** `Store::compact` writes a full snapshot and removes the updates it contains
  (point 4); history is kept, and dropping it stays an explicit user action, because dropping it is
  safe only under a precondition Keel cannot establish yet. It is not because history is small: at
  10,000 tasks it is about 59 % of the snapshot (18,818,621 B with all 54,020 changes, 7,627,567 B
  for a shallow snapshot that keeps one). A shallow snapshot (`ExportMode::shallow_snapshot`) drops
  history only up to the latest version that every change in the document precedes or follows
  (Loro's `calc_shallow_doc_start`). With concurrent writers that can be the document's first
  change: at the spike fixture's end state (4 peers, 4 heads) it was, and the shallow export kept
  all 54,020 changes. A local commit made after importing every other peer's changes creates such a
  version. The shallow document then rejects every update that depends on history before it,
  which includes every change concurrent with it, so dropping history is safe only when no peer
  still holds an undelivered concurrent change. In Keel the app, the CLI and the MCP server each
  write through their own peer ([ADR-0012](0012-agent-access-process-model.md)).
  **Local peers (process-model spike):** every process that has the workspace open holds
  `workspace.lock` shared (one that stands aside writes nothing and holds it only while it
  reads, point 7), so a compactor that takes it exclusively knows that no other local
  process is writing and that every local change that was acknowledged is in a log on disk (it
  was flushed before it was acknowledged). A creation also holds it exclusively, from taking it
  until it has committed (point 8), so another process that creates the folder meanwhile is
  refused (`CreationBusy`) and one that opens it is refused (`NotAWorkspace`). An open that
  migrates the document holds it exclusively too (point 7). Holding it, a
  compactor that dropped history would import every log, commit once (a single head) and only then
  take a shallow snapshot; no local
  peer could hold an undelivered concurrent change, and none could open the workspace until the
  lock is released. The spike tested the lock and that a shallow snapshot rejects a change
  concurrent with its start (`ImportUpdatesThatDependsOnOutdatedVersion`) but accepts it when it
  was imported before the commit; it did not prototype compaction itself. `Store::compact` takes
  the same lock and imports every log, but writes the full history: it does not commit or take a
  shallow snapshot. The app holds the shared lock while it runs, so it compacts only after
  releasing it and getting the exclusive lock, which another process that still has the workspace
  open after `EXCLUSIVE_WAIT` (point 9) makes fail with `StoreError::CompactionBusy` until a later
  attempt.
  **Open:** remote peers. Once sync lands (M6), an offline device can hold a change concurrent with
  any local commit and no local lock covers it, so whether Keel ever drops history without the user
  asking, and what it must know about remote peers first, belongs to the sync design. Full-history
  compaction (point 4) has no such precondition; its crash safety is the order described there.

//! [`Core`]: one open workspace and the only way to change or read it.
//!
//! # One command, one commit
//!
//! [`Core::execute`] checks the command against the document (`commands::plan`, no writes),
//! then hands the writes to the store as one command: the store commits them once, with the
//! command's ID, author, client, name and timestamp as the commit's metadata, and returns only
//! after the update is flushed to this peer's log. Only then are the subscribers told. Every
//! failure before that point leaves the document and the logs as they were. The one command that
//! is preceded by a commit of the core's own is the first that changes the document of an agent
//! identity (see "An agent identity" below).
//!
//! # Who a command runs as
//!
//! A core writes as one person and client, the author of its [`PeerPolicy`](crate::PeerPolicy):
//! the peer slot it holds belongs to that pair for its whole life, and the document's `peers`
//! row credits the peer's changes to that person. [`Core::execute`] therefore refuses a command
//! run as any other author ([`ValidationError::ForeignAuthor`]): it would put one person in the
//! commit's metadata under a peer the document credits to another, and history could not tell
//! an agent's commit from a human's. To act as another identity (an agent), open the workspace
//! with a [`CoreConfig`] for that identity, or with [`Core::open_as_agent`]; it writes as its own
//! peer. That the author is a live person of the workspace is not checked by `execute`, except
//! for an agent identity (below): the rule above is about which peer writes, and the first commit
//! of a peer records the person behind it.
//!
//! # An agent identity
//!
//! [`Core::open_as_agent`] opens a workspace as an [`AgentIdentity`](crate::AgentIdentity), whose
//! person has an ID computed from the workspace, the client and the name, so the process knows its
//! author before it opens anything. Opening writes no person. [`Core::execute`] looks up that person
//! in the document before every command:
//!
//! * **Live** (renamed or not): the command runs as one commit, as for any core.
//! * **Not in the document:** the command is checked first. A command that is refused, or that
//!   would write nothing, makes no commit and no person. Otherwise `execute` makes two commits,
//!   both as the identity: `create_person`, which writes the person row (kind `agent`, named
//!   "<name> via CLI" or "<name> via MCP") and, as every first commit of a peer does, the peer's
//!   row naming that person, and then the command. Subscribers get one event for each, the last
//!   naming the version [`Core::version`] answers. The [`Executed`] it returns is the command's:
//!   its `inverse` undoes the command, and the person is in neither `created` nor `changed`.
//!   If the second commit fails, the person stays: the caller is told the command's error, and
//!   the next command finds the person and makes one commit. If the process ends between the two,
//!   the same holds.
//! * **Deleted:** every command is refused with [`ValidationError::AgentPersonDeleted`], which
//!   names the person and says to restore it; queries still work. A person another process
//!   deleted that this core has not taken in yet (see "Other processes' changes") is not seen:
//!   the command runs, and the merge leaves the person deleted.
//!
//! Two processes that use an identity for the first time before either has taken in the other's
//! changes both write the same person row, which merges into one. A deletion of that row by
//! either survives the merge, since writing a person that has no tombstone writes no operation
//! for the tombstone.
//!
//! # A command that changes nothing
//!
//! A valid command whose writes the document already holds (renaming the workspace to the name it
//! has, updating a person to the values it has) succeeds without a commit:
//! [`Executed::change`] is `None`, no event is sent, nothing is written to the document or its
//! logs (an index that is unavailable is tried again, see the index section), and the
//! command's ID is recorded nowhere, so it has no history entry. The caller who needs to know can
//! read `change`; one who does not can ignore it. Such a result reports no created and no changed
//! entity either. Rejecting such a command would make a form that saves unchanged values an
//! error, and recording it would fill history with entries that changed nothing.
//!
//! # Undo
//!
//! [`Executed::inverse`] is the command that undoes the one just executed, computed from the
//! state before its write, in the same call: from the draft the commands before it in a batch
//! left, for a command in a batch. The core keeps no undo stack; the client that wants undo keeps
//! the inverses it was handed, and executing one is an ordinary command. It is checked against
//! the document as it is then, written as the person and client that execute it and shown in
//! history under its own command name, and it returns its own inverse, which redoes the change.
//! An inverse that no longer fits (the item was deleted since, the status it names was deleted,
//! the workflow's allow-list forbids the move back) is refused with a typed error and writes
//! nothing; it is no exception to a rule the original command was held to.
//!
//! Every command family has inverses, and the module docs of each family have its table. A
//! creation is undone by the deletion of what it created (`CreateItem` by `DeleteItem`,
//! `CreatePerson`, `CreateProject`, `CreateField` and `CreateView` by the deletion of the same
//! kind), which stays in the document as a deleted entity under its ID, so the redo is the
//! restoration of that entity, not a second creation. A deletion is undone by the restoration,
//! an edit by an edit that sets what the entity held, `AddFieldOption` by `DeleteFieldOption`,
//! and a `Batch` by a `Batch` of the inverses of its commands in the opposite order. The kinds
//! [`Command::without_inverse`](crate::Command::without_inverse) names have none whatever they
//! change (`CreateWorkflow`, `AddStatus`, `DeleteStatus`, `SetProjectWorkflow`,
//! `SetProjectKeyPrefix`, `DeleteFieldOption` and `ChangeFieldType`).
//!
//! A command that changed nothing has none, nor has one whose change no command puts back
//! exactly:
//!
//! * a `MoveItem` of an item under a deleted parent;
//! * a `ReorderItem` of an item whose rank another item holds;
//! * a `ReorderStatus`, `ReorderFieldOption` or `ReorderView` of an entry when another entry of
//!   its list, live or deleted, has a rank from that of the live entry right below it to that of
//!   the one right above it (the ends of the list are no bound), those two excepted: a deleted
//!   entry in the gap or beyond the end the entry sat at, or an entry sharing a rank with it or
//!   with a neighbour. The reorder names those neighbours and takes a rank between theirs as they
//!   are when it runs, which a batch's inverses change; a `ReorderView` also has none while a row
//!   of the document cannot be read as a view;
//! * a `SetFieldValue` over a value written as another type, a `SetStatus` of an item that stores
//!   no status;
//! * a `DeleteItem` while another node holds a mark naming the item, and a `RestoreItem` that
//!   clears a mark an inverse deletion would not write again (the item's own, one on a node
//!   outside its subtree or that keeps its own tombstone, or one that names a node live below
//!   the item);
//! * a `SetTransitions` over an allow-list that names a deleted status or is not stored sorted
//!   and without repeats;
//! * a `DisableFieldForProject` of a field that is not the last one of the project's list;
//! * a `RenameWorkspace` of a workspace that has no name yet;
//! * a `Batch` with a command of any of these kinds.
//!
//! The module docs of the families give the reasons.
//!
//! # A write that fails half-way
//!
//! The CRDT library has no rollback: a write that fails after the command's first write leaves
//! that command's writes pending in the document, and the next commit would include them. After
//! any failure inside the store the core therefore drops the store and opens the workspace again,
//! so the document in memory is what is on disk, and the command left nothing behind. If opening
//! again fails too, or the folder now holds another workspace than the one the core was opened
//! with, the core is closed: every call returns [`KeelError::Storage`], naming the reason, until
//! the workspace is opened anew. A failure that left the document usable does not close the
//! core and does not give the document up: see "A document the folder no longer gives back".
//! When the document read again holds a version the subscribers were not told of (a record the
//! failed write did append, or one another process wrote), one change event without a command ID
//! is sent; when it is the version they know, none is.
//!
//! # Updates from other replicas
//!
//! [`Core::export_updates_since`] and [`Core::import_updates`] exchange changes with another
//! replica of the workspace (another local process now, the relay later). An import is made
//! durable by the store before it returns, and sends a change event without a command ID.
//! Then, when it took in changes, the core normalizes the document (the
//! [`normalize`](crate::normalize) module): it repairs the states a merge can leave behind that
//! no command writes, with commits of the system author (`SYSTEM_PERSON`, client `system`),
//! and sends one more event for each repair commit. A repair that fails never fails the import;
//! see [`Imported::normalized`]. [`Core::open`] normalizes the same way, unless the workspace
//! opens read-only.
//!
//! # Other processes' changes
//!
//! The other processes of a workspace (the app, the CLI, the MCP server) write their changes to
//! logs of their own in the workspace folder. [`Core::open`] reads every log, and
//! [`Core::take_in_local_changes`] reads what they appended since this core last looked. The
//! caller decides when to look (the core starts no thread). It is an entry point next to
//! [`import_updates`](Core::import_updates) and not a use of it: a record of another process is in
//! that process's log already, so handing it to `import_updates` would append it to this
//! process's log too, and every running process would store every record a second time. The two
//! share everything after the document changed: normalization, one index update for the changes
//! and the repairs, one change event without a command ID, and one event for each repair. The
//! changes keep the authors, clients and command names their writers recorded.
//!
//! A call that finds nothing new sends no event, writes nothing, opens no log segment whose length
//! is what it was at the last call (except one that ends in a record that does not check out, which
//! is read at every call until it is whole) and does not normalize (a normalization that did not
//! settle is made again by the next call that takes something in, an import or an open). Its
//! result, [`LocalChanges::changed`], says whether anything was taken in. A call that took changes
//! in appends nothing to this process's log for them: the only writes are the repairs of
//! normalization and, when the changes left the schema version register below the version of the
//! document, the rewrite of the register that an import makes too (with the same handling of a
//! rewrite that fails after its commit: the core reads the workspace again before it normalizes,
//! indexes or announces).
//!
//! What a call could not read is in [`LocalChanges::damage`]. A log that does not check out is
//! read up to the damage, reported once, and not read further (`retryable` is `false`), and the
//! other logs are taken in all the same. A call reports what its own scan found; the damage an
//! open found (the store stops reading such a log, so no scan meets it again) is reported once,
//! by the next call that succeeds, and so is the damage a reopen after a failure found (the
//! call after it reports it, even if the same damage was reported before). The damage the reload
//! of a compaction is the first to meet in a log another process wrote (also when the compaction
//! then fails) is reported the same way, once; a compaction does not report again what an open,
//! a scan or an earlier compaction did. A log that could not be read (an I/O error) is reported
//! with `retryable` set, by every call that meets the error, since the next call reads it again.
//! An append another process has not finished is not
//! damage, at an open or a call; it is read again by the next call. Changes that raise the
//! schema version above what this build understands make the workspace read-only (queries answer, [`Core::execute`]
//! returns [`KeelError::ReadOnly`], and the event is sent); a read-only workspace takes in
//! changes too, and is not indexed. The `keel-store` persistence docs have the rules of the
//! reading, including the order in which this process flushes what it took in.
//!
//! # The index
//!
//! The workspace folder holds a SQLite index of the document (derived data), in a file of its own
//! for each index schema version ([`index_file_name`](crate::index_file_name)), so that builds of
//! different versions never replace each other's. An open that may write removes the files of
//! earlier versions once no other process has the workspace open for writing. A
//! command that made a commit updates the index with the entities it changed before the
//! subscribers are told, so a query issued on an event sees the change; an import and a
//! compaction that took in changes, and a call of `take_in_local_changes` that did, catch it up
//! once, after their repairs, from the history records of the commits the file does not hold yet,
//! which is as much work as those commits and not as much as the workspace.
//! [`Core::open`] of a writable workspace brings the index current before it returns the same
//! way: a file that is
//! missing, damaged, of another schema, or recorded at a version the document does not hold and
//! is not behind is rebuilt in full, one recorded at the document's own version is used as it is,
//! one recorded at an earlier version of the document is caught up, and one recorded at a version
//! the document is behind is left alone (the document answers until it has taken that in). The
//! `pipeline` module docs say
//! what a failing index does (queries use the document until the index is rebuilt, and no
//! command fails for it, so an index that could not be built does not stop a workspace from
//! opening), what a workspace that is read-only or still being created has, and how the
//! processes of one workspace share the file. A workspace that becomes read-only while it is open
//! (changes of a newer schema version taken in by a compaction, including the one a command or
//! an import triggers, or by [`Core::take_in_local_changes`], or found by a reopen after a failed
//! write) writes nothing new to the index file, lets go of it (SQLite then checkpoints what this
//! process had already committed into the file, so its bytes may change, not its content or
//! recorded version) and answers from the document, from the call that made it read-only on.
//!
//! [`Query::Items`], [`Query::Search`] and [`Query::ListProjects`], and [`Query::ListChildren`]
//! without `include_deleted`, are answered by the index; every other query, and `ListChildren`
//! with `include_deleted`, reads the document.
//! Those four answer from the document when the index cannot answer for exactly this core's
//! document version (it is unavailable, the workspace is read-only and has none, another process
//! rewrote the file, or a read failed): `ListChildren` and `ListProjects` read the document
//! directly, `Query::Items` and `Query::Search` run the same query on a temporary index built
//! from the document in memory, which costs a read of the whole document (and, for a search, the
//! tokenizing of every title and description).
//!
//! [`Query::History`] and [`Query::Activity`] are answered by the index too, from the history rows
//! it derives from the document's change log (every command adds the rows of its commit in the
//! same update as its entities; a rebuild walks the whole log). When the index cannot answer for
//! this core's document version they run the same read on a temporary index of the people and
//! history of the document, built in memory, which walks the whole change log. A page beyond the
//! limits is refused with [`ValidationError::Filter`] before either is read.
//!
//! # An older build that has the workspace open
//!
//! A document of an older schema version is not migrated while a build that does not write this
//! version has the workspace open for writing: it would go on acknowledging edits it checked
//! against a schema the document has left. The workspace then opens read-only, neither migrated
//! nor indexed, queries answer from the document, and [`Core::execute`] returns
//! [`KeelError::OlderWriter`], whose message names the older process
//! ([`Core::older_writer_notice`]). It stays read-only until it is opened again; an open after the
//! older process has let go migrates, also while this core is still open. The `keel-store`
//! persistence docs say how such a process is told and how one that is still opening is kept out.
//!
//! # A snapshot that is passed over
//!
//! An open that passed over a damaged snapshot, or one of another workspace, for an older one may
//! lack changes that were acknowledged: a compaction that wrote a snapshot removed the logs it
//! holds. The workspace then opens read-only, neither migrated nor indexed, queries answer from
//! the document, and [`Core::execute`] returns [`KeelError::DamagedSnapshot`], whose message names
//! the file ([`Core::damaged_snapshot_notice`]). This holds for every open: [`Core::open`],
//! [`Core::open_as_agent`] and the reopen after a failed write or compaction. A compaction fails,
//! writing no snapshot and removing nothing, on such a file numbered above the snapshot the
//! core's document is based on; when that file is the newest, the reopen that follows is how a
//! running core comes to say it. The `keel-store` persistence docs have what such an open leaves
//! as it is.
//!
//! # A document the folder no longer gives back
//!
//! The folder can stop holding what a running core holds: the snapshot it loaded removed or
//! damaged from outside, next to a newer one that does not load. A core whose document is still
//! usable after a failure (a compaction that refused, taking in changes that failed) then keeps
//! it when the folder does not open again, or opens with less than the core holds. It is
//! read-only from then on: queries answer from the document, [`Core::execute`] returns
//! [`KeelError::DamagedSnapshot`] with the message [`Core::damaged_snapshot_notice`] has, and
//! [`Core::backup`] saves the document, which is the way back.
//!
//! # Compaction
//!
//! After an acknowledged command (or import) the core compacts when the update log has gathered
//! as many records or bytes as [`CompactionPolicy`] allows. A compaction that cannot run (another
//! process has the workspace open) or fails never fails the command that triggered it; it is
//! tried again after the log has grown by a quarter of the record threshold. A compaction that
//! fails for another reason than a busy or read-only workspace is followed by opening the
//! workspace again, within the limits of the previous section. A compaction that
//! took in the changes of processes that ended since this one loaded is followed by
//! normalization, as an import is, before the index is brought current (one catch-up for both),
//! and a repair that fails is reported by [`Core::normalization`] and fails nothing.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use keel_domain::{
    AuthorContext, Client, CommandId, CommitMeta, IdSourceExt, PeerId, PeerInfo, Person, PersonId,
    Sha256Hex, Timestamp, WorkspaceId,
};
use keel_store::{
    CURRENT_SCHEMA_VERSION, CreateStage, OpenReport, SkipKind, Skipped, Source, Store, StoreError,
    WorkspaceDoc,
};
use serde::Serialize;

use crate::agent::AgentIdentity;
use crate::commands::{
    self, Command, Env, LastRanks, MAX_ATTACHMENT_BYTES, NewPerson, Plan, StoredBlob,
    WorkspaceSummary, check_file_name, media_type,
};
use crate::config::{CoreConfig, PeerPolicy, SharedClock, SharedIds};
use crate::error::{Candidates, KeelError, ValidationError};
use crate::event::{ChangeEvent, ChangeRef, ChangedEntity, Subscription, Version};
use crate::normalize::{self, Normalized};
use crate::pipeline::IndexPipeline;
use crate::query::{self, Query, QueryResult};

/// What [`Core::open_attachment`] found.
#[derive(Debug)]
pub enum AttachmentContent {
    /// The content, open at its start.
    Present(File),
    /// The attachment store does not hold it.
    Missing,
}

/// What [`Core::execute`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Executed {
    /// Names this execution. The commit records it, so history can name the command; when
    /// `change` is `None` it is recorded nowhere.
    pub command_id: CommandId,
    /// The commit the command made, or `None` when it changed nothing and so made none.
    pub change: Option<ChangeRef>,
    /// The document version after the command.
    pub version: Version,
    /// The entities the command created, in the order it wrote them: what a client reads to
    /// find the ID of the project or item it just made. Empty when `change` is `None`.
    pub created: Vec<ChangedEntity>,
    /// Every entity the command wrote, the created ones included, and every item that reads
    /// differently because of what it wrote (a node whose deletion mark names an item the
    /// command deletes reads that item's tombstone): what the change event carries. Empty when
    /// `change` is `None`.
    pub changed: Vec<ChangedEntity>,
    /// The command that undoes this one: executed on the state this command left, it brings back
    /// what this command changed, and it returns its own inverse (redo). `None` when `change` is
    /// `None`, and when no single command puts the change back: the kinds of command that
    /// `Command::without_inverse` names, and the changes the docs of the command families name.
    pub inverse: Option<Command>,
}

/// A stored entity that is left out of every read because it cannot be read
/// ([`Core::unreadable_rows`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableRow {
    /// `workspace`, `person`, `peer`, `workflow`, `field`, `view`, `dependency` or `node`.
    pub entity: &'static str,
    /// The key the entity is stored under; for a node its ID, or its place in the tree
    /// (`peer@counter`) when it has no readable ID.
    pub id: String,
    pub reason: String,
}

/// What [`Core::import_updates`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// Whether the document holds changes it did not hold before.
    pub changed: bool,
    /// Whether some of the imported changes wait for changes the document does not have yet.
    pub pending: bool,
    /// The document version after the import and the repairs normalization made after it.
    pub version: Version,
    /// What normalization did after the import (see the [`normalize`](crate::normalize)
    /// module docs). A repair that failed is reported here and does not fail the import, which
    /// is durable before normalization starts. An import that took in nothing reports the
    /// default, unless the last normalization did not settle: that one is made again.
    pub normalized: Normalized,
}

/// What [`Core::take_in_local_changes`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalChanges {
    /// Whether the document holds changes it did not hold before. When it is `false` the call
    /// sent no event and wrote nothing.
    pub changed: bool,
    /// How many records of other processes' logs were read. A record that waits for changes the
    /// document does not have yet counts, though it changes nothing until they arrive.
    pub records: usize,
    /// The document version after the call and the repairs normalization made after it.
    pub version: Version,
    /// What normalization did after the changes taken in; the default when nothing was taken in.
    pub normalized: Normalized,
    /// What the call could not read, one entry for each; an append another process has not
    /// finished is not one of them. A damaged log is reported by the call that finds it, and
    /// is not read further; the other logs are taken in whatever one of them holds.
    pub damage: Vec<LogDamage>,
}

/// What [`Core::backup`] is asked for besides the destination. The default is a backup of
/// everything that replaces no file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackupOptions {
    /// Replace a file that is at the destination already.
    pub replace: bool,
    /// Leave the attachments out.
    pub document_only: bool,
}

/// One file a backup holds besides its manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupEntry {
    /// The name in the archive, with `/` between folders.
    pub path: String,
    pub size: u64,
    /// Lowercase hexadecimal.
    pub sha256: String,
}

/// What [`Core::backup`] wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupReport {
    pub path: PathBuf,
    /// The size of the backup file in bytes.
    pub size: u64,
    pub entries: Vec<BackupEntry>,
    /// The version of the document in the backup.
    pub version: Version,
    pub schema_version: u32,
    /// Attachment files whose content does not have the SHA-256 their path says. They are in
    /// the backup as they are.
    pub mismatched_attachments: Vec<String>,
    /// Where the logs on disk could not be read, and records that wait for predecessors that
    /// are in no log. What only they hold is not in the backup. A snapshot is never listed: a
    /// damaged one that may hold changes fails the backup.
    pub left_out: Vec<LogDamage>,
}

/// A log of another process the call could not take in, and where it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogDamage {
    /// The peer whose log it is.
    pub peer: PeerId,
    /// The number of the segment of that peer's log.
    pub segment: u64,
    /// The byte offset in the segment where the trouble starts; records before it were taken in.
    pub offset: u64,
    /// What is wrong, in words.
    pub detail: String,
    /// Whether the read failed in a way the next call reads again (the file could not be opened
    /// or read) and the trouble may be gone by then. `false` for a log that does not check out:
    /// it is not read further, and what it holds from `offset` on stays out of the document.
    pub retryable: bool,
}

impl LogDamage {
    /// The final damage the load of an open found in the logs (see [`OpenReport::damage`]); a
    /// snapshot is not a log and is left out.
    fn found_by_open(report: OpenReport) -> Vec<Self> {
        report.damage.into_iter().filter_map(Self::of).collect()
    }

    /// What a store skipped in a log, as damage; `None` for a skipped snapshot.
    fn of(skipped: Skipped) -> Option<Self> {
        let retryable = skipped.kind == SkipKind::Unreadable;
        match skipped.source {
            Source::Log(at) => Some(Self {
                peer: at.peer,
                segment: at.segment,
                offset: at.offset,
                detail: skipped.detail,
                retryable,
            }),
            Source::Snapshot { .. } => None,
        }
    }
}

/// One open workspace.
pub struct Core {
    dir: PathBuf,
    /// `None` when reopening after a failure did not work.
    store: Option<Store>,
    config: CoreConfig,
    subscribers: Vec<mpsc::Sender<ChangeEvent>>,
    /// A test hook: the next command fails after this many of its steps were written.
    fail_after: Option<usize>,
    /// A test hook: how the next append of a command's record to the log fails.
    fail_append: Option<AppendFailure>,
    /// The log size (in records) before which a failed compaction is not tried again.
    retry_compaction_at: usize,
    index: IndexPipeline,
    /// The highest item rank of each project, for the document version it was computed at.
    /// Used only while the document is at exactly that version, so an import, a reopen or a
    /// compaction that changes the document makes it unused, never wrong.
    rank_cache: Option<RankCache>,
    /// A test hook: called right after a command's commit is durable, before the index is
    /// updated.
    after_commit: Option<Box<dyn Fn() + Send>>,
    /// A test hook: called with the core as a subscriber could see it, right before an event is
    /// sent.
    event_probe: Option<EventProbe>,
    /// What normalization did at the last open or import that took in changes.
    normalized: Normalized,
    /// The document version of the last change event sent, or the one the workspace was opened
    /// at, which is what the subscribers have been told of.
    published: Option<Version>,
    /// A test hook: the repair commit of the next import this names fails.
    fail_repair: Option<(usize, usize)>,
    /// The most passes an import's normalization makes.
    max_passes: u32,
    /// The agent identity this core was opened as, which `execute` writes the person of before
    /// the first command that changes the document; `None` for any other core.
    agent: Option<AgentSeat>,
    /// The workspace this core was opened or created on, which every reopen of the folder has to
    /// find again.
    workspace: WorkspaceId,
    /// Why the workspace could not be opened again after a failure, while the core is closed.
    closed_by: Option<String>,
    /// How many times a compaction was started since this core was opened or created.
    compaction_attempts: u64,
    /// The final damage this core found in the logs by reading all of them (the open, the
    /// reopens after a failure, and the reload of a compaction), which the store reports once
    /// and no scan reports again; the next `take_in_local_changes` that succeeds delivers it.
    pending_damage: Vec<LogDamage>,
}

/// An agent identity and the workspace its person is derived in.
struct AgentSeat {
    identity: AgentIdentity,
    workspace: WorkspaceId,
    person: PersonId,
}

/// A test hook: where the append of a command's record fails.
#[derive(Debug, Clone, Copy)]
enum AppendFailure {
    /// Before the record is written.
    BeforeWrite,
    /// After the record is written, before it is flushed.
    AfterWrite,
}

type EventProbe = Box<dyn FnMut(&Core, &ChangeEvent) + Send>;

struct RankCache {
    version: keel_store::Version,
    ranks: LastRanks,
}

fn closed(reason: Option<&str>) -> KeelError {
    KeelError::Storage(match reason {
        Some(reason) => format!(
            "the workspace was closed after a failed write and could not be opened again ({reason}); open it anew"
        ),
        None => "the workspace was closed after a failed write and could not be opened again; open it anew"
            .to_owned(),
    })
}

impl Core {
    /// Creates the workspace folder `dir`. One commit, made as the author of the config's peer
    /// policy, names the workspace and writes its first person, `first_person`, whose ID is that
    /// author's person, and its default workflow. Everything is checked before anything is
    /// written.
    ///
    /// Creation is all or nothing across a crash or a failure. The folder becomes a workspace
    /// (`workspace.json` appears) only after that commit is flushed, so a folder either opens
    /// with its workspace row, first person and default workflow, or does not open at all
    /// ([`Core::open`] then refuses it) and creating again at the same place removes what the
    /// interrupted creation left and starts over. Only what is recognised as the leftovers of an
    /// unfinished creation is removed; a folder that holds a workspace is refused and not
    /// touched, and so is one that holds files this creation does not recognise. The creation
    /// holds the folder exclusively, so another process that creates or opens it meanwhile is
    /// refused. The `keel-store` persistence docs have the sequence.
    ///
    /// # Errors
    ///
    /// [`KeelError::Validation`] for a blank workspace or person name or for the system person
    /// as author, [`KeelError::Storage`] when the folder cannot be created, already holds a
    /// workspace or is held by another process.
    pub fn create(
        dir: &Path,
        name: &str,
        first_person: &NewPerson,
        config: CoreConfig,
    ) -> Result<Self, KeelError> {
        Self::create_with(dir, name, first_person, config, None, &|_| {})
    }

    /// [`create`](Self::create) that calls `hook` at each stage of the creation, so that a test
    /// can stop it, for instance by aborting the process, at a point it chooses. Not part of
    /// the API.
    ///
    /// # Errors
    ///
    /// Those of [`create`](Self::create).
    #[doc(hidden)]
    pub fn create_hooked(
        dir: &Path,
        name: &str,
        first_person: &NewPerson,
        config: CoreConfig,
        hook: &dyn Fn(CreateStage),
    ) -> Result<Self, KeelError> {
        Self::create_with(dir, name, first_person, config, None, hook)
    }

    fn create_with(
        dir: &Path,
        name: &str,
        first_person: &NewPerson,
        config: CoreConfig,
        fail_after: Option<usize>,
        hook: &dyn Fn(CreateStage),
    ) -> Result<Self, KeelError> {
        let workspace_id: WorkspaceId = config.ids.next_id();
        let author = config.peer_policy.author;
        let ids = SharedIds(config.ids.clone());
        let at = config.clock.now();
        let env = Env {
            at,
            by: author.person,
            ids: &ids,
            blobs: &|_| Ok(None),
        };
        let plan = commands::plan_create(&env, workspace_id, name, first_person)?;
        let store = Store::begin_create_hooked(
            dir,
            workspace_id,
            &ids,
            &SharedClock(config.clock.clone()),
            &config.store_policy(),
            hook,
        )?;
        let mut core = Self {
            dir: dir.to_path_buf(),
            store: Some(store),
            config,
            subscribers: Vec::new(),
            fail_after,
            fail_append: None,
            retry_compaction_at: 0,
            index: IndexPipeline::off(),
            rank_cache: None,
            after_commit: None,
            event_probe: None,
            normalized: Normalized::default(),
            published: None,
            fail_repair: None,
            max_passes: normalize::MAX_PASSES,
            agent: None,
            workspace: workspace_id,
            closed_by: None,
            compaction_attempts: 0,
            pending_damage: Vec::new(),
        };
        core.commit_plan(&author, &plan, at)?;
        hook(CreateStage::CommandDurable);
        core.store
            .as_mut()
            .ok_or_else(|| closed(core.closed_by.as_deref()))?
            .finish_create()?;
        // The folder is a workspace now, and only now gets an index file.
        core.start_index();
        core.compact_if_due();
        Ok(core)
    }

    /// Opens the workspace folder `dir`. A workspace whose newest snapshot is damaged or of
    /// another workspace while an older one loads is opened from the older one, read-only: every command returns
    /// [`KeelError::DamagedSnapshot`], and
    /// [`damaged_snapshot_notice`](Self::damaged_snapshot_notice) has what to tell the user.
    /// A workspace written by a newer Keel opens read-only:
    /// queries work, and every command returns [`KeelError::ReadOnly`]. A workspace whose
    /// document is of an older schema version than this build's, while an older build has it open
    /// for writing, opens read-only too: it is not migrated, and every command returns
    /// [`KeelError::OlderWriter`], whose message names that process
    /// ([`older_writer_notice`](Self::older_writer_notice)). Neither is normalized or indexed.
    /// Any other workspace is migrated when it is older, after a backup of the document as it
    /// was is written to the data folder's `backups/`, and then normalized (see the
    /// [`normalize`](crate::normalize) module docs): the states a merge left in it are repaired
    /// by commits of the system author before the index is brought current, and a repair that
    /// cannot be made does not stop the workspace from opening
    /// ([`normalization`](Self::normalization) says what happened).
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the folder is not a workspace this Keel can open, and
    /// [`KeelError::MigrationBackup`] when the workspace is to be migrated and that backup
    /// cannot be written: nothing is migrated then.
    pub fn open(dir: &Path, config: CoreConfig) -> Result<Self, KeelError> {
        Self::open_hooked(dir, config, normalize::MAX_PASSES, None)
    }

    /// [`open`](Self::open) that normalizes with at most `max_passes` passes, and fails the
    /// repair commit `fail_at` names (its index, and the number of steps it writes first), so
    /// that a test can show what a bound that is hit and a repair that fails leave. Not part of
    /// the API.
    ///
    /// # Errors
    ///
    /// Those of [`open`](Self::open).
    #[doc(hidden)]
    pub fn open_hooked(
        dir: &Path,
        config: CoreConfig,
        max_passes: u32,
        fail_at: Option<(usize, usize)>,
    ) -> Result<Self, KeelError> {
        Self::open_inner(dir, config, max_passes, fail_at, None, None)
    }

    /// [`open_hooked`](Self::open_hooked) that also hands `hold` a second handle on the lock of
    /// the peer slot the first open of the store took (`None` when it took none), right after
    /// that open and before anything is repaired. The handle keeps the lock held after the
    /// store is dropped, for as long as it is open. Not part of the API.
    ///
    /// # Errors
    ///
    /// Those of [`open`](Self::open), and [`KeelError::Storage`] when the handle cannot be
    /// duplicated.
    #[doc(hidden)]
    pub fn open_hooked_holding_peer_lock(
        dir: &Path,
        config: CoreConfig,
        max_passes: u32,
        fail_at: Option<(usize, usize)>,
        hold: &mut dyn FnMut(Option<std::fs::File>),
    ) -> Result<Self, KeelError> {
        Self::open_inner(dir, config, max_passes, fail_at, Some(hold), None)
    }

    fn open_inner(
        dir: &Path,
        config: CoreConfig,
        max_passes: u32,
        fail_at: Option<(usize, usize)>,
        hold: Option<&mut dyn FnMut(Option<std::fs::File>)>,
        expected: Option<WorkspaceId>,
    ) -> Result<Self, KeelError> {
        let (mut store, report) = match expected {
            Some(workspace) => Store::open_expecting(dir, &config.store_policy(), workspace)?,
            None => Store::open(dir, &config.store_policy())?,
        };
        let workspace = store.workspace_id();
        let mut pending_damage = LogDamage::found_by_open(report);
        if let Some(hold) = hold {
            hold(store.duplicate_peer_lock()?);
        }
        // Before the index catches up, so that a repair costs no second index update.
        let outcome = normalize::run(&mut store, &config, fail_at, max_passes);
        if outcome.failed.is_some() {
            // The failed commit may have left writes pending in the document: it is read again
            // from what is on disk. Only a store that writes attempts a repair commit, so it
            // holds a peer slot, which is named so that the open waits a short, bounded time
            // for its lock if its release is late, instead of writing as a new peer.
            let peer = store.peer_id();
            drop(store);
            let (reopened, report) = Store::open_expecting(
                dir,
                &config.store_policy().after_release_of(peer),
                workspace,
            )?;
            store = reopened;
            Self::add_pending_damage(&mut pending_damage, LogDamage::found_by_open(report));
        }
        let published = store.doc().version().ok().map(Version);
        let mut core = Self {
            dir: dir.to_path_buf(),
            store: Some(store),
            config,
            subscribers: Vec::new(),
            fail_after: None,
            fail_append: None,
            retry_compaction_at: 0,
            index: IndexPipeline::off(),
            rank_cache: None,
            after_commit: None,
            event_probe: None,
            normalized: outcome.report,
            published,
            fail_repair: None,
            max_passes,
            agent: None,
            workspace,
            closed_by: None,
            compaction_attempts: 0,
            pending_damage,
        };
        core.start_index();
        core.remove_superseded_indexes();
        Ok(core)
    }

    /// Removes the index files of earlier schema versions, unless the workspace is read-only or
    /// another process, which may hold one of them, has it open for writing.
    fn remove_superseded_indexes(&self) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        // The slots are looked at only when there is something to remove, since looking at one
        // locks it for a moment.
        if store.is_read_only()
            || !keel_index::has_superseded_indexes(&self.dir)
            || !matches!(store.another_writer_is_open(), Ok(false))
        {
            return;
        }
        // Nothing reads these files; one that cannot be removed is tried again at the next open.
        let _ = keel_index::remove_superseded_indexes(&self.dir);
    }

    /// Opens `workspace`, as [`choose_workspace`](crate::choose_workspace) or
    /// [`list_workspaces`](crate::list_workspaces) found it, as the agent identity `identity`:
    /// the core writes as the identity's person and client (see [`author`](Self::author)), and
    /// the opening is otherwise [`open`](Self::open)'s, read-only workspaces included.
    ///
    /// The person is not written by the open. The first command that changes the document writes
    /// it (see the module docs), so a core that only reads, or whose first command is refused or
    /// changes nothing, leaves the people of the workspace and its version as they were.
    ///
    /// # Errors
    ///
    /// [`ValidationError::WorkspaceUnreadable`] for a workspace that has a `problem` or no ID,
    /// [`KeelError::Storage`] for a folder that is not that workspace or cannot be opened, and
    /// [`KeelError::MigrationBackup`] as [`open`](Self::open) returns it.
    pub fn open_as_agent(
        workspace: &WorkspaceSummary,
        identity: &AgentIdentity,
    ) -> Result<Self, KeelError> {
        Self::open_as_agent_with(workspace, identity, |config| config)
    }

    /// [`open_as_agent`](Self::open_as_agent) with the settings `tune` changes: it gets the
    /// configuration of the identity and returns the one the core is opened with, for another
    /// clock, ID source, device label or compaction policy (a process that runs once and ends
    /// takes [`CompactionPolicy::never`](crate::CompactionPolicy::never)). What it does to the
    /// config's peer policy is undone: the core writes as the identity.
    ///
    /// # Errors
    ///
    /// Those of [`open_as_agent`](Self::open_as_agent).
    pub fn open_as_agent_with(
        workspace: &WorkspaceSummary,
        identity: &AgentIdentity,
        tune: impl FnOnce(CoreConfig) -> CoreConfig,
    ) -> Result<Self, KeelError> {
        let unreadable = |problem: &str| {
            KeelError::from(ValidationError::WorkspaceUnreadable {
                workspace: workspace
                    .id
                    .map_or_else(|| workspace.dir.display().to_string(), |id| id.to_string()),
                problem: problem.to_owned(),
                available: Candidates {
                    shown: Vec::new(),
                    total: 0,
                },
            })
        };
        if let Some(problem) = &workspace.problem {
            return Err(unreadable(problem));
        }
        let Some(id) = workspace.id else {
            return Err(unreadable("its ID is not known"));
        };
        let author = identity.author(id);
        let mut config = tune(CoreConfig::new(author));
        config.peer_policy = PeerPolicy::new(author);
        // The person is derived from the ID the caller was told; the folder has to hold that
        // workspace, which the open checks before it writes anything.
        let mut core = Self::open_inner(
            &workspace.dir,
            config,
            normalize::MAX_PASSES,
            None,
            None,
            Some(id),
        )?;
        core.agent = Some(AgentSeat {
            identity: identity.clone(),
            workspace: id,
            person: author.person,
        });
        Ok(core)
    }

    /// The author this core writes as, and the only one [`execute`](Self::execute) accepts: for
    /// a core opened as an agent identity, the identity's person and client.
    #[must_use]
    pub const fn author(&self) -> AuthorContext {
        self.config.peer_policy.author
    }

    fn store(&self) -> Result<&Store, KeelError> {
        self.store
            .as_ref()
            .ok_or_else(|| closed(self.closed_by.as_deref()))
    }

    /// Whether nothing can be written to the workspace: it was written by a newer Keel, an
    /// older build had it open for writing when it was opened with migrations pending
    /// ([`older_writer_notice`](Self::older_writer_notice)), it was opened past a snapshot, or
    /// it keeps a document its folder no longer gives back
    /// ([`damaged_snapshot_notice`](Self::damaged_snapshot_notice) for the last two).
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.store.as_ref().is_some_and(Store::is_read_only)
    }

    /// The client of the older build that keeps the workspace read-only; `None` for a core
    /// that is read-only for another reason or not at all. [`Client::System`](crate::Client)
    /// when the client could not be told.
    #[must_use]
    pub fn older_writer(&self) -> Option<Client> {
        self.store.as_ref().and_then(Store::older_writer)
    }

    /// What to tell a user whose workspace is read-only because an older build has it open: the
    /// message of [`KeelError::OlderWriter`]. `None` for any other core.
    #[must_use]
    pub fn older_writer_notice(&self) -> Option<String> {
        self.older_writer()
            .map(|writer| keel_store::older_writer_message(writer, CURRENT_SCHEMA_VERSION))
    }

    /// What to tell a user whose workspace is read-only because its newest snapshot is damaged
    /// or of another workspace and it was opened from an older one: the files, and that changes
    /// made after the older one may be missing. For a core that keeps a document its folder no
    /// longer gives back (see the module docs): why, and how to save it. It is also the message
    /// of [`KeelError::DamagedSnapshot`]. `None` for any other core.
    #[must_use]
    pub fn damaged_snapshot_notice(&self) -> Option<String> {
        self.store.as_ref().and_then(Store::damaged_snapshot_notice)
    }

    /// Whether a newer Keel wrote the document, so that this build can only read it, and a copy
    /// of it too. `false` for a core that is closed.
    #[must_use]
    pub fn is_newer_document(&self) -> bool {
        self.store.as_ref().is_some_and(|store| {
            store
                .doc()
                .schema_version()
                .is_ok_and(|version| version > CURRENT_SCHEMA_VERSION)
        })
    }

    /// The peer ID this process writes as.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed.
    pub fn peer_id(&self) -> Result<PeerId, KeelError> {
        Ok(self.store()?.peer_id())
    }

    /// The current document version.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the document cannot be read.
    pub fn version(&self) -> Result<Version, KeelError> {
        Ok(Version(self.store()?.doc().version()?))
    }

    /// The whole document as sorted-key JSON, equal for equal documents. For tests and
    /// diagnostics: its shape follows the storage layout and can change with it. A client that
    /// hands data to another tool uses [`export_json`](Self::export_json), whose format is
    /// documented and versioned.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed.
    pub fn canonical_export(&self) -> Result<serde_json::Value, KeelError> {
        Ok(self.store()?.doc().canonical_export())
    }

    /// The stored entities that are left out of every read because they are not of the shape
    /// Keel writes, or sit where no read can place them (ARCHITECTURE.md section 4.1); empty for
    /// a workspace only Keel has written.
    /// The same document gives the same list on every replica.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed.
    pub fn unreadable_rows(&self) -> Result<Vec<UnreadableRow>, KeelError> {
        Ok(self
            .store()?
            .doc()
            .unreadable()
            .into_iter()
            .map(|row| UnreadableRow {
                entity: row.entity,
                id: row.id,
                reason: row.reason,
            })
            .collect())
    }

    /// What normalization did at the last [`open`](Self::open) or import that took in changes.
    #[must_use]
    pub const fn normalization(&self) -> &Normalized {
        &self.normalized
    }

    /// Every domain rule the document breaks and how each is handled; see
    /// [`normalize::check_invariants`](crate::normalize::check_invariants).
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the document cannot be read.
    pub fn check_invariants(&self) -> Result<Vec<keel_domain::Violation>, KeelError> {
        normalize::check_invariants(self.store()?.doc())
    }

    /// Runs a read.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed, or a row the query asks for by its ID
    /// cannot be read. A list leaves such a row out (ARCHITECTURE.md section 4.1).
    pub fn query(&self, query: &Query) -> Result<QueryResult, KeelError> {
        let reader = if self.is_read_only() {
            None
        } else {
            self.index.reader()
        };
        query::run(self.store()?.doc(), reader, query)
    }

    /// Puts the content of the file at `path` in the workspace's attachment store, the first
    /// half of attaching it: [`Command::AddAttachment`] then writes the reference. It writes
    /// nothing to the document and is not undone; content the store holds is not written again.
    ///
    /// # Errors
    ///
    /// [`KeelError::Validation`] when the file's name is not one an attachment can have or the
    /// file is over [`MAX_ATTACHMENT_BYTES`](crate::MAX_ATTACHMENT_BYTES),
    /// [`KeelError::ReadOnly`], [`KeelError::OlderWriter`] or [`KeelError::DamagedSnapshot`]
    /// for a read-only workspace, and
    /// [`KeelError::Storage`] when the core is closed, `path` is not a file or cannot be read, or
    /// the content cannot be written.
    pub fn store_blob(&mut self, path: &Path) -> Result<StoredBlob, KeelError> {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ValidationError::AttachmentName(path.display().to_string()))?;
        check_file_name(file_name)?;
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        let (sha256, size) = store.store_blob(path, MAX_ATTACHMENT_BYTES)?.ok_or(
            ValidationError::AttachmentTooLarge {
                limit: MAX_ATTACHMENT_BYTES,
            },
        )?;
        Ok(StoredBlob {
            sha256,
            file_name: file_name.to_owned(),
            size,
            media_type: media_type(file_name).to_owned(),
        })
    }

    /// The content an attachment's `sha256` names. Content the store does not hold is an answer
    /// of its own, not an error: the node and its reference read as they are.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the content is there and cannot be
    /// read.
    pub fn open_attachment(&self, sha256: &Sha256Hex) -> Result<AttachmentContent, KeelError> {
        Ok(match self.store()?.open_blob(sha256)? {
            Some(file) => AttachmentContent::Present(file),
            None => AttachmentContent::Missing,
        })
    }

    /// Subscribes to the changes of the document: one event per command that changed it, and one
    /// per import that did. Events sent before the call are not replayed.
    pub fn subscribe(&mut self) -> Subscription {
        let (sender, receiver) = mpsc::channel();
        self.subscribers.push(sender);
        Subscription(receiver)
    }

    /// Runs `command` as `author`: checks it, makes one commit, flushes it and tells the
    /// subscribers. See the module docs for what happens when it changes nothing or fails, and
    /// for the second commit that comes first when the core is an agent identity's and its person
    /// is not in the document yet.
    ///
    /// # Errors
    ///
    /// [`KeelError::Validation`] when the command breaks a rule (nothing is written), and
    /// [`ValidationError::AgentPersonDeleted`] for every command of an agent identity whose
    /// person is deleted,
    /// [`KeelError::ReadOnly`] for a workspace written by a newer Keel,
    /// [`KeelError::OlderWriter`] for one an older build holds back from being migrated,
    /// [`KeelError::DamagedSnapshot`] for one opened past a snapshot,
    /// [`KeelError::Storage`] when writing fails and the workspace, opened again from what is
    /// on disk, holds nothing of the command (it failed before its commit, or the reopened
    /// document shows that the commit did not reach the log),
    /// [`KeelError::Recovered`] when the write failed after the commit was made and the
    /// reopened document holds the commit, found by the command's ID in its message, and
    /// [`KeelError::OutcomeUnknown`] when it failed after the commit was made and the core
    /// cannot tell (the workspace could not be opened again, or its document changed in other
    /// ways too). Only a [`KeelError::Storage`] says that nothing was written; a failure of the
    /// commit that writes an agent's person is one, since the command did not run.
    pub fn execute(
        &mut self,
        author: &AuthorContext,
        command: Command,
    ) -> Result<Executed, KeelError> {
        self.execute_planned(author, |doc, env, ranks| {
            commands::plan(command, doc, env, ranks)
        })
    }

    /// [`execute`](Self::execute) for a plan `plan` makes: the one way a command reaches the
    /// document, with its checks of the workspace and the author. `plan` runs only when those
    /// pass, and writes nothing.
    pub(crate) fn execute_planned(
        &mut self,
        author: &AuthorContext,
        plan: impl FnOnce(
            &WorkspaceDoc,
            &Env,
            Option<LastRanks>,
        ) -> Result<(Plan, Option<LastRanks>), KeelError>,
    ) -> Result<Executed, KeelError> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        if store.is_read_only() {
            let doc_version = store.doc().schema_version()?;
            let supported = CURRENT_SCHEMA_VERSION;
            return Err(
                match (store.damaged_snapshot_notice(), store.older_writer()) {
                    (Some(message), _) => KeelError::DamagedSnapshot {
                        message,
                        doc_version,
                        supported,
                    },
                    (None, Some(writer)) => KeelError::OlderWriter {
                        writer,
                        doc_version,
                        supported,
                    },
                    (None, None) => KeelError::ReadOnly {
                        doc_version,
                        supported,
                    },
                },
            );
        }
        let expected = self.config.peer_policy.author;
        if *author != expected {
            return Err(ValidationError::ForeignAuthor {
                expected,
                given: *author,
            }
            .into());
        }
        let at = self.config.clock.now();
        let missing = self.agent_person_to_create(at)?;
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        let ids = SharedIds(self.config.ids.clone());
        let env = Env {
            at,
            by: author.person,
            ids: &ids,
            blobs: &|sha256| store.blob_size(sha256),
        };
        let known = Self::rank_cache_for(self.rank_cache.as_ref(), store.doc());
        let (plan, ranks_after) = plan(store.doc(), &env, known)?;
        // The command is judged before the person is written: one that is refused (above) or
        // changes nothing leaves the document as it is.
        let person_missing = missing.is_some();
        let creating = match missing {
            Some(person) if plan.writes(store.doc(), at, author.person)? => Some(person),
            _ => None,
        };
        let creates_person = creating.is_some();
        if let Some(person) = creating {
            // The hook that fails the next command's writes is for the command, not the person.
            let hooks = (self.fail_after.take(), self.fail_append.take());
            let created = self.commit_plan(author, &Plan::create_person(person), at);
            (self.fail_after, self.fail_append) = hooks;
            // The command itself did not run, so whatever became of the person's commit, nothing
            // of the command was written.
            created.map_err(|error| match error {
                KeelError::Recovered { message, .. } | KeelError::OutcomeUnknown(message) => {
                    KeelError::Storage(message)
                }
                other => other,
            })?;
        }
        let executed = self.commit_plan(author, &plan, at)?;
        debug_assert!(
            !person_missing || creates_person == executed.change.is_some(),
            "the judgement of whether the first command of an identity writes was wrong"
        );
        if executed.change.is_some() {
            self.rank_cache = ranks_after.map(|ranks| RankCache {
                version: executed.version.0.clone(),
                ranks,
            });
        }
        self.compact_if_due();
        Ok(executed)
    }

    /// Runs `plan` against the document as a command would be planned now, and writes nothing:
    /// for the check of what a later command would be refused for, on a read-only workspace too.
    pub(crate) fn plan_without_writing<T>(
        &self,
        plan: impl FnOnce(&WorkspaceDoc, &Env, Option<LastRanks>) -> T,
    ) -> Result<T, KeelError> {
        let store = self.store()?;
        let ids = SharedIds(self.config.ids.clone());
        let env = Env {
            at: self.config.clock.now(),
            by: self.config.peer_policy.author.person,
            ids: &ids,
            blobs: &|sha256| store.blob_size(sha256),
        };
        let known = Self::rank_cache_for(self.rank_cache.as_ref(), store.doc());
        Ok(plan(store.doc(), &env, known))
    }

    /// [`take_in_local_changes`](Self::take_in_local_changes) for a caller inside the core that
    /// does not report the damage it finds: the damage stays pending, and the next call of
    /// `take_in_local_changes` delivers it.
    pub(crate) fn take_in_keeping_damage(&mut self) -> Result<(), KeelError> {
        let taken = self.take_in_local_changes()?;
        Self::add_pending_damage(&mut self.pending_damage, taken.damage);
        Ok(())
    }

    /// The row the core writes before its next command that changes the document: the person of
    /// the agent identity this core was opened as, when the document does not hold it. `None`
    /// for a core that is not an agent's and for a person that is in the document.
    ///
    /// # Errors
    ///
    /// [`ValidationError::AgentPersonDeleted`] when the person is deleted.
    fn agent_person_to_create(&self, at: Timestamp) -> Result<Option<Person>, KeelError> {
        let Some(seat) = &self.agent else {
            return Ok(None);
        };
        let held = match self.store()?.doc().get_person(seat.person) {
            // A row that cannot be read is not written over: the command runs without it.
            Err(StoreError::Malformed { .. }) => return Ok(None),
            held => held?,
        };
        Ok(match held {
            Some(person) if person.is_live() => None,
            Some(person) => {
                return Err(ValidationError::AgentPersonDeleted {
                    person: person.id,
                    name: person.display_name,
                }
                .into());
            }
            None => Some(seat.identity.person(seat.workspace, at)),
        })
    }

    /// The cached item ranks when they were computed for exactly the version `doc` is at.
    fn rank_cache_for(cache: Option<&RankCache>, doc: &WorkspaceDoc) -> Option<LastRanks> {
        let cache = cache?;
        let now = doc.version().ok()?;
        (now == cache.version).then(|| cache.ranks.clone())
    }

    /// Commits a checked plan as one command of `author`: writes it, flushes it, tells the
    /// subscribers. `at` is the time the plan was made with.
    fn commit_plan(
        &mut self,
        author: &AuthorContext,
        plan: &Plan,
        at: Timestamp,
    ) -> Result<Executed, KeelError> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        let command_id: CommandId = self.config.ids.next_id();
        let meta = CommitMeta::new(command_id, *author, plan.name, at);
        let peer = PeerInfo {
            peer: store.peer_id(),
            person: self.config.peer_policy.author.person,
            client: self.config.peer_policy.author.client,
            device_label: self.config.device_label.clone(),
            first_seen: at,
        };
        let fail_after = self.fail_after.take();
        match self.fail_append.take() {
            Some(AppendFailure::BeforeWrite) => store.fail_next_append(false),
            Some(AppendFailure::AfterWrite) => store.fail_next_append(true),
            None => {}
        }
        let before = store.doc().version().ok();
        let mut applied = None;
        let committed = store.command(&meta, |doc| {
            let done = commands::apply(doc, plan, at, author.person, fail_after)?;
            // The peer is recorded by the first commit it makes.
            if !done.entities.is_empty() && !doc.has_peer(peer.peer) {
                doc.put_peer(&peer)?;
            }
            applied = Some(done);
            Ok(())
        });
        let change = match committed {
            Ok(change) => change,
            Err(err) => {
                let error = self.failed(err);
                // A command that did not finish writing its steps never reached its commit.
                let error = match &applied {
                    Some(done) => {
                        self.after_failed_commit(error, command_id, before.as_ref(), done, plan)
                    }
                    None => error,
                };
                self.announce_recovered();
                return Err(error);
            }
        };
        let version = self.version()?;
        let (created, changed) = match applied {
            Some(done) if change.is_some() => (done.created, done.entities),
            _ => (Vec::new(), Vec::new()),
        };
        if let Some(change) = change {
            if let Some(hook) = &self.after_commit {
                hook();
            }
            self.with_index(|index, path, doc| index.after_command(path, doc, &changed, change));
            self.emit(&ChangeEvent {
                command_id: Some(command_id),
                entities: changed.clone(),
                version: version.clone(),
            });
        } else {
            // Nothing was committed, and an index that is unavailable gets its retry.
            self.sync_index();
        }
        let inverse = if change.is_some() {
            plan.inverse.clone()
        } else {
            None
        };
        Ok(Executed {
            command_id,
            change: change.map(ChangeRef::from),
            version,
            created,
            changed,
            inverse,
        })
    }

    /// What a command whose write failed after its commit was made left in the workspace, which
    /// `failed` has opened again from disk: the error as it was when `before`, the version the
    /// command started at, is still the version (nothing of the command is in the log and
    /// nothing else was either), [`KeelError::Recovered`] when a record of the reopened
    /// document carries the command's ID, and [`KeelError::OutcomeUnknown`] otherwise: the
    /// workspace could not be opened again, or it holds changes none of which is the command's.
    fn after_failed_commit(
        &self,
        error: KeelError,
        command_id: CommandId,
        before: Option<&keel_store::Version>,
        done: &commands::Applied,
        plan: &Plan,
    ) -> KeelError {
        let KeelError::Storage(message) = error else {
            return error;
        };
        let (Some(store), Some(before)) = (self.store.as_ref(), before) else {
            return KeelError::OutcomeUnknown(message);
        };
        let Ok(now) = store.doc().version() else {
            return KeelError::OutcomeUnknown(message);
        };
        if now == *before {
            return KeelError::Storage(message);
        }
        let Ok(Some(since)) = store.doc().history_since(before) else {
            return KeelError::OutcomeUnknown(message);
        };
        let Some(record) = since
            .records
            .iter()
            .find(|record| record.command_id == command_id)
        else {
            return KeelError::OutcomeUnknown(message);
        };
        KeelError::Recovered {
            message,
            executed: Box::new(Executed {
                command_id,
                change: Some(ChangeRef {
                    peer: record.change.peer,
                    counter: record.change.counter,
                }),
                version: Version(now),
                created: done.created.clone(),
                changed: done.entities.clone(),
                inverse: plan.inverse.clone(),
            }),
        }
    }

    /// The changes made since `since`, as one blob another replica can
    /// [`import_updates`](Self::import_updates). Reads only.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the changes cannot be encoded.
    pub fn export_updates_since(&mut self, since: &Version) -> Result<Vec<u8>, KeelError> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        Ok(store.export_updates_since(&since.0)?)
    }

    /// Writes the whole workspace to the backup file `dest`: the document with its history,
    /// taken with every record the logs on disk hold, and the attachments. The format is
    /// ADR-0014's. It writes nothing to the document, the logs or the index, sends no event and
    /// does not compact, and it works on a read-only workspace.
    ///
    /// The file is written under a temporary name next to `dest` and moved there once it is
    /// whole and flushed.
    ///
    /// # Errors
    ///
    /// [`KeelError::Validation`] when something is at `dest` and `options` does not replace it,
    /// or `dest` is inside the workspace folder. [`KeelError::Storage`] when the core is
    /// closed, a file of the workspace cannot be read or is not a plain file, a snapshot newer
    /// than the one the workspace was loaded from is damaged (unless the core keeps a document
    /// its folder no longer gives back, see the module docs), or the backup cannot be written.
    /// Nothing is at `dest` then that was not there before, except when the flush after the move
    /// fails: the whole backup is at `dest` and the error is returned.
    pub fn backup(
        &mut self,
        dest: &Path,
        options: BackupOptions,
    ) -> Result<BackupReport, KeelError> {
        let at = self.config.clock.now();
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        let written = store.write_backup(
            dest,
            at,
            keel_store::BackupOptions {
                replace: options.replace,
                document_only: options.document_only,
            },
        )?;
        let orphaned = written.orphaned.into_iter().map(|at| LogDamage {
            peer: at.peer,
            segment: at.segment,
            offset: at.offset,
            detail: "a record whose predecessors are in no log".to_owned(),
            retryable: false,
        });
        Ok(BackupReport {
            path: dest.to_path_buf(),
            size: written.size,
            entries: written
                .manifest
                .entries
                .into_iter()
                .map(|entry| BackupEntry {
                    path: entry.path,
                    size: entry.size,
                    sha256: entry.sha256.to_string(),
                })
                .collect(),
            version: Version(written.version),
            schema_version: written.manifest.schema_version,
            mismatched_attachments: written.mismatched_attachments,
            left_out: written
                .skipped
                .into_iter()
                .filter_map(LogDamage::of)
                .chain(orphaned)
                .collect(),
        })
    }

    /// The workspace folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.dir
    }

    /// Takes in changes another replica exported, and makes them durable before returning.
    /// Refused before anything is taken in is an update that nests containers or values deeper than
    /// Keel writes, leaves the workspace ID or the schema version unreadable, moves a node in a tree
    /// that did not create it, or that the library refuses or panics on. Any other shape is taken
    /// in, and what cannot be read is left out of every read and listed by
    /// [`unreadable_rows`](Self::unreadable_rows) (ARCHITECTURE.md section 4.1). A blob that brings
    /// a change waiting in the logs into effect is also refused, after it was applied, when that
    /// change moves a node, in a tree below another container, that the tree did not create: nothing
    /// of the blob is logged and the workspace is opened again. Importing is
    /// idempotent. A blob has to apply whole: one that depends on changes this document lacks is
    /// refused, and `export_updates_since` of this document's version always applies. A change
    /// event without a command ID is sent when the document changed, and another
    /// after the events of the repairs when a failed repair made the core read the workspace again
    /// and it holds a version the subscribers were not told of. An import
    /// that took in nothing normalizes the document again when the last normalization did not
    /// settle. When the rewrite of the schema version register that follows the import fails after
    /// its commit, the workspace is read again before the document is normalized, indexed or
    /// announced, and the import still succeeds; if that reading fails too, the core is closed and
    /// the call returns the error of a closed core.
    ///
    /// # Errors
    ///
    /// [`KeelError::Validation`] for a blob that is damaged, is not an update, belongs to
    /// another workspace or is one of the refused above (the document is unchanged),
    /// [`KeelError::ReadOnly`] for a read-only
    /// workspace ([`KeelError::OlderWriter`] when an older build holds it back from being
    /// migrated, [`KeelError::DamagedSnapshot`] when it was opened past a snapshot)
    /// and for a blob that would raise the schema version past what this Keel
    /// understands, [`KeelError::Storage`] when writing fails; the workspace is then opened
    /// again.
    pub fn import_updates(&mut self, bytes: &[u8]) -> Result<Imported, KeelError> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        // A read-only store says so itself.
        if !store.is_read_only() {
            store.doc().check_update(bytes)?;
        }
        let report = match store.import_updates(bytes) {
            Ok(report) => report,
            Err(err) => {
                let error = self.failed(err);
                self.announce_recovered();
                return Err(error);
            }
        };
        let (version, normalized) = self.after_taking_in(report.changed, true)?;
        Ok(Imported {
            changed: report.changed,
            pending: report.pending,
            version,
            normalized,
        })
    }

    /// Everything that follows the document taking in changes, whether a blob was imported or
    /// the logs of other processes were read: the workspace is read again when the rewrite of
    /// the schema version register failed after its commit, the document is normalized, the index
    /// is brought current once for the changes and their repairs, one event without a command ID
    /// is sent for the changes and one for each repair, and a compaction is made if one is due.
    /// Returns the document version after the repairs and what normalization did.
    ///
    /// A call that took in nothing normalizes only when `retry_unsettled` and the last
    /// normalization did not settle, or when the workspace was read again.
    fn after_taking_in(
        &mut self,
        changed: bool,
        retry_unsettled: bool,
    ) -> Result<(Version, Normalized), KeelError> {
        // A rewrite of the schema version register that failed after its commit left the document
        // in memory ahead of the log: the workspace is read again before anything is read from
        // the document, indexed or announced.
        let mut reopened = self.reopen_if_unusable();
        let imported = self.version()?;
        let mut normalized = Normalized::default();
        let mut repairs = Vec::new();
        // An import that took in nothing still carries on a normalization that stopped short,
        // and a workspace read again may hold what the last normalization did not see.
        let recheck = changed || (retry_unsettled && !self.normalized.settled) || reopened;
        if recheck {
            // What was taken in is durable. Whatever normalization does from here, the call
            // succeeded: a failure is in `normalized`, and the next open or import repairs.
            let failed;
            (normalized, repairs, failed) = self.normalize_after_taking_in();
            reopened |= failed;
        }
        // One index update for the changes and their repairs.
        self.sync_index();
        let version = self.version().unwrap_or_else(|_| imported.clone());
        if changed {
            self.emit(&ChangeEvent {
                command_id: None,
                entities: Vec::new(),
                version: imported,
            });
        }
        for repair in repairs {
            self.emit(&ChangeEvent {
                command_id: Some(repair.command_id),
                entities: repair.entities,
                version: repair.version,
            });
        }
        if reopened {
            // The workspace was read again after the failed repair: what it holds now may be
            // newer than the last event, after it.
            self.announce_recovered();
        }
        if recheck {
            self.normalized = normalized.clone();
        }
        self.compact_if_due();
        Ok((version, normalized))
    }

    /// Takes in what the other processes of this workspace appended to their logs since this
    /// core last looked (see "Other processes' changes" in the module docs): the same steps as
    /// [`import_updates`](Self::import_updates) after the document changed (normalization, one
    /// index update, one change event without a command ID and one event per repair), without
    /// writing the records again, since they are in the logs they came from. The caller decides
    /// when to look; the core starts no thread.
    ///
    /// A call that finds nothing new sends no event, writes nothing and opens no log segment whose
    /// length is what it was at the last call (except one that ends in a record that does not check
    /// out, which is read at every call until it is whole). A call that took in changes writes only
    /// what an import writes after them: the repairs of normalization and, when concurrent
    /// migrations left the schema version register below the version of the document, its rewrite;
    /// records that need none of these add nothing to this process's own log. When the rewrite
    /// fails after its commit the workspace is read again before the document is normalized,
    /// indexed or announced, and the call still succeeds; if that reading fails too, the core is
    /// closed and the call returns the error of a closed core.
    ///
    /// Changes that raise the document's schema version above what this build understands make
    /// the workspace read-only, as a compaction that meets them does: queries answer, commands
    /// return [`KeelError::ReadOnly`], and the event is sent. A read-only workspace takes in
    /// changes too.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed, the logs of the other processes cannot be
    /// listed (nothing was taken in), or a write after the changes fails; the workspace is then
    /// opened again, and what was taken in is read again with it.
    pub fn take_in_local_changes(&mut self) -> Result<LocalChanges, KeelError> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| closed(self.closed_by.as_deref()))?;
        let taken = match store.take_in_local_changes() {
            Ok(taken) => taken,
            Err(err) => {
                let error = self.failed(err);
                self.announce_recovered();
                return Err(error);
            }
        };
        let found: Vec<LogDamage> = taken
            .skipped
            .into_iter()
            .filter_map(LogDamage::of)
            .collect();
        if !taken.changed {
            let version = self.version()?;
            return Ok(LocalChanges {
                changed: false,
                records: taken.records,
                version,
                normalized: Normalized::default(),
                damage: self.deliver_damage(found),
            });
        }
        let (version, normalized) = self.after_taking_in(true, false)?;
        Ok(LocalChanges {
            changed: true,
            records: taken.records,
            version,
            normalized,
            damage: self.deliver_damage(found),
        })
    }

    /// The damage a call reports: what the opens and the compactions found and no call has
    /// delivered yet, then what the call's own scan found and they did not. It is taken from
    /// `pending_damage` only here, after the call's fallible steps, so a call that fails leaves
    /// it for the next one.
    fn deliver_damage(&mut self, found: Vec<LogDamage>) -> Vec<LogDamage> {
        let mut damage = std::mem::take(&mut self.pending_damage);
        Self::add_pending_damage(&mut damage, found);
        damage
    }

    /// Adds `found` to the damage waiting to be delivered, leaving out what is there already.
    fn add_pending_damage(
        pending: &mut Vec<LogDamage>,
        found: impl IntoIterator<Item = LogDamage>,
    ) {
        for damage in found {
            if !pending.contains(&damage) {
                pending.push(damage);
            }
        }
    }

    /// Maps a store failure to the caller's error. A refusal that happened before anything was
    /// written needs nothing more; any other failure may have left writes pending in the
    /// document, and the workspace is opened again from what is on disk.
    fn failed(&mut self, err: StoreError) -> KeelError {
        self.rank_cache = None;
        if !matches!(
            err,
            StoreError::ReadOnly { .. }
                | StoreError::OlderWriter { .. }
                | StoreError::DamagedSnapshot { .. }
                | StoreError::InvalidBlob(_)
        ) {
            self.reopen();
        }
        self.bar_index_if_read_only();
        err.into()
    }

    /// Opens the workspace again when the store reports itself unusable after a call that
    /// succeeded (the rewrite of the schema version register that follows an import or a
    /// compaction can fail after its commit, which leaves a commit in memory that no log
    /// holds). Returns whether it did. Nothing is read, indexed or announced from the old
    /// document.
    fn reopen_if_unusable(&mut self) -> bool {
        if self.store.as_ref().is_none_or(Store::is_usable) {
            return false;
        }
        self.rank_cache = None;
        self.reopen();
        true
    }

    fn reopen(&mut self) {
        let held = self.store.take();
        // The open that follows names the peer slot the old store lets go of, so that it waits a
        // short, bounded time for the lock if its release is late, instead of writing as a new
        // peer.
        let policy = match &held {
            Some(store) => self.config.store_policy().after_release_of(store.peer_id()),
            None => self.config.store_policy(),
        };
        self.store = match held {
            // A usable store holds what was acknowledged and read, which the folder may have
            // stopped holding: it is replaced only by an open that gives all of it back.
            Some(mut store) if store.is_usable() => {
                Self::add_pending_damage(
                    &mut self.pending_damage,
                    store
                        .open_again(&policy)
                        .into_iter()
                        .filter_map(LogDamage::of),
                );
                Some(store)
            }
            unusable => {
                // It holds the peer slot and the workspace lock; they are let go first. A
                // folder that was replaced by another workspace's is refused, as any other
                // folder that cannot be opened again closes the core.
                drop(unusable);
                match Store::open_expecting(&self.dir, &policy, self.workspace) {
                    Ok((store, report)) => {
                        Self::add_pending_damage(
                            &mut self.pending_damage,
                            LogDamage::found_by_open(report),
                        );
                        self.closed_by = None;
                        Some(store)
                    }
                    Err(err) => {
                        self.closed_by = Some(err.to_string());
                        None
                    }
                }
            }
        };
        // What is on disk may hold a record the failed command did append: the index is
        // checked against it.
        self.sync_index();
    }

    /// Tells the subscribers, with an event that has no command ID, when the document read again
    /// after a failure holds a version they were not told of: a record the failed write did
    /// append, or one another process wrote. Nothing is sent when it is the version they know.
    fn announce_recovered(&mut self) {
        let Some(version) = self
            .store
            .as_ref()
            .and_then(|store| store.doc().version().ok())
            .map(Version)
        else {
            return;
        };
        if self.published.as_ref() == Some(&version) {
            return;
        }
        self.emit(&ChangeEvent {
            command_id: None,
            entities: Vec::new(),
            version,
        });
    }

    /// Brings the index current with the document when something other than a command may have
    /// changed it. Never fails (see the `pipeline` module docs).
    fn sync_index(&mut self) {
        self.with_index(IndexPipeline::sync);
    }

    /// Turns the index on for a workspace that has just been opened or created.
    fn start_index(&mut self) {
        self.with_index(IndexPipeline::start);
    }

    /// Runs `step`, which may write the index file, on the index, the path of its file and the
    /// document, unless the workspace is read-only (then it does not run, and `None` is
    /// returned). Every write to the index file from the core goes through here, so that no way
    /// into read-only (an open, a reopen, a compaction, taking in changes) can miss the rule of
    /// the `pipeline` module docs: a read-only workspace has no index.
    fn with_index<R>(
        &mut self,
        step: impl FnOnce(&mut IndexPipeline, &Path, &keel_store::WorkspaceDoc) -> R,
    ) -> Option<R> {
        if self.bar_index_if_read_only() {
            return None;
        }
        let store = self.store.as_ref()?;
        let path = self.dir.join(keel_index::index_file_name());
        Some(step(&mut self.index, &path, store.doc()))
    }

    /// When the workspace is read-only, lets go of the index and its file (a handle kept open
    /// would stop a newer Keel from replacing the file on Windows) and returns `true`. A workspace
    /// can become read-only while it is open when a compaction, `take_in_local_changes` or a
    /// reopen takes in changes of a newer schema version; a call that may have done that makes
    /// this check before it goes on.
    fn bar_index_if_read_only(&mut self) -> bool {
        let read_only = self.is_read_only();
        if read_only {
            self.index.turn_off();
        }
        read_only
    }

    fn emit(&mut self, event: &ChangeEvent) {
        self.published = Some(event.version.clone());
        if let Some(mut probe) = self.event_probe.take() {
            probe(self, event);
            self.event_probe = Some(probe);
        }
        self.subscribers
            .retain(|subscriber| subscriber.send(event.clone()).is_ok());
    }

    /// Compacts when the log is past the threshold. Never fails the caller.
    fn compact_if_due(&mut self) {
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let stats = store.log_stats();
        let limits = self.config.compaction;
        let due = stats.records >= limits.max_records || stats.bytes >= limits.max_bytes;
        if store.is_read_only() || !due || stats.records < self.retry_compaction_at {
            return;
        }
        let before = store.doc().version().ok();
        self.compaction_attempts += 1;
        let outcome = store.compact();
        // Damage the reload of the logs met, taken whatever the outcome and before a reopen
        // drops the store.
        Self::add_pending_damage(
            &mut self.pending_damage,
            store
                .take_compaction_damage()
                .into_iter()
                .filter_map(LogDamage::of),
        );
        let reopen = match outcome {
            Ok(_) => {
                self.retry_compaction_at = 0;
                // The rewrite of the schema version register that follows a compaction can fail
                // after its commit, which the call that took the compaction in does not report.
                !store.is_usable()
            }
            Err(err) => {
                self.retry_compaction_at = stats.records + (limits.max_records / 4).max(1);
                !matches!(
                    err,
                    StoreError::CompactionBusy | StoreError::ReadOnly { .. }
                )
            }
        };
        if reopen {
            self.reopen();
        }
        // A compaction that meets a newer schema version makes the workspace read-only, whether
        // or not it took anything in.
        self.bar_index_if_read_only();
        // A compaction takes in what processes that ended since this one loaded wrote.
        let after = self
            .store
            .as_ref()
            .and_then(|store| store.doc().version().ok());
        if let (Some(before), Some(after)) = (before, after)
            && before != after
        {
            // What the compaction took in is normalized as an import is, and the index is
            // brought current once for both. A repair that fails does not fail the command that
            // triggered the compaction: the reason is in `normalization`.
            let (normalized, repairs, reopened) = self.normalize_after_taking_in();
            self.normalized = normalized;
            self.sync_index();
            self.emit(&ChangeEvent {
                command_id: None,
                entities: Vec::new(),
                version: Version(after),
            });
            for repair in repairs {
                self.emit(&ChangeEvent {
                    command_id: Some(repair.command_id),
                    entities: repair.entities,
                    version: repair.version,
                });
            }
            if reopened {
                self.announce_recovered();
            }
        }
    }

    /// Normalizes the document after it took in changes of other replicas or processes (an
    /// import, a compaction), writing the repairs as the system. A repair that fails is in the
    /// report and never an error: what was taken in is durable, the half-written commit is
    /// dropped by opening the store again, and the next open, import or compaction that takes in
    /// changes recomputes the repair. The index is not touched: the caller brings it current once.
    /// The last value is whether a failed repair made the core open the workspace again: the
    /// caller then announces what it reads, after the events of what committed before.
    fn normalize_after_taking_in(&mut self) -> (Normalized, Vec<normalize::Committed>, bool) {
        let fail_at = self.fail_repair.take();
        let Some(store) = self.store.as_mut() else {
            return (Normalized::default(), Vec::new(), false);
        };
        let outcome = normalize::run(store, &self.config, fail_at, self.max_passes);
        let failed = outcome.failed.is_some();
        if let Some(err) = outcome.failed {
            drop(self.failed(err));
        }
        (outcome.report, outcome.committed, failed)
    }

    /// How many log segments of other processes the calls of
    /// [`take_in_local_changes`](Self::take_in_local_changes) opened for reading since this core
    /// last opened the workspace. Not part of the API.
    #[doc(hidden)]
    #[must_use]
    pub fn segments_opened(&self) -> u64 {
        self.store.as_ref().map_or(0, Store::segments_opened)
    }

    /// How many times a compaction was started since this core was opened or created. Not part of
    /// the API.
    #[doc(hidden)]
    #[must_use]
    pub const fn compaction_attempts(&self) -> u64 {
        self.compaction_attempts
    }

    /// A test hook: the next command fails once `steps` of its steps are written, as the
    /// library refusing a write would.
    #[doc(hidden)]
    pub fn fail_next_command_after(&mut self, steps: usize) {
        self.fail_after = Some(steps);
    }

    /// A test hook: the next command's record fails to be appended to the log, before it is
    /// written (`after_write` false) or after it is written and before it is flushed
    /// (`after_write` true), so that the record is in the log while the command fails. Not part
    /// of the API.
    #[doc(hidden)]
    pub fn fail_next_command_append(&mut self, after_write: bool) {
        self.fail_append = Some(if after_write {
            AppendFailure::AfterWrite
        } else {
            AppendFailure::BeforeWrite
        });
    }

    /// A test hook: the next backup fails to write once its file holds `after_bytes` bytes.
    /// Not part of the API.
    #[doc(hidden)]
    pub fn fail_next_backup_write(&mut self, after_bytes: u64) {
        if let Some(store) = self.store.as_mut() {
            store.fail_next_backup_write(after_bytes);
        }
    }

    /// A test hook: a second handle on the lock of the peer slot this core writes as, which
    /// keeps the lock held after the core drops its store, for as long as the handle is open.
    /// `None` when the core is closed or read-only. Not part of the API.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the handle cannot be duplicated.
    #[doc(hidden)]
    pub fn duplicate_peer_lock(&self) -> Result<Option<std::fs::File>, KeelError> {
        match &self.store {
            Some(store) => Ok(store.duplicate_peer_lock()?),
            None => Ok(None),
        }
    }

    /// A test hook: the next import that takes in changes fails the repair commit with this
    /// index (from 0) after it wrote `steps` steps, and makes at most `max_passes` passes from
    /// now on. Not part of the API.
    #[doc(hidden)]
    pub fn fail_next_repair(&mut self, commit: usize, steps: usize, max_passes: u32) {
        self.fail_repair = Some((commit, steps));
        self.max_passes = max_passes;
    }

    /// A test hook: the log cannot be appended to when the next import or compaction rewrites
    /// the schema version register, so that the rewrite fails after its commit. Not part of
    /// the API.
    #[doc(hidden)]
    pub fn fail_next_register_rewrite(&mut self) {
        if let Some(store) = self.store.as_mut() {
            store.fail_next_register_rewrite();
        }
    }

    /// A test hook: `hook` runs after every command's commit is durable and before the index
    /// is updated for it, so that a test can stop the process between the two.
    #[doc(hidden)]
    pub fn set_after_commit_hook(&mut self, hook: impl Fn() + Send + 'static) {
        self.after_commit = Some(Box::new(hook));
    }

    /// A test hook: `hook` runs after the core has decided how to write to the index file and
    /// before it writes, so that a test can have another process write to the file in between.
    #[doc(hidden)]
    pub fn set_index_before_write_hook(&mut self, hook: impl FnMut() + Send + 'static) {
        self.index.set_before_write(Box::new(hook));
    }

    /// A test hook: `probe` runs right before each change event is sent, with the core as a
    /// subscriber would find it, and may query it.
    #[doc(hidden)]
    pub fn set_event_probe(&mut self, probe: impl FnMut(&Core, &ChangeEvent) + Send + 'static) {
        self.event_probe = Some(Box::new(probe));
    }

    /// The cached highest item rank of each project, when the cache holds it for the current
    /// document version. Not part of the API.
    #[doc(hidden)]
    #[must_use]
    pub fn cached_last_ranks(
        &self,
    ) -> Option<std::collections::BTreeMap<keel_domain::NodeId, keel_domain::Rank>> {
        Self::rank_cache_for(self.rank_cache.as_ref(), self.store.as_ref()?.doc())
    }

    /// The highest item rank of each project, read from every node of the document. Not part
    /// of the API.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the document cannot be read.
    #[doc(hidden)]
    pub fn scanned_last_ranks(
        &self,
    ) -> Result<std::collections::BTreeMap<keel_domain::NodeId, keel_domain::Rank>, KeelError> {
        commands::scan_last_ranks(self.store()?.doc())
    }

    /// A test hook: the next index update fails, and the index stays unavailable until the next
    /// command, import or reopen brings it current.
    #[doc(hidden)]
    pub fn fail_next_index_update(&mut self) {
        self.index.fail_next_update();
    }

    /// How many times the whole index was rebuilt from the document since this core was opened
    /// or created. Not part of the API.
    #[doc(hidden)]
    #[must_use]
    pub const fn index_rebuilds(&self) -> u64 {
        self.index.rebuilds()
    }

    /// How long the last index sync (the catch-up of an import, a compaction or an open) took.
    /// Not part of the API.
    #[doc(hidden)]
    #[must_use]
    pub const fn last_index_sync(&self) -> std::time::Duration {
        self.index.last_sync()
    }

    /// Whether the index is usable and the file records the version of this document right now.
    #[doc(hidden)]
    #[must_use]
    pub fn index_is_current(&self) -> bool {
        self.index.current().is_some()
    }

    /// The content of the index table by table, or `None` when it is not current.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the index cannot be read.
    #[doc(hidden)]
    pub fn index_dump(&self) -> Result<Option<keel_index::Dump>, KeelError> {
        self.index
            .current()
            .map(keel_index::Index::canonical_dump)
            .transpose()
            .map_err(|err| KeelError::Storage(err.to_string()))
    }

    /// The content an index rebuilt from the document right now would have.
    ///
    /// # Errors
    ///
    /// [`KeelError::Storage`] when the core is closed or the document cannot be read.
    #[doc(hidden)]
    pub fn rebuilt_index_dump(&self) -> Result<keel_index::Dump, KeelError> {
        keel_index::dump_of_rebuild(&crate::pipeline::DocSource(self.store()?.doc()))
            .map_err(|err| KeelError::Storage(err.to_string()))
    }
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("folder", &self.dir)
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use keel_domain::{AuthorContext, Client, IdSourceExt, PersonId, SeededIdSource};

    use super::*;

    /// A folder name of this test's own under the system's temporary directory; nothing exists
    /// there yet.
    fn scratch(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("keel-core-unit-{}-{tag}", std::process::id()))
    }

    fn config() -> CoreConfig {
        let person: PersonId = SeededIdSource::new(1).next_id();
        CoreConfig::new(AuthorContext::new(person, Client::Cli)).with_ids(SeededIdSource::new(2))
    }

    fn ada() -> NewPerson {
        NewPerson {
            display_name: "Ada".to_owned(),
            email: None,
        }
    }

    #[test]
    fn a_creation_that_fails_leaves_no_workspace() {
        for steps in 1..=3 {
            let parent = scratch(&format!("create-{steps}"));
            let dir = parent.join("ws");
            let failed = Core::create_with(&dir, "Home", &ada(), config(), Some(steps), &|_| {});
            assert!(
                matches!(failed, Err(KeelError::Storage(_))),
                "failing after {steps} steps: {failed:?}"
            );
            // What is left does not open as a workspace, so no workspace without its first
            // person or default workflow exists ...
            assert!(
                Core::open(&dir, config()).is_err(),
                "a folder left by a failed creation opens (after {steps} steps)"
            );
            // ... and creating again at the same place gives a complete one.
            let core = Core::create(&dir, "Home", &ada(), config()).unwrap();
            let people = core
                .query(&Query::ListPeople {
                    include_deleted: true,
                })
                .unwrap();
            assert!(matches!(people, QueryResult::People(ref found) if found.len() == 1));
            drop(core);
            // The folder is this test's own: made under its own scratch name just above.
            fs::remove_dir_all(&parent).unwrap();
        }
    }
}

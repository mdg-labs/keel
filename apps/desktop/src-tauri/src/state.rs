//! Opening the workspace and the state the commands share.
//!
//! The data directory is `keel_core::default_data_dir_with` for the process environment: the
//! `KEEL_DATA_DIR` override when it is set and not empty, `%APPDATA%\Keel` otherwise (ADR-0014).
//! The app opens the workspace it had open last (remembered device-locally in
//! `last-workspace.json` in the data directory, open question Q7) and otherwise the first workspace
//! under `<data dir>/workspaces/` by folder name, and creates one only when there is none. What
//! counts as a workspace is what `keel_core::list_workspaces` lists, for the start and for the
//! switcher alike, and a workspace is known by the ID in its `workspace.json`, never by the name
//! of its folder. Looking and creating happen one at a time, under an exclusive lock on
//! `workspaces.lock` in the data directory, so that two starts at once (two processes, or two
//! threads) end up on one workspace and not on two.
//!
//! Opening can take seconds (a migration, an index rebuild), so it runs off the main thread and
//! the commands wait for it. What it ends in, a workspace or an error, is kept in [`AppState`] and
//! answers every command until a retry runs it again; a failed start never takes the window down.
//!
//! Switching opens the other workspace first and lets go of the open one only when that has
//! worked, so a switch that fails leaves the open workspace as it was.
//!
//! An update and a restore that sets a folder aside need the app to hold no workspace: it closes
//! the open one once the calls running on it have finished, refuses every call meanwhile and opens
//! the same workspace, by its ID, afterwards. A switch does not wait for the calls that run on the
//! workspace it leaves, an export for instance, so closing waits for those as well.
//!
//! Other local processes (the CLI, the MCP server) write to the same workspace folder. While a
//! workspace is open, a thread of its own asks the core to take in what they wrote
//! ([`Session::look`], ADR-0012), every [`Host::look_every`]; the core announces what it took in
//! to the subscription like any other change. See [`look_for_changes`] for when the thread ends.

use std::collections::BTreeSet;
#[cfg(test)]
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::TryLockError as LockBusy;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use keel_core::{
    AttachmentContent, AuthorContext, BackupOptions, BackupReport, Client, Command, Core,
    CoreConfig, CsvImportOptions, CsvImportPlan, CsvImported, EntityId, Executed, Export,
    ExportScope, IdSource, IdSourceExt, KeelError, LogDamage, NewPerson, NodeId, Person, PersonId,
    PersonKind, Query, QueryResult, RestoreOptions, RestoreReport, SYSTEM_PERSON, Sha256Hex,
    Subscription, SystemIdSource, Workspace, WorkspaceId, WorkspaceSummary, list_workspaces,
    restore,
};
use uuid::Uuid;

use crate::commands::{CommandError, WorkspaceInfo};
use crate::import::Previewed;

/// The folder of the data directory that holds one folder per workspace.
const WORKSPACES_DIR: &str = "workspaces";
/// The lock file, directly in the data directory, that serialises finding and creating.
const LOCK_FILE: &str = "workspaces.lock";
/// How long a start waits for the lock, which another start holds only while it looks for a
/// workspace and creates one.
const LOCK_WAIT: Duration = Duration::from_secs(30);
/// The pause between two attempts to take the lock.
const LOCK_POLL: Duration = Duration::from_millis(25);
/// How long closing the workspace waits for the calls that are running on it.
const CLOSE_WAIT: Duration = Duration::from_secs(30);
/// The file, directly in the data directory, that remembers the workspace that was open last.
const REMEMBER_FILE: &str = "last-workspace.json";
/// How long the thread that looks for other processes' changes waits after a failed look before
/// the next one: a failure makes the core open the workspace again, which is not worth doing ten
/// times a second.
const LOOK_AFTER_FAILURE: Duration = Duration::from_secs(1);
/// The file that makes a folder a workspace (ADR-0014, point 8).
const WORKSPACE_MARKER: &str = "workspace.json";
/// What a folder holds instead of `workspace.json` while its creation is unfinished (ADR-0014,
/// point 8). Creating again at the same path makes such a folder whole.
const CREATING_MARKER: &str = "workspace.creating";
/// The name and first person of the workspace the app creates on a first start.
const DEFAULT_WORKSPACE_NAME: &str = "My workspace";
const DEFAULT_PERSON_NAME: &str = "Me";

/// One open workspace and who the app acts as in it.
pub struct Session {
    core: Mutex<Core>,
    author: AuthorContext,
    dir: PathBuf,
    workspace: WorkspaceId,
    /// The CSV import that was previewed and not yet applied or discarded (`import.rs`).
    import: Mutex<Option<Previewed>>,
    /// Declared after the core, so that it goes once the core has let go of the workspace: a
    /// `Weak` of it tells whether a session that was switched away from, or that a retry
    /// replaced, still holds it.
    alive: Arc<()>,
    /// Runs inside the next JSON export, while it holds the core, for tests that keep one running.
    #[cfg(test)]
    during_export: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// The workspace row of `core`.
fn workspace_of(core: &Core) -> Result<Workspace, CommandError> {
    match core.query(&Query::Workspace)? {
        QueryResult::Workspace(Some(workspace)) => Ok(workspace),
        QueryResult::Workspace(None) => Err(KeelError::NotFound {
            entity: "workspace",
            id: String::new(),
        }
        .into()),
        _ => Err(unexpected("Workspace")),
    }
}

impl Session {
    /// Wraps the workspace in `dir`, which `core` has open. The returned subscription receives the
    /// core's change events.
    fn new(
        mut core: Core,
        author: AuthorContext,
        dir: &Path,
    ) -> Result<(Self, Subscription), CommandError> {
        let workspace = workspace_of(&core)?.id;
        let subscription = core.subscribe();
        let session = Self {
            core: Mutex::new(core),
            author,
            dir: dir.to_path_buf(),
            workspace,
            import: Mutex::new(None),
            alive: Arc::new(()),
            #[cfg(test)]
            during_export: Mutex::new(None),
        };
        Ok((session, subscription))
    }

    /// The ID of the workspace, from its own document.
    pub fn workspace_id(&self) -> WorkspaceId {
        self.workspace
    }

    fn core(&self) -> Result<MutexGuard<'_, Core>, KeelError> {
        // A command that panicked while holding the core may have left it half-way: refuse
        // rather than carry on with it.
        self.core.lock().map_err(|_: PoisonError<_>| {
            KeelError::Storage("an earlier command failed unexpectedly; restart Keel".to_owned())
        })
    }

    /// Why the app cannot show the workspace, when it is read from an older snapshot, past one
    /// that was passed over, and that older state lacks the workspace or the person the app acts
    /// as: a core that reads its folder again after a failed write ends up there. `None` when the
    /// workspace can be shown.
    fn cannot_show(&self, core: &Core) -> Option<CommandError> {
        let notice = core.damaged_snapshot_notice()?;
        let workspace = matches!(
            core.query(&Query::Workspace),
            Ok(QueryResult::Workspace(Some(_)))
        );
        let person = matches!(
            core.query(&Query::ListPeople { include_deleted: true }),
            Ok(QueryResult::People(people))
                if people.iter().any(|person| person.id == self.author.person)
        );
        (!(workspace && person)).then(|| damaged_snapshot_error(&self.dir, &notice))
    }

    /// Whether opening the workspace again could not change what it shows: it can answer, and
    /// what it answers is a workspace the app can show.
    fn is_working(&self) -> bool {
        self.is_usable()
            && self
                .core()
                .is_ok_and(|core| self.cannot_show(&core).is_none())
    }

    /// Whether the core can still answer: false once a failed write the core could not recover
    /// from has closed it, or a command panicked while holding it.
    fn is_usable(&self) -> bool {
        self.core().is_ok_and(|core| core.peer_id().is_ok())
    }

    /// The error `error` of a call as the UI is told it: `workspace_closed` when the core can no
    /// longer answer, so that the UI offers to open the workspace again, the error's own kind
    /// otherwise. A recovered write keeps its kind whatever became of the core since: the command
    /// was made, and the next call says that the workspace is closed.
    pub fn classify(&self, error: KeelError) -> CommandError {
        if matches!(error, KeelError::Recovered { .. }) || self.is_usable() {
            error.into()
        } else {
            CommandError::WorkspaceClosed {
                outcome_unknown: matches!(error, KeelError::OutcomeUnknown(_)),
                message: error.to_string(),
            }
        }
    }

    /// Runs `work` on the core, for tests that break it.
    #[cfg(test)]
    pub fn with_core<R>(&self, work: impl FnOnce(&mut Core) -> R) -> R {
        work(&mut self.core().unwrap())
    }

    /// The person and client every command of this app runs as.
    #[cfg(test)]
    pub fn author(&self) -> AuthorContext {
        self.author
    }

    /// Asks the core to take in what other local processes wrote since the last look. A core that
    /// a command or a query holds is not waited for: the look is skipped, not queued, since the
    /// next one comes soon and the user's calls come first.
    fn look(&self) -> Look {
        let mut core = match self.core.try_lock() {
            Ok(core) => core,
            Err(LockBusy::WouldBlock) => return Look::Busy,
            // A command panicked while holding the core: it answers nothing any more.
            Err(LockBusy::Poisoned(_)) => return Look::Closed,
        };
        match core.take_in_local_changes() {
            Ok(taken) => Look::Taken {
                damage: taken.damage,
            },
            Err(error) if core.peer_id().is_ok() => Look::Failed(error),
            Err(_) => Look::Closed,
        }
    }

    /// Runs `command` as the app's author.
    pub fn execute(&self, command: Command) -> Result<Executed, KeelError> {
        self.core()?.execute(&self.author, command)
    }

    /// Answers `query`.
    pub fn query(&self, query: &Query) -> Result<QueryResult, KeelError> {
        self.core()?.query(query)
    }

    /// Stores the file at `path` and attaches it to `node` as the app's author. The core is held
    /// for both writes, so no other call of the app comes between them.
    pub fn attach(&self, node: NodeId, path: &Path) -> Result<Executed, KeelError> {
        let mut core = self.core()?;
        let blob = core.store_blob(path)?;
        core.execute(
            &self.author,
            Command::AddAttachment {
                node,
                sha256: blob.sha256,
                file_name: blob.file_name,
                media_type: blob.media_type,
            },
        )
    }

    /// What `Core::open_attachment` gives.
    pub fn open_attachment(&self, sha256: &Sha256Hex) -> Result<AttachmentContent, KeelError> {
        self.core()?.open_attachment(sha256)
    }

    /// The place of the previewed CSV import. A plan that runs holds it until it is kept.
    pub fn previewed_import(&self) -> MutexGuard<'_, Option<Previewed>> {
        self.import.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What `Core::plan_csv_import` gives. It writes nothing.
    pub fn plan_csv_import(
        &self,
        project: NodeId,
        source: impl std::io::Read,
        options: &CsvImportOptions,
    ) -> Result<CsvImportPlan, KeelError> {
        self.core()?.plan_csv_import(project, source, options)
    }

    /// Runs `plan` as the app's author (`Core::apply_csv_import`).
    pub fn apply_csv_import(&self, plan: &CsvImportPlan) -> Result<CsvImported, KeelError> {
        self.core()?.apply_csv_import(&self.author, plan)
    }

    /// The workspace folder.
    pub fn folder(&self) -> &Path {
        &self.dir
    }

    /// What `Core::export_json` gives. It writes nothing; like every call it holds the core until
    /// it is done.
    pub fn export_json(&self, scope: ExportScope) -> Result<Export, KeelError> {
        let core = self.core()?;
        #[cfg(test)]
        if let Some(during) = self.during_export.lock().unwrap().take() {
            during();
        }
        core.export_json(scope)
    }

    /// What `Core::export_csv` gives, as [`export_json`](Self::export_json) does.
    pub fn export_csv(&self, project: NodeId) -> Result<String, KeelError> {
        self.core()?.export_csv(project)
    }

    /// Writes the whole workspace to the backup file `dest`, replacing a file that is there: the
    /// save dialog that names `dest` asks about that before it answers. Also says whether the
    /// workspace is read-only because a newer Keel wrote it, which a restore of the file is too.
    pub fn backup(&self, dest: &Path) -> Result<(BackupReport, bool), KeelError> {
        let mut core = self.core()?;
        let report = core.backup(
            dest,
            BackupOptions {
                replace: true,
                document_only: false,
            },
        )?;
        let newer = core.is_newer_document();
        Ok((report, newer))
    }

    /// The workspace, the person the app acts as and whether commands are refused.
    pub fn info(&self) -> Result<WorkspaceInfo, CommandError> {
        let core = self.core()?;
        if let Some(why) = self.cannot_show(&core) {
            return Err(why);
        }
        let workspace = workspace_of(&core)?;
        let QueryResult::People(people) = core.query(&Query::ListPeople {
            include_deleted: true,
        })?
        else {
            return Err(unexpected("ListPeople"));
        };
        let person = people
            .into_iter()
            .find(|person| person.id == self.author.person)
            .ok_or_else(|| KeelError::NotFound {
                entity: "person",
                id: self.author.person.to_string(),
            })?;
        Ok(WorkspaceInfo {
            workspace,
            person,
            read_only: core.is_read_only(),
            older_writer: core.older_writer(),
            damaged_snapshot: core.damaged_snapshot_notice(),
        })
    }

    /// The workspace as `list_workspaces` lists one: its ID, folder and name, and whether it is
    /// read-only.
    pub fn summary(&self) -> Result<WorkspaceSummary, CommandError> {
        let core = self.core()?;
        if let Some(why) = self.cannot_show(&core) {
            return Err(why);
        }
        let workspace = workspace_of(&core)?;
        Ok(WorkspaceSummary {
            id: Some(workspace.id),
            dir: self.dir.clone(),
            name: Some(workspace.name),
            read_only: core.is_read_only(),
            damaged_snapshot: core.damaged_snapshot_notice(),
            problem: None,
        })
    }
}

/// What one look for other processes' changes came to.
#[derive(Debug)]
enum Look {
    /// A command or a query held the core: nothing was looked at.
    Busy,
    /// The core looked. When it took changes in, it announced them to its subscription (the
    /// event has no entities, so the UI refetches everything, and one more event follows each
    /// repair); `damage` is what it could not read, which it reports once, to this call.
    Taken { damage: Vec<LogDamage> },
    /// The look failed and the core answers still: it opened the workspace again, and what it
    /// had taken in is read again with it.
    Failed(KeelError),
    /// The core cannot answer any more, closed by a failure or by a command that panicked. No
    /// event says so: the UI finds out with its next call, which is `workspace_closed` and
    /// offers the retry.
    Closed,
}

/// What has been reported about the looks of one workspace, so that the same trouble is said once
/// and not at every look.
#[derive(Default)]
struct Reported {
    failure: Option<String>,
    /// The logs that were said to be damaged, which stay damaged: said once for good.
    damage: BTreeSet<DamageKey>,
    /// The logs the last look could not read: said when it happens, so a look that still meets
    /// the error does not say it again, and one that reads the log forgets it.
    unreadable: BTreeSet<DamageKey>,
}

/// Which trouble in which log: the peer, the segment, the offset and the words for it.
type DamageKey = (u64, u64, u64, String);

fn key_of(damage: &LogDamage) -> DamageKey {
    (
        damage.peer.get(),
        damage.segment,
        damage.offset,
        damage.detail.clone(),
    )
}

impl Reported {
    /// What `look` says that has not been said yet.
    fn news(&mut self, look: &Look) -> Vec<String> {
        match look {
            Look::Busy => Vec::new(),
            Look::Taken { damage } => {
                self.failure = None;
                let unreadable: BTreeSet<DamageKey> = damage
                    .iter()
                    .filter(|damage| damage.retryable)
                    .map(key_of)
                    .collect();
                let news = damage
                    .iter()
                    .filter(|damage| {
                        let key = key_of(damage);
                        if damage.retryable {
                            !self.unreadable.contains(&key)
                        } else {
                            self.damage.insert(key)
                        }
                    })
                    .map(|damage| {
                        let place = format!(
                            "peer {}, segment {}, offset {}",
                            damage.peer, damage.segment, damage.offset
                        );
                        if damage.retryable {
                            format!(
                                "keel: a log of another process could not be read and is tried \
                                 again at the next look ({place}): {}",
                                damage.detail
                            )
                        } else {
                            format!(
                                "keel: a log of another process is damaged and is read up to \
                                 the damage only ({place}): {}",
                                damage.detail
                            )
                        }
                    })
                    .collect();
                self.unreadable = unreadable;
                news
            }
            Look::Failed(error) => {
                let message = error.to_string();
                if self.failure.replace(message.clone()).as_ref() == Some(&message) {
                    return Vec::new();
                }
                vec![format!(
                    "keel: could not look for changes of other processes: {message}"
                )]
            }
            Look::Closed => vec![
                "keel: the workspace is closed; no longer looking for changes of other processes"
                    .to_owned(),
            ],
        }
    }
}

/// Looks for the changes of other processes in the workspace of `session` every `every`, until the
/// session is gone or its core is closed. Run on a thread of its own: it sleeps in between and
/// holds the session only while it looks, so it never keeps a workspace that was closed, replaced
/// or switched away from open. A retry or a switch opens a new session, which starts a thread
/// of its own, so there is one thread for each workspace that is open.
fn look_for_changes(session: &Weak<Session>, every: Duration) {
    let mut reported = Reported::default();
    let mut pause = every;
    loop {
        std::thread::sleep(pause);
        let look = {
            let Some(session) = session.upgrade() else {
                return;
            };
            session.look()
        };
        for line in reported.news(&look) {
            eprintln!("{line}");
        }
        pause = match look {
            Look::Closed => return,
            Look::Failed(_) => LOOK_AFTER_FAILURE.max(every),
            Look::Busy | Look::Taken { .. } => every,
        };
    }
}

/// The error for a query that answered with another kind of result than it asks for.
pub fn unexpected(query: &str) -> CommandError {
    CommandError::Other {
        message: format!("the core answered {query} with another kind of result"),
    }
}

/// What the state needs from the app around it.
pub struct Host {
    /// The data directory, or why it cannot be told.
    pub data_dir: Result<PathBuf, CommandError>,
    /// Receives the change events of every workspace the state opens, to send them on to the UI.
    pub attach: Box<dyn Fn(Subscription) + Send + Sync>,
    /// How often a workspace that is open is looked at for the changes of other processes; none
    /// looks never.
    pub look_every: Option<Duration>,
}

enum Phase {
    Starting,
    Ready(Arc<Session>),
    /// Starting ended in `error`. `reopen` is the workspace the start was run for when a closed
    /// workspace was being opened again, so that a retry opens that one and not another.
    Failed {
        error: CommandError,
        reopen: Option<WorkspaceId>,
    },
}

struct Shared {
    phase: Mutex<Phase>,
    changed: Condvar,
    host: Host,
    /// Held by whoever opens another workspace or opens the open one again, so that one such
    /// change runs at a time.
    changing: Mutex<()>,
    /// The sessions a switch or a retry let go of that may still be held by a call.
    left: Mutex<Vec<Weak<()>>>,
    /// The threads that look for other processes' changes, which tests wait for: a look thread
    /// can hold the last reference to a session, so the core is dropped on that thread, after
    /// whoever closed the workspace has returned.
    #[cfg(test)]
    looks: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

/// Where starting stands: under way, done with a workspace, or failed with the error that
/// stopped it. Cheap to clone; every clone is the same state.
#[derive(Clone)]
pub struct AppState(Arc<Shared>);

impl AppState {
    /// A state that is starting; call [`run_start`](Self::run_start) to open the workspace.
    pub fn new(host: Host) -> Self {
        Self(Arc::new(Shared {
            phase: Mutex::new(Phase::Starting),
            changed: Condvar::new(),
            host,
            changing: Mutex::new(()),
            left: Mutex::new(Vec::new()),
            #[cfg(test)]
            looks: Mutex::new(Vec::new()),
        }))
    }

    fn phase(&self) -> MutexGuard<'_, Phase> {
        self.0.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changing(&self) -> MutexGuard<'_, ()> {
        self.0
            .changing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn left(&self) -> MutexGuard<'_, Vec<Weak<()>>> {
        self.0.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records `session`, which is being let go of and which a call may still hold, so that what
    /// closes a workspace waits for that call.
    fn leave(&self, session: &Session) {
        let mut left = self.left();
        left.retain(|held| held.strong_count() > 0);
        left.push(Arc::downgrade(&session.alive));
    }

    /// The data directory the workspaces live in.
    pub fn data_dir(&self) -> Result<&Path, CommandError> {
        self.0.host.data_dir.as_deref().map_err(CommandError::clone)
    }

    /// Opens the workspace, which may take seconds, and records how it ended, a panic included,
    /// and wakes the commands that wait. Only for a state that is starting.
    pub fn run_start(&self) {
        self.start(None);
    }

    /// [`run_start`](Self::run_start) that opens `prefer` when there is one, and the remembered
    /// workspace otherwise.
    fn start(&self, prefer: Option<WorkspaceId>) {
        let outcome = catch_unwind(AssertUnwindSafe(|| self.open_for_start(prefer)))
            .unwrap_or_else(|_| {
                Err(CommandError::Startup {
                    message: "opening the workspace failed unexpectedly".to_owned(),
                })
            });
        *self.phase() = match outcome {
            Ok(session) => Phase::Ready(session),
            Err(error) => Phase::Failed {
                error,
                reopen: prefer,
            },
        };
        self.0.changed.notify_all();
    }

    fn open_for_start(&self, prefer: Option<WorkspaceId>) -> Result<Arc<Session>, CommandError> {
        let data_dir = self.data_dir()?;
        let (session, changes) = open_or_create_within(data_dir, prefer, LOCK_WAIT)?;
        self.opened(session, changes)
    }

    /// Sends the changes of the workspace that was just opened to the UI, remembers it as the
    /// one to open at the next start and starts looking for the changes of other processes in it.
    fn opened(
        &self,
        session: Session,
        changes: Subscription,
    ) -> Result<Arc<Session>, CommandError> {
        (self.0.host.attach)(changes);
        remember(self.data_dir()?, session.workspace_id());
        let session = Arc::new(session);
        if let Some(every) = self.0.host.look_every {
            let looked = Arc::downgrade(&session);
            let thread = std::thread::Builder::new()
                .name("keel-look".to_owned())
                .spawn(move || look_for_changes(&looked, every));
            match thread {
                #[cfg(test)]
                Ok(thread) => self
                    .0
                    .looks
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(thread),
                #[cfg(not(test))]
                Ok(_) => {}
                Err(err) => eprintln!("keel: cannot look for changes of other processes: {err}"),
            }
        }
        Ok(session)
    }

    /// Runs the start again when it has failed, when the open workspace is closed (a failed
    /// write the core could not recover from leaves it answering every call with an error, and
    /// only opening the workspace anew helps), or when the app cannot show it (see
    /// `Session::cannot_show`). The command that failed is not run again. Does
    /// nothing in any other state, so a workspace that works stays open, and of several retries
    /// at once one runs and the others find it done (and then wait for it in
    /// [`session`](Self::session)).
    pub fn retry(&self) {
        let _one_change = self.changing();
        self.retry_locked();
    }

    /// [`retry`](Self::retry) for a caller that holds the lock of changes.
    fn retry_locked(&self) {
        // A closed workspace is opened again, not another one, and a reopen that failed is
        // tried again for the same workspace.
        let (seen, prefer) = match &*self.phase() {
            Phase::Failed { reopen, .. } => (None, *reopen),
            Phase::Ready(session) => (Some(session.clone()), Some(session.workspace_id())),
            Phase::Starting => return,
        };
        // Asked without the phase lock held: a command that is running holds the core, and
        // everyone who wants the session would wait behind it.
        if seen.as_ref().is_some_and(|session| session.is_working()) {
            return;
        }
        let replaced = {
            let mut phase = self.phase();
            let unchanged = match (&*phase, &seen) {
                (Phase::Failed { .. }, None) => true,
                (Phase::Ready(now), Some(then)) => Arc::ptr_eq(now, then),
                _ => false,
            };
            if !unchanged {
                return;
            }
            std::mem::replace(&mut *phase, Phase::Starting)
        };
        if let Phase::Ready(previous) = &replaced {
            self.leave(previous);
        }
        // The closed session lets go of the workspace before it is opened again.
        drop(seen);
        drop(replaced);
        self.start(prefer);
    }

    /// The open workspace, once starting has finished; the error that stopped it otherwise.
    /// Blocks until then, so it never runs on the main thread.
    pub fn session(&self) -> Result<Arc<Session>, CommandError> {
        let mut phase = self.phase();
        loop {
            match &*phase {
                Phase::Ready(session) => return Ok(session.clone()),
                Phase::Failed { error, .. } => return Err(error.clone()),
                Phase::Starting => {
                    phase = self
                        .0
                        .changed
                        .wait(phase)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    /// The open workspace, or none when starting failed, once starting has finished.
    fn open_session(&self) -> Option<Arc<Session>> {
        self.session().ok()
    }

    /// The workspaces of the data directory, as `keel_core::list_workspaces` lists them.
    pub fn workspaces(&self) -> Result<Vec<WorkspaceSummary>, CommandError> {
        Ok(list_workspaces(self.data_dir()?)?)
    }

    /// Opens the workspace `id` and lets go of the open one, which is when its locks are
    /// released, once no call is still running on it, and gives the workspace as it is then.
    /// What the new workspace answers is read before anything is published, so a switch either
    /// has happened, remembered and announced, or has not: when opening `id` or reading it
    /// fails, the open workspace stays open and usable. When starting had failed, there is none
    /// to keep and a successful open makes `id` the open workspace.
    ///
    /// Asking for the open workspace changes nothing, unless a failure closed it or left the app
    /// unable to show it: it is then opened again, as [`retry`](Self::retry) does.
    pub fn open_workspace(&self, id: WorkspaceId) -> Result<WorkspaceInfo, CommandError> {
        let _one_change = self.changing();
        let current = self.open_session();
        let reopen = match &current {
            Some(open) if open.workspace_id() == id => {
                if open.is_working() {
                    return open.info();
                }
                true
            }
            _ => false,
        };
        if reopen {
            // The closed session lets go of the workspace before it is opened again.
            drop(current);
            self.retry_locked();
            return self.session()?.info();
        }
        let data_dir = self.data_dir()?;
        let listed = list_workspaces(data_dir)?;
        let dir = usable_workspace(&listed, id)?.dir.clone();
        let (session, changes) = open_existing(&dir)?;
        let info = self.switch_to(session, changes)?;
        drop(current);
        Ok(info)
    }

    /// Makes `session`, just opened, the open workspace and gives what it answers about itself.
    /// That is read first: when it fails, nothing is attached, remembered or replaced.
    fn switch_to(
        &self,
        session: Session,
        changes: Subscription,
    ) -> Result<WorkspaceInfo, CommandError> {
        let info = session.info()?;
        let session = self.opened(session, changes)?;
        let previous = std::mem::replace(&mut *self.phase(), Phase::Ready(session));
        self.0.changed.notify_all();
        if let Phase::Ready(previous) = &previous {
            self.leave(previous);
        }
        drop(previous);
        Ok(info)
    }

    /// Creates a workspace named `name` in a new folder of the data directory and gives its
    /// summary. Its first person is made from the app person of the open workspace. When starting
    /// failed and none is open, a failure closed the open one, or the app cannot show it (see
    /// `Session::cannot_show`), there is no such person to take over, and it is the one a first
    /// start creates ("Me", without an email). The open workspace, if any, is left as it is.
    pub fn create_workspace(&self, name: &str) -> Result<WorkspaceSummary, CommandError> {
        match self.session() {
            Ok(session) if session.is_working() => {
                self.create_workspace_for(session.info()?.person, name)
            }
            _ => self.create_workspace_with(&default_first_person(), name),
        }
    }

    /// Creates the workspace `name` with a person made from `person` as its first person. The
    /// email goes with it only when it passes the rule a new email has to pass: a stored value
    /// that breaks it stays readable where it is, and would make the core refuse the creation.
    fn create_workspace_for(
        &self,
        person: Person,
        name: &str,
    ) -> Result<WorkspaceSummary, CommandError> {
        let first = NewPerson {
            display_name: person.display_name,
            email: person
                .email
                .filter(|email| Person::validate_email(email).is_ok()),
        };
        self.create_workspace_with(&first, name)
    }

    fn create_workspace_with(
        &self,
        first: &NewPerson,
        name: &str,
    ) -> Result<WorkspaceSummary, CommandError> {
        let data_dir = self.data_dir()?;
        fs::create_dir_all(data_dir)
            .map_err(|err| startup_error("cannot create", data_dir, &err))?;
        let lock = lock_data_dir(&data_dir.join(LOCK_FILE), LOCK_WAIT)?;
        let created = create_in(&data_dir.join(WORKSPACES_DIR), None, name, first);
        drop(lock);
        let (session, _changes) = created?;
        session.summary()
    }

    /// Closes the open workspace so that an update can replace the app: waits until a start that
    /// is under way has ended and the calls running on the workspace, or on a session that a switch
    /// or a retry let go of, have finished, then drops the core, which releases its locks. Every
    /// later call answers with a startup error until [`retry`](Self::retry) opens the same
    /// workspace again. Nothing is closed when no workspace is open. When a call does not finish
    /// in time the workspace stays open and this fails.
    pub fn close_for_update(&self) -> Result<(), CommandError> {
        self.close_for_update_within(CLOSE_WAIT)
    }

    fn close_for_update_within(&self, wait: Duration) -> Result<(), CommandError> {
        let _one_change = self.changing();
        self.close_locked("Keel closed the workspace to install an update", wait)
            .map(drop)
    }

    /// [`close_for_update`](Self::close_for_update) for a caller that holds the lock of changes;
    /// `why` is what the calls made meanwhile are told. Returns whether a workspace was closed.
    fn close_locked(&self, why: &str, wait: Duration) -> Result<bool, CommandError> {
        let open = self.open_session();
        let deadline = Instant::now() + wait;
        let still_running = || CommandError::Other {
            message: "a change or an export is still running; the workspace stays open".to_owned(),
        };
        // A call on a session that a switch or a retry let go of keeps its folder open too.
        while self.left().iter().any(|held| held.strong_count() > 0) {
            if Instant::now() >= deadline {
                return Err(still_running());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let Some(mut session) = open else {
            return Ok(false);
        };
        let closed = Phase::Failed {
            error: CommandError::Startup {
                message: why.to_owned(),
            },
            reopen: Some(session.workspace_id()),
        };
        // No call takes the session from here on; the ones that have it are waited for.
        drop(std::mem::replace(&mut *self.phase(), closed));
        loop {
            match Arc::try_unwrap(session) {
                Ok(last) => {
                    drop(last);
                    return Ok(true);
                }
                Err(held) => session = held,
            }
            if Instant::now() >= deadline {
                *self.phase() = Phase::Ready(session);
                return Err(still_running());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Restores the backup at `file` into the data folder, with `keel_core::restore`, whose
    /// answer is the inner result.
    ///
    /// With `set_aside_existing` the folder that holds the backup's workspace is moved away, which
    /// the core does only while no process has it open, this app included. The open workspace is
    /// therefore closed first, as for an update, and opened again afterwards whether the restore
    /// worked or not. It is opened by its ID, so when it is the one that was restored it is the
    /// restored one that opens. The outer error is why nothing was restored at all.
    pub fn restore(
        &self,
        file: &Path,
        set_aside_existing: bool,
    ) -> Result<Result<RestoreReport, KeelError>, CommandError> {
        let data_dir = self.data_dir()?;
        let run = || restore(data_dir, file, RestoreOptions { set_aside_existing });
        if !set_aside_existing {
            return Ok(run());
        }
        let _one_change = self.changing();
        let closed =
            self.close_locked("Keel closed the workspace to restore a backup", CLOSE_WAIT)?;
        let restored = run();
        if closed {
            self.retry_locked();
        }
        Ok(restored)
    }

    /// Lets go of the open workspace and waits until every thread that looked at it has ended,
    /// so that its locks and files are released when this returns, provided that nothing else
    /// holds a session (a test that still does fails here after the wait). For tests, which
    /// delete the folder afterwards.
    #[cfg(test)]
    pub fn close(&self) {
        let closed = std::mem::replace(
            &mut *self.phase(),
            Phase::Failed {
                error: CommandError::Startup {
                    message: "closed".to_owned(),
                },
                reopen: None,
            },
        );
        drop(closed);
        self.wait_for_looks(0);
    }

    /// Waits until at most `running` of the threads that look for other processes' changes are
    /// still running: a thread ends once the session it looks at is gone, and the core of that
    /// session is dropped, whichever thread dropped it last, before the thread ends. Panics
    /// after a generous wait, unless the test is already failing.
    #[cfg(test)]
    pub fn wait_for_looks(&self, running: usize) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let alive = self
                .0
                .looks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter(|thread| !thread.is_finished())
                .count();
            if alive <= running {
                return;
            }
            if Instant::now() >= deadline {
                assert!(
                    std::thread::panicking(),
                    "{alive} threads that look for changes did not end: something holds a session"
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// The workspace `id` of `listed`, when it can be opened. A workspace is known by the ID in its
/// `workspace.json`, never by the name of its folder.
fn usable_workspace(
    listed: &[WorkspaceSummary],
    id: WorkspaceId,
) -> Result<&WorkspaceSummary, CommandError> {
    let mut found = listed.iter().filter(|workspace| workspace.id == Some(id));
    let workspace = found.next().ok_or_else(|| KeelError::NotFound {
        entity: "workspace",
        id: id.to_string(),
    })?;
    if found.next().is_some() {
        return Err(CommandError::Other {
            message: format!("more than one folder holds the workspace {id}"),
        });
    }
    usable(workspace)
}

/// `workspace`, when it has no problem.
fn usable(workspace: &WorkspaceSummary) -> Result<&WorkspaceSummary, CommandError> {
    match &workspace.problem {
        None => Ok(workspace),
        Some(problem) => Err(CommandError::Storage {
            message: format!(
                "the workspace {} cannot be opened: {problem}",
                workspace.dir.display()
            ),
        }),
    }
}

/// The workspace that was open last, when the file that remembers it is whole.
fn remembered(data_dir: &Path) -> Option<WorkspaceId> {
    let text = fs::read_to_string(data_dir.join(REMEMBER_FILE)).ok()?;
    text.trim()
        .strip_prefix(REMEMBER_PREFIX)?
        .strip_suffix(REMEMBER_SUFFIX)?
        .parse()
        .ok()
}

/// The text of the file that remembers the workspace, around the workspace ID.
const REMEMBER_PREFIX: &str = "{\"workspace\":\"";
const REMEMBER_SUFFIX: &str = "\"}";

/// Writes down that `id` was open last. The file is only a convenience, so a failure is
/// reported and does not fail the open that has worked.
fn remember(data_dir: &Path, id: WorkspaceId) {
    let file = data_dir.join(REMEMBER_FILE);
    let temporary = data_dir.join(format!("{REMEMBER_FILE}.{}.tmp", std::process::id()));
    let written = fs::write(
        &temporary,
        format!("{REMEMBER_PREFIX}{id}{REMEMBER_SUFFIX}\n"),
    )
    .and_then(|()| fs::rename(&temporary, &file));
    if let Err(err) = written {
        let _ = fs::remove_file(&temporary);
        eprintln!(
            "keel: could not remember the open workspace in {}: {err}",
            file.display()
        );
    }
}

/// Opens the workspace of the data directory `var` names (see the module docs) and returns it
/// with the subscription to its changes.
#[cfg(test)]
pub fn open_default(
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<(Session, Subscription), CommandError> {
    let data_dir = keel_core::default_data_dir_with(var)?;
    open_or_create(&data_dir)
}

/// Opens the workspace that was open last under `data_dir/workspaces/`, or the first one by
/// folder name, or creates one when there is none.
#[cfg(test)]
pub fn open_or_create(data_dir: &Path) -> Result<(Session, Subscription), CommandError> {
    open_or_create_within(data_dir, None, LOCK_WAIT)
}

/// [`open_or_create`] that opens `prefer` instead of the remembered workspace when there is one,
/// and fails when that cannot be opened, and waits up to `wait` for the lock of the data
/// directory.
fn open_or_create_within(
    data_dir: &Path,
    prefer: Option<WorkspaceId>,
    wait: Duration,
) -> Result<(Session, Subscription), CommandError> {
    fs::create_dir_all(data_dir).map_err(|err| startup_error("cannot create", data_dir, &err))?;
    let lock = lock_data_dir(&data_dir.join(LOCK_FILE), wait)?;
    let workspaces = data_dir.join(WORKSPACES_DIR);
    let listed = list_workspaces(data_dir)?;
    let target = match prefer {
        Some(id) => Some(usable_workspace(&listed, id)?),
        // A remembered workspace that is gone or cannot be opened is not an error: the start goes
        // on as if nothing were remembered.
        None => remembered(data_dir).and_then(|id| usable_workspace(&listed, id).ok()),
    };
    let target = match target {
        Some(target) => Some(target),
        None => first_workspace(&listed)?,
    };
    if let Some(workspace) = target {
        // Finding is over: opening is the store's business, which has its own locks.
        let dir = workspace.dir.clone();
        drop(lock);
        return open_existing(&dir);
    }
    let created = create_default(&workspaces, unfinished_creation(&workspaces)?);
    drop(lock);
    created
}

/// The first of `listed` by folder name, when there is one. The folders this app creates are
/// named by the workspace's time-ordered ID, so the first of them by name is the oldest. A
/// first folder that cannot be opened is an error: going on to a later one, or creating
/// another workspace next to it, would hide it.
fn first_workspace(listed: &[WorkspaceSummary]) -> Result<Option<&WorkspaceSummary>, CommandError> {
    listed
        .iter()
        .min_by(|a, b| a.dir.cmp(&b.dir))
        .map(usable)
        .transpose()
}

fn startup_error(what: &str, path: &Path, err: &std::io::Error) -> CommandError {
    CommandError::Startup {
        message: format!("{what} {}: {err}", path.display()),
    }
}

/// Takes `path` exclusively, waiting up to `wait`. The lock belongs to the handle that took it,
/// so another handle of this process excludes it as another process would, and it is released
/// when the returned file is dropped.
fn lock_data_dir(path: &Path, wait: Duration) -> Result<File, CommandError> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|err| startup_error("cannot open", path, &err))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(CommandError::Startup {
                        message: format!(
                            "another Keel is setting up the workspace ({} is locked)",
                            path.display()
                        ),
                    });
                }
                std::thread::sleep(LOCK_POLL);
            }
            Err(TryLockError::Error(err)) => return Err(startup_error("cannot lock", path, &err)),
        }
    }
}

fn has_file(dir: &Path, name: &str) -> Result<bool, CommandError> {
    let path = dir.join(name);
    match fs::metadata(&path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(startup_error("cannot read", &path, &err)),
    }
}

/// The first folder by name directly under `workspaces` that holds a `workspace.creating` and no
/// `workspace.json`: an unfinished creation. A link, a file and a folder with neither marker are
/// left as they are. `list_workspaces` skips these folders, so none of them is a workspace.
fn unfinished_creation(workspaces: &Path) -> Result<Option<PathBuf>, CommandError> {
    let entries = match fs::read_dir(workspaces) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(startup_error("cannot read", workspaces, &err)),
    };
    let mut unfinished = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| startup_error("cannot read", workspaces, &err))?;
        let dir = entry.path();
        // The type of the entry itself: a link to a folder is not a folder here.
        let is_dir = entry
            .file_type()
            .map_err(|err| startup_error("cannot read", &dir, &err))?
            .is_dir();
        if is_dir && !has_file(&dir, WORKSPACE_MARKER)? && has_file(&dir, CREATING_MARKER)? {
            unfinished.push(dir);
        }
    }
    Ok(unfinished.into_iter().min())
}

/// Opens an existing workspace as the human person the app acts as.
///
/// A core is opened for one person, and opening takes a writer slot for that person, but the
/// people of a workspace are only known once it is open. So the workspace is opened first as the
/// system identity, which owns migrations and merge normalization anyway and runs no command, to
/// read the people, and then again as the person the app acts as.
///
/// The person is the first live human in the order the core lists people (ID order), that is, the
/// live human with the lowest ID. A workspace whose humans are all deleted still opens: the app
/// then acts as the deleted human [`most_recently_deleted_human`] picks, so that the person can
/// be restored, and the core does not refuse the commands of a deleted author. A workspace with
/// no human at all, live or deleted, does not open. That is also the case after an open that fell
/// back past a damaged snapshot to an older one that holds no person yet (the one a creation
/// writes holds neither a person nor the workspace row, which one commit adds): the error then
/// has the core's notice of the damaged file and how to restore a backup.
fn open_existing(dir: &Path) -> Result<(Session, Subscription), CommandError> {
    let person = {
        let reader = Core::open(
            dir,
            CoreConfig::new(AuthorContext::new(SYSTEM_PERSON, Client::System)),
        )?;
        let live = list_people(&reader, false)?;
        match first_live_human(&live) {
            Some(person) => person,
            None => most_recently_deleted_human(&list_people(&reader, true)?).ok_or_else(|| {
                match reader.damaged_snapshot_notice() {
                    Some(notice) => damaged_snapshot_error(dir, &notice),
                    None => no_human_error(dir),
                }
            })?,
        }
    };
    let author = AuthorContext::new(person, Client::App);
    let core = Core::open(dir, CoreConfig::new(author))?;
    Session::new(core, author, dir)
}

fn list_people(core: &Core, include_deleted: bool) -> Result<Vec<Person>, CommandError> {
    let QueryResult::People(people) = core.query(&Query::ListPeople { include_deleted })? else {
        return Err(unexpected("ListPeople"));
    };
    Ok(people)
}

fn is_human(person: &Person) -> bool {
    person.kind == PersonKind::Human && person.id != SYSTEM_PERSON
}

/// The first live human of `people`, in the order given.
fn first_live_human(people: &[Person]) -> Option<PersonId> {
    people
        .iter()
        .find(|person| is_human(person) && person.is_live())
        .map(|person| person.id)
}

/// The deleted human whose tombstone is latest by `deleted_at`, the greater person ID among
/// those deleted at the same instant. The result depends only on the people and their
/// tombstones, not on the order they are listed in, so starts on the same document state pick
/// the same person.
fn most_recently_deleted_human(people: &[Person]) -> Option<PersonId> {
    people
        .iter()
        .filter(|person| is_human(person))
        .filter_map(|person| {
            let tombstone = person.tombstone.as_ref()?;
            Some((tombstone.deleted_at, person.id))
        })
        .max()
        .map(|(_, id)| id)
}

fn no_human_error(dir: &Path) -> CommandError {
    CommandError::Startup {
        message: format!(
            "the workspace {} has no human person the app could act as",
            dir.display()
        ),
    }
}

/// The error for a workspace that was read from an older snapshot, past a damaged one, whose
/// state holds no person: the app cannot show it, so `notice` is all the person gets to see.
fn damaged_snapshot_error(dir: &Path, notice: &str) -> CommandError {
    CommandError::Startup {
        message: format!(
            "the app cannot show the workspace {}, as its older state holds no person to act as: \
             {notice}. Choose \"Restore from a backup…\", or run \
             `keel workspace restore <backup file> --set-aside-existing`",
            dir.display()
        ),
    }
}

/// Hands out one ID chosen in advance first, then fresh ones, so that the folder of a workspace
/// can be named by the ID the core gives it: the core draws the workspace ID first.
struct FirstIdChosen {
    first: Mutex<Option<Uuid>>,
    source: SystemIdSource,
}

impl FirstIdChosen {
    /// The first ID is `first` when there is one, and a fresh one otherwise.
    fn new(first: Option<WorkspaceId>) -> (Self, WorkspaceId) {
        let source = SystemIdSource::new();
        let first = first.map_or_else(|| source.next_v7(), |id| id.as_uuid());
        let id = WorkspaceId::from_uuid(first).expect("a source of UUIDv7 gives UUIDv7");
        let ids = Self {
            first: Mutex::new(Some(first)),
            source,
        };
        (ids, id)
    }
}

impl IdSource for FirstIdChosen {
    fn next_v7(&self) -> Uuid {
        let first = self
            .first
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        first.unwrap_or_else(|| self.source.next_v7())
    }
}

/// The workspace ID a folder is named by, when it is named as this app names the folders it
/// creates.
fn workspace_id_of(dir: &Path) -> Option<WorkspaceId> {
    dir.file_name()?.to_str()?.parse().ok()
}

/// Creates the workspace "My workspace" with one human person, "Me". It goes in the folder of an
/// unfinished creation when there is one: creating again at the same path makes that folder
/// whole and removes only what the interrupted creation left. The workspace then has the ID the
/// folder is named by when it is named as this app names its folders, so that the name and the
/// ID agree, and a fresh one otherwise. Without an unfinished creation it goes in a new folder
/// named by its fresh ID.
fn create_default(
    workspaces: &Path,
    unfinished: Option<PathBuf>,
) -> Result<(Session, Subscription), CommandError> {
    create_in(
        workspaces,
        unfinished,
        DEFAULT_WORKSPACE_NAME,
        &default_first_person(),
    )
}

/// The first person of a workspace that is created without an app person to take over.
fn default_first_person() -> NewPerson {
    NewPerson {
        display_name: DEFAULT_PERSON_NAME.to_owned(),
        email: None,
    }
}

/// Creates the workspace `name` with `first` as its one human person, in the folder of the
/// unfinished creation `unfinished` or else in a new folder of `workspaces` named by its ID.
fn create_in(
    workspaces: &Path,
    unfinished: Option<PathBuf>,
    name: &str,
    first: &NewPerson,
) -> Result<(Session, Subscription), CommandError> {
    let named = unfinished.as_deref().and_then(workspace_id_of);
    let (ids, workspace) = FirstIdChosen::new(named);
    let dir = if let Some(dir) = unfinished {
        dir
    } else {
        fs::create_dir_all(workspaces)
            .map_err(|err| startup_error("cannot create", workspaces, &err))?;
        workspaces.join(workspace.to_string())
    };
    let person: PersonId = SystemIdSource::new().next_id();
    let author = AuthorContext::new(person, Client::App);
    let core = Core::create(&dir, name, first, CoreConfig::new(author).with_ids(ids))?;
    Session::new(core, author, &dir)
}

/// Temporary folders for tests, always under the system temp directory and never the real data
/// folder.
#[cfg(test)]
pub mod testdir {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The prefix of every folder tests make; a leftover is recognised by it.
    pub const PREFIX: &str = "keel-desktop-test-";

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// A new empty folder, removed on drop. A removal that fails fails the test (unless the test
    /// is already failing), so a folder cannot be left behind unnoticed: whatever holds the
    /// workspace open has to be dropped first, and a state that looks for changes is closed with
    /// `AppState::close`, which waits for the threads that look.
    pub struct Dir(PathBuf);

    impl Dir {
        pub fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "{PREFIX}{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            if !std::thread::panicking() {
                removed.unwrap_or_else(|err| {
                    panic!(
                        "could not remove the test folder {}: {err}",
                        self.0.display()
                    )
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testdir::Dir;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Barrier, mpsc};

    use keel_core::{
        Audit, BackupOptions, ChangedEntity, ItemQuery, NodeKind, RestoreOptions, Timestamp,
        Tombstone, restore, restore_hooked,
    };

    use crate::commands::WorkspaceInfo;
    use tauri::Manager;

    fn only_env(name: &'static str, value: &Path) -> impl Fn(&str) -> Option<OsString> {
        let value = value.as_os_str().to_owned();
        move |asked| (asked == name).then(|| value.clone())
    }

    fn workspace_folders(data_dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(data_dir.join(WORKSPACES_DIR))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn keel_data_dir_decides_where_the_workspace_lives() {
        let data = Dir::new();
        let (session, _events) = open_default(only_env("KEEL_DATA_DIR", data.path())).unwrap();
        let info = session.info().unwrap();
        // The folder is named by the workspace's own ID, under the directory the variable names.
        assert_eq!(
            workspace_folders(data.path()),
            [info.workspace.id.to_string()]
        );
        assert!(
            data.path()
                .join(WORKSPACES_DIR)
                .join(info.workspace.id.to_string())
                .join(WORKSPACE_MARKER)
                .is_file()
        );
    }

    /// A workspace "Home" under `data` of the document schema before this build's, which an older
    /// `keel-mcp` has open for writing: it holds the workspace lock and the lock of its peer slot,
    /// for as long as the returned files live.
    fn held_by_an_older_build(data: &std::path::Path) -> [std::fs::File; 2] {
        let dir = data.join("workspaces").join("Home");
        let slot = dir.join("doc").join("updates").join("12345");
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::write(
            dir.join("workspace.json"),
            r#"{"format_version":1,"workspace_id":"01900000-0000-7000-8000-000000000001","created_at":1}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../crates/keel-store/tests/fixtures/schema-v4.bin"
            )),
        )
        .unwrap();
        std::fs::write(
            slot.join("owner"),
            "mcp\n01900000-0000-7000-8000-000000000011\n",
        )
        .unwrap();
        let lock = |path: std::path::PathBuf| {
            std::fs::File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)
                .unwrap()
        };
        let held = [
            lock(dir.join("workspace.lock")),
            lock(slot.join("peer.lock")),
        ];
        held[0].lock_shared().unwrap();
        held[1].lock().unwrap();
        held
    }

    #[test]
    fn a_workspace_an_older_build_holds_starts_read_only_and_names_it() {
        let data = Dir::new();
        let older = held_by_an_older_build(data.path());

        let (session, events) = open_or_create(data.path()).unwrap();
        let info = session.info().unwrap();
        assert!(info.read_only);
        assert_eq!(info.older_writer, Some(Client::Mcp));
        // It backs up all the same, and is not said to restore read-only: the restored folder is
        // held by nothing and migrates.
        let file = data.path().join("home.keelbackup");
        let (_report, restores_read_only) = session.backup(&file).unwrap();
        assert!(!restores_read_only);
        assert!(file.is_file());
        drop((session, events, older));

        let (session, _events) = open_or_create(data.path()).unwrap();
        let info = session.info().unwrap();
        assert!(!info.read_only);
        assert_eq!(info.older_writer, None);
    }

    /// Every file and folder under `root`, by path, with the content of each file.
    fn tree(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut found = std::collections::BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path.clone());
                    found.insert(path, None);
                } else {
                    let content = fs::read(&path).unwrap();
                    found.insert(path, Some(content));
                }
            }
        }
        found
    }

    #[test]
    fn an_export_of_a_workspace_held_read_only_writes_nothing_once_the_older_build_is_gone() {
        let data = Dir::new();
        let out = Dir::new();
        let older = held_by_an_older_build(data.path());
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        assert!(state.session().unwrap().info().unwrap().read_only);
        // Nothing holds the workspace now but this app, which still has it read-only.
        drop(older);
        let QueryResult::Projects(projects) = state
            .session()
            .unwrap()
            .query(&Query::ListProjects {
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("projects");
        };
        let project = projects.first().expect("the fixture has a project").id;
        let workspace = state.session().unwrap().workspace_id();
        let before = tree(data.path());
        let app = tauri::test::mock_app();
        app.manage(state.clone());

        for exported in [
            tauri::async_runtime::block_on(crate::export::export_json(
                app.state(),
                workspace,
                out.path().join("all.json"),
                None,
            ))
            .map(drop),
            tauri::async_runtime::block_on(crate::export::export_csv(
                app.state(),
                workspace,
                out.path().join("items.csv"),
                project,
            ))
            .map(drop),
        ] {
            exported.unwrap();
        }

        assert_eq!(
            fs::read_dir(out.path()).unwrap().count(),
            2,
            "both files were written"
        );
        assert_eq!(tree(data.path()), before);
        let info = state.session().unwrap().info().unwrap();
        assert!(info.read_only);
        assert_eq!(info.workspace.schema_version, 4);
        state.close();
    }

    #[test]
    fn an_environment_without_a_data_directory_does_not_start() {
        // No variable at all: the lookup fails instead of picking a directory, so this test can
        // never reach a real one.
        let Err(error) = open_default(|_| None) else {
            panic!("an environment without a data directory must not start");
        };
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
    }

    #[test]
    fn a_first_start_creates_my_workspace_with_the_person_me() {
        let data = Dir::new();
        let (session, _events) = open_or_create(data.path()).unwrap();
        let WorkspaceInfo {
            workspace,
            person,
            read_only,
            older_writer,
            damaged_snapshot,
        } = session.info().unwrap();
        assert_eq!(workspace.name, DEFAULT_WORKSPACE_NAME);
        assert_eq!(person.display_name, DEFAULT_PERSON_NAME);
        assert_eq!(person.kind, PersonKind::Human);
        assert_eq!(person.id, session.author().person);
        assert_eq!(session.author().client, Client::App);
        assert!(!read_only);
        assert_eq!(older_writer, None);
        assert_eq!(damaged_snapshot, None);
    }

    #[test]
    fn a_second_start_opens_the_workspace_the_first_created() {
        let data = Dir::new();
        let first = {
            let (session, _events) = open_or_create(data.path()).unwrap();
            session.info().unwrap()
        };
        let (session, _events) = open_or_create(data.path()).unwrap();
        let second = session.info().unwrap();
        assert_eq!(second.workspace.id, first.workspace.id);
        assert_eq!(second.person.id, first.person.id);
        assert_eq!(session.author().person, first.person.id);
        assert_eq!(workspace_folders(data.path()).len(), 1);
    }

    #[test]
    fn the_first_workspace_by_folder_name_is_opened_and_what_is_not_a_workspace_is_ignored() {
        let data = Dir::new();
        let workspaces = data.path().join(WORKSPACES_DIR);
        // Two workspaces: create them one after the other and keep the older one's ID.
        let (older, _events) = open_or_create(data.path()).unwrap();
        let older = older.info().unwrap();
        create_default(&workspaces, None).unwrap();
        assert_eq!(workspace_folders(data.path()).len(), 2);
        // A folder that sorts before both but holds no workspace.json (an unfinished creation),
        // and a plain file.
        let unfinished = workspaces.join("00000000-unfinished");
        leave_unfinished(&unfinished);
        fs::write(workspaces.join("0-not-a-folder"), b"x").unwrap();

        let (session, _events) = open_or_create(data.path()).unwrap();
        assert_eq!(session.info().unwrap().workspace.id, older.workspace.id);
        assert!(unfinished.join(CREATING_MARKER).is_file());
        assert_eq!(workspace_folders(data.path()).len(), 4);
    }

    #[test]
    fn an_existing_workspace_is_opened_as_its_first_human_person() {
        let data = Dir::new();
        let (first, _events) = open_or_create(data.path()).unwrap();
        let me = first.info().unwrap().person.id;
        first
            .execute(Command::CreatePerson {
                kind: PersonKind::Human,
                display_name: "Second".to_owned(),
                email: None,
            })
            .unwrap();
        first
            .execute(Command::CreatePerson {
                kind: PersonKind::Agent,
                display_name: "Claude".to_owned(),
                email: None,
            })
            .unwrap();
        drop(first);

        let (session, _events) = open_or_create(data.path()).unwrap();
        assert_eq!(session.info().unwrap().person.id, me);
    }

    fn create_human(session: &Session, name: &str) -> PersonId {
        let executed = session
            .execute(Command::CreatePerson {
                kind: PersonKind::Human,
                display_name: name.to_owned(),
                email: None,
            })
            .unwrap();
        let [ChangedEntity::Person(id)] = executed.created[..] else {
            panic!("a person was created: {executed:?}");
        };
        id
    }

    fn delete_person(session: &Session, id: PersonId) {
        // Distinct milliseconds, so that the order of deletions is the order of the tombstones.
        std::thread::sleep(Duration::from_millis(5));
        session.execute(Command::DeletePerson { id }).unwrap();
    }

    /// Starts the data directory again, as the next start of the app does.
    fn start_again(data: &Dir) -> Session {
        open_or_create(data.path()).unwrap().0
    }

    #[test]
    fn a_workspace_whose_only_human_was_deleted_opens_as_that_person_and_restoring_makes_it_live() {
        let data = Dir::new();
        let (first, _events) = open_or_create(data.path()).unwrap();
        let me = first.info().unwrap().person.id;
        delete_person(&first, me);
        // The core takes commands from the author it was opened for even when that person is
        // deleted: nothing in `execute` looks at the author's tombstone.
        first
            .execute(Command::CreatePerson {
                kind: PersonKind::Agent,
                display_name: "Claude".to_owned(),
                email: None,
            })
            .unwrap();
        drop(first);

        let session = start_again(&data);
        let info = session.info().unwrap();
        assert_eq!(info.person.id, me);
        assert!(info.person.tombstone.is_some());
        assert_eq!(session.author(), AuthorContext::new(me, Client::App));
        // A deleted author is accepted for commands in general, and for the restore itself.
        session
            .execute(Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            })
            .unwrap();
        session.execute(Command::RestorePerson { id: me }).unwrap();
        assert!(session.info().unwrap().person.tombstone.is_none());
        drop(session);

        let session = start_again(&data);
        let info = session.info().unwrap();
        assert_eq!(info.person.id, me);
        assert!(info.person.tombstone.is_none());
    }

    #[test]
    fn with_several_deleted_humans_every_start_picks_the_most_recently_deleted() {
        let data = Dir::new();
        let (first, _events) = open_or_create(data.path()).unwrap();
        let me = first.info().unwrap().person.id;
        let second = create_human(&first, "Second");
        let third = create_human(&first, "Third");
        let fourth = create_human(&first, "Fourth");
        for id in [third, me, fourth, second] {
            delete_person(&first, id);
        }
        drop(first);

        // Neither the first created (`me`) nor the last (`fourth`) nor the first deleted.
        for _ in 0..2 {
            let session = start_again(&data);
            assert_eq!(session.info().unwrap().person.id, second);
        }
    }

    #[test]
    fn a_live_human_wins_over_a_deleted_one_the_app_acted_as_before() {
        let data = Dir::new();
        let (first, _events) = open_or_create(data.path()).unwrap();
        let me = first.info().unwrap().person.id;
        delete_person(&first, me);
        drop(first);
        let session = start_again(&data);
        assert_eq!(session.info().unwrap().person.id, me);
        let later = create_human(&session, "Later");
        drop(session);

        let session = start_again(&data);
        let info = session.info().unwrap();
        assert_eq!(info.person.id, later);
        assert!(info.person.tombstone.is_none());
    }

    fn person(id: u128, kind: PersonKind, deleted_at: Option<i64>) -> Person {
        let by = PersonId::from_uuid(Uuid::from_u128((0x7 << 76) | (0x8 << 60) | id)).unwrap();
        let at = Timestamp::from_millis(0);
        Person {
            id: by,
            kind,
            display_name: format!("person {id}"),
            email: None,
            audit: Audit::created(at, by),
            tombstone: deleted_at.map(|ms| Tombstone::new(Timestamp::from_millis(ms), by)),
        }
    }

    #[test]
    fn deleted_humans_are_ordered_by_deletion_time_and_then_by_id() {
        let people = [
            person(1, PersonKind::Human, Some(10)),
            person(2, PersonKind::Human, Some(30)),
            person(3, PersonKind::Human, Some(30)),
            person(4, PersonKind::Agent, Some(40)),
            person(5, PersonKind::Human, None),
        ];
        let id = |n: usize| people[n].id;
        // The tie at 30 goes to the greater ID; an agent and a live human are never chosen.
        assert_eq!(most_recently_deleted_human(&people), Some(id(2)));
        // The same whatever order the core lists them in.
        let mut reversed = people.clone();
        reversed.reverse();
        assert_eq!(most_recently_deleted_human(&reversed), Some(id(2)));
    }

    #[test]
    fn a_workspace_without_any_human_has_no_person_to_act_as() {
        let agents = [
            person(1, PersonKind::Agent, None),
            person(2, PersonKind::Agent, Some(5)),
        ];
        assert_eq!(first_live_human(&agents), None);
        assert_eq!(most_recently_deleted_human(&agents), None);
        assert_eq!(most_recently_deleted_human(&[]), None);
        let CommandError::Startup { message } = no_human_error(Path::new("ws")) else {
            panic!("the error is a startup error");
        };
        assert!(message.contains("no human person"), "{message}");
    }

    #[test]
    fn a_failed_creation_is_an_error_and_no_workspace_starts() {
        let data = Dir::new();
        // `workspaces` is a file, so neither listing nor creating works.
        fs::write(data.path().join(WORKSPACES_DIR), b"x").unwrap();
        let Err(error) = open_or_create(data.path()) else {
            panic!("a data directory that cannot hold workspaces must not start");
        };
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
    }

    #[test]
    fn a_damaged_workspace_is_an_error_and_no_second_workspace_is_created() {
        let data = Dir::new();
        let workspaces = data.path().join(WORKSPACES_DIR);
        // A marker with nothing behind it: the folder claims to be a workspace but does not open.
        let broken = workspaces.join("broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join(WORKSPACE_MARKER), b"{}").unwrap();
        let Err(error) = open_or_create(data.path()) else {
            panic!("a damaged workspace must not start");
        };
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
        // No second workspace was created next to it.
        assert_eq!(workspace_folders(data.path()), ["broken"]);
    }

    /// Leaves `folder` as a creation that stops once its marker is written, as a crash would.
    fn leave_unfinished(folder: &Path) {
        let stages = std::cell::Cell::new(0);
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            Core::create_hooked(
                folder,
                DEFAULT_WORKSPACE_NAME,
                &NewPerson {
                    display_name: DEFAULT_PERSON_NAME.to_owned(),
                    email: None,
                },
                CoreConfig::new(AuthorContext::new(
                    SystemIdSource::new().next_id::<PersonId>(),
                    Client::App,
                )),
                &|_| {
                    stages.set(stages.get() + 1);
                    // The second stage is `MarkerWritten`.
                    if stages.get() == 2 {
                        std::panic::resume_unwind(Box::new("stopped"));
                    }
                },
            )
        }));
        assert!(stopped.is_err());
        assert!(folder.join(CREATING_MARKER).is_file());
        assert!(!folder.join(WORKSPACE_MARKER).exists());
    }

    #[test]
    fn an_unfinished_creation_is_finished_in_its_own_folder() {
        let data = Dir::new();
        let workspaces = data.path().join(WORKSPACES_DIR);
        let folder = workspaces.join("00000000-0000-7000-8000-000000000000");
        leave_unfinished(&folder);

        let (session, _events) = open_or_create(data.path()).unwrap();
        let info = session.info().unwrap();
        assert_eq!(info.workspace.name, DEFAULT_WORKSPACE_NAME);
        // The same folder is the workspace now, named by its ID, and no other folder was made.
        assert_eq!(
            info.workspace.id.to_string(),
            "00000000-0000-7000-8000-000000000000"
        );
        assert_eq!(
            workspace_folders(data.path()),
            ["00000000-0000-7000-8000-000000000000"]
        );
        assert!(folder.join(WORKSPACE_MARKER).is_file());
        assert!(!folder.join(CREATING_MARKER).exists());
    }

    #[test]
    fn an_unfinished_folder_not_named_by_an_id_is_finished_with_a_fresh_workspace_id() {
        let data = Dir::new();
        let folder = data.path().join(WORKSPACES_DIR).join("left-over");
        leave_unfinished(&folder);

        let (session, _events) = open_or_create(data.path()).unwrap();
        let info = session.info().unwrap();
        assert_eq!(workspace_folders(data.path()), ["left-over"]);
        assert_ne!(info.workspace.id.to_string(), "left-over");
        assert!(folder.join(WORKSPACE_MARKER).is_file());
    }

    /// A restore that stops leaves an unfinished folder, which the next start finishes. The
    /// workspace made there has an ID of its own, so the backup can be restored again.
    #[test]
    fn a_start_after_a_stopped_restore_does_not_take_the_backups_workspace_id() {
        // At the fourth stage of a restore every file is written; the fifth is reached once the
        // workspace that was there is set aside.
        for (stops_at, sets_aside) in [(4, false), (5, true)] {
            let source = Dir::new();
            let empty = Dir::new();
            let home = source.path().join(WORKSPACES_DIR).join("home");
            let author =
                AuthorContext::new(SystemIdSource::new().next_id::<PersonId>(), Client::App);
            let mut core = Core::create(
                &home,
                "Home",
                &default_first_person(),
                CoreConfig::new(author),
            )
            .unwrap();
            fs::write(home.join("attachments").join("note.txt"), b"note").unwrap();
            let backup = source.path().join("home.keelbackup");
            core.backup(&backup, BackupOptions::default()).unwrap();
            drop(core);
            let backed_up = list_workspaces(source.path()).unwrap()[0].id.unwrap();
            let data = if sets_aside {
                source.path()
            } else {
                empty.path()
            };
            let stages = std::cell::Cell::new(0);
            let stopped = catch_unwind(AssertUnwindSafe(|| {
                restore_hooked(
                    data,
                    &backup,
                    RestoreOptions {
                        set_aside_existing: sets_aside,
                    },
                    &|_| {
                        stages.set(stages.get() + 1);
                        if stages.get() == stops_at {
                            std::panic::resume_unwind(Box::new("stopped"));
                        }
                    },
                )
            }));
            assert!(stopped.is_err());

            let (session, events) = open_or_create(data).unwrap();
            let made = session.info().unwrap().workspace;
            assert_eq!(made.name, DEFAULT_WORKSPACE_NAME);
            assert_ne!(made.id, backed_up, "stopped at stage {stops_at}");
            drop((session, events));

            let report = restore(data, &backup, RestoreOptions::default()).unwrap();
            assert_eq!(report.workspace_id, backed_up);
            let ids: BTreeSet<_> = list_workspaces(data)
                .unwrap()
                .into_iter()
                .map(|workspace| workspace.id)
                .collect();
            assert_eq!(ids, BTreeSet::from([Some(made.id), Some(backed_up)]));
            assert_eq!(data.join("replaced").is_dir(), sets_aside);
        }
    }

    /// A restore that fails leaves its folder with only the lock file, which is no unfinished
    /// creation: a start leaves it alone and makes its workspace in a folder of its own.
    #[test]
    fn a_start_after_a_failed_restore_leaves_its_folder_alone() {
        let source = Dir::new();
        let data = Dir::new();
        let home = source.path().join(WORKSPACES_DIR).join("home");
        let author = AuthorContext::new(SystemIdSource::new().next_id::<PersonId>(), Client::App);
        let mut core = Core::create(
            &home,
            "Home",
            &default_first_person(),
            CoreConfig::new(author),
        )
        .unwrap();
        fs::write(home.join("attachments").join("note.txt"), b"note").unwrap();
        let backup = source.path().join("home.keelbackup");
        core.backup(&backup, BackupOptions::default()).unwrap();
        drop(core);
        let backed_up = list_workspaces(source.path()).unwrap()[0].id.unwrap();
        let left = format!("{backed_up}-restored");
        let folder = data.path().join(WORKSPACES_DIR).join(&left);
        let stages = std::cell::Cell::new(0);
        let failed = restore_hooked(data.path(), &backup, RestoreOptions::default(), &|_| {
            stages.set(stages.get() + 1);
            // Once the snapshot is written, a file is in the way of the backup's attachment.
            if stages.get() == 3 {
                fs::write(folder.join("attachments").join("note.txt"), b"in the way").unwrap();
            }
        });
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(workspace_folders(data.path()), std::slice::from_ref(&left));

        let (session, events) = open_or_create(data.path()).unwrap();
        let made = session.info().unwrap().workspace;
        assert_ne!(made.id, backed_up);
        drop((session, events));

        let mut expected = vec![left, made.id.to_string()];
        expected.sort();
        assert_eq!(workspace_folders(data.path()), expected);
        let in_left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(in_left, ["workspace.lock"]);
    }

    #[test]
    fn two_starts_at_once_on_an_empty_data_directory_end_on_one_workspace() {
        for _ in 0..20 {
            let data = Dir::new();
            let barrier = Barrier::new(2);
            let ids: Vec<_> = std::thread::scope(|scope| {
                let starts: Vec<_> = (0..2)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            let (session, _events) = open_or_create(data.path()).unwrap();
                            session.info().unwrap().workspace.id
                        })
                    })
                    .collect();
                starts
                    .into_iter()
                    .map(|start| start.join().unwrap())
                    .collect()
            });
            assert_eq!(ids[0], ids[1]);
            assert_eq!(workspace_folders(data.path()).len(), 1);
        }
    }

    #[test]
    fn a_start_waits_for_the_lock_and_then_fails_with_a_typed_error() {
        let data = Dir::new();
        let held = lock_data_dir(&data.path().join(LOCK_FILE), Duration::ZERO).unwrap();

        let began = Instant::now();
        let Err(error) = open_or_create_within(data.path(), None, Duration::from_millis(300))
        else {
            panic!("a start must not go on while the data directory is locked");
        };
        let waited = began.elapsed();
        assert!(matches!(error, CommandError::Startup { .. }), "{error:?}");
        assert!(waited >= Duration::from_millis(300), "{waited:?}");
        assert!(waited < Duration::from_secs(10), "{waited:?}");
        assert!(!data.path().join(WORKSPACES_DIR).exists());

        // Once the lock is let go the same start goes through.
        drop(held);
        assert!(open_or_create_within(data.path(), None, Duration::from_millis(300)).is_ok());
    }

    /// A state on the data directory `data` that counts the workspaces it opens.
    fn counting_state(data: &Path) -> (AppState, Arc<AtomicUsize>) {
        let opened = Arc::new(AtomicUsize::new(0));
        let host = Host {
            data_dir: Ok(data.to_path_buf()),
            attach: Box::new({
                let opened = opened.clone();
                move |_changes| {
                    opened.fetch_add(1, Ordering::SeqCst);
                }
            }),
            look_every: None,
        };
        (AppState::new(host), opened)
    }

    /// Makes starting in `data` fail until [`unblock`] is called: `workspaces` is a file.
    fn block(data: &Path) {
        fs::write(data.join(WORKSPACES_DIR), b"x").unwrap();
    }

    fn unblock(data: &Path) {
        fs::remove_file(data.join(WORKSPACES_DIR)).unwrap();
    }

    #[test]
    fn commands_wait_while_starting() {
        let data = Dir::new();
        let (state, opened) = counting_state(data.path());
        // The start waits for the lock of the data directory, which the test holds.
        let held = lock_data_dir(&data.path().join(LOCK_FILE), Duration::ZERO).unwrap();
        let starting = std::thread::spawn({
            let state = state.clone();
            move || state.run_start()
        });
        let waiting = std::thread::spawn({
            let state = state.clone();
            move || state.session().map(|_| ())
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished(), "answered before starting finished");
        drop(held);
        starting.join().unwrap();
        assert_eq!(waiting.join().unwrap(), Ok(()));
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        state.close();
    }

    #[test]
    fn a_failed_start_stays_failed_until_retried_and_a_retry_runs_only_a_failed_one() {
        let data = Dir::new();
        block(data.path());
        let (state, opened) = counting_state(data.path());
        state.run_start();
        let failed = state.session().map(|_| ()).unwrap_err();
        assert!(matches!(failed, CommandError::Storage { .. }), "{failed:?}");
        // Asking again answers the same, and a retry while the cause is there fails again.
        assert_eq!(state.session().map(|_| ()), Err(failed.clone()));
        state.retry();
        assert_eq!(state.session().map(|_| ()), Err(failed));
        assert_eq!(opened.load(Ordering::SeqCst), 0);

        unblock(data.path());
        state.retry();
        let session = state.session().unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        // Nothing to retry once the workspace is open.
        state.retry();
        assert!(Arc::ptr_eq(&session, &state.session().unwrap()));
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        drop(session);
        state.close();
    }

    fn project_titles(session: &Session) -> Vec<String> {
        let QueryResult::Items(items) = session.query(&Query::Items(ItemQuery::default())).unwrap()
        else {
            panic!("items");
        };
        items.rows.into_iter().map(|row| row.node.title).collect()
    }

    #[test]
    fn a_retry_opens_a_closed_workspace_again_and_leaves_a_working_one_open() {
        let data = Dir::new();
        let (state, opened) = counting_state(data.path());
        state.run_start();
        let session = state.session().unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        // A workspace that works stays the same session.
        state.retry();
        assert!(Arc::ptr_eq(&session, &state.session().unwrap()));
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        // A write fails and the core cannot open the workspace again, so it is closed.
        let marker = data
            .path()
            .join(WORKSPACES_DIR)
            .join(&workspace_folders(data.path())[0])
            .join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        session.core().unwrap().fail_next_command_after(1);
        let failed = session.execute(Command::CreateProject {
            name: "Lost".to_owned(),
            key_prefix: "LOST".to_owned(),
            workflow: None,
        });
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        assert!(session.query(&Query::Workspace).is_err());
        assert!(session.info().is_err());
        // Still the same closed session: nothing opens it by itself.
        assert!(Arc::ptr_eq(&session, &state.session().unwrap()));

        // The retry opens the workspace again; the failed command is not run again.
        fs::write(&marker, marker_bytes).unwrap();
        state.retry();
        let reopened = state.session().unwrap();
        assert!(!Arc::ptr_eq(&session, &reopened));
        assert_eq!(opened.load(Ordering::SeqCst), 2);
        assert_eq!(
            reopened.info().unwrap().workspace.name,
            DEFAULT_WORKSPACE_NAME
        );
        assert_eq!(project_titles(&reopened), Vec::<String>::new());
        reopened
            .execute(Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            })
            .unwrap();
        assert_eq!(project_titles(&reopened), ["Alpha"]);

        drop((session, reopened));
        state.close();
    }

    /// The person of an open workspace, with the stored email `email`.
    fn app_person(state: &AppState, email: Option<&str>) -> Person {
        Person {
            email: email.map(str::to_owned),
            ..state.session().unwrap().info().unwrap().person
        }
    }

    fn first_person_of(state: &AppState, id: WorkspaceId) -> Person {
        let opened = state.open_workspace(id).unwrap();
        opened.person
    }

    #[test]
    fn a_stored_email_that_breaks_the_rule_is_not_passed_on_to_a_new_workspace() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let legacy = Person {
            display_name: "Ada".to_owned(),
            ..app_person(&state, Some("ada at work"))
        };

        let created = state.create_workspace_for(legacy, "Second").unwrap();

        let first = first_person_of(&state, created.id.unwrap());
        assert_eq!(first.display_name, "Ada");
        assert_eq!(first.email, None);
        state.close();
    }

    #[test]
    fn an_email_that_passes_the_rule_is_passed_on_to_a_new_workspace() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let person = Person {
            display_name: "Ada".to_owned(),
            ..app_person(&state, Some("ada@example.com"))
        };

        let created = state.create_workspace_for(person, "Second").unwrap();

        let first = first_person_of(&state, created.id.unwrap());
        assert_eq!(first.display_name, "Ada");
        assert_eq!(first.email.as_deref(), Some("ada@example.com"));
        state.close();
    }

    #[test]
    fn a_workspace_is_found_by_its_id_whatever_its_folder_is_called() {
        let data = Dir::new();
        let folder = data.path().join(WORKSPACES_DIR).join("left-over");
        leave_unfinished(&folder);
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let left_over = state.session().unwrap().workspace_id();
        // The creation went on in the folder it was left in, which is not named by the ID.
        assert_ne!(left_over.to_string(), "left-over");
        assert_eq!(state.session().unwrap().summary().unwrap().dir, folder);

        let other = state.create_workspace("Other").unwrap().id.unwrap();
        assert_eq!(state.open_workspace(other).unwrap().workspace.id, other);
        assert_eq!(
            state.open_workspace(left_over).unwrap().workspace.id,
            left_over
        );
        let back = state.session().unwrap();
        assert_eq!(back.workspace_id(), left_over);
        assert_eq!(back.summary().unwrap().dir, folder);
        drop(back);
        state.close();
    }

    #[test]
    fn a_workspace_can_be_opened_when_starting_failed_and_the_failed_open_leaves_that_as_it_was() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let other = state.create_workspace("Other").unwrap().id.unwrap();
        // Starting failed: no workspace is open.
        state.close();
        assert!(state.session().is_err());

        // An open that fails leaves the failure as it was.
        let unknown =
            WorkspaceId::from_uuid(Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0001))
                .unwrap();
        let failed = state.open_workspace(unknown).map(|_| ()).unwrap_err();
        assert!(
            matches!(failed, CommandError::NotFound { .. }),
            "{failed:?}"
        );
        assert!(state.session().is_err());

        assert_eq!(state.open_workspace(other).unwrap().workspace.id, other);
        let opened = state.session().unwrap();
        assert_eq!(opened.summary().unwrap().name.as_deref(), Some("Other"));
        drop(opened);
        state.close();
    }

    #[test]
    fn a_retry_opens_the_closed_workspace_again_and_not_the_first_one() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let first = state.session().unwrap().workspace_id();
        let second = state.create_workspace("Second").unwrap();
        let second_id = second.id.unwrap();
        state.open_workspace(second_id).unwrap();
        let session = state.session().unwrap();

        // Close the second workspace as a failed write does, and forget what was open last, so
        // that only the closed session says which workspace to open again.
        let marker = second.dir.join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        session.core().unwrap().fail_next_command_after(1);
        let failed = session.execute(Command::CreateProject {
            name: "Lost".to_owned(),
            key_prefix: "LOST".to_owned(),
            workflow: None,
        });
        assert!(failed.is_err());
        assert!(!session.is_usable());
        fs::write(&marker, marker_bytes).unwrap();
        fs::remove_file(data.path().join(REMEMBER_FILE)).unwrap();

        drop(session);
        state.retry();
        let reopened = state.session().unwrap();
        assert_eq!(reopened.workspace_id(), second_id);
        assert_ne!(reopened.workspace_id(), first);
        drop(reopened);
        state.close();
    }

    #[test]
    fn a_retry_after_a_failed_reopen_opens_the_same_workspace_again() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let first = state.session().unwrap().workspace_id();
        let second = state.create_workspace("Second").unwrap();
        let second_id = second.id.unwrap();
        state.open_workspace(second_id).unwrap();
        let session = state.session().unwrap();

        // Close the second workspace as a failed write does, and forget what was open last, so
        // that nothing but the failed attempt says which workspace to open again.
        let marker = second.dir.join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        session.core().unwrap().fail_next_command_after(1);
        let failed = session.execute(Command::CreateProject {
            name: "Lost".to_owned(),
            key_prefix: "LOST".to_owned(),
            workflow: None,
        });
        assert!(failed.is_err());
        assert!(!session.is_usable());
        fs::remove_file(data.path().join(REMEMBER_FILE)).unwrap();

        // The workspace cannot be opened yet: the retry fails, and so does the next one.
        drop(session);
        state.retry();
        assert!(state.session().is_err());
        state.retry();
        assert!(state.session().is_err());

        fs::write(&marker, marker_bytes).unwrap();
        state.retry();
        let reopened = state.session().unwrap();
        assert_eq!(reopened.workspace_id(), second_id);
        assert_ne!(reopened.workspace_id(), first);
        drop(reopened);
        state.close();
    }

    #[test]
    fn a_switch_whose_info_cannot_be_read_leaves_the_open_workspace_open() {
        let data = Dir::new();
        let (state, attached) = counting_state(data.path());
        state.run_start();
        let first = state.session().unwrap();
        let first_id = first.workspace_id();
        let second = state.create_workspace("Second").unwrap();
        assert_eq!(attached.load(Ordering::SeqCst), 1);

        // The second workspace opens, and then its core closes, as a failed write closes it.
        let (broken, changes) = open_existing(&second.dir).unwrap();
        let marker = second.dir.join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        broken.with_core(|core| core.fail_next_command_after(1));
        let failed = broken.execute(Command::CreateProject {
            name: "Lost".to_owned(),
            key_prefix: "LOST".to_owned(),
            workflow: None,
        });
        assert!(failed.is_err());
        assert!(broken.info().is_err());
        fs::write(&marker, marker_bytes).unwrap();

        assert!(state.switch_to(broken, changes).is_err());

        // Nothing was attached, remembered or replaced.
        assert_eq!(attached.load(Ordering::SeqCst), 1);
        assert_eq!(remembered(data.path()), Some(first_id));
        assert!(Arc::ptr_eq(&first, &state.session().unwrap()));
        assert_eq!(first.info().unwrap().workspace.id, first_id);
        first
            .execute(Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            })
            .unwrap();
        assert_eq!(project_titles(&first), ["Alpha"]);
        drop(first);
        state.close();
    }

    #[test]
    fn a_switch_remembers_and_announces_the_workspace_it_answers_for() {
        let data = Dir::new();
        let (state, attached) = counting_state(data.path());
        state.run_start();
        let second = state.create_workspace("Second").unwrap();
        let second_id = second.id.unwrap();

        let info = state.open_workspace(second_id).unwrap();
        assert_eq!(info.workspace.id, second_id);
        assert_eq!(attached.load(Ordering::SeqCst), 2);
        assert_eq!(remembered(data.path()), Some(second_id));
        assert_eq!(state.session().unwrap().workspace_id(), second_id);
        state.close();
    }

    #[test]
    fn closing_for_an_update_waits_for_the_calls_that_are_running() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let running = state.session().unwrap();

        std::thread::scope(|scope| {
            let closing = scope.spawn(|| state.close_for_update());
            std::thread::sleep(Duration::from_millis(200));
            assert!(!closing.is_finished(), "closed under a running call");
            // New calls are refused while the running one finishes.
            assert!(matches!(
                state.session().map(|_| ()),
                Err(CommandError::Startup { .. })
            ));
            running
                .execute(create_project_command("Alpha", "ALPHA"))
                .unwrap();
            drop(running);
            closing.join().unwrap().unwrap();
        });

        state.retry();
        let reopened = state.session().unwrap();
        assert_eq!(project_titles(&reopened), ["Alpha"]);
        drop(reopened);
        state.close();
    }

    #[test]
    fn closing_for_an_update_waits_for_a_call_on_a_session_that_a_retry_replaced() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let running = state.session().unwrap();

        // A failed write closes the workspace under the running call, and a retry replaces it.
        let marker = running.dir.join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        running.core().unwrap().fail_next_command_after(1);
        assert!(
            running
                .execute(create_project_command("Lost", "LOST"))
                .is_err()
        );
        assert!(!running.is_usable());
        fs::write(&marker, marker_bytes).unwrap();
        state.retry();
        assert!(!Arc::ptr_eq(&running, &state.session().unwrap()));

        let refused = state.close_for_update_within(Duration::from_millis(100));

        assert!(
            matches!(&refused, Err(CommandError::Other { message }) if message.contains("still running")),
            "{refused:?}"
        );
        drop(running);
        state
            .close_for_update_within(Duration::from_secs(60))
            .unwrap();
        state.close();
    }

    #[test]
    fn a_call_that_does_not_finish_keeps_the_workspace_open_and_the_update_refused() {
        let data = Dir::new();
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let running = state.session().unwrap();

        let refused = state.close_for_update_within(Duration::from_millis(100));

        assert!(
            matches!(refused, Err(CommandError::Other { .. })),
            "{refused:?}"
        );
        assert!(Arc::ptr_eq(&running, &state.session().unwrap()));
        drop(running);
        state.close();
    }

    /// A JSON export of the open workspace that runs on a thread of its own and stays inside the
    /// core until the returned sender is used or dropped. Nothing but the export holds the
    /// session when this returns.
    fn paused_export(
        app: &tauri::App<tauri::test::MockRuntime>,
        path: PathBuf,
    ) -> (
        std::thread::JoinHandle<Result<(), CommandError>>,
        mpsc::Sender<()>,
    ) {
        let (entered, inside) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let session = app.state::<AppState>().session().unwrap();
        *session.during_export.lock().unwrap() = Some(Box::new(move || {
            entered.send(()).unwrap();
            let _ = released.recv();
        }));
        let workspace = session.workspace_id();
        drop(session);
        let handle = app.handle().clone();
        let export = std::thread::spawn(move || {
            tauri::async_runtime::block_on(crate::export::export_json(
                handle.state(),
                workspace,
                path,
                None,
            ))
        });
        inside
            .recv_timeout(Duration::from_secs(60))
            .expect("the export reached the core");
        (export, release)
    }

    /// An app whose open workspace has the project "Alpha", and a second workspace to switch to.
    fn app_with_two_workspaces(data: &Path) -> (tauri::App<tauri::test::MockRuntime>, WorkspaceId) {
        let (state, _opened) = counting_state(data);
        state.run_start();
        state
            .session()
            .unwrap()
            .execute(create_project_command("Alpha", "ALPHA"))
            .unwrap();
        let second = state.create_workspace("Second").unwrap().id.unwrap();
        let app = tauri::test::mock_app();
        app.manage(state);
        (app, second)
    }

    /// The export finished and left its file and nothing else in `out`.
    fn assert_exported(export: std::thread::JoinHandle<Result<(), CommandError>>, out: &Path) {
        export.join().unwrap().unwrap();
        let written: Vec<_> = fs::read_dir(out)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(written, ["all.json"]);
        assert!(
            fs::read_to_string(out.join("all.json"))
                .unwrap()
                .contains("Alpha")
        );
    }

    #[test]
    fn closing_for_an_update_waits_for_an_export_of_a_workspace_that_was_switched_away_from() {
        let data = Dir::new();
        let out = Dir::new();
        let (app, second) = app_with_two_workspaces(data.path());
        let state = app.state::<AppState>();
        let (export, release) = paused_export(&app, out.path().join("all.json"));
        state.open_workspace(second).unwrap();

        let refused = state.close_for_update_within(Duration::from_millis(100));
        assert_eq!(
            refused,
            Err(CommandError::Other {
                message: "a change or an export is still running; the workspace stays open"
                    .to_owned()
            })
        );
        assert_eq!(state.session().unwrap().workspace_id(), second);

        std::thread::scope(|scope| {
            let closing = scope.spawn(|| state.close_for_update());
            std::thread::sleep(Duration::from_millis(200));
            assert!(!closing.is_finished(), "closed under a running export");
            release.send(()).unwrap();
            closing.join().unwrap().unwrap();
        });
        assert_exported(export, out.path());
        state.close();
    }

    #[test]
    fn a_restore_waits_for_an_export_of_the_workspace_it_sets_aside() {
        let data = Dir::new();
        let out = Dir::new();
        let backups = Dir::new();
        let (app, second) = app_with_two_workspaces(data.path());
        let state = app.state::<AppState>();
        let file = backups.path().join("first.keelbackup");
        state.session().unwrap().backup(&file).unwrap();
        let (export, release) = paused_export(&app, out.path().join("all.json"));
        state.open_workspace(second).unwrap();

        std::thread::scope(|scope| {
            let restoring = scope.spawn(|| state.restore(&file, true));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!restoring.is_finished(), "restored under a running export");
            release.send(()).unwrap();
            restoring.join().unwrap().unwrap().unwrap();
        });
        assert_exported(export, out.path());
        state.close();
    }

    #[test]
    fn closing_for_an_update_leaves_a_failed_start_as_it_was() {
        let data = Dir::new();
        block(data.path());
        let (state, _opened) = counting_state(data.path());
        state.run_start();
        let failed = state.session().map(|_| ());

        state.close_for_update().unwrap();

        assert_eq!(state.session().map(|_| ()), failed);
    }

    #[test]
    fn retries_at_once_run_the_start_once_and_every_caller_gets_the_workspace() {
        let data = Dir::new();
        block(data.path());
        let (state, opened) = counting_state(data.path());
        state.run_start();
        assert!(state.session().is_err());
        unblock(data.path());
        let barrier = Barrier::new(8);
        let answers: Vec<bool> = std::thread::scope(|scope| {
            let retries: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        state.retry();
                        state.session().is_ok()
                    })
                })
                .collect();
            retries
                .into_iter()
                .map(|retry| retry.join().unwrap())
                .collect()
        });
        assert!(answers.iter().all(|answer| *answer), "{answers:?}");
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        state.close();
    }

    /// A state that looks every `every`, and the subscriptions of the workspaces it opens, in the
    /// order it opens them.
    fn looking_state(data: &Path, every: Duration) -> (AppState, mpsc::Receiver<Subscription>) {
        let (sender, receiver) = mpsc::channel();
        let state = AppState::new(Host {
            data_dir: Ok(data.to_path_buf()),
            attach: Box::new(move |changes| sender.send(changes).unwrap()),
            look_every: Some(every),
        });
        (state, receiver)
    }

    /// The core of another process of the workspace of `session`: the same person, as the CLI.
    fn other_process(session: &Session) -> (Core, AuthorContext) {
        let author = AuthorContext::new(session.author().person, Client::Cli);
        (
            Core::open(&session.dir, CoreConfig::new(author)).unwrap(),
            author,
        )
    }

    fn create_project_command(name: &str, key: &str) -> Command {
        Command::CreateProject {
            name: name.to_owned(),
            key_prefix: key.to_owned(),
            workflow: None,
        }
    }

    /// The next event of `changes`, waited for up to `wait`.
    fn next_event(changes: &Subscription, wait: Duration) -> Option<keel_core::ChangeEvent> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(event) = changes.try_recv() {
                return Some(event);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits up to `wait` until `done` holds.
    fn wait_until(wait: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + wait;
        while !done() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Whether the core behind `changes` is dropped within a generous wait, which is when nothing
    /// holds the workspace any more, and how many events it announced before that.
    fn ends_after(changes: Subscription) -> Option<usize> {
        let (done, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let mut events = 0;
            while changes.recv().is_some() {
                events += 1;
            }
            done.send(events).ok();
        });
        ended.recv_timeout(Duration::from_secs(10)).ok()
    }

    #[test]
    fn a_change_of_another_process_is_announced_and_readable() {
        let data = Dir::new();
        let (state, subscriptions) = looking_state(data.path(), Duration::from_millis(100));
        state.run_start();
        let session = state.session().unwrap();
        let changes = subscriptions.recv().unwrap();
        let (mut other, author) = other_process(&session);
        assert!(changes.try_recv().is_none());

        other
            .execute(&author, create_project_command("From the CLI", "CLI"))
            .unwrap();
        let event =
            next_event(&changes, Duration::from_secs(20)).expect("the change was announced");
        // Not itemised: the UI refetches everything.
        assert_eq!(event.command_id, None);
        assert_eq!(event.entities, []);
        assert_eq!(project_titles(&session), ["From the CLI"]);

        drop((other, session));
        state.close();
    }

    #[test]
    fn a_burst_of_100_commands_of_another_process_ends_with_equal_documents() {
        let data = Dir::new();
        let (state, _subscriptions) = looking_state(data.path(), Duration::from_millis(20));
        state.run_start();
        let session = state.session().unwrap();
        let (mut other, author) = other_process(&session);
        let before = session.with_core(|core| core.version().unwrap());

        for n in 0..100_u8 {
            let key = format!(
                "P{}{}",
                char::from(b'A' + n / 26),
                char::from(b'A' + n % 26)
            );
            other
                .execute(&author, create_project_command(&format!("P{n}"), &key))
                .unwrap();
        }
        let theirs = other.version().unwrap();
        assert_ne!(theirs, before, "the other process made changes");
        assert!(
            wait_until(Duration::from_secs(20), || {
                session.with_core(|core| core.version().unwrap()) == theirs
            }),
            "the app took in every command of the burst"
        );
        let mut titles = project_titles(&session);
        titles.sort();
        let mut expected: Vec<String> = (0..100).map(|n| format!("P{n}")).collect();
        expected.sort();
        assert_eq!(titles, expected);

        drop((other, session));
        state.close();
    }

    #[test]
    fn a_switch_ends_the_looking_in_the_old_workspace_and_goes_on_in_the_new_one() {
        let data = Dir::new();
        let (state, subscriptions) = looking_state(data.path(), Duration::from_millis(20));
        state.run_start();
        let first = state.session().unwrap();
        let first_dir = first.dir.clone();
        let first_author = first.author();
        let second_id = state.create_workspace("Second").unwrap().id.unwrap();
        drop(first);
        let old = subscriptions.recv().unwrap();

        state.open_workspace(second_id).unwrap();
        let new = subscriptions.recv().unwrap();
        // The old core is dropped, which it is only once the thread that looked at it let go;
        // only the thread of the new workspace is still running.
        assert_eq!(ends_after(old), Some(0));
        state.wait_for_looks(1);
        let left = AuthorContext::new(first_author.person, Client::Cli);
        let mut left_core = Core::open(&first_dir, CoreConfig::new(left)).unwrap();
        left_core
            .execute(&left, create_project_command("Old", "OLD"))
            .unwrap();
        drop(left_core);

        let second = state.session().unwrap();
        assert_eq!(second.workspace_id(), second_id);
        let (mut other, author) = other_process(&second);
        other
            .execute(&author, create_project_command("New", "NEW"))
            .unwrap();
        assert!(next_event(&new, Duration::from_secs(20)).is_some());
        assert_eq!(project_titles(&second), ["New"]);

        drop((other, second));
        state.close();
    }

    #[test]
    fn a_closed_core_ends_the_looking_and_the_retry_starts_it_again() {
        let data = Dir::new();
        let (state, subscriptions) = looking_state(data.path(), Duration::from_millis(20));
        state.run_start();
        let session = state.session().unwrap();
        let _closed_one = subscriptions.recv().unwrap();
        assert_eq!(Arc::weak_count(&session), 1, "one look for the workspace");

        let marker = session.dir.join(WORKSPACE_MARKER);
        let marker_bytes = fs::read(&marker).unwrap();
        fs::write(&marker, b"not json").unwrap();
        session.core().unwrap().fail_next_command_after(1);
        let failed = session.execute(create_project_command("Lost", "LOST"));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        assert!(!session.is_usable());
        assert!(
            wait_until(Duration::from_secs(10), || Arc::weak_count(&session) == 0),
            "the closed core ended the looking"
        );

        fs::write(&marker, marker_bytes).unwrap();
        state.retry();
        let reopened = state.session().unwrap();
        assert!(!Arc::ptr_eq(&session, &reopened));
        assert_eq!(
            Arc::weak_count(&reopened),
            1,
            "the retry started the looking"
        );
        let changes = subscriptions.recv().unwrap();
        let (mut other, author) = other_process(&reopened);
        other
            .execute(&author, create_project_command("After the retry", "AFTER"))
            .unwrap();
        assert!(next_event(&changes, Duration::from_secs(20)).is_some());
        assert_eq!(project_titles(&reopened), ["After the retry"]);

        drop((other, session, reopened));
        state.close();
    }

    #[test]
    fn a_look_does_not_wait_for_a_core_that_a_call_holds_and_a_panicked_one_is_closed() {
        let data = Dir::new();
        let (session, _events) = open_or_create(data.path()).unwrap();
        // The core is held, as by a command: the look is skipped and the core stays as it was.
        let held = session.with_core(|_| matches!(session.look(), Look::Busy));
        assert!(held);
        assert!(matches!(session.look(), Look::Taken { .. }));
        assert!(session.is_usable());

        // A call that panicked with the core held left it poisoned: that is not "busy".
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            session.with_core(|_| panic!("a command"))
        }));
        assert!(panicked.is_err());
        assert!(matches!(session.look(), Look::Closed));
    }

    /// The offset of every record in the bytes of a log segment: a 56 byte header, then records
    /// that each start with a little-endian length and 8 bytes of header.
    fn record_offsets(bytes: &[u8]) -> Vec<usize> {
        let mut offsets = Vec::new();
        let mut at = 56;
        while at < bytes.len() {
            offsets.push(at);
            let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            at += 8 + len;
        }
        offsets
    }

    #[test]
    fn a_damaged_log_of_another_process_is_reported_once_and_leaves_the_workspace_usable() {
        let data = Dir::new();
        // No thread looks: every look is made by hand, so that what each finds is known.
        let (session, _events) = open_or_create(data.path()).unwrap();
        let (mut other, author) = other_process(&session);
        for (name, key) in [("One", "ONE"), ("Two", "TWO"), ("Three", "THREE")] {
            other
                .execute(&author, create_project_command(name, key))
                .unwrap();
        }
        let peer = other.peer_id().unwrap();
        drop(other);
        // The second record is damaged while another follows it.
        let log = session
            .dir
            .join("doc")
            .join("updates")
            .join(peer.to_string())
            .join("0.seg");
        let mut bytes = fs::read(&log).unwrap();
        let offsets = record_offsets(&bytes);
        assert_eq!(offsets.len(), 3);
        bytes[offsets[1] + 8 + 3] ^= 0xff;
        fs::write(&log, &bytes).unwrap();

        // What precedes the damage is taken in, and the damage is reported by this look only.
        let Look::Taken { damage } = session.look() else {
            panic!("the look took in what it could");
        };
        assert_eq!(damage.len(), 1, "{damage:?}");
        assert_eq!(project_titles(&session), ["One"]);
        let mut reported = Reported::default();
        let said = reported.news(&Look::Taken {
            damage: damage.clone(),
        });
        assert_eq!(said.len(), 1, "{said:?}");
        // The same damage is not said again, whoever reports it.
        assert_eq!(reported.news(&Look::Taken { damage }), no_lines());
        assert!(matches!(session.look(), Look::Taken { damage } if damage.is_empty()));

        // The workspace is not closed and still takes commands.
        assert!(session.is_usable());
        session
            .execute(create_project_command("Mine", "MINE"))
            .unwrap();
        assert!(matches!(session.look(), Look::Taken { .. }));
    }

    fn no_lines() -> Vec<String> {
        Vec::new()
    }

    fn damage_of(peer: u64, offset: u64, retryable: bool) -> LogDamage {
        LogDamage {
            peer: keel_core::PeerId::new(peer),
            segment: 0,
            offset,
            detail: "the detail".to_owned(),
            retryable,
        }
    }

    #[test]
    fn a_log_that_could_not_be_read_is_worded_as_tried_again_and_said_when_it_happens() {
        let stopped = || Look::Taken {
            damage: vec![damage_of(7, 120, false)],
        };
        let unreadable = || Look::Taken {
            damage: vec![damage_of(8, 0, true)],
        };
        let none = || Look::Taken { damage: Vec::new() };
        let mut reported = Reported::default();

        // A stopped log is damage: read up to the damage only, and said once for good.
        let said = reported.news(&stopped());
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("damaged"), "{said:?}");
        assert!(said[0].contains("read up to the damage only"), "{said:?}");
        assert_eq!(reported.news(&stopped()), no_lines());
        assert_eq!(reported.news(&none()), no_lines());
        assert_eq!(reported.news(&stopped()), no_lines());

        // A log that could not be read is tried again by the next look, and is not called
        // damaged: it is said when it happens, not at every look while it lasts.
        let said = reported.news(&unreadable());
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("could not be read"), "{said:?}");
        assert!(said[0].contains("tried again"), "{said:?}");
        assert!(
            !said[0].contains("damaged") && !said[0].contains("read up to the damage only"),
            "{said:?}"
        );
        assert_eq!(reported.news(&unreadable()), no_lines());
        assert_eq!(reported.news(&Look::Busy), no_lines());
        assert_eq!(reported.news(&unreadable()), no_lines());

        // Once a look reads it, a later error is a new event and is said again.
        assert_eq!(reported.news(&none()), no_lines());
        assert_eq!(reported.news(&unreadable()).len(), 1);
    }

    #[test]
    fn a_failure_is_reported_once_until_a_look_works_again() {
        let failure = || Look::Failed(KeelError::Storage("cannot list the logs".to_owned()));
        let mut reported = Reported::default();
        assert_eq!(reported.news(&failure()).len(), 1);
        assert_eq!(reported.news(&failure()), no_lines());
        // A busy core says nothing and forgets nothing.
        assert_eq!(reported.news(&Look::Busy), no_lines());
        assert_eq!(reported.news(&failure()), no_lines());
        assert_eq!(
            reported.news(&Look::Taken { damage: Vec::new() }),
            no_lines()
        );
        assert_eq!(reported.news(&failure()).len(), 1);
        let other = Look::Failed(KeelError::Storage("another cause".to_owned()));
        assert_eq!(reported.news(&other).len(), 1);
    }

    #[test]
    fn a_session_runs_commands_as_the_app_author() {
        let data = Dir::new();
        let (session, events) = open_or_create(data.path()).unwrap();
        let outcome = session
            .execute(Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            })
            .unwrap();
        assert_eq!(outcome.created.len(), 1);
        let event = events.try_recv().expect("the command sent a change event");
        assert_eq!(event.entities, outcome.changed);
        let QueryResult::Items(items) = session.query(&Query::Items(ItemQuery::default())).unwrap()
        else {
            panic!("items");
        };
        assert!(
            items
                .rows
                .iter()
                .all(|row| row.node.kind == NodeKind::Project)
        );
    }
}

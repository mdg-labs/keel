//! Opening the workspace and the state the commands share.
//!
//! The data directory is `keel_core::default_data_dir_with` for the process environment: the
//! `KEEL_DATA_DIR` override when it is set and not empty, `%APPDATA%\Keel` otherwise (ADR-0014).
//! The app opens the first workspace under `<data dir>/workspaces/` and creates one only when
//! there is none. Looking and creating happen one at a time, under an exclusive lock on
//! `workspaces.lock` in the data directory, so that two starts at once (two processes, or two
//! threads) end up on one workspace and not on two.
//!
//! Opening can take seconds (a migration, an index rebuild), so it runs off the main thread and
//! the commands wait for it. What it ends in, a workspace or an error, is kept in [`AppState`] and
//! answers every command until a retry runs it again; a failed start never takes the window down.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use keel_core::{
    AuthorContext, Client, Command, Core, CoreConfig, EntityId, Executed, IdSource, IdSourceExt,
    KeelError, NewPerson, Person, PersonId, PersonKind, Query, QueryResult, SYSTEM_PERSON,
    Subscription, SystemIdSource, WorkspaceId, default_data_dir_with,
};
use uuid::Uuid;

use crate::commands::{CommandError, WorkspaceInfo};

/// The folder of the data directory that holds one folder per workspace.
const WORKSPACES_DIR: &str = "workspaces";
/// The lock file, directly in the data directory, that serialises finding and creating.
const LOCK_FILE: &str = "workspaces.lock";
/// How long a start waits for the lock, which another start holds only while it looks for a
/// workspace and creates one.
const LOCK_WAIT: Duration = Duration::from_secs(30);
/// The pause between two attempts to take the lock.
const LOCK_POLL: Duration = Duration::from_millis(25);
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
}

impl Session {
    /// Wraps an open workspace. The returned subscription receives the core's change events.
    fn new(mut core: Core, author: AuthorContext) -> (Self, Subscription) {
        let subscription = core.subscribe();
        let session = Self {
            core: Mutex::new(core),
            author,
        };
        (session, subscription)
    }

    fn core(&self) -> Result<MutexGuard<'_, Core>, KeelError> {
        // A command that panicked while holding the core may have left it half-way: refuse
        // rather than carry on with it.
        self.core.lock().map_err(|_: PoisonError<_>| {
            KeelError::Storage("an earlier command failed unexpectedly; restart Keel".to_owned())
        })
    }

    /// Whether the core can still answer: false once a failed write the core could not recover
    /// from has closed it, or a command panicked while holding it.
    fn is_usable(&self) -> bool {
        self.core().is_ok_and(|core| core.peer_id().is_ok())
    }

    /// The error `error` of a call as the UI is told it: `workspace_closed` when the core can no
    /// longer answer, so that the UI offers to open the workspace again, the error's own kind
    /// otherwise.
    pub fn classify(&self, error: KeelError) -> CommandError {
        if self.is_usable() {
            error.into()
        } else {
            CommandError::WorkspaceClosed {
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

    /// Runs `command` as the app's author.
    pub fn execute(&self, command: Command) -> Result<Executed, KeelError> {
        self.core()?.execute(&self.author, command)
    }

    /// Answers `query`.
    pub fn query(&self, query: &Query) -> Result<QueryResult, KeelError> {
        self.core()?.query(query)
    }

    /// The workspace, the person the app acts as and whether commands are refused.
    pub fn info(&self) -> Result<WorkspaceInfo, CommandError> {
        let core = self.core()?;
        let QueryResult::Workspace(Some(workspace)) = core.query(&Query::Workspace)? else {
            return Err(KeelError::NotFound {
                entity: "workspace",
                id: String::new(),
            }
            .into());
        };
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
        })
    }
}

/// The error for a query that answered with another kind of result than it asks for.
pub fn unexpected(query: &str) -> CommandError {
    CommandError::Other {
        message: format!("the core answered {query} with another kind of result"),
    }
}

/// What opens the workspace: run at start and again by every retry.
pub type Starter = Arc<dyn Fn() -> Result<Session, CommandError> + Send + Sync>;

enum Phase {
    Starting,
    Ready(Arc<Session>),
    Failed(CommandError),
}

struct Shared {
    phase: Mutex<Phase>,
    changed: Condvar,
    starter: Starter,
}

/// Where starting stands: under way, done with a workspace, or failed with the error that
/// stopped it. Cheap to clone; every clone is the same state.
#[derive(Clone)]
pub struct AppState(Arc<Shared>);

impl AppState {
    /// A state that is starting; call [`run_start`](Self::run_start) to run `starter`.
    pub fn new(starter: Starter) -> Self {
        Self(Arc::new(Shared {
            phase: Mutex::new(Phase::Starting),
            changed: Condvar::new(),
            starter,
        }))
    }

    fn phase(&self) -> MutexGuard<'_, Phase> {
        self.0.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs the starter, which may take seconds, and records how it ended, a panic included, and
    /// wakes the commands that wait. Only for a state that is starting.
    pub fn run_start(&self) {
        let outcome = catch_unwind(AssertUnwindSafe(|| (self.0.starter)())).unwrap_or_else(|_| {
            Err(CommandError::Startup {
                message: "opening the workspace failed unexpectedly".to_owned(),
            })
        });
        *self.phase() = match outcome {
            Ok(session) => Phase::Ready(Arc::new(session)),
            Err(error) => Phase::Failed(error),
        };
        self.0.changed.notify_all();
    }

    /// Runs the start again when it has failed, or when the open workspace is closed: a failed
    /// write the core could not recover from leaves it answering every call with an error, and
    /// only opening the workspace anew helps. The command that failed is not run again. Does
    /// nothing in any other state, so a workspace that works stays open, and of several retries
    /// at once one runs and the others find it under way (and then wait for it in
    /// [`session`](Self::session)).
    pub fn retry(&self) {
        let seen = match &*self.phase() {
            Phase::Failed(_) => None,
            Phase::Ready(session) => Some(session.clone()),
            Phase::Starting => return,
        };
        // Asked without the phase lock held: a command that is running holds the core, and
        // everyone who wants the session would wait behind it.
        if seen.as_ref().is_some_and(|session| session.is_usable()) {
            return;
        }
        let replaced = {
            let mut phase = self.phase();
            let unchanged = match (&*phase, &seen) {
                (Phase::Failed(_), None) => true,
                (Phase::Ready(now), Some(then)) => Arc::ptr_eq(now, then),
                _ => false,
            };
            if !unchanged {
                return;
            }
            std::mem::replace(&mut *phase, Phase::Starting)
        };
        // The closed session lets go of the workspace before it is opened again.
        drop(seen);
        drop(replaced);
        self.run_start();
    }

    /// The open workspace, once starting has finished; the error that stopped it otherwise.
    /// Blocks until then, so it never runs on the main thread.
    pub fn session(&self) -> Result<Arc<Session>, CommandError> {
        let mut phase = self.phase();
        loop {
            match &*phase {
                Phase::Ready(session) => return Ok(session.clone()),
                Phase::Failed(error) => return Err(error.clone()),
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

    /// Lets go of the open workspace, so that its locks and files are released once nothing
    /// else holds it. For tests, which delete the folder afterwards.
    #[cfg(test)]
    pub fn close(&self) {
        *self.phase() = Phase::Failed(CommandError::Startup {
            message: "closed".to_owned(),
        });
    }
}

/// Opens the workspace of the data directory `var` names (see the module docs) and returns it
/// with the subscription to its changes.
pub fn open_default(
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<(Session, Subscription), CommandError> {
    let data_dir = default_data_dir_with(var)?;
    open_or_create(&data_dir)
}

/// Opens the first workspace under `data_dir/workspaces/`, or creates one when there is none.
pub fn open_or_create(data_dir: &Path) -> Result<(Session, Subscription), CommandError> {
    open_or_create_within(data_dir, LOCK_WAIT)
}

/// [`open_or_create`] that waits up to `wait` for the lock of the data directory.
fn open_or_create_within(
    data_dir: &Path,
    wait: Duration,
) -> Result<(Session, Subscription), CommandError> {
    fs::create_dir_all(data_dir).map_err(|err| startup_error("cannot create", data_dir, &err))?;
    let lock = lock_data_dir(&data_dir.join(LOCK_FILE), wait)?;
    let workspaces = data_dir.join(WORKSPACES_DIR);
    let found = scan(&workspaces)?;
    if let Some(dir) = found.workspace {
        // Finding is over: opening is the store's business, which has its own locks.
        drop(lock);
        return open_existing(&dir);
    }
    let created = create_default(&workspaces, found.unfinished);
    drop(lock);
    created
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

/// What `workspaces/` holds that matters to a start.
struct Found {
    /// The first workspace by folder name: a folder that holds a `workspace.json`. The folders
    /// this app creates are named by the workspace's time-ordered ID, so the first of them by
    /// name is the oldest.
    workspace: Option<PathBuf>,
    /// The first folder by name that holds a `workspace.creating` and no `workspace.json`: an
    /// unfinished creation.
    unfinished: Option<PathBuf>,
}

fn has_file(dir: &Path, name: &str) -> Result<bool, CommandError> {
    let path = dir.join(name);
    match fs::metadata(&path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(startup_error("cannot read", &path, &err)),
    }
}

/// Lists the folders directly under `workspaces`. A file, and a folder with neither marker, is
/// neither and is left as it is.
fn scan(workspaces: &Path) -> Result<Found, CommandError> {
    let entries = match fs::read_dir(workspaces) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(Found {
                workspace: None,
                unfinished: None,
            });
        }
        Err(err) => return Err(startup_error("cannot read", workspaces, &err)),
    };
    let mut workspace = Vec::new();
    let mut unfinished = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| startup_error("cannot read", workspaces, &err))?;
        let dir = entry.path();
        let is_dir = entry
            .file_type()
            .map_err(|err| startup_error("cannot read", &dir, &err))?
            .is_dir();
        if !is_dir {
            continue;
        }
        if has_file(&dir, WORKSPACE_MARKER)? {
            workspace.push(dir);
        } else if has_file(&dir, CREATING_MARKER)? {
            unfinished.push(dir);
        }
    }
    Ok(Found {
        workspace: workspace.into_iter().min(),
        unfinished: unfinished.into_iter().min(),
    })
}

/// Opens an existing workspace as the human person the app acts as.
///
/// A core is opened for one person, and opening takes a writer slot for that person, but the
/// people of a workspace are only known once it is open. So the workspace is opened first as the
/// system identity, which owns migrations and merge normalization anyway and runs no command, to
/// read the people, and then again as the person the app acts as.
///
/// The person is the first live human, in the order the core lists people (creation order). A
/// workspace whose humans are all deleted still opens: the app then acts as the deleted human
/// [`most_recently_deleted_human`] picks, so that the person can be restored, and the core does
/// not refuse the commands of a deleted author. A workspace with no human at all, live or
/// deleted, does not open.
fn open_existing(dir: &Path) -> Result<(Session, Subscription), CommandError> {
    let person = {
        let reader = Core::open(
            dir,
            CoreConfig::new(AuthorContext::new(SYSTEM_PERSON, Client::System)),
        )?;
        let live = list_people(&reader, false)?;
        match first_live_human(&live) {
            Some(person) => person,
            None => most_recently_deleted_human(&list_people(&reader, true)?)
                .ok_or_else(|| no_human_error(dir))?,
        }
    };
    let author = AuthorContext::new(person, Client::App);
    let core = Core::open(dir, CoreConfig::new(author))?;
    Ok(Session::new(core, author))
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
    let first_person = NewPerson {
        display_name: DEFAULT_PERSON_NAME.to_owned(),
        email: None,
    };
    let core = Core::create(
        &dir,
        DEFAULT_WORKSPACE_NAME,
        &first_person,
        CoreConfig::new(author).with_ids(ids),
    )?;
    Ok(Session::new(core, author))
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
    /// workspace open has to be dropped first.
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

    use keel_core::{Audit, ChangedEntity, ItemQuery, NodeKind, Timestamp, Tombstone};

    use crate::commands::WorkspaceInfo;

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
        } = session.info().unwrap();
        assert_eq!(workspace.name, DEFAULT_WORKSPACE_NAME);
        assert_eq!(person.display_name, DEFAULT_PERSON_NAME);
        assert_eq!(person.kind, PersonKind::Human);
        assert_eq!(person.id, session.author().person);
        assert_eq!(session.author().client, Client::App);
        assert!(!read_only);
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
        fs::create_dir_all(&unfinished).unwrap();
        fs::write(unfinished.join(CREATING_MARKER), b"{}").unwrap();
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
        assert!(matches!(error, CommandError::Startup { .. }), "{error:?}");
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
        let Err(error) = open_or_create_within(data.path(), Duration::from_millis(300)) else {
            panic!("a start must not go on while the data directory is locked");
        };
        let waited = began.elapsed();
        assert!(matches!(error, CommandError::Startup { .. }), "{error:?}");
        assert!(waited >= Duration::from_millis(300), "{waited:?}");
        assert!(waited < Duration::from_secs(10), "{waited:?}");
        assert!(!data.path().join(WORKSPACES_DIR).exists());

        // Once the lock is let go the same start goes through.
        drop(held);
        assert!(open_or_create_within(data.path(), Duration::from_millis(300)).is_ok());
    }

    /// A state whose starter fails `failures` times and then opens the workspace in `data`,
    /// counting its runs.
    fn counting_state(data: &Path, failures: usize) -> (AppState, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let starter: Starter = {
            let (data, runs) = (data.to_path_buf(), runs.clone());
            Arc::new(move || {
                if runs.fetch_add(1, Ordering::SeqCst) < failures {
                    return Err(CommandError::Startup {
                        message: "not yet".to_owned(),
                    });
                }
                open_or_create(&data).map(|(session, _events)| session)
            })
        };
        (AppState::new(starter), runs)
    }

    #[test]
    fn commands_wait_while_starting_and_a_failed_start_stays_failed_until_retried() {
        let (gate, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let state = AppState::new(Arc::new(move || {
            released.lock().unwrap().recv().unwrap();
            Err(CommandError::Startup {
                message: "held".to_owned(),
            })
        }));
        let starting = std::thread::spawn({
            let state = state.clone();
            move || state.run_start()
        });
        let waiting = std::thread::spawn({
            let state = state.clone();
            move || state.session().map(|_| ())
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waiting.is_finished(), "answered before starting finished");
        gate.send(()).unwrap();
        starting.join().unwrap();
        let held = CommandError::Startup {
            message: "held".to_owned(),
        };
        assert_eq!(waiting.join().unwrap(), Err(held.clone()));
        // Asking again answers the same.
        assert_eq!(state.session().map(|_| ()), Err(held));
    }

    #[test]
    fn a_retry_runs_a_failed_start_again_and_only_a_failed_one() {
        let data = Dir::new();
        let (state, runs) = counting_state(data.path(), 1);
        state.run_start();
        assert!(state.session().is_err());
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        state.retry();
        assert!(state.session().is_ok());
        assert_eq!(runs.load(Ordering::SeqCst), 2);

        // Nothing to retry once the workspace is open.
        state.retry();
        assert!(state.session().is_ok());
        assert_eq!(runs.load(Ordering::SeqCst), 2);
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
        let (state, runs) = counting_state(data.path(), 0);
        state.run_start();
        let session = state.session().unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // A workspace that works stays the same session.
        state.retry();
        assert!(Arc::ptr_eq(&session, &state.session().unwrap()));
        assert_eq!(runs.load(Ordering::SeqCst), 1);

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
        assert_eq!(runs.load(Ordering::SeqCst), 2);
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

    #[test]
    fn retries_at_once_run_the_start_once_and_every_caller_gets_the_workspace() {
        let data = Dir::new();
        let (state, runs) = counting_state(data.path(), 1);
        state.run_start();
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
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        state.close();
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

//! The Tauri commands that list, create, switch, back up and restore workspaces. Like the commands of
//! `commands.rs` they are thin adapters: what counts as a workspace, what a name may be and how a
//! workspace opens are decisions of `keel-core`, and the shell only decides which one is open.
//! The commands are `async` and run their work on the blocking pool, since listing reads every
//! workspace's document and opening can take seconds.

use std::path::PathBuf;

use keel_core::{KeelError, ValidationError, WorkspaceId, WorkspaceSummary};
use serde::Serialize;
use specta::Type;
use tauri::State;

use crate::commands::{CommandError, WorkspaceInfo, blocking, require_workspace};
use crate::state::AppState;

/// Runs `work` with the state on the blocking pool.
pub(crate) async fn run<T: Send + 'static>(
    state: State<'_, AppState>,
    work: impl FnOnce(&AppState) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let state = state.inner().clone();
    blocking(
        move || work(&state),
        |message| CommandError::Other { message },
    )
    .await
}

/// The workspaces of the data directory, with their names and states, without opening any of
/// them. A workspace that cannot be read is listed with its `problem`.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspaces_list(
    state: State<'_, AppState>,
) -> Result<Vec<WorkspaceSummary>, CommandError> {
    run(state, AppState::workspaces).await
}

/// Creates a workspace named `name` in a new folder of the data directory. Its first person is
/// the one the app acts as in the open workspace, copied by name and email. It is "Me", as a
/// first start creates, when there is no such person to read: starting failed and none is open,
/// a failure closed the open one, or the app cannot show it. The open workspace, if any, is left
/// as it is; `workspace_open` opens the new one.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_create(
    state: State<'_, AppState>,
    name: String,
) -> Result<WorkspaceSummary, CommandError> {
    run(state, move |state| state.create_workspace(&name)).await
}

/// Opens the workspace `id` and lets go of the open one, and remembers it as the one to open at
/// the next start. When it cannot be opened the open workspace stays open. Answers like
/// `workspace_info`, about the workspace that is open afterwards.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_open(
    state: State<'_, AppState>,
    id: WorkspaceId,
) -> Result<WorkspaceInfo, CommandError> {
    run(state, move |state| state.open_workspace(id)).await
}

/// The open workspace as `workspaces_list` lists it, once the workspace is open, or the error
/// that kept it from opening.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_current(
    state: State<'_, AppState>,
) -> Result<WorkspaceSummary, CommandError> {
    run(state, |state| state.session()?.summary()).await
}

/// Closes the open workspace before an update replaces the app, once the calls running on it
/// have finished. Every later call fails until `workspace_info` is asked to retry, which opens the
/// same workspace again when the update was not installed.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn update_prepare(state: State<'_, AppState>) -> Result<(), CommandError> {
    run(state, AppState::close_for_update).await
}

/// What `workspace_backup` wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct WorkspaceBackup {
    pub path: String,
    /// The size of the file in bytes, in decimal digits: it can pass what a number holds exactly.
    pub size: String,
    /// A newer Keel wrote the workspace, so a restore of this file opens read-only.
    pub restores_read_only: bool,
    /// How many places of other processes' logs could not be read; what only they hold from there
    /// on is not in the backup.
    pub unread_changes: u32,
    /// How many attachment files do not have the content their name says; they are in the backup
    /// as they are.
    pub mismatched_attachments: u32,
}

/// What `workspace_restore` came to, where it did not fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum WorkspaceRestore {
    Restored {
        workspace: WorkspaceId,
        name: Option<String>,
        /// A newer Keel wrote the workspace, so it opens read-only.
        read_only: bool,
        /// `false` for a backup of the document only: the restored workspace has no attachments.
        attachments_in_backup: bool,
        /// The folders that held the workspace are here now.
        set_aside: Vec<String>,
    },
    /// The workspace is there and was not to be set aside; nothing was written.
    Exists {
        name: Option<String>,
        folders: Vec<String>,
    },
    /// A process has the folder to set aside open; nothing of the backup was written.
    InUse { message: String },
}

fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// Writes the workspace `workspace`, with its history and attachments, to the backup file `path`,
/// replacing a file that is there (`Core::backup`). It works on a read-only workspace. The UI
/// reads `workspace` before the save dialog; when it is no longer the open one, the call is
/// refused (`workspace_changed`) and nothing is written.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_backup(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    path: PathBuf,
) -> Result<WorkspaceBackup, CommandError> {
    run(state, move |state| {
        let session = state.session()?;
        require_workspace(&session, workspace)?;
        let (report, restores_read_only) = session
            .backup(&path)
            .map_err(|error| session.classify(error))?;
        Ok(WorkspaceBackup {
            path: report.path.display().to_string(),
            size: report.size.to_string(),
            restores_read_only,
            unread_changes: count(report.left_out.len()),
            mismatched_attachments: count(report.mismatched_attachments.len()),
        })
    })
    .await
}

/// Makes a workspace of the data directory from the backup file `path` (`keel_core::restore`),
/// without opening it. A workspace that is there already is answered as `exists`, unless
/// `set_aside_existing` is set: its folder is then moved to `replaced/`, for which the app closes
/// its open workspace and opens it again, the restored one when that is the one it was.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_restore(
    state: State<'_, AppState>,
    path: PathBuf,
    set_aside_existing: bool,
) -> Result<WorkspaceRestore, CommandError> {
    run(state, move |state| {
        match state.restore(&path, set_aside_existing)? {
            Ok(report) => Ok(WorkspaceRestore::Restored {
                workspace: report.workspace_id,
                name: report.name,
                read_only: report.read_only,
                attachments_in_backup: report.attachments_in_backup,
                set_aside: report
                    .set_aside
                    .iter()
                    .map(|folder| folder.display().to_string())
                    .collect(),
            }),
            Err(KeelError::Validation(ValidationError::WorkspaceExists {
                name, folders, ..
            })) => Ok(WorkspaceRestore::Exists { name, folders }),
            Err(error @ KeelError::Validation(ValidationError::WorkspaceInUse { .. })) => {
                Ok(WorkspaceRestore::InUse {
                    message: error.to_string(),
                })
            }
            Err(error) => Err(error.into()),
        }
    })
    .await
}

/// The folder of the backups Keel writes on its own before a migration (ADR-0014, point 11), when
/// there is one: where the dialog that picks a backup to restore starts, since the data directory
/// is in a hidden folder.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn backups_folder(state: State<'_, AppState>) -> Result<Option<String>, CommandError> {
    run(state, |state| {
        let folder = state.data_dir()?.join("backups");
        Ok(folder.is_dir().then(|| folder.display().to_string()))
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use keel_core::{
        AuthorContext, BackupOptions, Client, Command, Core, CoreConfig, PersonKind, Query,
        QueryResult,
    };
    use tauri::test::{MockRuntime, mock_app};
    use tauri::{Manager, State};

    use super::*;
    use crate::state::{Host, testdir::Dir};
    use std::sync::Arc;

    /// A mock app whose workspace is open in the data directory `data`. Dropping it lets go of
    /// the workspace, so the folder can be removed.
    struct App(tauri::App<MockRuntime>);

    impl App {
        fn on(data: &Path) -> Self {
            let app = mock_app();
            let state = AppState::new(Host {
                data_dir: Ok(data.to_path_buf()),
                attach: Box::new(drop),
                look_every: None,
            });
            state.run_start();
            app.manage(state);
            Self(app)
        }

        fn state(&self) -> State<'_, AppState> {
            self.0.state()
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.0.state::<AppState>().close();
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tauri::async_runtime::block_on(future)
    }

    fn list(app: &App) -> Vec<WorkspaceSummary> {
        block_on(workspaces_list(app.state())).unwrap()
    }

    fn current(app: &App) -> WorkspaceSummary {
        block_on(workspace_current(app.state())).unwrap()
    }

    fn create(app: &App, name: &str) -> Result<WorkspaceSummary, CommandError> {
        block_on(workspace_create(app.state(), name.to_owned()))
    }

    fn open(app: &App, id: WorkspaceId) -> Result<WorkspaceInfo, CommandError> {
        block_on(workspace_open(app.state(), id))
    }

    fn id_of(summary: &WorkspaceSummary) -> WorkspaceId {
        summary.id.expect("the workspace has an ID")
    }

    fn names(listed: &[WorkspaceSummary]) -> Vec<Option<&str>> {
        listed.iter().map(|one| one.name.as_deref()).collect()
    }

    fn project_names(app: &App) -> Vec<String> {
        let session = app.state().session().unwrap();
        let QueryResult::Projects(projects) = session
            .query(&Query::ListProjects {
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("projects");
        };
        projects.into_iter().map(|project| project.title).collect()
    }

    fn create_project(app: &App, name: &str, key: &str) {
        app.state()
            .session()
            .unwrap()
            .execute(Command::CreateProject {
                name: name.to_owned(),
                key_prefix: key.to_owned(),
                workflow: None,
            })
            .unwrap();
    }

    #[test]
    fn the_list_has_the_workspaces_of_the_data_folder_and_the_current_one_is_among_them() {
        let data = Dir::new();
        let app = App::on(data.path());
        let first = current(&app);
        assert_eq!(first.name.as_deref(), Some("My workspace"));
        assert!(first.problem.is_none() && !first.read_only);
        assert_eq!(list(&app), std::slice::from_ref(&first));

        let second = create(&app, "Second").unwrap();
        // A folder that claims to be a workspace and is not one is listed with its problem and
        // no ID; a file is not listed.
        let broken = data.path().join("workspaces").join("broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("workspace.json"), b"{}").unwrap();
        fs::write(data.path().join("workspaces").join("note.txt"), b"x").unwrap();

        let listed = list(&app);
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert!(listed.contains(&first) && listed.contains(&second));
        let problem = listed.iter().find(|one| one.id.is_none()).unwrap();
        assert_eq!(problem.dir, broken);
        assert!(problem.problem.is_some() && problem.name.is_none());
        // Named workspaces come first, by name.
        assert_eq!(names(&listed), [Some("My workspace"), Some("Second"), None]);
        // Listing opened nothing: the current workspace is still the first one.
        assert_eq!(current(&app), first);
    }

    #[test]
    fn a_created_workspace_has_the_app_person_of_the_open_one_and_is_not_opened() {
        let data = Dir::new();
        let app = App::on(data.path());
        let session = app.state().session().unwrap();
        let me = session.info().unwrap().person;
        session
            .execute(Command::UpdatePerson {
                id: me.id,
                display_name: "Ada".to_owned(),
                email: Some("ada@example.com".to_owned()),
            })
            .unwrap();
        drop(session);
        let before = current(&app);

        let created = create(&app, "Second").unwrap();
        assert_eq!(created.name.as_deref(), Some("Second"));
        assert_ne!(created.id, before.id);
        assert_eq!(
            created.dir,
            data.path()
                .join("workspaces")
                .join(id_of(&created).to_string())
        );
        // The open workspace stays open, and its folder is not given to the new one.
        assert_eq!(current(&app), before);
        assert_eq!(list(&app).len(), 2);

        let info = open(&app, id_of(&created)).unwrap();
        assert_eq!(info.workspace.name, "Second");
        assert_eq!(info.person.kind, PersonKind::Human);
        assert_eq!(info.person.display_name, "Ada");
        assert_eq!(info.person.email.as_deref(), Some("ada@example.com"));
    }

    #[test]
    fn a_name_the_core_refuses_creates_nothing() {
        let data = Dir::new();
        let app = App::on(data.path());
        let Err(error) = create(&app, "   ") else {
            panic!("a blank name must be refused");
        };
        assert!(
            matches!(error, CommandError::Validation { .. }),
            "{error:?}"
        );
        assert_eq!(list(&app).len(), 1);
    }

    #[test]
    fn opening_another_workspace_switches_to_it_and_the_open_one_is_not_touched() {
        let data = Dir::new();
        let app = App::on(data.path());
        create_project(&app, "Alpha", "ALPHA");
        let first = current(&app);
        let second = create(&app, "Second").unwrap();

        let info = open(&app, id_of(&second)).unwrap();
        assert_eq!(info.workspace.id, id_of(&second));
        assert_eq!(current(&app), second);
        assert_eq!(project_names(&app), Vec::<String>::new());
        create_project(&app, "Beta", "BETA");

        // Back again: each workspace has what was written in it.
        let info = open(&app, id_of(&first)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        assert_eq!(project_names(&app), ["Alpha"]);

        // Asking for the open workspace is not a switch.
        let session = app.state().session().unwrap();
        open(&app, id_of(&first)).unwrap();
        assert!(Arc::ptr_eq(&session, &app.state().session().unwrap()));
    }

    #[test]
    fn a_failed_open_keeps_the_open_workspace_usable() {
        let data = Dir::new();
        let app = App::on(data.path());
        create_project(&app, "Alpha", "ALPHA");
        let first = current(&app);
        let broken = create(&app, "Broken").unwrap();
        // The document of the workspace is gone: it is listed with its ID and a problem.
        fs::remove_dir_all(broken.dir.join("doc")).unwrap();
        let listed = list(&app);
        let listed = listed.iter().find(|one| one.id == broken.id).unwrap();
        assert!(listed.problem.is_some(), "{listed:?}");

        let Err(error) = open(&app, id_of(&broken)) else {
            panic!("a workspace with a problem must not open");
        };
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
        let unknown = WorkspaceId::from_uuid(uuid::Uuid::from_u128(
            0x018f_0000_0000_7000_8000_0000_0000_0001,
        ))
        .unwrap();
        let Err(error) = open(&app, unknown) else {
            panic!("a workspace that is not there must not open");
        };
        assert!(matches!(error, CommandError::NotFound { .. }), "{error:?}");

        // The workspace that was open still answers and still takes writes, and is the one that
        // the next start opens.
        assert_eq!(current(&app), first);
        assert_eq!(project_names(&app), ["Alpha"]);
        create_project(&app, "Beta", "BETA");
        assert_eq!(project_names(&app), ["Alpha", "Beta"]);
    }

    #[test]
    fn switching_away_lets_go_of_the_workspace_so_that_another_core_can_open_it() {
        let data = Dir::new();
        let app = App::on(data.path());
        let first = current(&app);
        let person = first_person(&first.dir);
        // The workspace lock is shared by everyone who has the workspace open and exclusive for
        // a compaction, so taking it exclusively shows that nobody holds the workspace open.
        let unheld = || {
            let lock = fs::File::open(first.dir.join("workspace.lock")).unwrap();
            lock.try_lock().is_ok()
        };
        assert!(!unheld(), "the app has the workspace open");

        let second = create(&app, "Second").unwrap();
        open(&app, id_of(&second)).unwrap();

        assert!(
            unheld(),
            "the app let go of the workspace it switched away from"
        );
        let core = Core::open(
            &first.dir,
            CoreConfig::new(AuthorContext::new(person, Client::App)),
        )
        .unwrap();
        assert!(core.query(&Query::Workspace).is_ok());
    }

    /// The first human person of the workspace in `dir`, read as the system identity.
    fn first_person(dir: &Path) -> keel_core::PersonId {
        let reader = Core::open(
            dir,
            CoreConfig::new(AuthorContext::new(keel_core::SYSTEM_PERSON, Client::System)),
        )
        .unwrap();
        let QueryResult::People(people) = reader
            .query(&Query::ListPeople {
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("people");
        };
        people
            .into_iter()
            .find(|person| person.kind == PersonKind::Human)
            .unwrap()
            .id
    }

    #[test]
    fn the_workspace_that_was_open_last_is_opened_at_the_next_start() {
        let data = Dir::new();
        let (first, second) = {
            let app = App::on(data.path());
            let first = current(&app);
            let second = create(&app, "Second").unwrap();
            open(&app, id_of(&second)).unwrap();
            (first, second)
        };
        {
            let app = App::on(data.path());
            assert_eq!(current(&app), second);
            open(&app, id_of(&first)).unwrap();
        }
        // The first workspace sorts first by folder name, so only the memory can open it.
        let app = App::on(data.path());
        assert_eq!(current(&app), first);
    }

    #[test]
    fn a_remembered_workspace_that_is_gone_or_unreadable_falls_back_to_the_default() {
        let data = Dir::new();
        let first = {
            let app = App::on(data.path());
            let second = create(&app, "Second").unwrap();
            open(&app, id_of(&second)).unwrap();
            // The first workspace by folder name is the older one.
            list(&app)
                .into_iter()
                .min_by_key(|one| one.dir.clone())
                .unwrap()
        };
        let file = data.path().join("last-workspace.json");
        assert!(file.is_file());
        for content in [
            "not json",
            "",
            "{\"workspace\":\"00000000-0000-7000-8000-000000000000\"}",
        ] {
            fs::write(&file, content).unwrap();
            let app = App::on(data.path());
            assert_eq!(current(&app), first, "{content:?}");
        }
        fs::remove_file(&file).unwrap();
        let app = App::on(data.path());
        assert_eq!(current(&app), first);
    }

    #[test]
    fn preparing_an_update_closes_the_workspace_and_a_retry_opens_the_same_one_again() {
        let data = Dir::new();
        let app = App::on(data.path());
        let second = create(&app, "Second").unwrap();
        open(&app, id_of(&second)).unwrap();
        create_project(&app, "Alpha", "ALPHA");
        let session = Arc::downgrade(&app.state().session().unwrap());

        block_on(update_prepare(app.state())).unwrap();
        assert!(session.upgrade().is_none(), "the workspace was let go of");
        let Err(error) = block_on(workspace_current(app.state())) else {
            panic!("no workspace is open");
        };
        assert!(matches!(error, CommandError::Startup { .. }), "{error:?}");

        let info = block_on(crate::commands::workspace_info(app.state(), true)).unwrap();
        assert_eq!(info.workspace.id, id_of(&second));
        assert_eq!(project_names(&app), ["Alpha"]);
    }

    #[test]
    fn the_shell_commands_answer_with_the_error_of_a_start_that_failed() {
        let data = Dir::new();
        fs::write(data.path().join("workspaces"), b"x").unwrap();
        let app = App::on(data.path());
        let Err(error) = block_on(workspace_current(app.state())) else {
            panic!("no workspace is open");
        };
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
        assert!(block_on(workspaces_list(app.state())).is_err());
        assert!(create(&app, "Second").is_err());
    }

    /// A data folder whose first workspace by folder name is damaged and which has nothing
    /// remembered, so that starting fails; the other workspace in it is `Second`.
    fn data_with_a_damaged_first_workspace() -> (Dir, WorkspaceSummary) {
        let data = Dir::new();
        let second = {
            let app = App::on(data.path());
            create(&app, "Second").unwrap()
        };
        fs::remove_file(data.path().join("last-workspace.json")).unwrap();
        let broken = data.path().join("workspaces").join("00-broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("workspace.json"), b"{}").unwrap();
        (data, second)
    }

    #[test]
    fn with_the_first_workspace_damaged_the_others_are_listed_and_one_of_them_opens() {
        let (data, second) = data_with_a_damaged_first_workspace();
        let app = App::on(data.path());
        assert!(block_on(workspace_current(app.state())).is_err());

        // The list answers without an open workspace, and has the damaged one with its problem.
        let listed = list(&app);
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert!(listed.contains(&second));
        assert!(
            listed
                .iter()
                .any(|one| one.id.is_none() && one.problem.is_some())
        );

        let info = open(&app, id_of(&second)).unwrap();
        assert_eq!(info.workspace.id, id_of(&second));
        assert_eq!(current(&app), second);
    }

    #[test]
    fn a_workspace_created_after_a_failed_start_has_the_first_person_a_first_start_makes() {
        let (data, _second) = data_with_a_damaged_first_workspace();
        let app = App::on(data.path());
        assert!(block_on(workspace_current(app.state())).is_err());

        let created = create(&app, "Third").unwrap();
        assert_eq!(created.name.as_deref(), Some("Third"));
        let info = open(&app, id_of(&created)).unwrap();
        assert_eq!(info.workspace.name, "Third");
        assert_eq!(info.person.kind, PersonKind::Human);
        assert_eq!(info.person.display_name, "Me");
        assert_eq!(info.person.email, None);
    }

    /// A snapshot of another workspace above the newest of the folder `dir`.
    fn put_a_foreign_snapshot_into(dir: &Path) {
        let other = Dir::new();
        let app = App::on(other.path());
        let foreign = current(&app).dir.join("doc").join("snapshot-1.bin");
        fs::copy(foreign, dir.join("doc").join("snapshot-9.bin")).unwrap();
    }

    #[test]
    fn a_workspace_behind_a_passed_over_snapshot_is_listed_opened_and_backed_up_as_that() {
        let data = Dir::new();
        let files = Dir::new();
        let app = App::on(data.path());
        let first = current(&app);
        let second = create(&app, "Second").unwrap();
        put_a_foreign_snapshot_into(&second.dir);

        let listed = list(&app);

        let marked = listed.iter().find(|one| one.id == second.id).unwrap();
        assert!(marked.read_only);
        assert_eq!(marked.problem, None);
        let notice = marked.damaged_snapshot.clone().expect("a notice");
        assert!(notice.contains("doc/snapshot-9.bin belongs to another workspace"));
        let healthy = listed.iter().find(|one| one.id == first.id).unwrap();
        assert_eq!(healthy.damaged_snapshot, None);

        let info = open(&app, id_of(&second)).unwrap();
        assert!(info.read_only);
        assert_eq!(info.damaged_snapshot.as_ref(), Some(&notice));
        assert_eq!(current(&app).damaged_snapshot, Some(notice));
        // What a restore of this backup makes is not read-only because of a newer Keel.
        let backup = back_up(&app, &files.path().join("second.keelbackup")).unwrap();
        assert!(!backup.restores_read_only);
    }

    fn back_up(app: &App, file: &Path) -> Result<WorkspaceBackup, CommandError> {
        let workspace = app.state().session().unwrap().workspace_id();
        block_on(workspace_backup(app.state(), workspace, file.to_path_buf()))
    }

    fn restore(app: &App, file: &Path, set_aside: bool) -> Result<WorkspaceRestore, CommandError> {
        block_on(workspace_restore(
            app.state(),
            file.to_path_buf(),
            set_aside,
        ))
    }

    /// An app on `data` whose workspace has the project Alpha, backed up to a file of `files`,
    /// with the project Beta created after the backup.
    fn backed_up(data: &Path, files: &Path) -> (App, WorkspaceSummary, PathBuf) {
        let app = App::on(data);
        create_project(&app, "Alpha", "ALPHA");
        let file = files.join("home.keelbackup");
        back_up(&app, &file).unwrap();
        create_project(&app, "Beta", "BETA");
        let open = current(&app);
        (app, open, file)
    }

    #[test]
    fn a_backup_is_the_open_workspace_and_replaces_the_file_that_is_there() {
        let data = Dir::new();
        let files = Dir::new();
        let app = App::on(data.path());
        let file = files.path().join("home.keelbackup");
        fs::write(&file, b"the file the save dialog asked about").unwrap();

        let report = back_up(&app, &file).unwrap();

        assert_eq!(report.path, file.display().to_string());
        assert_eq!(report.size, fs::metadata(&file).unwrap().len().to_string());
        assert!(fs::read(&file).unwrap().starts_with(b"PK"));
        assert!(!report.restores_read_only);
        assert_eq!(report.unread_changes, 0);
        assert_eq!(report.mismatched_attachments, 0);
    }

    #[test]
    fn a_backup_for_a_workspace_that_was_left_is_refused_and_writes_no_file() {
        let data = Dir::new();
        let files = Dir::new();
        let app = App::on(data.path());
        let left = id_of(&current(&app));
        let second = create(&app, "Second").unwrap();
        open(&app, id_of(&second)).unwrap();

        let refused = block_on(workspace_backup(
            app.state(),
            left,
            files.path().join("home.keelbackup"),
        ));

        assert_eq!(
            refused,
            Err(CommandError::WorkspaceChanged {
                message: format!("the workspace {left} is no longer the open one"),
            })
        );
        assert_eq!(fs::read_dir(files.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_backup_counts_the_attachments_whose_content_does_not_match_their_name() {
        let data = Dir::new();
        let files = Dir::new();
        let app = App::on(data.path());
        let folder = current(&app)
            .dir
            .join("attachments")
            .join("sha256")
            .join("ab");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("c".repeat(62)), b"not what the name says").unwrap();

        let report = back_up(&app, &files.path().join("home.keelbackup")).unwrap();

        assert_eq!(report.mismatched_attachments, 1);
    }

    #[test]
    fn a_backup_into_the_workspace_folder_is_refused_with_the_reason() {
        let data = Dir::new();
        let app = App::on(data.path());
        let file = current(&app).dir.join("home.keelbackup");

        let Err(error) = back_up(&app, &file) else {
            panic!("a backup inside the workspace must be refused");
        };

        assert!(
            matches!(error, CommandError::Validation { .. }),
            "{error:?}"
        );
        assert!(!file.exists());
    }

    #[test]
    fn a_workspace_a_newer_keel_wrote_backs_up_and_restores_read_only() {
        let data = Dir::new();
        let other = Dir::new();
        let files = Dir::new();
        let (dir, person) = {
            let app = App::on(data.path());
            let dir = current(&app).dir;
            let person = first_person(&dir);
            (dir, person)
        };
        keel_core::test_support::make_newer_than_this_build(
            &dir,
            AuthorContext::new(person, Client::App),
        )
        .unwrap();
        let file = files.path().join("newer.keelbackup");
        {
            let app = App::on(data.path());
            assert!(current(&app).read_only);
            assert!(back_up(&app, &file).unwrap().restores_read_only);
        }

        let app = App::on(other.path());
        let WorkspaceRestore::Restored {
            workspace,
            read_only,
            ..
        } = restore(&app, &file, false).unwrap()
        else {
            panic!("restored");
        };
        assert!(read_only);
        assert!(open(&app, workspace).unwrap().read_only);
    }

    #[test]
    fn a_backup_restores_into_another_data_folder_without_being_opened() {
        let data = Dir::new();
        let other = Dir::new();
        let files = Dir::new();
        let (source, original, file) = backed_up(data.path(), files.path());
        drop(source);
        let app = App::on(other.path());
        let own = current(&app);

        let restored = restore(&app, &file, false).unwrap();

        assert_eq!(
            restored,
            WorkspaceRestore::Restored {
                workspace: id_of(&original),
                name: original.name.clone(),
                read_only: false,
                attachments_in_backup: true,
                set_aside: Vec::new(),
            }
        );
        assert_eq!(current(&app), own);
        open(&app, id_of(&original)).unwrap();
        assert_eq!(project_names(&app), ["Alpha"]);
    }

    #[test]
    fn a_workspace_that_is_there_is_answered_as_that_and_nothing_is_touched() {
        let data = Dir::new();
        let files = Dir::new();
        let (app, original, file) = backed_up(data.path(), files.path());
        let session = app.state().session().unwrap();

        let answer = restore(&app, &file, false).unwrap();

        assert_eq!(
            answer,
            WorkspaceRestore::Exists {
                name: original.name.clone(),
                folders: vec![original.dir.display().to_string()],
            }
        );
        assert!(Arc::ptr_eq(&session, &app.state().session().unwrap()));
        assert_eq!(project_names(&app), ["Alpha", "Beta"]);
        assert!(!data.path().join("replaced").exists());
    }

    #[test]
    fn setting_the_open_workspace_aside_opens_the_restored_one_in_its_place() {
        let data = Dir::new();
        let files = Dir::new();
        let (app, original, file) = backed_up(data.path(), files.path());

        let WorkspaceRestore::Restored {
            workspace,
            set_aside,
            ..
        } = restore(&app, &file, true).unwrap()
        else {
            panic!("restored");
        };

        assert_eq!(workspace, id_of(&original));
        let [folder] = &set_aside[..] else {
            panic!("one folder was set aside: {set_aside:?}");
        };
        let folder = Path::new(folder);
        assert!(folder.starts_with(data.path().join("replaced")));
        assert!(folder.join("workspace.json").is_file());
        let now = current(&app);
        assert_eq!(now.id, original.id);
        assert_ne!(now.dir, original.dir);
        assert_eq!(project_names(&app), ["Alpha"]);
        create_project(&app, "Gamma", "GAMMA");
        assert_eq!(project_names(&app), ["Alpha", "Gamma"]);
    }

    #[test]
    fn a_workspace_another_program_holds_is_in_use_and_the_app_opens_it_again() {
        let data = Dir::new();
        let files = Dir::new();
        let (app, original, file) = backed_up(data.path(), files.path());
        let person = first_person(&original.dir);
        let other = Core::open(
            &original.dir,
            CoreConfig::new(AuthorContext::new(person, Client::Mcp)),
        )
        .unwrap();

        let answer = restore(&app, &file, true).unwrap();

        let WorkspaceRestore::InUse { message } = answer else {
            panic!("in use: {answer:?}");
        };
        assert!(
            message.contains(&original.dir.display().to_string()),
            "{message}"
        );
        assert_eq!(current(&app), original);
        assert_eq!(project_names(&app), ["Alpha", "Beta"]);
        assert!(!data.path().join("replaced").exists());
        drop(other);
    }

    #[test]
    fn a_file_that_is_no_backup_is_refused_and_the_open_workspace_is_there_after() {
        let data = Dir::new();
        let files = Dir::new();
        let app = App::on(data.path());
        create_project(&app, "Alpha", "ALPHA");
        let open_before = current(&app);
        let file = files.path().join("note.keelbackup");
        fs::write(&file, b"not a zip archive").unwrap();

        for set_aside in [false, true] {
            let Err(error) = restore(&app, &file, set_aside) else {
                panic!("a file that is no backup must be refused");
            };
            assert!(
                matches!(&error, CommandError::Validation { message } if message.contains("not a backup")),
                "{error:?}"
            );
            assert_eq!(current(&app), open_before);
            assert_eq!(project_names(&app), ["Alpha"]);
        }
    }

    #[test]
    fn a_backup_of_the_document_only_says_that_it_held_no_attachments() {
        let data = Dir::new();
        let other = Dir::new();
        let files = Dir::new();
        let file = files.path().join("document.keelbackup");
        {
            let app = App::on(data.path());
            app.state().session().unwrap().with_core(|core| {
                core.backup(
                    &file,
                    BackupOptions {
                        replace: false,
                        document_only: true,
                    },
                )
                .unwrap();
            });
        }
        let app = App::on(other.path());

        let answer = restore(&app, &file, false).unwrap();

        assert!(
            matches!(
                answer,
                WorkspaceRestore::Restored {
                    attachments_in_backup: false,
                    ..
                }
            ),
            "{answer:?}"
        );
    }

    #[test]
    fn a_damaged_workspace_that_kept_the_app_from_starting_is_restored_over() {
        let data = Dir::new();
        let files = Dir::new();
        let (app, original, file) = backed_up(data.path(), files.path());
        drop(app);
        fs::remove_dir_all(original.dir.join("doc")).unwrap();
        let app = App::on(data.path());
        assert!(block_on(workspace_current(app.state())).is_err());

        let WorkspaceRestore::Restored { workspace, .. } = restore(&app, &file, true).unwrap()
        else {
            panic!("restored");
        };

        open(&app, workspace).unwrap();
        assert_eq!(project_names(&app), ["Alpha"]);
    }

    #[test]
    fn the_backups_folder_is_given_once_keel_has_written_one() {
        let data = Dir::new();
        let app = App::on(data.path());
        assert_eq!(block_on(backups_folder(app.state())).unwrap(), None);

        fs::create_dir(data.path().join("backups")).unwrap();

        assert_eq!(
            block_on(backups_folder(app.state())).unwrap(),
            Some(data.path().join("backups").display().to_string())
        );
    }
}

//! The Tauri commands that list, create and switch workspaces. Like the commands of
//! `commands.rs` they are thin adapters: what counts as a workspace, what a name may be and how a
//! workspace opens are decisions of `keel-core`, and the shell only decides which one is open.
//! The commands are `async` and run their work on the blocking pool, since listing reads every
//! workspace's document and opening can take seconds.

use keel_core::{WorkspaceId, WorkspaceSummary};
use tauri::State;

use crate::commands::{CommandError, WorkspaceInfo, blocking};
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
/// the one the app acts as in the open workspace, copied by name and email; when starting failed
/// and none is open, it is "Me", as a first start creates. The open workspace, if any, stays
/// open; `workspace_open` opens the new one.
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use keel_core::{
        AuthorContext, Client, Command, Core, CoreConfig, PersonKind, Query, QueryResult,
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
}

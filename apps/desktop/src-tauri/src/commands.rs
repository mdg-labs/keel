//! The Tauri commands the UI calls, and the types they take and return.
//!
//! Each command builds the `keel-core` command or query for its arguments, runs it as the app's
//! author (the workspace's human person, client `app`) and returns the core's answer or its error;
//! no rule of the product lives here (ADR-0004, rule 3). The commands are `async` so that Tauri
//! runs them off the main thread, and the work itself, which blocks on the open workspace, runs
//! on the blocking pool.

use keel_core::{
    ChangedEntity, Command, ItemQuery, KeelError, LocalDate, Node, NodeId, NodeKind, Patch, Person,
    Priority, Query, QueryResult, Workspace,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use crate::state::{AppState, Session, unexpected};

/// Why a command failed, tagged by `kind`. `message` is the text to show.
///
/// The core's [`KeelError`] is not serializable and nests the error types of the domain, so the
/// shell sends its kind and message, with the fields a screen can act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommandError {
    /// The command or input breaks a rule; nothing was written.
    Validation { message: String },
    /// The command names something that does not exist.
    NotFound {
        entity: String,
        id: String,
        message: String,
    },
    /// The workspace was written by a newer Keel: it can be read and not changed.
    ReadOnly {
        doc_version: u32,
        supported: u32,
        message: String,
    },
    /// The command no longer fits the document.
    Conflict { message: String },
    /// Reading or writing the workspace failed.
    Storage { message: String },
    /// The app could not open a workspace at start.
    Startup { message: String },
    /// A failure of another kind, or one the app does not know how to classify.
    Other { message: String },
}

impl From<KeelError> for CommandError {
    fn from(err: KeelError) -> Self {
        let message = err.to_string();
        match err {
            KeelError::Validation(_) => Self::Validation { message },
            KeelError::NotFound { entity, id } => Self::NotFound {
                entity: entity.to_owned(),
                id,
                message,
            },
            KeelError::ReadOnly {
                doc_version,
                supported,
            } => Self::ReadOnly {
                doc_version,
                supported,
                message,
            },
            KeelError::Conflict(_) => Self::Conflict { message },
            KeelError::Storage(_) => Self::Storage { message },
            _ => Self::Other { message },
        }
    }
}

/// The open workspace and who the app acts as in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct WorkspaceInfo {
    pub workspace: Workspace,
    /// The person every change the app makes is credited to.
    pub person: Person,
    /// Whether the workspace was written by a newer Keel, so every change is refused.
    pub read_only: bool,
}

/// What a command that wrote changed: the entities it created, in the order it wrote them, and
/// every entity it wrote. Both are empty when it changed nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CommandOutcome {
    pub created: Vec<ChangedEntity>,
    pub changed: Vec<ChangedEntity>,
}

/// A new project: the workspace's default workflow is used.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct NewProject {
    pub name: String,
    /// 2 to 10 uppercase ASCII letters, unique among the projects.
    pub key_prefix: String,
}

/// A new item, last under its parent.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct NewItem {
    pub kind: NodeKind,
    pub parent: NodeId,
    pub title: String,
}

/// An edit of a live item; what is not given stays as it is.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct ItemUpdate {
    pub id: NodeId,
    pub title: Option<String>,
    #[serde(default)]
    pub start_date: Patch<LocalDate>,
    #[serde(default)]
    pub due_date: Patch<LocalDate>,
    #[serde(default)]
    pub priority: Patch<Priority>,
}

/// Tells the UI that the workspace changed: one event for every change event of the core.
/// `entities` are the entities written; it is empty when the change is not itemised, and then
/// every view has to refresh.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct CoreChanged {
    pub entities: Vec<ChangedEntity>,
}

/// Runs `work` on the blocking pool, so a call that waits for the workspace or for the core
/// never holds up the main thread or an async worker.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| CommandError::Other {
            message: format!("the command did not finish: {err}"),
        })?
}

/// Runs `work` on the blocking pool once the workspace is open.
async fn run<T: Send + 'static>(
    state: State<'_, AppState>,
    work: impl FnOnce(&Session) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let state = state.inner().clone();
    blocking(move || work(&*state.session()?)).await
}

/// The open workspace, the person the app acts as and whether the workspace is read-only.
/// Answers once the workspace is open, or with the error that kept it from opening.
///
/// An error of starting is kept and answers again and again. With `retry` set, opening runs once
/// more when it has failed, and the answer is that of the new attempt. `retry` starts no attempt
/// while the workspace is open or one is under way; the answer is then that of the open workspace
/// or of the attempt under way.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_info(
    state: State<'_, AppState>,
    retry: bool,
) -> Result<WorkspaceInfo, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        if retry {
            state.retry();
        }
        state.session()?.info()
    })
    .await
}

/// The live projects, in list order.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn projects_list(state: State<'_, AppState>) -> Result<Vec<Node>, CommandError> {
    run(state, |session| {
        match session.query(&Query::ListProjects {
            include_deleted: false,
        })? {
            QueryResult::Projects(projects) => Ok(projects),
            _ => Err(unexpected("ListProjects")),
        }
    })
    .await
}

/// Adds a project.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn project_create(
    state: State<'_, AppState>,
    project: NewProject,
) -> Result<CommandOutcome, CommandError> {
    run(state, move |session| {
        session.execute(Command::CreateProject {
            name: project.name,
            key_prefix: project.key_prefix,
            workflow: None,
        })
    })
    .await
}

/// One page of the nodes that match `query`, in the order it gives.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn items_query(
    state: State<'_, AppState>,
    query: ItemQuery,
) -> Result<Vec<Node>, CommandError> {
    run(state, move |session| {
        match session.query(&Query::Items(query))? {
            QueryResult::Items(items) => Ok(items),
            _ => Err(unexpected("Items")),
        }
    })
    .await
}

/// Adds an epic, task or subtask under `item.parent`, last among its children.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn item_create(
    state: State<'_, AppState>,
    item: NewItem,
) -> Result<CommandOutcome, CommandError> {
    run(state, move |session| {
        session.execute(Command::CreateItem {
            kind: item.kind,
            parent: item.parent,
            title: item.title,
            after: None,
            status: None,
            assignees: std::collections::BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            fields: std::collections::BTreeMap::new(),
        })
    })
    .await
}

/// Changes the title, dates and priority of an item.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn item_update(
    state: State<'_, AppState>,
    update: ItemUpdate,
) -> Result<CommandOutcome, CommandError> {
    run(state, move |session| {
        session.execute(Command::UpdateItem {
            id: update.id,
            title: update.title,
            start_date: update.start_date,
            due_date: update.due_date,
            priority: update.priority,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use keel_core::{Direction, Filter, Page, Predicate, SortKey, SortSpec};
    use tauri::Manager;
    use tauri::async_runtime::JoinHandle;
    use tauri::test::{MockRuntime, mock_app};

    use super::*;
    use crate::bindings;
    use crate::state::{self, Starter, testdir::Dir};

    /// A mock app with a workspace of its own in a temporary folder, wired the way `run` wires
    /// the real one: events mounted, state managed, changes forwarded.
    struct Fixture {
        app: tauri::App<MockRuntime>,
        forwarders: Arc<Mutex<Vec<JoinHandle<()>>>>,
        // Declared last, so that the folder is removed after everything that holds it.
        data: Dir,
    }

    impl Fixture {
        /// An app whose workspace has not been opened yet.
        fn unstarted() -> Self {
            let data = Dir::new();
            let app = mock_app();
            bindings::<MockRuntime>().mount_events(&app).unwrap();
            let forwarders = Arc::new(Mutex::new(Vec::new()));
            let starter: Starter = {
                let (handle, dir, forwarders) = (
                    app.handle().clone(),
                    data.path().to_path_buf(),
                    forwarders.clone(),
                );
                Arc::new(move || {
                    let (session, events) = state::open_or_create(&dir)?;
                    forwarders
                        .lock()
                        .unwrap()
                        .push(crate::forward_changes(handle.clone(), events));
                    Ok(session)
                })
            };
            app.manage(AppState::new(starter));
            Self {
                app,
                forwarders,
                data,
            }
        }

        /// An app whose workspace is open.
        fn new() -> Self {
            let fixture = Self::unstarted();
            fixture.app.state::<AppState>().run_start();
            fixture.app.state::<AppState>().session().unwrap();
            fixture
        }

        fn state(&self) -> State<'_, AppState> {
            self.app.state()
        }
    }

    impl Drop for Fixture {
        /// Lets go of the workspace and waits until the thread that forwards its changes has
        /// ended, so that nothing holds the folder when it is removed.
        fn drop(&mut self) {
            self.state().close();
            for forwarder in self.forwarders.lock().unwrap().drain(..) {
                let (ended, ending) = mpsc::channel();
                std::thread::spawn(move || {
                    block_on(forwarder).ok();
                    ended.send(()).ok();
                });
                let waited = ending.recv_timeout(Duration::from_secs(10));
                if !std::thread::panicking() {
                    waited.expect("the thread that forwards changes did not end");
                }
            }
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tauri::async_runtime::block_on(future)
    }

    fn create_project(fixture: &Fixture, name: &str, key: &str) -> NodeId {
        let outcome = block_on(project_create(
            fixture.state(),
            NewProject {
                name: name.to_owned(),
                key_prefix: key.to_owned(),
            },
        ))
        .unwrap();
        let [ChangedEntity::Project(id)] = outcome.created[..] else {
            panic!("a project was created: {outcome:?}");
        };
        id
    }

    #[test]
    fn workspace_info_names_the_workspace_and_the_person_the_app_acts_as() {
        let fixture = Fixture::new();
        let info = block_on(workspace_info(fixture.state(), false)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        assert_eq!(info.person.display_name, "Me");
        assert!(!info.read_only);
    }

    #[test]
    fn projects_are_created_and_listed() {
        let fixture = Fixture::new();
        assert_eq!(block_on(projects_list(fixture.state())).unwrap(), []);
        let id = create_project(&fixture, "Alpha", "ALPHA");
        let projects = block_on(projects_list(fixture.state())).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, id);
        assert_eq!(projects[0].title, "Alpha");
        assert_eq!(projects[0].key.to_string(), "ALPHA");
    }

    #[test]
    fn a_project_the_core_refuses_comes_back_as_a_typed_validation_error() {
        let fixture = Fixture::new();
        create_project(&fixture, "Alpha", "ALPHA");
        for (name, key) in [("", "OTHER"), ("Beta", "a"), ("Beta", "ALPHA")] {
            let error = block_on(project_create(
                fixture.state(),
                NewProject {
                    name: name.to_owned(),
                    key_prefix: key.to_owned(),
                },
            ))
            .unwrap_err();
            assert!(
                matches!(&error, CommandError::Validation { message } if !message.is_empty()),
                "{name:?} {key:?}: {error:?}"
            );
        }
        assert_eq!(block_on(projects_list(fixture.state())).unwrap().len(), 1);
    }

    #[test]
    fn items_are_created_queried_and_updated() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let outcome = block_on(item_create(
            fixture.state(),
            NewItem {
                kind: NodeKind::Task,
                parent: project,
                title: "First".to_owned(),
            },
        ))
        .unwrap();
        let [ChangedEntity::Item(item)] = outcome.created[..] else {
            panic!("an item was created: {outcome:?}");
        };

        let query = ItemQuery {
            filter: Filter::Predicate(Predicate::Parent {
                parent: Some(project),
            }),
            sort: vec![SortSpec {
                key: SortKey::Rank,
                direction: Direction::Ascending,
            }],
            page: Page::default(),
            include_deleted: false,
        };
        let items = block_on(items_query(fixture.state(), query.clone())).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, item);
        assert_eq!(items[0].title, "First");
        assert_eq!(items[0].key.to_string(), "ALPHA-1");

        let update = ItemUpdate {
            id: item,
            title: Some("Renamed".to_owned()),
            start_date: Patch::Keep,
            due_date: Patch::Set("2026-12-31".parse().unwrap()),
            priority: Patch::Set(Priority::High),
        };
        let outcome = block_on(item_update(fixture.state(), update)).unwrap();
        assert_eq!(outcome.changed, [ChangedEntity::Item(item)]);
        let items = block_on(items_query(fixture.state(), query)).unwrap();
        assert_eq!(items[0].title, "Renamed");
        assert_eq!(items[0].due_date, Some("2026-12-31".parse().unwrap()));
        assert_eq!(items[0].priority, Some(Priority::High));
    }

    #[test]
    fn an_item_the_core_refuses_and_an_edit_of_nothing_are_typed_errors() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let blank = block_on(item_create(
            fixture.state(),
            NewItem {
                kind: NodeKind::Task,
                parent: project,
                title: "  ".to_owned(),
            },
        ))
        .unwrap_err();
        assert!(
            matches!(blank, CommandError::Validation { .. }),
            "{blank:?}"
        );

        // A project cannot be an item's kind, and a subtask cannot sit directly under a project.
        let misplaced = block_on(item_create(
            fixture.state(),
            NewItem {
                kind: NodeKind::Subtask,
                parent: project,
                title: "Misplaced".to_owned(),
            },
        ))
        .unwrap_err();
        assert!(
            matches!(misplaced, CommandError::Validation { .. }),
            "{misplaced:?}"
        );

        let stranger = NodeId::generate(&keel_core::SystemIdSource::new());
        let missing = block_on(item_update(
            fixture.state(),
            ItemUpdate {
                id: stranger,
                title: Some("x".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        ))
        .unwrap_err();
        assert!(
            matches!(missing, CommandError::NotFound { .. }),
            "{missing:?}"
        );

        let over_the_limit = block_on(items_query(
            fixture.state(),
            ItemQuery {
                page: Page {
                    limit: 0,
                    offset: 0,
                },
                ..ItemQuery::default()
            },
        ))
        .unwrap_err();
        assert!(
            matches!(over_the_limit, CommandError::Validation { .. }),
            "{over_the_limit:?}"
        );
    }

    #[test]
    fn a_failed_start_answers_every_command_with_its_error_until_it_is_retried() {
        let fixture = Fixture::unstarted();
        // `workspaces` is a file, so the first start cannot list or create workspaces.
        let blocker = fixture.data.path().join("workspaces");
        std::fs::write(&blocker, b"x").unwrap();
        fixture.state().run_start();

        let failed = block_on(workspace_info(fixture.state(), false)).unwrap_err();
        assert!(matches!(failed, CommandError::Startup { .. }), "{failed:?}");
        // The error is kept: asking again, by any command, gives the same, never an empty result.
        assert_eq!(
            block_on(workspace_info(fixture.state(), false)).unwrap_err(),
            failed
        );
        assert_eq!(
            block_on(projects_list(fixture.state())).unwrap_err(),
            failed
        );

        // The cause goes away; a retry opens the workspace and the commands work.
        std::fs::remove_file(&blocker).unwrap();
        let info = block_on(workspace_info(fixture.state(), true)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        let project = create_project(&fixture, "Alpha", "ALPHA");
        assert_eq!(block_on(projects_list(fixture.state())).unwrap().len(), 1);
        let outcome = block_on(item_create(
            fixture.state(),
            NewItem {
                kind: NodeKind::Task,
                parent: project,
                title: "First".to_owned(),
            },
        ))
        .unwrap();
        let [ChangedEntity::Item(item)] = outcome.created[..] else {
            panic!("an item was created: {outcome:?}");
        };
        block_on(item_update(
            fixture.state(),
            ItemUpdate {
                id: item,
                title: Some("Renamed".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        ))
        .unwrap();
        let items = block_on(items_query(fixture.state(), ItemQuery::default())).unwrap();
        assert!(items.iter().any(|node| node.title == "Renamed"));

        // The forwarder of the new attempt works: a change sends core-changed.
        let (sender, receiver) = std::sync::mpsc::channel();
        CoreChanged::listen(fixture.app.handle(), move |event| {
            let _ = sender.send(event.payload);
        });
        create_project(&fixture, "Beta", "BETA");
        assert!(receiver.recv_timeout(Duration::from_secs(10)).is_ok());
    }

    #[test]
    fn a_retry_that_fails_again_answers_with_the_new_error() {
        let fixture = Fixture::unstarted();
        std::fs::write(fixture.data.path().join("workspaces"), b"x").unwrap();
        fixture.state().run_start();
        let error = block_on(workspace_info(fixture.state(), true)).unwrap_err();
        assert!(matches!(error, CommandError::Startup { .. }), "{error:?}");
    }

    #[test]
    fn a_command_emits_core_changed_with_the_entities_it_wrote() {
        let fixture = Fixture::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        CoreChanged::listen(fixture.app.handle(), move |event| {
            let _ = sender.send(event.payload);
        });
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let event = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("core-changed was emitted after the command");
        assert_eq!(event.entities, [ChangedEntity::Project(project)]);

        // One command, one event.
        assert!(receiver.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn core_errors_keep_their_kind() {
        use keel_core::ValidationError;
        let read_only = CommandError::from(KeelError::ReadOnly {
            doc_version: 9,
            supported: 2,
        });
        assert!(matches!(
            read_only,
            CommandError::ReadOnly {
                doc_version: 9,
                supported: 2,
                ..
            }
        ));
        assert!(matches!(
            CommandError::from(KeelError::from(ValidationError::EmptyBatch)),
            CommandError::Validation { .. }
        ));
        assert!(matches!(
            CommandError::from(KeelError::Conflict("x".to_owned())),
            CommandError::Conflict { .. }
        ));
        assert!(matches!(
            CommandError::from(KeelError::Storage("x".to_owned())),
            CommandError::Storage { .. }
        ));
    }
}

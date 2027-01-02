//! The Tauri commands the UI calls, and the types they take and return.
//!
//! The UI reaches the core through two generic commands: [`core_execute`] runs a `keel-core`
//! command and [`core_query`] answers a query, both as the app's author (the workspace's human
//! person, client `app`), and both return the core's answer or its error as a [`CommandError`];
//! no rule of the product lives here (ADR-0004, rule 3). Both name the workspace they are meant
//! for, and the shell refuses a call whose workspace is no longer the open one. [`workspace_info`] is the one command of the shell's
//! own: it answers once the workspace is open, who the app acts as, and starts opening again after
//! a failure, which the core does not know about. The commands are `async` so that Tauri runs them
//! off the main thread, and the work itself, which blocks on the open workspace, runs on the
//! blocking pool.

use keel_core::{
    ChangeEvent, Client, Command, Executed, KeelError, Person, Query, QueryResult, Workspace,
    WorkspaceId,
};
use serde::Serialize;
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use crate::state::{AppState, Session};

/// Why a command of the shell failed, tagged by `kind`. `message` is the text to show. The kinds
/// the core knows have the form of the matching [`KeelError`]; `workspace_closed`,
/// `workspace_changed`, `startup` and `other` are the shell's: the open workspace was closed by a
/// failure, a call was meant for a workspace that is no longer the open one, the app could not
/// open a workspace, or a failure none of the others describes.
///
/// A call that writes and fails says which of three things happened. `recovered`: the command was
/// made. `outcome_unknown`, or `workspace_closed` with `outcome_unknown` set: it cannot be told.
/// Any other: nothing was written.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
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
    /// The workspace was written by a newer Keel, an older one has it open while it is still to
    /// be migrated, or its newest snapshot is damaged or of another workspace: it can be read and
    /// not changed. The message says which.
    ReadOnly {
        doc_version: u32,
        supported: u32,
        message: String,
    },
    /// The command no longer fits the document.
    Conflict { message: String },
    /// Reading or writing the workspace failed.
    Storage { message: String },
    /// The command was made although writing it reported a failure: the workspace was read again
    /// and holds its commit. `executed` is what it did, as a successful call reports it, and
    /// `message` is what failed.
    Recovered {
        message: String,
        executed: Box<Executed>,
    },
    /// Writing the command failed and it cannot be told whether it was made.
    OutcomeUnknown { message: String },
    /// The open workspace was closed by a failure it could not recover from: every call fails
    /// until `workspace_info` is asked to retry, which opens it again. `outcome_unknown` is set
    /// for the command whose failed write closed it when it cannot be told whether that command
    /// was made.
    WorkspaceClosed {
        message: String,
        outcome_unknown: bool,
    },
    /// The call was meant for a workspace that is no longer the open one, because the app
    /// switched workspaces before the shell ran the call. Nothing ran.
    WorkspaceChanged { message: String },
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
            }
            | KeelError::OlderWriter {
                doc_version,
                supported,
                ..
            }
            | KeelError::DamagedSnapshot {
                doc_version,
                supported,
                ..
            } => Self::ReadOnly {
                doc_version,
                supported,
                message,
            },
            KeelError::Conflict(_) => Self::Conflict { message },
            KeelError::Storage(_) | KeelError::MigrationBackup { .. } => Self::Storage { message },
            KeelError::Recovered {
                message: failure,
                executed,
            } => Self::Recovered {
                message: failure,
                executed,
            },
            KeelError::OutcomeUnknown(_) => Self::OutcomeUnknown { message },
            _ => Self::Other { message },
        }
    }
}

/// The open workspace and who the app acts as in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct WorkspaceInfo {
    pub workspace: Workspace,
    /// The person every change the app makes is credited to. It has a `tombstone` when it is
    /// deleted: either the start picked a deleted human because the workspace had no live one, or
    /// the person was deleted while the app was running. The app keeps this person until it
    /// starts again or a retry opens the workspace again (after a failed start, or when the
    /// open workspace was closed by a failure), and restoring the person makes it live again.
    pub person: Person,
    /// Whether every change is refused: the workspace was written by a newer Keel, an older one
    /// has it open (see `older_writer`), or its newest snapshot is damaged or of another
    /// workspace (see `damaged_snapshot`).
    pub read_only: bool,
    /// The client of the older Keel that had the workspace open when it was opened and keeps it
    /// read-only; absent for any other workspace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub older_writer: Option<Client>,
    /// What to tell the person when the newest snapshot is damaged or of another workspace and
    /// the workspace was opened from an older one: the files, and that changes may be missing.
    /// Absent for any other workspace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged_snapshot: Option<String>,
}

/// Tells the UI that the workspace changed: one event for every change event of the core. Its
/// `entities` are the entities written; they are empty when the change is not itemised, and then
/// every view has to refresh.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct CoreChanged(pub ChangeEvent);

/// Runs `work` on the blocking pool, so a call that waits for the workspace or for the core
/// never holds up the main thread or an async worker.
pub(crate) async fn blocking<T: Send + 'static, E: Send + 'static>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
    unfinished: impl FnOnce(String) -> E,
) -> Result<T, E> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| unfinished(format!("the command did not finish: {err}")))?
}

/// Runs `work` on the blocking pool once the workspace is open.
async fn run<T: Send + 'static>(
    state: State<'_, AppState>,
    workspace: Option<WorkspaceId>,
    work: impl FnOnce(&Session) -> Result<T, KeelError> + Send + 'static,
) -> Result<T, CommandError> {
    let state = state.inner().clone();
    blocking(
        move || run_for(&state, workspace, work),
        |message| CommandError::Other { message },
    )
    .await
}

/// Runs `work` on the open session when that is the workspace the call is meant for, or whatever
/// is open when the call names none. The session is taken once, so a switch that happens while
/// `work` runs leaves it on the workspace it was checked against. A call for another workspace is
/// `workspace_changed` and runs nothing. A failure is told as `Session::classify` says.
fn run_for<T>(
    state: &AppState,
    workspace: Option<WorkspaceId>,
    work: impl FnOnce(&Session) -> Result<T, KeelError>,
) -> Result<T, CommandError> {
    let session = state.session()?;
    if let Some(meant) = workspace {
        require_workspace(&session, meant)?;
    }
    work(&session).map_err(|error| session.classify(error))
}

/// Refuses a call that is meant for the workspace `meant`, as `workspace_changed`, when `session`
/// is another workspace.
pub(crate) fn require_workspace(session: &Session, meant: WorkspaceId) -> Result<(), CommandError> {
    if meant == session.workspace_id() {
        return Ok(());
    }
    Err(CommandError::WorkspaceChanged {
        message: format!("the workspace {meant} is no longer the open one"),
    })
}

/// The open workspace, the person the app acts as and whether the workspace is read-only.
/// Answers once the workspace is open, or with the error that kept it from opening.
///
/// An error of starting is kept and answers again and again. With `retry` set, opening runs once
/// more when it has failed, or when the open workspace was closed by a failure, and the answer is
/// that of the new attempt. `retry` starts no attempt while a working workspace is open or one is
/// under way; the answer is then that of the open workspace or of the attempt under way.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn workspace_info(
    state: State<'_, AppState>,
    retry: bool,
) -> Result<WorkspaceInfo, CommandError> {
    let state = state.inner().clone();
    blocking(
        move || {
            if retry {
                state.retry();
            }
            state.session()?.info()
        },
        |message| CommandError::Other { message },
    )
    .await
}

/// Runs a core command as the app's author (the workspace's human person, client `app`) and
/// answers what the core answers: the commit it made and the entities it wrote, or its error.
/// The core checks the command; nothing is checked here, except that `workspace`, the workspace
/// the app sent the command for, is the open one. A command for another workspace is refused as
/// `workspace_changed`, so a switch made after the app sent it cannot move it onto the new
/// workspace. `workspace` is empty only before the app has been told which workspace is open,
/// and the command then runs on the open one.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn core_execute(
    state: State<'_, AppState>,
    workspace: Option<WorkspaceId>,
    command: Command,
) -> Result<Executed, CommandError> {
    run(state, workspace, move |session| session.execute(command)).await
}

/// Answers a core query for `workspace`, as [`core_execute`] runs a command for it.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn core_query(
    state: State<'_, AppState>,
    workspace: Option<WorkspaceId>,
    query: Query,
) -> Result<QueryResult, CommandError> {
    run(state, workspace, move |session| session.query(&query)).await
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use keel_core::{
        AuthorContext, ChangedEntity, Client, CompactionPolicy, Core, CoreConfig, Direction,
        EntityId, FieldType, Filter, HistoryEntity, IdSource, IdSourceExt, ItemQuery, NewPerson,
        NewStatus, NodeId, NodeKind, Page, Patch, PersonId, PersonKind, Place, Predicate, Priority,
        SearchQuery, SeededIdSource, SortKey, SortSpec, StatusCategory, SystemIdSource,
        ValidationError,
    };
    use tauri::async_runtime::JoinHandle;
    use tauri::test::{MockRuntime, mock_app};
    use tauri::{Listener, Manager};

    use super::*;
    use crate::bindings;
    use crate::state::testdir::Dir;
    use crate::workspaces::{workspace_create, workspace_open, workspaces_list};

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
            let host = crate::host(app.handle().clone(), Ok(data.path().to_path_buf()), {
                let forwarders = forwarders.clone();
                move |forwarder| forwarders.lock().unwrap().push(forwarder)
            });
            app.manage(AppState::new(host));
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
        /// Lets go of the workspace and waits until the threads that look for changes of other
        /// processes (`AppState::close`) and the thread that forwards its changes have ended,
        /// so that nothing holds the folder when it is removed. The forwarder ends when the
        /// core's subscribers are dropped, which is before its index, so the wait for the look
        /// threads is what makes the folder free.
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

    /// The ID of the workspace that is open, as the app learns it from `workspace_info`; none
    /// when no workspace is open, as before the app has learned one.
    fn open_id(fixture: &Fixture) -> Option<WorkspaceId> {
        fixture
            .state()
            .session()
            .ok()
            .map(|open| open.workspace_id())
    }

    fn execute(fixture: &Fixture, command: Command) -> Result<Executed, CommandError> {
        block_on(core_execute(fixture.state(), open_id(fixture), command))
    }

    fn query(fixture: &Fixture, query: Query) -> Result<QueryResult, CommandError> {
        block_on(core_query(fixture.state(), open_id(fixture), query))
    }

    /// Runs `command`, which must be accepted, and returns the first entity it created.
    fn create(fixture: &Fixture, command: Command) -> ChangedEntity {
        let executed = execute(fixture, command).unwrap();
        *executed
            .created
            .first()
            .unwrap_or_else(|| panic!("an entity was created: {executed:?}"))
    }

    fn create_project(fixture: &Fixture, name: &str, key: &str) -> NodeId {
        let ChangedEntity::Project(id) = create(
            fixture,
            Command::CreateProject {
                name: name.to_owned(),
                key_prefix: key.to_owned(),
                workflow: None,
            },
        ) else {
            panic!("a project was created");
        };
        id
    }

    fn create_task(fixture: &Fixture, parent: NodeId, title: &str) -> NodeId {
        let ChangedEntity::Item(id) = create(
            fixture,
            Command::CreateItem {
                kind: NodeKind::Task,
                parent,
                title: title.to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        ) else {
            panic!("an item was created");
        };
        id
    }

    fn projects(fixture: &Fixture) -> Vec<keel_core::Node> {
        match query(
            fixture,
            Query::ListProjects {
                include_deleted: false,
            },
        )
        .unwrap()
        {
            QueryResult::Projects(projects) => projects,
            other => panic!("not projects: {other:?}"),
        }
    }

    /// The variants of the enum `header` opens in `source`, as their serde tags (snake case).
    fn variant_tags(source: &str, header: &str) -> BTreeSet<String> {
        let body = source
            .split_once(header)
            .unwrap_or_else(|| panic!("{header} is not in the source"))
            .1;
        let body = body.split_once("\n}\n").expect("the enum ends").0;
        body.lines()
            .filter(|line| {
                line.starts_with("    ")
                    && line[4..].starts_with(|first: char| first.is_ascii_uppercase())
            })
            .map(|line| {
                let name: String = line[4..]
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                let mut tag = String::new();
                for (at, c) in name.chars().enumerate() {
                    if c.is_ascii_uppercase() && at > 0 {
                        tag.push('_');
                    }
                    tag.push(c.to_ascii_lowercase());
                }
                tag
            })
            .collect()
    }

    const COMMAND_SOURCE: &str = include_str!("../../../../crates/keel-core/src/commands/mod.rs");
    const QUERY_SOURCE: &str = include_str!("../../../../crates/keel-core/src/query.rs");

    fn tag_of<T: serde::Serialize>(value: &T) -> String {
        serde_json::to_value(value).unwrap()["type"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn workspace_info_names_the_workspace_and_the_person_the_app_acts_as() {
        let fixture = Fixture::new();
        let info = block_on(workspace_info(fixture.state(), false)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        assert_eq!(info.person.display_name, "Me");
        assert!(!info.read_only);
    }

    /// Lets go of the open workspace and starts again, as the next start of the app does, through
    /// the retry of `workspace_info`.
    fn restart(fixture: &Fixture) -> WorkspaceInfo {
        fixture.state().close();
        block_on(workspace_info(fixture.state(), true)).unwrap()
    }

    #[test]
    fn a_workspace_whose_only_human_was_deleted_opens_again_and_the_restore_makes_it_live() {
        let fixture = Fixture::new();
        let me = block_on(workspace_info(fixture.state(), false))
            .unwrap()
            .person;
        assert!(me.tombstone.is_none());
        execute(&fixture, Command::DeletePerson { id: me.id }).unwrap();

        let info = restart(&fixture);
        assert_eq!(info.person.id, me.id);
        assert!(info.person.tombstone.is_some());
        assert!(!info.read_only);
        // The core accepts what a deleted author sends, the restore included.
        create_project(&fixture, "Alpha", "ALPHA");
        execute(&fixture, Command::RestorePerson { id: me.id }).unwrap();

        let info = restart(&fixture);
        assert_eq!(info.person.id, me.id);
        assert!(info.person.tombstone.is_none());
        assert_eq!(projects(&fixture).len(), 1);
    }

    /// One command of every family through `core_execute`, each read back through `core_query`,
    /// and every `Query` variant through `core_query`, against a workspace in a temporary folder.
    #[test]
    #[allow(clippy::too_many_lines)] // One story that uses every query once.
    fn a_command_of_every_family_and_every_query_round_trip_through_the_pair() {
        let fixture = Fixture::new();
        let mut commands = Vec::new();
        let mut queries = Vec::new();

        // workspace
        commands.push(Command::RenameWorkspace {
            name: "Home".to_owned(),
        });
        let renamed = execute(&fixture, commands[0].clone()).unwrap();
        assert!(renamed.change.is_some());
        assert!(matches!(renamed.changed[..], [ChangedEntity::Workspace(_)]));
        queries.push(Query::Workspace);
        let QueryResult::Workspace(Some(workspace)) = query(&fixture, Query::Workspace).unwrap()
        else {
            panic!("the workspace has a row");
        };
        assert_eq!(workspace.name, "Home");

        // person
        commands.push(Command::CreatePerson {
            kind: PersonKind::Agent,
            display_name: "Claude".to_owned(),
            email: None,
        });
        let ChangedEntity::Person(agent) = create(&fixture, commands[1].clone()) else {
            panic!("a person was created");
        };
        queries.push(Query::ListPeople {
            include_deleted: false,
        });
        let QueryResult::People(people) = query(
            &fixture,
            Query::ListPeople {
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("people");
        };
        assert!(people.iter().any(|person| person.id == agent));
        queries.push(Query::Peers);
        let QueryResult::Peers(peers) = query(&fixture, Query::Peers).unwrap() else {
            panic!("peers");
        };
        assert!(
            peers
                .iter()
                .any(|peer| peer.client == keel_core::Client::App)
        );

        // project
        let project = create_project(&fixture, "Alpha", "ALPHA");
        commands.push(Command::RenameProject {
            id: project,
            name: "Alpha".to_owned(),
        });
        queries.push(Query::ListProjects {
            include_deleted: false,
        });
        assert_eq!(projects(&fixture).len(), 1);
        queries.push(Query::GetProject { id: project });
        let QueryResult::Project(Some(found)) =
            query(&fixture, Query::GetProject { id: project }).unwrap()
        else {
            panic!("the project exists");
        };
        assert_eq!(found.key.to_string(), "ALPHA");

        // workflow
        let ChangedEntity::Workflow(workflow) = create(
            &fixture,
            Command::CreateWorkflow {
                name: "Flow".to_owned(),
                statuses: vec![
                    NewStatus {
                        name: "Open".to_owned(),
                        category: StatusCategory::Todo,
                        color: "blue".to_owned(),
                    },
                    NewStatus {
                        name: "Closed".to_owned(),
                        category: StatusCategory::Done,
                        color: "green".to_owned(),
                    },
                ],
            },
        ) else {
            panic!("a workflow was created");
        };
        commands.push(Command::RenameWorkflow {
            id: workflow,
            name: "Flow".to_owned(),
        });
        queries.push(Query::ListWorkflows {
            include_deleted: false,
        });
        let QueryResult::Workflows(workflows) = query(
            &fixture,
            Query::ListWorkflows {
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("workflows");
        };
        assert!(workflows.iter().any(|candidate| candidate.id == workflow));

        // field
        let ChangedEntity::Field(field) = create(
            &fixture,
            Command::CreateField {
                name: "Estimate".to_owned(),
                field_type: FieldType::Number,
                options: Vec::new(),
            },
        ) else {
            panic!("a field was created");
        };
        execute(&fixture, Command::EnableFieldForProject { field, project }).unwrap();
        commands.push(Command::SetFieldRequired {
            field,
            required: false,
        });
        queries.push(Query::ListFields {
            project: Some(project),
            include_deleted: false,
        });
        let QueryResult::Fields(fields) = query(
            &fixture,
            Query::ListFields {
                project: Some(project),
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("fields");
        };
        assert_eq!(fields.len(), 1);

        // item, with a custom field value as JSON
        let item = create_task(&fixture, project, "First");
        commands.push(Command::SetFieldValue {
            item,
            field,
            value: Some(serde_json::json!(3.5)),
        });
        execute(
            &fixture,
            Command::SetFieldValue {
                item,
                field,
                value: Some(serde_json::json!(3.5)),
            },
        )
        .unwrap();
        queries.push(Query::GetItem {
            id: item,
            include_deleted: false,
        });
        let QueryResult::Item(Some(detail)) = query(
            &fixture,
            Query::GetItem {
                id: item,
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("the item exists");
        };
        assert_eq!(detail.node.title, "First");
        assert_eq!(detail.project, project);
        assert_eq!(
            detail.node.field_values[&field],
            serde_json::json!({ "type": "number", "value": 3.5 })
        );
        let by_key = Query::ItemByKey {
            key: detail.node.key.to_string().to_lowercase(),
            include_deleted: false,
        };
        queries.push(by_key.clone());
        let QueryResult::Item(Some(by_its_key)) = query(&fixture, by_key).unwrap() else {
            panic!("the item has a key");
        };
        assert_eq!(by_its_key.node.id, item);
        assert_eq!(by_its_key, detail);
        queries.push(Query::ListChildren {
            parent: project,
            include_deleted: false,
        });
        let QueryResult::Items(children) = query(
            &fixture,
            Query::ListChildren {
                parent: project,
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("children");
        };
        assert_eq!(children.rows.len(), 1);
        assert_eq!(children.total, 1);
        assert_eq!(children.rows[0].shown_parent, Some(project));
        assert_eq!(children.rows[0].project, project);
        let items = ItemQuery {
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
        queries.push(Query::Items(items.clone()));
        let QueryResult::Items(listed) = query(&fixture, Query::Items(items)).unwrap() else {
            panic!("items");
        };
        assert_eq!(listed.rows[0].node.id, item);
        assert_eq!(listed.total, 1);

        // batch: two commands, one commit
        let batch = execute(
            &fixture,
            Command::Batch {
                commands: vec![
                    Command::UpdateItem {
                        id: item,
                        title: Some("Renamed".to_owned()),
                        start_date: Patch::Keep,
                        due_date: Patch::Set("2026-12-31".parse().unwrap()),
                        priority: Patch::Set(Priority::High),
                    },
                    Command::SetDescription {
                        id: item,
                        text: "Notes".to_owned(),
                    },
                ],
            },
        )
        .unwrap();
        assert!(batch.change.is_some());
        commands.push(Command::Batch {
            commands: Vec::new(),
        });
        let QueryResult::Item(Some(detail)) = query(
            &fixture,
            Query::GetItem {
                id: item,
                include_deleted: false,
            },
        )
        .unwrap() else {
            panic!("the item exists");
        };
        assert_eq!(detail.node.title, "Renamed");
        assert_eq!(detail.description, "Notes");

        // search, history, activity, markers
        let search = SearchQuery {
            text: "renamed".to_owned(),
            ..SearchQuery::default()
        };
        queries.push(Query::Search(search.clone()));
        let QueryResult::Items(found) = query(&fixture, Query::Search(search)).unwrap() else {
            panic!("search answers items");
        };
        assert_eq!(found.rows.len(), 1);
        assert_eq!(found.total, 1);
        queries.push(Query::History {
            entity: HistoryEntity::Node(item),
            page: Page::default(),
        });
        let QueryResult::History(history) = query(
            &fixture,
            Query::History {
                entity: HistoryEntity::Node(item),
                page: Page::default(),
            },
        )
        .unwrap() else {
            panic!("history");
        };
        assert!(history.total >= 2);
        queries.push(Query::Activity {
            since: None,
            page: Page::default(),
        });
        let QueryResult::History(activity) = query(
            &fixture,
            Query::Activity {
                since: None,
                page: Page::default(),
            },
        )
        .unwrap() else {
            panic!("activity");
        };
        assert!(activity.total >= history.total);
        queries.push(Query::Markers { nodes: None });
        let QueryResult::Markers(markers) =
            query(&fixture, Query::Markers { nodes: None }).unwrap()
        else {
            panic!("markers");
        };
        assert_eq!(markers, []);
        let QueryResult::Markers(of_the_page) = query(
            &fixture,
            Query::Markers {
                nodes: Some(vec![item]),
            },
        )
        .unwrap() else {
            panic!("markers");
        };
        assert_eq!(of_the_page, []);

        // saved views: one command of each kind through core_execute, read back by the queries
        let new_view = |name: &str| Command::CreateView {
            name: name.to_owned(),
            kind: keel_core::ViewKind::Board,
            scope: keel_core::ViewScope::Project { project },
            filter: keel_core::Filter::default(),
            sort: Vec::new(),
            group_by: Some(keel_core::GroupKey::Status),
            columns: Vec::new(),
        };
        commands.push(new_view("Open work"));
        let ChangedEntity::View(view) = create(&fixture, new_view("Open work")) else {
            panic!("a view was created");
        };
        let ChangedEntity::View(other) = create(&fixture, new_view("Other")) else {
            panic!("a view was created");
        };
        for command in [
            Command::RenameView {
                id: view,
                name: "Triage".to_owned(),
            },
            Command::UpdateView {
                id: view,
                filter: Patch::Set(keel_core::Filter::Predicate(Predicate::NoPriority)),
                sort: Patch::Keep,
                group_by: Patch::Clear,
                columns: Patch::Set(vec![keel_core::ColumnKey::Title]),
            },
            Command::ReorderView {
                id: view,
                between: (Some(other), None),
            },
            Command::DeleteView { id: other },
            Command::RestoreView { id: other },
        ] {
            commands.push(command.clone());
            let done = execute(&fixture, command).unwrap();
            assert!(matches!(done.changed[..], [ChangedEntity::View(_)]));
        }
        for scope in [None, Some(project)] {
            queries.push(Query::ListViews {
                scope,
                include_deleted: true,
            });
            let QueryResult::Views(views) = query(
                &fixture,
                Query::ListViews {
                    scope,
                    include_deleted: true,
                },
            )
            .unwrap() else {
                panic!("views");
            };
            assert_eq!(views.unreadable.len(), 0);
            let found: Vec<(&str, bool)> = views
                .views
                .iter()
                .map(|view| (view.name.as_str(), view.is_live()))
                .collect();
            if scope.is_none() {
                assert_eq!(found, []);
            } else {
                assert_eq!(found, [("Other", true), ("Triage", true)]);
            }
        }
        let QueryResult::View(Some(found)) = query(&fixture, Query::GetView { id: view }).unwrap()
        else {
            panic!("the view exists");
        };
        assert_eq!(found.name, "Triage");
        assert_eq!(found.group_by, None);
        let stranger = keel_core::ViewId::generate(&keel_core::SystemIdSource::new());
        queries.push(Query::GetView { id: stranger });
        let QueryResult::View(absent) = query(&fixture, Query::GetView { id: stranger }).unwrap()
        else {
            panic!("a view answer");
        };
        assert_eq!(absent, None);

        // dependencies: the two commands through core_execute, read back by the query
        let after = create_task(&fixture, project, "After");
        let list_dependencies = |include_deleted| {
            let asked = Query::ListDependencies {
                project,
                include_deleted,
            };
            let QueryResult::Dependencies(found) = query(&fixture, asked).unwrap() else {
                panic!("a dependency answer");
            };
            assert_eq!(found.unreadable.len(), 0);
            found.dependencies
        };
        queries.push(Query::ListDependencies {
            project,
            include_deleted: false,
        });
        assert_eq!(list_dependencies(false).len(), 0);
        let add = Command::AddDependency {
            from: item,
            to: after,
        };
        commands.push(add.clone());
        let done = execute(&fixture, add).unwrap();
        assert!(matches!(done.changed[..], [ChangedEntity::Dependency(_)]));
        let listed = list_dependencies(false);
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].dependency.from, listed[0].dependency.to),
            (item, after)
        );
        let remove = Command::RemoveDependency {
            from: item,
            to: after,
        };
        commands.push(remove.clone());
        let done = execute(&fixture, remove).unwrap();
        assert!(matches!(done.changed[..], [ChangedEntity::Dependency(_)]));
        assert_eq!(list_dependencies(false).len(), 0);
        assert_eq!(list_dependencies(true).len(), 1);

        // The run above used every variant of `Query` the core has.
        assert_eq!(
            queries.iter().map(tag_of).collect::<BTreeSet<_>>(),
            variant_tags(QUERY_SOURCE, "pub enum Query {"),
            "a query of every variant ran through core_query"
        );
        // One command of each family (workspace, person, project, workflow, field, item, view,
        // dependency, batch).
        let families: BTreeSet<_> = commands.iter().map(tag_of).collect();
        for family in [
            "rename_workspace",
            "create_person",
            "rename_project",
            "rename_workflow",
            "set_field_required",
            "set_field_value",
            "create_view",
            "rename_view",
            "update_view",
            "reorder_view",
            "delete_view",
            "restore_view",
            "add_dependency",
            "remove_dependency",
            "batch",
        ] {
            assert!(families.contains(family), "{family}");
        }
    }

    #[test]
    fn a_command_the_core_refuses_comes_back_as_a_typed_validation_error_and_writes_nothing() {
        let fixture = Fixture::new();
        create_project(&fixture, "Alpha", "ALPHA");
        for (name, key) in [("", "OTHER"), ("Beta", "a"), ("Beta", "ALPHA")] {
            let error = execute(
                &fixture,
                Command::CreateProject {
                    name: name.to_owned(),
                    key_prefix: key.to_owned(),
                    workflow: None,
                },
            )
            .unwrap_err();
            assert!(
                matches!(&error, CommandError::Validation { .. }),
                "{name:?} {key:?}: {error:?}"
            );
        }
        assert_eq!(projects(&fixture).len(), 1);

        let error = execute(&fixture, Command::Batch { commands: vec![] }).unwrap_err();
        assert_eq!(
            error,
            CommandError::from(KeelError::from(ValidationError::EmptyBatch))
        );
        // The error reaches the UI in the form of the bindings: its kind, and the text to show.
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            serde_json::json!({ "kind": "validation", "message": "invalid: a batch holds no command" })
        );

        let project = projects(&fixture)[0].id;
        let stranger = NodeId::generate(&keel_core::SystemIdSource::new());
        let missing = execute(
            &fixture,
            Command::UpdateItem {
                id: stranger,
                title: Some("x".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        )
        .unwrap_err();
        assert!(
            matches!(missing, CommandError::NotFound { .. }),
            "{missing:?}"
        );
        let blank = execute(
            &fixture,
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "  ".to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(blank, CommandError::Validation { .. }),
            "{blank:?}"
        );

        let over_the_limit = query(
            &fixture,
            Query::Items(ItemQuery {
                page: Page {
                    limit: 0,
                    offset: 0,
                },
                ..ItemQuery::default()
            }),
        )
        .unwrap_err();
        assert!(
            matches!(over_the_limit, CommandError::Validation { .. }),
            "{over_the_limit:?}"
        );
    }

    #[test]
    fn a_read_only_workspace_refuses_every_command_with_read_only_and_still_answers_queries() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let me = block_on(workspace_info(fixture.state(), false))
            .unwrap()
            .person
            .id;

        // Open the same workspace again after a newer build has migrated it.
        fixture.state().close();
        let workspaces = fixture.data.path().join("workspaces");
        let folder = std::fs::read_dir(&workspaces)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        keel_core::test_support::make_newer_than_this_build(
            &folder,
            keel_core::AuthorContext::new(me, keel_core::Client::App),
        )
        .unwrap();
        fixture.state().retry();

        let info = block_on(workspace_info(fixture.state(), false)).unwrap();
        assert!(info.read_only);
        let refused = execute(
            &fixture,
            Command::RenameProject {
                id: project,
                name: "Changed".to_owned(),
            },
        )
        .unwrap_err();
        let CommandError::ReadOnly {
            doc_version,
            supported,
            ..
        } = refused
        else {
            panic!("a read-only workspace refuses with ReadOnly: {refused:?}");
        };
        assert_eq!(doc_version, supported + 1);
        assert_eq!(serde_json::to_value(&refused).unwrap()["kind"], "read_only");
        // Even a command the core would refuse for another reason is refused for this one.
        let invalid = execute(&fixture, Command::Batch { commands: vec![] }).unwrap_err();
        assert!(
            matches!(invalid, CommandError::ReadOnly { .. }),
            "{invalid:?}"
        );
        assert_eq!(projects(&fixture)[0].title, "Alpha");
    }

    #[test]
    fn a_workspace_with_a_damaged_snapshot_says_so_and_refuses_commands_as_read_only() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        fixture.state().close();
        let folder = std::fs::read_dir(fixture.data.path().join("workspaces"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        // A newer snapshot that does not load, above the one the workspace was created with.
        std::fs::write(folder.join("doc").join("snapshot-2.bin"), b"damaged").unwrap();
        fixture.state().retry();

        let info = block_on(workspace_info(fixture.state(), false)).unwrap();

        assert!(info.read_only);
        assert_eq!(info.older_writer, None);
        let notice = info.damaged_snapshot.expect("a notice");
        assert!(notice.contains("doc/snapshot-2.bin"), "{notice}");
        let refused = execute(
            &fixture,
            Command::RenameProject {
                id: project,
                name: "Changed".to_owned(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(&refused, CommandError::ReadOnly { message, .. } if *message == notice),
            "{refused:?}"
        );
    }

    #[test]
    fn a_start_past_a_damaged_first_compaction_says_so_and_how_to_restore() {
        let fixture = Fixture::new();
        let session = fixture.state().session().unwrap();
        let folder = session.folder().to_path_buf();
        let person = session.info().unwrap().person.id;
        let backup = fixture.data.path().join("before.keelbackup");
        session.backup(&backup).unwrap();
        drop(session);
        fixture.state().close();
        let created = folder.join("doc").join("snapshot-1.bin");
        let created_bytes = std::fs::read(&created).unwrap();
        // The workspace's first compaction, which the core runs after a command once the log is
        // due: here after the first one.
        let author = AuthorContext::new(person, Client::App);
        let mut core = Core::open(
            &folder,
            CoreConfig::new(author).with_compaction(CompactionPolicy {
                max_records: 1,
                max_bytes: u64::MAX,
            }),
        )
        .unwrap();
        core.execute(
            &author,
            Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            },
        )
        .unwrap();
        drop(core);
        assert!(!created.exists(), "the compaction removes the older one");
        // A compaction that dies before it removes the older snapshot leaves it, and then a byte
        // of the newer one is flipped.
        std::fs::write(&created, created_bytes).unwrap();
        let newest = folder.join("doc").join("snapshot-2.bin");
        let mut damaged = std::fs::read(&newest).unwrap();
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0xff;
        std::fs::write(&newest, &damaged).unwrap();

        fixture.state().retry();
        let failed = block_on(workspace_info(fixture.state(), false)).unwrap_err();

        let CommandError::Startup { message } = &failed else {
            panic!("not a start error: {failed:?}");
        };
        for told in [
            "the newest snapshot doc/snapshot-2.bin is damaged",
            "changes made after that older snapshot may be missing",
            "Restore from a backup…",
            "keel workspace restore <backup file> --set-aside-existing",
        ] {
            assert!(message.contains(told), "{told}: {message}");
        }
        assert_eq!(std::fs::read(&newest).unwrap(), damaged);
        // The way the message names works while the start has failed.
        fixture.state().restore(&backup, true).unwrap().unwrap();
        fixture.state().retry();
        let info = block_on(workspace_info(fixture.state(), false)).unwrap();
        assert!(!info.read_only);
        assert_eq!(info.person.id, person);
    }

    /// Brings the running app of `fixture`, whose workspace in `folder` was just created, onto the
    /// older of two snapshots, which holds no workspace row and no person: an interrupted first
    /// compaction left both, the newer one is damaged while the app runs, a write fails and the
    /// core reads the folder again. Returns the damaged file, its bytes and the flipped one's
    /// place.
    fn read_back_behind_a_damaged_compaction(
        fixture: &Fixture,
        folder: &std::path::Path,
    ) -> (std::path::PathBuf, Vec<u8>, usize) {
        let person = fixture.state().session().unwrap().info().unwrap().person.id;
        fixture.state().close();
        let created = folder.join("doc").join("snapshot-1.bin");
        let created_bytes = std::fs::read(&created).unwrap();
        let author = AuthorContext::new(person, Client::App);
        let mut core = Core::open(
            folder,
            CoreConfig::new(author).with_compaction(CompactionPolicy {
                max_records: 1,
                max_bytes: u64::MAX,
            }),
        )
        .unwrap();
        core.execute(
            &author,
            Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            },
        )
        .unwrap();
        drop(core);
        // A compaction that died before it removed the older snapshot: the app starts normally.
        std::fs::write(&created, created_bytes).unwrap();
        fixture.state().retry();
        assert!(
            !block_on(workspace_info(fixture.state(), false))
                .unwrap()
                .read_only
        );

        let newest = folder.join("doc").join("snapshot-2.bin");
        let mut damaged = std::fs::read(&newest).unwrap();
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0xff;
        std::fs::write(&newest, &damaged).unwrap();
        let session = fixture.state().session().unwrap();
        session.with_core(|core| core.fail_next_command_after(1));
        session
            .execute(Command::CreateProject {
                name: "Lost".to_owned(),
                key_prefix: "LOST".to_owned(),
                workflow: None,
            })
            .unwrap_err();
        assert!(session.with_core(|core| core.damaged_snapshot_notice().is_some()));
        (newest, damaged, middle)
    }

    #[test]
    fn a_running_app_that_reads_back_an_empty_older_state_answers_with_the_damaged_snapshot() {
        let fixture = Fixture::new();
        let session = fixture.state().session().unwrap();
        let folder = session.folder().to_path_buf();
        let person = session.info().unwrap().person.id;
        let id = session.workspace_id();
        drop(session);
        let (newest, mut damaged, middle) =
            read_back_behind_a_damaged_compaction(&fixture, &folder);

        let reason = "the newest snapshot doc/snapshot-2.bin is damaged";
        let told = |failed: &CommandError| {
            assert!(
                matches!(failed, CommandError::Startup { message } if message.contains(reason)),
                "{failed:?}"
            );
        };
        told(&block_on(workspace_info(fixture.state(), false)).unwrap_err());
        told(&fixture.state().session().unwrap().summary().unwrap_err());
        // Choosing the workspace again reads it anew, which ends as a failed start does.
        told(&fixture.state().open_workspace(id).unwrap_err());
        assert!(fixture.state().session().is_err());
        // "Try again" opens it anew as well: with the snapshot whole again, it shows.
        told(&block_on(workspace_info(fixture.state(), true)).unwrap_err());
        assert_eq!(std::fs::read(&newest).unwrap(), damaged);
        damaged[middle] ^= 0xff;
        std::fs::write(&newest, &damaged).unwrap();
        let info = block_on(workspace_info(fixture.state(), true)).unwrap();
        assert!(!info.read_only);
        assert_eq!(info.person.id, person);
    }

    #[test]
    fn a_retry_alone_opens_a_workspace_the_running_app_cannot_show() {
        let fixture = Fixture::new();
        let session = fixture.state().session().unwrap();
        let folder = session.folder().to_path_buf();
        drop(session);
        let (newest, mut damaged, middle) =
            read_back_behind_a_damaged_compaction(&fixture, &folder);

        // The session is still there and answers, with the reason; nothing but the retry asks
        // for the folder to be read again.
        assert!(fixture.state().session().is_ok());
        damaged[middle] ^= 0xff;
        std::fs::write(&newest, &damaged).unwrap();
        let info = block_on(workspace_info(fixture.state(), true)).unwrap();
        assert!(!info.read_only);
    }

    #[test]
    fn a_new_workspace_is_created_and_opened_while_the_running_app_cannot_show_the_open_one() {
        let fixture = Fixture::new();
        let session = fixture.state().session().unwrap();
        let folder = session.folder().to_path_buf();
        let id = session.workspace_id();
        drop(session);
        let (newest, damaged, _) = read_back_behind_a_damaged_compaction(&fixture, &folder);
        block_on(workspace_info(fixture.state(), false)).unwrap_err();
        let files = |dir: &std::path::Path| -> BTreeMap<_, _> {
            std::fs::read_dir(dir.join("doc"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
                .map(|path| (path.clone(), std::fs::read(path).unwrap()))
                .collect()
        };
        let before = files(&folder);
        assert_eq!(before[&newest], damaged);

        let created = block_on(workspace_create(fixture.state(), "Second".to_owned())).unwrap();
        let second = created.id.unwrap();
        let info = block_on(workspace_open(fixture.state(), second)).unwrap();

        assert_eq!(info.workspace.name, "Second");
        assert_eq!(info.person.display_name, "Me");
        assert_eq!(info.person.email, None);
        assert_eq!(open_id(&fixture), Some(second));
        assert_eq!(files(&folder), before);
        let listed = block_on(workspaces_list(fixture.state())).unwrap();
        let left = listed.iter().find(|one| one.dir == folder).unwrap();
        assert_eq!(left.id, Some(id));
        let reason = "the newest snapshot doc/snapshot-2.bin is damaged";
        assert!(
            left.damaged_snapshot
                .as_ref()
                .is_some_and(|notice| notice.contains(reason)),
            "{left:?}"
        );
    }

    /// The content of every file below `dir`, by its path.
    fn every_file(dir: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(every_file(&path));
            } else {
                let content = std::fs::read(&path).unwrap();
                files.insert(path, content);
            }
        }
        files
    }

    /// `files` without the SQLite index, which is derived from the document.
    fn without_index(
        mut files: BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        files.retain(|path, _| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("index-"))
        });
        files
    }

    #[test]
    fn a_new_workspace_is_created_and_opened_while_a_failed_write_has_closed_the_open_one() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let session = fixture.state().session().unwrap();
        let folder = session.folder().to_path_buf();
        // A write fails, and opening the workspace again to recover from it fails too.
        std::fs::write(folder.join("workspace.json"), b"not a workspace").unwrap();
        session.with_core(|core| core.fail_next_command_after(1));
        drop(session);
        let failed = execute(
            &fixture,
            Command::RenameProject {
                id: project,
                name: "Lost".to_owned(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(failed, CommandError::WorkspaceClosed { .. }),
            "{failed:?}"
        );
        let before = every_file(&folder);

        let created = block_on(workspace_create(fixture.state(), "Second".to_owned())).unwrap();
        assert_eq!(every_file(&folder), before);
        let second = created.id.unwrap();
        let info = block_on(workspace_open(fixture.state(), second)).unwrap();

        assert_eq!(info.workspace.name, "Second");
        assert_eq!(info.person.display_name, "Me");
        assert_eq!(info.person.email, None);
        assert_eq!(open_id(&fixture), Some(second));
        // Letting go of the closed session closes its index, which folds the index's own log
        // into the index file.
        assert_eq!(without_index(every_file(&folder)), without_index(before));
    }

    #[test]
    fn a_failed_start_answers_every_command_with_its_error_until_it_is_retried() {
        let fixture = Fixture::unstarted();
        // `workspaces` is a file, so the first start cannot list or create workspaces.
        let blocker = fixture.data.path().join("workspaces");
        std::fs::write(&blocker, b"x").unwrap();
        fixture.state().run_start();

        let failed = block_on(workspace_info(fixture.state(), false)).unwrap_err();
        let CommandError::Storage { message } = &failed else {
            panic!("starting failed: {failed:?}");
        };
        // The error is kept: asking again, by any command, gives an error, never an empty result.
        assert_eq!(
            block_on(workspace_info(fixture.state(), false)).unwrap_err(),
            failed
        );
        let unavailable = query(&fixture, Query::Workspace).unwrap_err();
        assert_eq!(
            unavailable,
            CommandError::Storage {
                message: message.clone()
            }
        );
        assert!(
            execute(
                &fixture,
                Command::RenameWorkspace {
                    name: "x".to_owned()
                }
            )
            .is_err()
        );

        // The cause goes away; a retry opens the workspace and the commands work.
        std::fs::remove_file(&blocker).unwrap();
        let info = block_on(workspace_info(fixture.state(), true)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        let project = create_project(&fixture, "Alpha", "ALPHA");
        assert_eq!(projects(&fixture).len(), 1);
        let item = create_task(&fixture, project, "First");
        execute(
            &fixture,
            Command::UpdateItem {
                id: item,
                title: Some("Renamed".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        )
        .unwrap();
        let QueryResult::Items(items) =
            query(&fixture, Query::Items(ItemQuery::default())).unwrap()
        else {
            panic!("items");
        };
        assert!(items.rows.iter().any(|row| row.node.title == "Renamed"));

        // The forwarder of the new attempt works: a change sends core-changed.
        let (sender, receiver) = std::sync::mpsc::channel();
        fixture.app.handle().listen("core-changed", move |event| {
            let _ = sender.send(event.payload().to_owned());
        });
        let beta = create_project(&fixture, "Beta", "BETA");
        // Events of earlier changes may still be on their way: read until the one for Beta, within
        // one deadline for all the reads.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let beta_entity = serde_json::json!({ "type": "project", "id": beta.to_string() });
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let payload = receiver
                .recv_timeout(left)
                .expect("core-changed was emitted for Beta");
            let event: serde_json::Value = serde_json::from_str(&payload).unwrap();
            if event["entities"]
                .as_array()
                .is_some_and(|entities| entities.contains(&beta_entity))
            {
                break;
            }
        }
    }

    /// The folder of the workspace the fixture has open.
    fn workspace_folder(fixture: &Fixture) -> std::path::PathBuf {
        let folder = std::fs::read_dir(fixture.data.path().join("workspaces"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        folder.path()
    }

    /// Calls `listen` with each `core-changed` payload as a value, in a channel.
    fn core_changed_events(fixture: &Fixture) -> std::sync::mpsc::Receiver<serde_json::Value> {
        let (sender, receiver) = std::sync::mpsc::channel();
        fixture.app.handle().listen("core-changed", move |event| {
            let _ = sender.send(serde_json::from_str(event.payload()).unwrap());
        });
        receiver
    }

    #[test]
    fn the_app_looks_for_changes_of_other_processes_every_100_ms() {
        // The fixture, and so every test of the shell, is wired by `host`, as the app is.
        let app = mock_app();
        let host = crate::host(app.handle().clone(), Ok(std::path::PathBuf::new()), drop);
        assert_eq!(host.look_every, Some(Duration::from_millis(100)));
    }

    #[test]
    fn a_change_of_another_process_reaches_the_ui_as_core_changed_and_core_query() {
        let fixture = Fixture::new();
        let me = block_on(workspace_info(fixture.state(), false))
            .unwrap()
            .person
            .id;
        let events = core_changed_events(&fixture);
        let author = AuthorContext::new(me, Client::Cli);
        let mut other = Core::open(&workspace_folder(&fixture), CoreConfig::new(author)).unwrap();

        other
            .execute(
                &author,
                Command::CreateProject {
                    name: "From the CLI".to_owned(),
                    key_prefix: "CLI".to_owned(),
                    workflow: None,
                },
            )
            .unwrap();
        let event = events
            .recv_timeout(Duration::from_secs(20))
            .expect("core-changed was emitted");
        // Not itemised, so that every view refetches.
        assert!(event["command_id"].is_null());
        assert_eq!(event["entities"], serde_json::json!([]));
        let titles: Vec<String> = projects(&fixture).into_iter().map(|p| p.title).collect();
        assert_eq!(titles, ["From the CLI"]);
        drop(other);
    }

    #[test]
    fn a_change_of_another_process_that_makes_the_workspace_read_only_reaches_the_ui() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        assert!(
            !block_on(workspace_info(fixture.state(), false))
                .unwrap()
                .read_only
        );
        let events = core_changed_events(&fixture);

        // A newer Keel opens the workspace, which the app has open, and migrates it.
        keel_core::test_support::make_newer_than_this_build(
            &workspace_folder(&fixture),
            AuthorContext::new(SystemIdSource::new().next_id::<PersonId>(), Client::Cli),
        )
        .unwrap();
        // The event of the project created above may still be on its way: read until the one
        // that is not a command's.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let event = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let event = events
                .recv_timeout(left)
                .expect("core-changed was emitted for the migration");
            if event["command_id"].is_null() {
                break event;
            }
        };
        assert_eq!(event["entities"], serde_json::json!([]));
        let info = block_on(workspace_info(fixture.state(), false)).unwrap();
        assert!(info.read_only);
        let refused = execute(
            &fixture,
            Command::RenameProject {
                id: project,
                name: "Changed".to_owned(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(refused, CommandError::ReadOnly { .. }),
            "{refused:?}"
        );
        assert_eq!(projects(&fixture)[0].title, "Alpha");
    }

    #[test]
    fn a_retry_that_fails_again_answers_with_the_new_error() {
        let fixture = Fixture::unstarted();
        std::fs::write(fixture.data.path().join("workspaces"), b"x").unwrap();
        fixture.state().run_start();
        let error = block_on(workspace_info(fixture.state(), true)).unwrap_err();
        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
    }

    #[test]
    fn a_command_emits_core_changed_with_the_entities_it_wrote_and_the_version() {
        let fixture = Fixture::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        fixture.app.handle().listen("core-changed", move |event| {
            let _ = sender.send(event.payload().to_owned());
        });
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let payload = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("core-changed was emitted after the command");
        let event: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            event["entities"],
            serde_json::json!([{ "type": "project", "id": project.to_string() }])
        );
        assert!(event["command_id"].is_string());
        // The event carries the version the command left, as `core_execute` reports it.
        let executed = execute(
            &fixture,
            Command::RenameProject {
                id: project,
                name: "Beta".to_owned(),
            },
        )
        .unwrap();
        let second: serde_json::Value = serde_json::from_str(
            &receiver
                .recv_timeout(Duration::from_secs(10))
                .expect("a second event"),
        )
        .unwrap();
        assert_eq!(
            second["version"],
            serde_json::to_value(&executed.version).unwrap()
        );
        assert_ne!(second["version"], event["version"]);

        // One command, one event.
        assert!(receiver.recv_timeout(Duration::from_millis(300)).is_err());
    }

    /// The next command of the open workspace fails to be appended to the log, before or after
    /// its record is written.
    fn fail_next_append(fixture: &Fixture, after_write: bool) {
        fixture
            .state()
            .session()
            .unwrap()
            .with_core(|core| core.fail_next_command_append(after_write));
    }

    /// A failed `core_execute` as the UI receives it.
    fn refused(fixture: &Fixture, command: Command) -> serde_json::Value {
        serde_json::to_value(execute(fixture, command).unwrap_err()).unwrap()
    }

    #[test]
    fn a_command_made_although_its_write_failed_is_answered_as_made_with_what_it_did() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let rename = |name: &str| Command::RenameProject {
            id: project,
            name: name.to_owned(),
        };
        let title = || projects(&fixture)[0].title.clone();

        // Before the record reaches the log, nothing is written.
        fail_next_append(&fixture, false);
        assert_eq!(refused(&fixture, rename("Lost"))["kind"], "storage");
        assert_eq!(title(), "Alpha");

        let (sender, changes) = mpsc::channel();
        fixture.app.listen_any("core-changed", move |_| {
            sender.send(()).ok();
        });
        fail_next_append(&fixture, true);
        let made = refused(&fixture, rename("Beta"));

        assert_eq!(title(), "Beta");
        assert_eq!(made["kind"], "recovered", "{made}");
        let message = made["message"].as_str().unwrap();
        assert!(message.contains("an injected failure"), "{message}");
        assert_eq!(
            made["executed"]["changed"],
            serde_json::json!([{ "type": "project", "id": project }])
        );
        // The views are told to read the workspace again.
        changes.recv_timeout(Duration::from_secs(10)).unwrap();
        // The inverse takes back this command, as the app's undo sends it.
        let inverse = serde_json::from_value(made["executed"]["inverse"].clone()).unwrap();
        execute(&fixture, inverse).unwrap();
        assert_eq!(title(), "Alpha");

        // Another call closes the workspace before the failure is told: the command was made all
        // the same.
        let session = fixture.state().session().unwrap();
        session.with_core(|core| core.fail_next_command_append(true));
        let recovered = session.execute(rename("Gamma")).unwrap_err();
        std::fs::write(session.folder().join("workspace.json"), b"not a workspace").unwrap();
        session.with_core(|core| core.fail_next_command_after(1));
        session.execute(rename("Lost")).unwrap_err();
        let told = session.classify(recovered);
        assert!(matches!(told, CommandError::Recovered { .. }), "{told:?}");
    }

    #[test]
    fn a_command_whose_outcome_cannot_be_told_is_not_answered_as_one_that_wrote_nothing() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let rename = Command::RenameProject {
            id: project,
            name: "Beta".to_owned(),
        };
        let session = fixture.state().session().unwrap();

        // While the workspace stays open.
        let unknown = session.classify(KeelError::OutcomeUnknown("the disk is gone".to_owned()));
        let unknown = serde_json::to_value(unknown).unwrap();
        assert_eq!(unknown["kind"], "outcome_unknown", "{unknown}");
        let message = unknown["message"].as_str().unwrap();
        assert!(message.contains("not known whether"), "{message}");

        // The write fails after its record, and the workspace cannot be read again.
        std::fs::write(session.folder().join("workspace.json"), b"not a workspace").unwrap();
        drop(session);
        fail_next_append(&fixture, true);
        let closing = refused(&fixture, rename.clone());
        assert_eq!(closing["kind"], "workspace_closed", "{closing}");
        assert_eq!(closing["outcome_unknown"], true);
        // A call the closed workspace refuses wrote nothing.
        let after = refused(&fixture, rename);
        assert_eq!(after["kind"], "workspace_closed", "{after}");
        assert_eq!(after["outcome_unknown"], false);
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
        assert!(matches!(
            CommandError::from(KeelError::MigrationBackup {
                from: 1,
                reason: "x".to_owned()
            }),
            CommandError::Storage { .. }
        ));
    }

    #[test]
    fn a_closed_workspace_answers_every_call_as_closed_until_a_retry_opens_it_again() {
        let fixture = Fixture::new();
        let project = create_project(&fixture, "Alpha", "ALPHA");
        let workspace_file = std::fs::read_dir(fixture.data.path().join("workspaces"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path()
            .join("workspace.json");
        let intact = std::fs::read(&workspace_file).unwrap();

        // A write fails, and opening the workspace again to recover from it fails too: the core
        // is closed. The failing call is answered as a closed workspace already, so that the UI
        // does not wait for the next one.
        std::fs::write(&workspace_file, b"not a workspace").unwrap();
        fixture
            .state()
            .session()
            .unwrap()
            .with_core(|core| core.fail_next_command_after(1));
        let rename = Command::RenameProject {
            id: project,
            name: "Lost".to_owned(),
        };
        let first = execute(&fixture, rename.clone()).unwrap_err();
        assert!(
            matches!(first, CommandError::WorkspaceClosed { .. }),
            "{first:?}"
        );
        // Later calls get the same answer, a query as much as a command, and so does one the core
        // would have refused for another reason.
        for answer in [
            query(&fixture, Query::Workspace).unwrap_err(),
            execute(&fixture, rename.clone()).unwrap_err(),
            execute(&fixture, Command::Batch { commands: vec![] }).unwrap_err(),
        ] {
            assert!(
                matches!(answer, CommandError::WorkspaceClosed { .. }),
                "{answer:?}"
            );
        }
        assert_eq!(
            serde_json::to_value(&first).unwrap()["kind"],
            "workspace_closed"
        );

        // A retry opens the workspace again, and the calls are answered from the new core: the
        // project is there and the rename that failed is not.
        std::fs::write(&workspace_file, intact).unwrap();
        let info = block_on(workspace_info(fixture.state(), true)).unwrap();
        assert_eq!(info.workspace.name, "My workspace");
        assert_eq!(projects(&fixture)[0].title, "Alpha");
        execute(&fixture, rename).unwrap();
        assert_eq!(projects(&fixture)[0].title, "Lost");
    }

    /// Hands out `first` as the first ID and then the IDs of a fixed seed, so that workspaces
    /// made with it differ in their workspace ID and agree on every ID drawn after it.
    struct SameIdsAfterTheFirst {
        first: Mutex<Option<uuid::Uuid>>,
        rest: SeededIdSource,
    }

    impl IdSource for SameIdsAfterTheFirst {
        fn next_v7(&self) -> uuid::Uuid {
            let first = self.first.lock().unwrap().take();
            first.unwrap_or_else(|| self.rest.next_v7())
        }
    }

    /// Makes the workspace `id` in a folder of `workspaces` with the project "Shared", whose ID
    /// is the same in every workspace made this way, as in a workspace made by copying another
    /// one's folder. Gives that ID.
    fn make_twin(workspaces: &Path, id: WorkspaceId) -> NodeId {
        let author = AuthorContext::new(SeededIdSource::new(1).next_id::<PersonId>(), Client::App);
        let ids = SameIdsAfterTheFirst {
            first: Mutex::new(Some(id.as_uuid())),
            rest: SeededIdSource::new(7),
        };
        let first = NewPerson {
            display_name: "Me".to_owned(),
            email: None,
        };
        let mut core = Core::create(
            &workspaces.join(id.to_string()),
            "Twin",
            &first,
            CoreConfig::new(author).with_ids(ids),
        )
        .unwrap();
        let executed = core
            .execute(
                &author,
                Command::CreateProject {
                    name: "Shared".to_owned(),
                    key_prefix: "SHR".to_owned(),
                    workflow: None,
                },
            )
            .unwrap();
        let Some(ChangedEntity::Project(project)) = executed.created.first().copied() else {
            panic!("a project was created: {executed:?}");
        };
        project
    }

    fn project_titles(fixture: &Fixture, workspace: WorkspaceId) -> Vec<String> {
        let QueryResult::Projects(projects) = block_on(core_query(
            fixture.state(),
            Some(workspace),
            Query::ListProjects {
                include_deleted: false,
            },
        ))
        .unwrap() else {
            panic!("projects");
        };
        projects.into_iter().map(|project| project.title).collect()
    }

    #[test]
    fn a_call_for_a_workspace_that_was_left_is_refused_and_changes_nothing_in_the_open_one() {
        let fixture = Fixture::unstarted();
        let workspaces = fixture.data.path().join("workspaces");
        let source = SystemIdSource::new();
        let (a, b): (WorkspaceId, WorkspaceId) = (source.next_id(), source.next_id());
        let project = make_twin(&workspaces, a);
        assert_eq!(
            make_twin(&workspaces, b),
            project,
            "both workspaces hold an entity with the same ID"
        );
        fixture.state().run_start();
        fixture.state().open_workspace(a).unwrap();
        let rename = |name: &str| Command::RenameProject {
            id: project,
            name: name.to_owned(),
        };

        // A command sent for the open workspace runs, as before.
        block_on(core_execute(fixture.state(), Some(a), rename("In A"))).unwrap();
        assert_eq!(project_titles(&fixture, a), ["In A"]);

        // The app switches to B after it sent a command for A and before the shell gets to run
        // it: the shell refuses it, with an error kind of its own, instead of running it on B.
        fixture.state().open_workspace(b).unwrap();
        let refused = block_on(core_execute(
            fixture.state(),
            Some(a),
            rename("Meant for A"),
        ))
        .unwrap_err();
        assert!(
            matches!(refused, CommandError::WorkspaceChanged { .. }),
            "{refused:?}"
        );
        assert_eq!(
            serde_json::to_value(&refused).unwrap()["kind"],
            "workspace_changed"
        );
        // A query is refused the same way, and not answered with the other workspace's data.
        let refused = block_on(core_query(fixture.state(), Some(a), Query::Workspace)).unwrap_err();
        assert!(
            matches!(refused, CommandError::WorkspaceChanged { .. }),
            "{refused:?}"
        );
        assert_eq!(project_titles(&fixture, b), ["Shared"]);

        // A call for the open workspace runs, and so does one that names none (the app has not
        // been told which workspace is open yet).
        block_on(core_execute(fixture.state(), Some(b), rename("In B"))).unwrap();
        assert_eq!(project_titles(&fixture, b), ["In B"]);
        block_on(core_execute(fixture.state(), None, rename("Unnamed"))).unwrap();
        assert_eq!(project_titles(&fixture, b), ["Unnamed"]);

        // Nothing of B reached A.
        fixture.state().open_workspace(a).unwrap();
        assert_eq!(project_titles(&fixture, a), ["In A"]);
    }

    /// The TypeScript the shell's builder exports, as the bindings file holds it.
    fn exported() -> String {
        use specta_typescript::Typescript;
        let dir = Dir::new();
        let file = dir.path().join("bindings.ts");
        bindings::<MockRuntime>()
            .export(Typescript::default(), &file)
            .unwrap();
        std::fs::read_to_string(file).unwrap()
    }

    /// The text of the exported declaration of the type `name`.
    fn declaration<'a>(exported: &'a str, name: &str) -> &'a str {
        let start = exported
            .find(&format!("export type {name} ="))
            .unwrap_or_else(|| panic!("the export has no type {name}"));
        let rest = &exported[start..];
        let end = rest.find("\nexport ").unwrap_or(rest.len());
        &rest[..end]
    }

    /// The words of TypeScript `text` outside comments and string literals.
    fn code_words(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'*') {
                let mut previous = ' ';
                for inner in chars.by_ref() {
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            } else if c == '/' && chars.peek() == Some(&'/') {
                for inner in chars.by_ref() {
                    if inner == '\n' {
                        break;
                    }
                }
            } else if c == '"' {
                for inner in chars.by_ref() {
                    if inner == '"' {
                        break;
                    }
                }
            } else if c.is_ascii_alphanumeric() || c == '_' {
                word.push(c);
                continue;
            }
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        }
        words
    }

    #[test]
    fn the_export_has_every_command_query_and_result_variant_and_no_any() {
        let exported = exported();
        for (header, types) in [
            (
                "pub enum Command {",
                ["Command_Deserialize", "Command_Serialize"],
            ),
            ("pub enum Query {", ["Query_Deserialize", "Query_Serialize"]),
        ] {
            let source = if header.contains("Command") {
                COMMAND_SOURCE
            } else {
                QUERY_SOURCE
            };
            let tags = variant_tags(source, header);
            assert!(tags.len() > 10, "{header} lists its variants");
            for name in types {
                let text = declaration(&exported, name);
                for tag in &tags {
                    assert!(
                        text.contains(&format!("type: \"{tag}\"")),
                        "{name} has no variant {tag}"
                    );
                }
            }
        }
        let results = variant_tags(QUERY_SOURCE, "pub enum QueryResult {");
        assert!(results.len() > 8);
        for tag in &results {
            assert!(
                declaration(&exported, "QueryResult_Serialize")
                    .contains(&format!("type: \"{tag}\"")),
                "QueryResult has no variant {tag}"
            );
        }

        // The generated types hold no `any` and no `unknown`; the runtime helpers after them do.
        let types = &exported[..exported
            .find("/* Tauri Specta runtime */")
            .expect("the export ends in the runtime helpers")];
        let words = code_words(types);
        for word in ["any", "unknown"] {
            assert!(
                !words.iter().any(|found| found == word),
                "the generated types contain `{word}`"
            );
        }
        assert!(
            words.iter().any(|found| found == "string"),
            "the words were read"
        );
        // The pair and the event are on the builder.
        assert!(
            exported.contains(
                "coreExecute: (workspace: WorkspaceId | null, command: Command_Deserialize"
            )
        );
        assert!(
            exported
                .contains("coreQuery: (workspace: WorkspaceId | null, query: Query_Deserialize")
        );
        assert!(exported.contains("coreChanged"));
        assert!(!exported.contains("projectsList"));
    }
}

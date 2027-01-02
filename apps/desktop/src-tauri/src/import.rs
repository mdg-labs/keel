//! The Tauri commands of the CSV import, adapters of `Core::plan_csv_import` and
//! `Core::apply_csv_import` (`docs/export-format.md`).
//!
//! The shell keeps the plan the webview was shown, one for each open workspace, and the apply runs
//! that plan: the file is not read again, so what is written is what was previewed, and a change
//! of the workspace since the preview is the core's refusal. The next plan replaces it; an apply,
//! a discard and closing the workspace (a switch included) drop it. The webview gets the first
//! rows and problems only, with the totals, and long texts cut.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use keel_core::{
    ChangedEntity, CsvImportColumn, CsvImportOptions, CsvImportPlan, CsvImportRow, CsvImported,
    CsvPositionMapping, CsvProblem, Executed, KeelError, NodeId,
};
use serde::Serialize;
use specta::Type;
use tauri::State;

use crate::commands::CommandError;
use crate::state::{AppState, Session};
use crate::workspaces::run;

/// How many rows of a plan the webview gets.
const SHOWN_ROWS: usize = 10;
/// How many problems of a plan the webview gets.
const SHOWN_PROBLEMS: usize = 200;
/// How much of a text of a shown row the webview gets, in characters.
const SHOWN_CHARS: usize = 200;

/// The plan the webview was shown, and what it was asked for.
pub(crate) struct Previewed {
    path: PathBuf,
    project: NodeId,
    mapping: Vec<CsvPositionMapping>,
    plan: CsvImportPlan,
}

/// What an import of a file would do, as far as the webview shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct CsvImportPreview {
    /// Every column of the file, in the order of the header.
    pub columns: Vec<CsvImportColumn>,
    /// The first rows, in the order of the file.
    pub rows: Vec<CsvPreviewRow>,
    /// How many rows the file would create.
    pub row_total: u32,
    /// The first problems, by row. A file with a problem is not imported.
    pub problems: Vec<CsvProblem>,
    /// How many problems there are.
    pub problem_total: u32,
}

/// One row of the preview.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct CsvPreviewRow {
    /// What the row would create, long texts cut. It is not filtered by the problems: the value
    /// of a column in `problem_columns` may be missing, a default or one the import refuses, and
    /// with `has_row_problem` any value may be from the wrong cell.
    pub values: CsvImportRow,
    /// The columns of the row that have a problem, also one past the problems that are listed.
    pub problem_columns: Vec<String>,
    /// Whether the row has a problem that is about no column.
    pub has_row_problem: bool,
}

/// What became of an import that did not fail with nothing written.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CsvImportOutcome {
    /// The items are written.
    Imported {
        /// How many items were created.
        tasks: u32,
        /// The batch as the core reports it, with the command that undoes it.
        executed: Box<Executed>,
        /// What failed, when the items are written although writing them did not report success.
        failure: Option<String>,
    },
    /// Writing failed and it cannot be told whether the items were written.
    Unknown { message: String },
}

fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

fn clip(text: &mut String) {
    if let Some((end, _)) = text.char_indices().nth(SHOWN_CHARS) {
        text.truncate(end);
        text.push('…');
    }
}

fn shown_row(row: &CsvImportRow, problems: &[CsvProblem]) -> CsvPreviewRow {
    let mut values = row.clone();
    clip(&mut values.title);
    clip(&mut values.description);
    values.status.iter_mut().for_each(clip);
    values.assignees.iter_mut().for_each(clip);
    for field in &mut values.fields {
        clip(&mut field.name);
        clip(&mut field.value);
    }
    let mut problem_columns = Vec::new();
    let mut has_row_problem = false;
    for problem in problems.iter().filter(|problem| problem.row == row.row) {
        match &problem.column {
            Some(column) if problem_columns.contains(column) => {}
            Some(column) => problem_columns.push(column.clone()),
            None => has_row_problem = true,
        }
    }
    CsvPreviewRow {
        values,
        problem_columns,
        has_row_problem,
    }
}

fn preview(plan: &CsvImportPlan) -> CsvImportPreview {
    CsvImportPreview {
        columns: plan.columns.clone(),
        rows: plan
            .rows
            .iter()
            .take(SHOWN_ROWS)
            .map(|row| shown_row(row, &plan.problems))
            .collect(),
        row_total: count(plan.rows.len()),
        problems: plan.problems.iter().take(SHOWN_PROBLEMS).cloned().collect(),
        problem_total: count(plan.problems.len()),
    }
}

/// Reads the file at `path` into a plan of the items it would create in `project`, keeps it for
/// `import_csv_apply` and answers what is shown of it. `mapping` names the columns that are not
/// to be read by their names; the delimiter is told from the header line. Nothing is written, so
/// it works on a read-only workspace.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn import_csv_plan(
    state: State<'_, AppState>,
    path: PathBuf,
    project: NodeId,
    mapping: Vec<CsvPositionMapping>,
) -> Result<CsvImportPreview, CommandError> {
    run(state, move |state| {
        let session = state.session()?;
        // Held until the plan is kept, so that a discard sent meanwhile drops it.
        let mut previewed = session.previewed_import();
        *previewed = None;
        let file = File::open(&path).map_err(|error| unreadable(&path, &error))?;
        let options = CsvImportOptions {
            map_at: mapping.clone(),
            ..CsvImportOptions::default()
        };
        let plan = session
            .plan_csv_import(project, file, &options)
            .map_err(|error| session.classify(error))?;
        let shown = preview(&plan);
        *previewed = Some(Previewed {
            path,
            project,
            mapping,
            plan,
        });
        Ok(shown)
    })
    .await
}

fn unreadable(path: &Path, error: &io::Error) -> CommandError {
    CommandError::Storage {
        message: format!("cannot read {}: {error}", path.display()),
    }
}

/// Creates the items of the plan `import_csv_plan` kept for the same `path`, `project` and
/// `mapping`, as one command of the app's author. With no such plan it is a `conflict` and nothing
/// is written; the plan is used once, however the apply ends. A write that fails after its commit
/// was made is answered as `CsvImportOutcome` says while the workspace stays open, and as
/// `workspace_closed`, with the core's message and `outcome_unknown` set, when it does not.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn import_csv_apply(
    state: State<'_, AppState>,
    path: PathBuf,
    project: NodeId,
    mapping: Vec<CsvPositionMapping>,
) -> Result<CsvImportOutcome, CommandError> {
    run(state, move |state| {
        let session = state.session()?;
        let previewed = session
            .previewed_import()
            .take_if(|kept| kept.path == path && kept.project == project && kept.mapping == mapping)
            .ok_or_else(|| {
                CommandError::from(KeelError::Conflict(
                    "there is no preview of this file with these columns any more, so nothing is \
                     imported; check the file again"
                        .to_owned(),
                ))
            })?;
        let applied = session.apply_csv_import(&previewed.plan);
        outcome(&session, applied)
    })
    .await
}

/// The answer to an apply. A write that reports a failure may have been made all the same, or it
/// may not be possible to tell: neither is an error, which says that nothing was written.
fn outcome(
    session: &Session,
    applied: Result<CsvImported, KeelError>,
) -> Result<CsvImportOutcome, CommandError> {
    match applied {
        Ok(imported) => Ok(CsvImportOutcome::Imported {
            tasks: count(imported.items.len()),
            executed: Box::new(imported.executed),
            failure: None,
        }),
        // The core has read the workspace again and found the batch in it.
        Err(KeelError::Recovered { message, executed }) => Ok(CsvImportOutcome::Imported {
            tasks: count(
                executed
                    .created
                    .iter()
                    .filter(|entity| matches!(entity, ChangedEntity::Item(_)))
                    .count(),
            ),
            executed,
            failure: Some(message),
        }),
        Err(error) => match session.classify(error) {
            // A workspace that is still open; a closed one is answered as closed.
            CommandError::OutcomeUnknown { message } => Ok(CsvImportOutcome::Unknown { message }),
            failed => Err(failed),
        },
    }
}

/// Drops the plan that was kept, for a dialog that is closed without an import.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn import_csv_discard(state: State<'_, AppState>) -> Result<(), CommandError> {
    run(state, |state| {
        *state.session()?.previewed_import() = None;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use keel_core::{
        AuthorContext, Client, Command, CsvColumnKind, Filter, ItemQuery, Predicate, Priority,
        Query, QueryResult,
    };
    use tauri::test::{MockRuntime, mock_app};
    use tauri::{Listener, Manager};

    use super::*;
    use crate::commands::{core_execute, core_query};
    use crate::state::testdir::Dir;

    /// A mock app wired as `run` wires the real one, with a workspace in a temporary data
    /// directory, and a temporary folder for the files it imports.
    struct App {
        tauri: tauri::App<MockRuntime>,
        changes: Arc<Mutex<Vec<serde_json::Value>>>,
        data: Dir,
        files: Dir,
    }

    impl App {
        fn new() -> Self {
            let data = Dir::new();
            let app = mock_app();
            crate::bindings::<MockRuntime>().mount_events(&app).unwrap();
            let changes = Arc::new(Mutex::new(Vec::new()));
            let seen = changes.clone();
            app.listen_any("core-changed", move |event| {
                seen.lock()
                    .unwrap()
                    .push(serde_json::from_str(event.payload()).unwrap());
            });
            let mut host = crate::host(app.handle().clone(), Ok(data.path().to_path_buf()), drop);
            host.look_every = None;
            let state = AppState::new(host);
            state.run_start();
            app.manage(state);
            Self {
                tauri: app,
                changes,
                data,
                files: Dir::new(),
            }
        }

        fn state(&self) -> State<'_, AppState> {
            self.tauri.state()
        }

        fn execute(&self, command: Command) -> keel_core::Executed {
            block_on(core_execute(self.state(), None, command)).unwrap()
        }

        fn project(&self, name: &str, key: &str) -> NodeId {
            let created = self
                .execute(Command::CreateProject {
                    name: name.to_owned(),
                    key_prefix: key.to_owned(),
                    workflow: None,
                })
                .created;
            let [ChangedEntity::Project(id)] = created[..] else {
                panic!("a project was created: {created:?}");
            };
            id
        }

        fn titles(&self, project: NodeId) -> Vec<String> {
            let under = Query::Items(ItemQuery {
                filter: Filter::Predicate(Predicate::Parent {
                    parent: Some(project),
                }),
                ..ItemQuery::default()
            });
            let answer = block_on(core_query(self.state(), None, under)).unwrap();
            let QueryResult::Items(items) = answer else {
                panic!("items: {answer:?}");
            };
            let mut titles: Vec<String> =
                items.rows.into_iter().map(|row| row.node.title).collect();
            titles.sort();
            titles
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.files.path().join(name);
            fs::write(&path, text).unwrap();
            path
        }

        fn plan(
            &self,
            path: &Path,
            project: NodeId,
            mapping: &[CsvPositionMapping],
        ) -> Result<CsvImportPreview, CommandError> {
            block_on(import_csv_plan(
                self.state(),
                path.to_path_buf(),
                project,
                mapping.to_vec(),
            ))
        }

        fn apply(
            &self,
            path: &Path,
            project: NodeId,
            mapping: &[CsvPositionMapping],
        ) -> Result<CsvImportOutcome, CommandError> {
            block_on(import_csv_apply(
                self.state(),
                path.to_path_buf(),
                project,
                mapping.to_vec(),
            ))
        }

        fn discard(&self) {
            block_on(import_csv_discard(self.state())).unwrap();
        }

        fn folder(&self) -> PathBuf {
            fs::read_dir(self.data.path().join("workspaces"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.tauri.state::<AppState>().close();
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tauri::async_runtime::block_on(future)
    }

    fn map(position: u32, column: &str, target: &str) -> CsvPositionMapping {
        CsvPositionMapping {
            position,
            column: column.to_owned(),
            target: target.to_owned(),
        }
    }

    /// The items of an answer that says they are written, and what it says failed.
    #[track_caller]
    fn imported(answer: Result<CsvImportOutcome, CommandError>) -> (u32, Executed, Option<String>) {
        let Ok(CsvImportOutcome::Imported {
            tasks,
            executed,
            failure,
        }) = answer
        else {
            panic!("an import: {answer:?}");
        };
        (tasks, *executed, failure)
    }

    #[track_caller]
    fn assert_conflict(result: Result<CsvImportOutcome, CommandError>, says: &str) {
        let Err(CommandError::Conflict { message }) = result else {
            panic!("a conflict: {result:?}");
        };
        assert!(message.contains(says), "{message}");
    }

    const NO_PREVIEW: &str = "there is no preview of this file with these columns";

    #[test]
    fn a_plan_answers_the_columns_the_rows_and_the_problems_and_writes_nothing() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file(
            "a.csv",
            "Summary,due,note\nFirst,2027-01-05,x\nSecond,soon,y\n",
        );

        let shown = app.plan(&path, alpha, &[]).unwrap();

        let kinds: Vec<_> = shown
            .columns
            .iter()
            .map(|column| (column.column.as_str(), column.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Summary", CsvColumnKind::Unmapped),
                ("due", CsvColumnKind::Fixed),
                ("note", CsvColumnKind::Unmapped),
            ]
        );
        assert_eq!((shown.row_total, shown.rows.len()), (2, 2));
        // No column is the title, and the second row's date is none.
        assert_eq!(shown.problem_total, 2);
        assert_eq!(shown.rows[1].problem_columns, ["due"]);
        assert_eq!(shown.rows[0].problem_columns, Vec::<String>::new());
        assert!(!shown.rows[1].has_row_problem);

        let mapped = app
            .plan(
                &path,
                alpha,
                &[map(0, "Summary", "title"), map(1, "due", "")],
            )
            .unwrap();
        assert_eq!(mapped.problem_total, 0);
        assert_eq!(mapped.columns[0].target.as_deref(), Some("title"));
        assert_eq!(mapped.columns[1].kind, CsvColumnKind::Ignored);
        assert_eq!(mapped.rows[0].values.title, "First");
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_plan_answers_the_priority_of_each_row() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title,Prio\nFirst,HIGH\nSecond,\n");

        let shown = app
            .plan(&path, alpha, &[map(1, "Prio", "priority")])
            .unwrap();

        let priorities: Vec<_> = shown.rows.iter().map(|row| row.values.priority).collect();
        assert_eq!(priorities, [Some(Priority::High), None]);
    }

    #[test]
    fn the_rows_and_problems_answered_are_capped_and_the_totals_are_not() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let long = "é".repeat(SHOWN_CHARS + 1);
        let row = format!("{long},soon\n");
        let path = app.file(
            "a.csv",
            &format!("title,due\n{}", row.repeat(SHOWN_PROBLEMS + 5)),
        );

        let shown = app.plan(&path, alpha, &[]).unwrap();

        assert_eq!(shown.rows.len(), SHOWN_ROWS);
        assert_eq!(shown.problems.len(), SHOWN_PROBLEMS);
        assert_eq!(shown.row_total, count(SHOWN_PROBLEMS + 5));
        assert_eq!(shown.problem_total, count(SHOWN_PROBLEMS + 5));
        assert_eq!(shown.rows[0].values.title, "é".repeat(SHOWN_CHARS) + "…");
    }

    #[test]
    fn a_row_keeps_its_problem_mark_when_its_problem_is_not_listed() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title,due\nTask,soon\n");
        // Mappings of columns the file does not have, which fill the listed problems with those
        // of the header.
        let mapping: Vec<_> = (0..SHOWN_PROBLEMS)
            .map(|at| map(900 + count(at), "none", "title"))
            .collect();

        let shown = app.plan(&path, alpha, &mapping).unwrap();

        assert_eq!(shown.problem_total, count(SHOWN_PROBLEMS + 1));
        assert!(shown.problems.iter().all(|problem| problem.row == 1));
        assert_eq!(shown.rows[0].problem_columns, ["due"]);
    }

    #[test]
    fn an_apply_imports_what_was_previewed_although_the_file_changed_since() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file(
            "a.csv",
            "title,description\nPreviewed,text\nAlso previewed,\n",
        );
        let shown = app.plan(&path, alpha, &[]).unwrap();
        assert_eq!(shown.row_total, 2);
        fs::write(&path, "title\nWritten later\nAnd another\nAnd a third\n").unwrap();

        let (tasks, _, failure) = imported(app.apply(&path, alpha, &[]));

        assert_eq!((tasks, failure), (2, None));
        assert_eq!(app.titles(alpha), ["Also previewed", "Previewed"]);
    }

    #[test]
    fn an_apply_tells_the_views_and_its_inverse_takes_the_items_away_again() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title,description\nOne,text\nTwo,\n");
        app.plan(&path, alpha, &[]).unwrap();

        let (_, executed, _) = imported(app.apply(&path, alpha, &[]));

        assert_eq!(executed.created.len(), 2);
        let command = serde_json::to_value(executed.command_id).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let change = loop {
            let found = app
                .changes
                .lock()
                .unwrap()
                .iter()
                .find(|change| change["command_id"] == command)
                .cloned();
            if let Some(change) = found {
                break change;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no core-changed for the import"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            change["entities"],
            serde_json::to_value(&executed.changed).unwrap()
        );

        // As the app's undo sends it: through JSON and `core_execute`.
        let sent = serde_json::to_value(executed.inverse.unwrap()).unwrap();
        app.execute(serde_json::from_value(sent).unwrap());
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_write_that_failed_and_is_there_all_the_same_is_answered_as_imported() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\nTwo\n");
        app.plan(&path, alpha, &[]).unwrap();
        app.state()
            .session()
            .unwrap()
            .with_core(|core| core.fail_next_command_append(true));

        let (tasks, executed, failure) = imported(app.apply(&path, alpha, &[]));

        assert_eq!(tasks, 2);
        let failure = failure.expect("the answer says what failed");
        assert!(failure.contains("an injected failure"), "{failure}");
        assert_eq!(app.titles(alpha), ["One", "Two"]);
        app.execute(executed.inverse.unwrap());
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_write_that_may_or_may_not_be_there_is_answered_as_unknown() {
        let app = App::new();
        let session = app.state().session().unwrap();

        let answer = outcome(
            &session,
            Err(KeelError::OutcomeUnknown("the disk is gone".to_owned())),
        );

        let Ok(CsvImportOutcome::Unknown { message }) = answer else {
            panic!("an unknown outcome: {answer:?}");
        };
        assert!(
            message.contains("the disk is gone") && message.contains("not known whether"),
            "{message}"
        );
        // A write that wrote nothing stays a failure.
        let refused = outcome(
            &session,
            Err(KeelError::Storage("the disk is full".to_owned())),
        );
        assert!(refused.is_err(), "{refused:?}");
    }

    #[test]
    fn a_write_that_closes_the_workspace_is_answered_as_closed_with_an_unknown_outcome() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\n");
        app.plan(&path, alpha, &[]).unwrap();
        fs::write(app.folder().join("workspace.json"), b"not a workspace").unwrap();
        app.state()
            .session()
            .unwrap()
            .with_core(|core| core.fail_next_command_append(true));

        let answer = app.apply(&path, alpha, &[]);

        let Err(CommandError::WorkspaceClosed {
            message,
            outcome_unknown,
        }) = answer
        else {
            panic!("a closed workspace: {answer:?}");
        };
        assert!(outcome_unknown, "{message}");
        assert!(message.contains("not known whether"), "{message}");
    }

    #[test]
    fn an_apply_without_the_preview_it_names_is_a_conflict_and_writes_nothing() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let beta = app.project("Beta", "BETA");
        let path = app.file("a.csv", "title\nOne\n");
        let other = app.file("b.csv", "title\nOne\n");

        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);

        app.plan(&path, alpha, &[]).unwrap();
        assert_conflict(app.apply(&other, alpha, &[]), NO_PREVIEW);
        assert_conflict(app.apply(&path, beta, &[]), NO_PREVIEW);
        assert_conflict(
            app.apply(&path, alpha, &[map(0, "title", "title")]),
            NO_PREVIEW,
        );
        app.discard();
        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);
        assert_eq!(app.titles(alpha), Vec::<String>::new());

        // A plan is used once.
        app.plan(&path, alpha, &[]).unwrap();
        app.apply(&path, alpha, &[]).unwrap();
        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);
        assert_eq!(app.titles(alpha), ["One"]);
    }

    #[test]
    fn a_plan_that_fails_drops_the_one_before_it() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\n");
        app.plan(&path, alpha, &[]).unwrap();

        let missing = app.files.path().join("gone.csv");
        let Err(CommandError::Storage { message }) = app.plan(&missing, alpha, &[]) else {
            panic!("a file that is not there is a storage error");
        };
        assert!(
            message.starts_with(&format!("cannot read {}: ", missing.display())),
            "{message}"
        );
        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);

        app.plan(&path, alpha, &[]).unwrap();
        let broken = app.file("broken.csv", "title\n\"open\n");
        assert!(matches!(
            app.plan(&broken, alpha, &[]),
            Err(CommandError::Validation { .. })
        ));
        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_change_since_the_preview_is_the_cores_conflict_and_writes_nothing() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\n");
        app.plan(&path, alpha, &[]).unwrap();
        app.project("Beta", "BETA");

        assert_conflict(
            app.apply(&path, alpha, &[]),
            "the workspace changed since the import was planned",
        );
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_switch_of_workspaces_drops_the_preview() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\n");
        app.plan(&path, alpha, &[]).unwrap();
        let home = app.state().session().unwrap().workspace_id();
        let other = app.state().create_workspace("Other").unwrap().id.unwrap();

        app.state().open_workspace(other).unwrap();
        app.state().open_workspace(home).unwrap();

        assert_conflict(app.apply(&path, alpha, &[]), NO_PREVIEW);
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }

    #[test]
    fn a_read_only_workspace_is_previewed_and_not_imported_into() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let path = app.file("a.csv", "title\nOne\n");
        let me = app.state().session().unwrap().author().person;
        app.state().close();
        keel_core::test_support::make_newer_than_this_build(
            &app.folder(),
            AuthorContext::new(me, Client::App),
        )
        .unwrap();
        app.state().retry();

        assert_eq!(app.plan(&path, alpha, &[]).unwrap().row_total, 1);
        let refused = app.apply(&path, alpha, &[]);

        assert!(
            matches!(refused, Err(CommandError::ReadOnly { .. })),
            "{refused:?}"
        );
        assert_eq!(app.titles(alpha), Vec::<String>::new());
    }
}

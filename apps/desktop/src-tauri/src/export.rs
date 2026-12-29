//! The Tauri commands that export the workspace, or one project, to a file
//! (`docs/export-format.md`). What the file holds is the core's answer (`Core::export_json`,
//! `Core::export_csv`); what is deleted is not in it.
//!
//! An export is a call on the open workspace like any other: it reads the core the app has open,
//! so it works on a read-only workspace and writes nothing to it. The calls made while the core
//! builds the export of a large workspace wait for it.
//!
//! No file is written into the folder of the open workspace, as no backup is: the export could
//! replace one of the workspace's own files.
//!
//! Each command names the workspace it is meant for. The UI reads it before the save dialog, and
//! a switch can finish while that dialog is open, so a call for a workspace that is no longer the
//! open one is refused before anything is read or written.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use keel_core::{ExportScope, IdSource, KeelError, NodeId, SystemIdSource, WorkspaceId};
use tauri::State;

use crate::commands::{CommandError, require_workspace};
use crate::state::{AppState, Session};
use crate::workspaces::run;

/// Writes the workspace `workspace`, or its project `project`, as JSON to `path`, replacing a
/// file that is there: the save dialog that names `path` asks about that before it answers. A
/// `path` in the workspace folder is refused, and so is a `workspace` that is no longer the open
/// one (`workspace_changed`). It works on a read-only workspace.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn export_json(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    path: PathBuf,
    project: Option<NodeId>,
) -> Result<(), CommandError> {
    export(state, workspace, path, move |session| {
        let export = session
            .export_json(ExportScope {
                project,
                include_deleted: false,
            })
            .map_err(|error| session.classify(error))?;
        let mut json =
            serde_json::to_string_pretty(&export).map_err(|error| CommandError::Other {
                message: format!("cannot write the export as JSON: {error}"),
            })?;
        json.push('\n');
        Ok(json)
    })
    .await
}

/// Writes the items of the project `project` as CSV to `path`, as `export_json` writes its
/// file.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn export_csv(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    path: PathBuf,
    project: NodeId,
) -> Result<(), CommandError> {
    export(state, workspace, path, move |session| {
        session
            .export_csv(project)
            .map_err(|error: KeelError| session.classify(error))
    })
    .await
}

/// Writes the text `read` gives of the open workspace to `path`, when that is `workspace`. The
/// session is taken once, so a switch that happens meanwhile leaves the export on the workspace it
/// was checked against, and is held until the file is there, so what closes the workspace waits
/// for the whole export.
async fn export(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    path: PathBuf,
    read: impl FnOnce(&Session) -> Result<String, CommandError> + Send + 'static,
) -> Result<(), CommandError> {
    run(state, move |state| {
        let session = state.session()?;
        require_workspace(&session, workspace)?;
        let unwritable = |error: io::Error| CommandError::Storage {
            message: format!("cannot write {}: {error}", path.display()),
        };
        if is_in(session.folder(), &path).map_err(unwritable)? {
            return Err(CommandError::Validation {
                message: format!(
                    "invalid: an export cannot be written into the workspace folder: {}",
                    path.display()
                ),
            });
        }
        let text = read(&session)?;
        replace_file(&path, &text).map_err(unwritable)
    })
    .await
}

/// Whether the folder `path` is in lies in the workspace folder `workspace`, by their canonical
/// paths. `Core::backup` refuses its destination by the same comparison, which the core does not
/// give to its callers.
fn is_in(workspace: &Path, path: &Path) -> io::Result<bool> {
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    Ok(fs::canonicalize(folder)?.starts_with(fs::canonicalize(workspace)?))
}

/// Puts `text` in the file at `path`, replacing one that is there. It is written and flushed to a
/// new file next to it, which is then moved over it, so a failure leaves what was there as it
/// was.
fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "it names no file",
        ));
    }
    let temporary = path.with_file_name(format!(
        ".keel-export-{}.tmp",
        SystemIdSource::new().next_v7()
    ));
    let mut file = File::create_new(&temporary)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let moved = written.and_then(|()| fs::rename(&temporary, path));
    if moved.is_err() {
        // The temporary file is this call's own; what is reported is why the export failed.
        let _ = fs::remove_file(&temporary);
    }
    moved
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use keel_core::{AuthorContext, ChangedEntity, Client, Command, NodeKind, Place};
    use tauri::Manager;
    use tauri::test::{MockRuntime, mock_app};

    use super::*;
    use crate::state::{Host, testdir::Dir};

    /// A mock app with a workspace open in a temporary data directory, and a temporary folder for
    /// the files it exports.
    struct App {
        tauri: tauri::App<MockRuntime>,
        data: Dir,
        out: Dir,
    }

    impl App {
        fn new() -> Self {
            let data = Dir::new();
            let app = mock_app();
            let state = AppState::new(Host {
                data_dir: Ok(data.path().to_path_buf()),
                attach: Box::new(drop),
                look_every: None,
            });
            state.run_start();
            app.manage(state);
            Self {
                tauri: app,
                data,
                out: Dir::new(),
            }
        }

        fn state(&self) -> State<'_, AppState> {
            self.tauri.state()
        }

        fn execute(&self, command: Command) -> Vec<ChangedEntity> {
            self.state()
                .session()
                .unwrap()
                .execute(command)
                .unwrap()
                .created
        }

        fn project(&self, name: &str, key: &str) -> NodeId {
            let created = self.execute(Command::CreateProject {
                name: name.to_owned(),
                key_prefix: key.to_owned(),
                workflow: None,
            });
            let [ChangedEntity::Project(id)] = created[..] else {
                panic!("a project was created: {created:?}");
            };
            id
        }

        fn task(&self, project: NodeId, title: &str) -> NodeId {
            let created = self.execute(Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: title.to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            });
            let [ChangedEntity::Item(id)] = created[..] else {
                panic!("an item was created: {created:?}");
            };
            id
        }

        /// The JSON the open workspace's own core exports, as a file holds it.
        fn core_json(&self, project: Option<NodeId>) -> String {
            let export = self.state().session().unwrap().with_core(|core| {
                core.export_json(ExportScope {
                    project,
                    include_deleted: false,
                })
                .unwrap()
            });
            serde_json::to_string_pretty(&export).unwrap() + "\n"
        }

        fn core_csv(&self, project: NodeId) -> String {
            self.state()
                .session()
                .unwrap()
                .with_core(|core| core.export_csv(project).unwrap())
        }

        fn file(&self, name: &str) -> PathBuf {
            self.out.path().join(name)
        }

        /// The names of what is in the folder of the exported files.
        fn written(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.out.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn open_workspace_id(&self) -> WorkspaceId {
            self.state().session().unwrap().workspace_id()
        }

        fn json(&self, path: &Path, project: Option<NodeId>) -> Result<(), CommandError> {
            let workspace = self.open_workspace_id();
            block_on(export_json(
                self.state(),
                workspace,
                path.to_path_buf(),
                project,
            ))
        }

        fn csv(&self, path: &Path, project: NodeId) -> Result<(), CommandError> {
            let workspace = self.open_workspace_id();
            block_on(export_csv(
                self.state(),
                workspace,
                path.to_path_buf(),
                project,
            ))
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

    #[test]
    fn the_json_of_the_workspace_is_what_the_core_exports_and_replaces_a_file() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        app.task(alpha, "Kept task");
        let gone = app.task(alpha, "Deleted task");
        app.state()
            .session()
            .unwrap()
            .execute(Command::DeleteItem { id: gone })
            .unwrap();
        app.project("Beta", "BETA");
        let path = app.file("all.json");
        fs::write(&path, "what was there").unwrap();

        app.json(&path, None).unwrap();

        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written, app.core_json(None));
        assert!(written.contains("Kept task") && written.contains("Beta"));
        assert!(!written.contains("Deleted task"));
        assert_eq!(app.written(), ["all.json"]);
    }

    #[test]
    fn the_json_of_a_project_holds_that_project_alone() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        app.task(alpha, "Of Alpha");
        let beta = app.project("Beta", "BETA");
        app.task(beta, "Of Beta");
        let path = app.file("alpha.json");

        app.json(&path, Some(alpha)).unwrap();

        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written, app.core_json(Some(alpha)));
        assert!(written.contains("Of Alpha") && !written.contains("Of Beta"));
    }

    #[test]
    fn the_csv_of_a_project_is_what_the_core_exports_and_replaces_a_file() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        app.task(alpha, "Of Alpha");
        let beta = app.project("Beta", "BETA");
        app.task(beta, "Of Beta");
        let path = app.file("alpha.csv");
        fs::write(&path, "what was there").unwrap();

        app.csv(&path, alpha).unwrap();

        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written, app.core_csv(alpha));
        assert!(written.starts_with('\u{feff}'));
        assert!(written.contains("Of Alpha") && !written.contains("Of Beta"));
        assert_eq!(app.written(), ["alpha.csv"]);
    }

    #[test]
    fn an_export_the_core_refuses_leaves_the_file_that_was_there() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        app.state()
            .session()
            .unwrap()
            .execute(Command::DeleteProject { id: alpha })
            .unwrap();
        let unknown = NodeId::from_uuid(uuid::Uuid::from_u128(
            0x018f_0000_0000_7000_8000_0000_0000_0001,
        ))
        .unwrap();
        let path = app.file("kept.csv");
        fs::write(&path, "what was there").unwrap();

        let deleted = app.csv(&path, alpha).unwrap_err();
        assert!(
            matches!(deleted, CommandError::Validation { .. }),
            "{deleted:?}"
        );
        for missing in [
            app.csv(&path, unknown).unwrap_err(),
            app.json(&path, Some(unknown)).unwrap_err(),
        ] {
            assert!(
                matches!(missing, CommandError::NotFound { .. }),
                "{missing:?}"
            );
        }

        assert_eq!(fs::read_to_string(&path).unwrap(), "what was there");
        assert_eq!(app.written(), ["kept.csv"]);
    }

    #[test]
    fn a_destination_in_the_workspace_folder_is_refused_and_its_files_stay_as_they_were() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let folder = app.folder();
        let manifest = folder.join("workspace.json");
        let before = fs::read(&manifest).unwrap();
        let below = folder.join("doc").join("all.json");

        for path in [&manifest, &below] {
            for error in [
                app.json(path, None).unwrap_err(),
                app.json(path, Some(alpha)).unwrap_err(),
                app.csv(path, alpha).unwrap_err(),
            ] {
                let CommandError::Validation { message } = &error else {
                    panic!("a destination in the workspace folder is refused: {error:?}");
                };
                assert_eq!(
                    message,
                    &format!(
                        "invalid: an export cannot be written into the workspace folder: {}",
                        path.display()
                    )
                );
            }
        }

        assert_eq!(fs::read(&manifest).unwrap(), before);
        assert!(!below.exists());
        for dir in [&folder, &folder.join("doc")] {
            assert!(
                fs::read_dir(dir).unwrap().all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".keel-export-")),
                "{}",
                dir.display()
            );
        }
        // As for a backup, only the folder of the workspace itself is refused.
        let beside = folder.parent().unwrap().join("beside.json");
        app.json(&beside, None).unwrap();
        assert!(beside.is_file());
    }

    #[test]
    fn a_file_that_cannot_be_written_is_named_and_nothing_is_left_behind() {
        let app = App::new();
        let taken = app.file("taken.json");
        fs::create_dir(&taken).unwrap();
        let nowhere = app.file("no such folder").join("all.json");

        for path in [&taken, &nowhere] {
            let error = app.json(path, None).unwrap_err();
            let CommandError::Storage { message } = &error else {
                panic!("a write that fails is a storage error: {error:?}");
            };
            assert!(
                message.starts_with(&format!("cannot write {}: ", path.display())),
                "{message}"
            );
        }

        assert!(taken.is_dir());
        assert_eq!(app.written(), ["taken.json"]);
    }

    /// Windows refuses to move a file over one that another program holds without letting it be
    /// deleted, while it would let that file be opened and emptied.
    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_neither_emptied_nor_replaced() {
        use std::os::windows::fs::OpenOptionsExt;

        const SHARE_READ_AND_WRITE: u32 = 0x1 | 0x2;
        let app = App::new();
        let path = app.file("held.json");
        fs::write(&path, "what was there").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_AND_WRITE)
            .open(&path)
            .unwrap();

        let error = app.json(&path, None).unwrap_err();

        assert!(matches!(error, CommandError::Storage { .. }), "{error:?}");
        drop(held);
        assert_eq!(fs::read_to_string(&path).unwrap(), "what was there");
        assert_eq!(app.written(), ["held.json"]);
    }

    #[test]
    fn an_export_for_a_workspace_that_was_left_is_refused_and_writes_no_file() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        let left = app.open_workspace_id();
        let second = app.state().create_workspace("Second").unwrap().id.unwrap();
        app.state().open_workspace(second).unwrap();

        for refused in [
            block_on(export_json(app.state(), left, app.file("all.json"), None)),
            block_on(export_csv(app.state(), left, app.file("alpha.csv"), alpha)),
        ] {
            assert_eq!(
                refused,
                Err(CommandError::WorkspaceChanged {
                    message: format!("the workspace {left} is no longer the open one"),
                })
            );
        }

        assert_eq!(app.written(), Vec::<String>::new());
    }

    #[test]
    fn a_read_only_workspace_is_exported() {
        let app = App::new();
        let alpha = app.project("Alpha", "ALPHA");
        app.task(alpha, "Of Alpha");
        let me = app.state().session().unwrap().author().person;
        app.state().close();
        keel_core::test_support::make_newer_than_this_build(
            &app.folder(),
            AuthorContext::new(me, Client::App),
        )
        .unwrap();
        app.state().retry();
        assert!(app.state().session().unwrap().info().unwrap().read_only);

        let json = app.file("all.json");
        let csv = app.file("alpha.csv");
        app.json(&json, None).unwrap();
        app.csv(&csv, alpha).unwrap();

        assert!(fs::read_to_string(&json).unwrap().contains("Of Alpha"));
        assert!(fs::read_to_string(&csv).unwrap().contains("Of Alpha"));
    }
}

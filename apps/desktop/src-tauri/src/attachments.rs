//! The Tauri commands for the files attached to a project or item. Attaching and reading the
//! content is the core's (`Core::store_blob`, `Command::AddAttachment`, `Core::open_attachment`);
//! removing a reference goes through `core_execute` like any other command.
//!
//! A stored blob is named by its hash and has no extension, so opening an attachment copies it
//! under its file name into a temporary folder of the app, never into the workspace folder, and
//! hands that copy to the system's default program. The path is passed to the program as it is; no
//! shell command is built from the file name.
//!
//! The name and the content of an attachment are whoever's added it, so opening is only for the
//! endings in [`OPENED_TYPES`]; any other name is refused before a copy is made, since the system
//! may run it. This holds for every attachment: the document does not say which device a
//! reference came from.
//!
//! Each command names the workspace it is meant for: the UI reads it before a file dialog, and a
//! switch can finish while that dialog is open.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use keel_core::{
    AttachmentContent, AttachmentRef, Executed, IdSource, KeelError, NodeId, Query, QueryResult,
    Sha256Hex, SystemIdSource, WorkspaceId, lies_in_workspace,
};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use crate::commands::{CommandError, require_workspace};
use crate::export::replace_file;
use crate::state::{AppState, Session};
use crate::workspaces::run;

/// The folder under the system's temporary directory that holds the opened copies.
const COPIES_DIR: &str = "keel-attachments";

/// The endings Open hands to the system's default program: documents, pictures, audio, video and
/// archives. What the system runs is not in it, and neither are HTML, SVG and the Microsoft Office
/// formats that can hold a macro (`.docm`, `.xls` and their like).
const OPENED_TYPES: &[&str] = &[
    "csv", "docx", "json", "log", "md", "odp", "ods", "odt", "pdf", "pptx", "rtf", "tsv", "txt",
    "xlsx", // documents
    "bmp", "gif", "heic", "jpeg", "jpg", "png", "tif", "tiff", "webp", // pictures
    "flac", "m4a", "mp3", "ogg", "wav", // audio
    "avi", "m4v", "mkv", "mov", "mp4", "webm", // video
    "7z", "zip", // archives
];

/// Stores the file at `path` and attaches it to `node`. Content the node already holds changes
/// nothing, which the answer says with an empty `change`.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn attachment_add(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    node: NodeId,
    path: PathBuf,
) -> Result<Executed, CommandError> {
    run(state, move |state| {
        let session = session_for(state, workspace)?;
        session
            .attach(node, &path)
            .map_err(|error| session.classify(error))
    })
    .await
}

/// Opens a copy of the attachment `sha256` of `node`, under its file name, with the system's
/// default program. Each call makes a new copy, so a program that still holds an earlier one
/// does not stand in the way. A file name that does not end in one of the types of documents,
/// pictures, audio, video and archives Keel opens is refused (`validation`), and nothing is
/// copied or started: the system may run it.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` and `AppHandle` by value only.
pub async fn attachment_open<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    node: NodeId,
    sha256: Sha256Hex,
) -> Result<(), CommandError> {
    run(state, move |state| {
        let session = session_for(state, workspace)?;
        let root = app
            .path()
            .temp_dir()
            .map_err(|error| CommandError::Storage {
                message: format!("there is no temporary folder: {error}"),
            })?
            .join(COPIES_DIR);
        open_with(&session, node, &sha256, &root, |copy| {
            let copy = copy
                .to_str()
                .ok_or_else(|| "its path is not text".to_owned())?;
            app.opener()
                .open_path(copy, None::<&str>)
                .map_err(|error| error.to_string())
        })
    })
    .await
}

/// Writes the content of the attachment `sha256` of `node` to `path`, replacing a file that is
/// there: the save dialog that names `path` asks about that before it answers. A `path` in the
/// workspace folder is refused.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn attachment_save(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    node: NodeId,
    sha256: Sha256Hex,
    path: PathBuf,
) -> Result<(), CommandError> {
    run(state, move |state| {
        let session = session_for(state, workspace)?;
        let unwritable = |error: io::Error| CommandError::Storage {
            message: format!("cannot write {}: {error}", path.display()),
        };
        if lies_in_workspace(session.folder(), &path).map_err(unwritable)? {
            return Err(CommandError::Validation {
                message: format!(
                    "invalid: an attachment cannot be saved into the workspace folder: {}",
                    path.display()
                ),
            });
        }
        let held = held_by(&session, node, &sha256)?;
        let content = content_of(&session, &held)?;
        replace_file(&path, content).map_err(unwritable)
    })
    .await
}

/// Which of `sha256s` the attachment store does not hold, so that the UI can say so before
/// anyone opens or saves them.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn attachment_missing(
    state: State<'_, AppState>,
    workspace: WorkspaceId,
    sha256s: Vec<Sha256Hex>,
) -> Result<Vec<Sha256Hex>, CommandError> {
    run(state, move |state| {
        let session = session_for(state, workspace)?;
        let mut missing = Vec::new();
        for sha256 in sha256s {
            let content = session
                .open_attachment(&sha256)
                .map_err(|error| session.classify(error))?;
            if matches!(content, AttachmentContent::Missing) {
                missing.push(sha256);
            }
        }
        Ok(missing)
    })
    .await
}

fn session_for(
    state: &AppState,
    workspace: WorkspaceId,
) -> Result<std::sync::Arc<Session>, CommandError> {
    let session = state.session()?;
    require_workspace(&session, workspace)?;
    Ok(session)
}

/// The reference `node`, an item or a project, keeps to the content `sha256`.
fn held_by(
    session: &Session,
    node: NodeId,
    sha256: &Sha256Hex,
) -> Result<AttachmentRef, CommandError> {
    let ask = |query: &Query| {
        session
            .query(query)
            .map_err(|error| session.classify(error))
    };
    let mut found = match ask(&Query::GetItem {
        id: node,
        include_deleted: false,
    })? {
        QueryResult::Item(Some(detail)) => Some(detail.node),
        _ => None,
    };
    if found.is_none()
        && let QueryResult::Project(Some(project)) = ask(&Query::GetProject { id: node })?
    {
        found = Some(*project);
    }
    found
        .and_then(|node| {
            node.attachments
                .into_iter()
                .find(|held| held.sha256 == *sha256)
        })
        .ok_or_else(|| {
            KeelError::NotFound {
                entity: "attachment",
                id: sha256.to_string(),
            }
            .into()
        })
}

fn content_of(session: &Session, held: &AttachmentRef) -> Result<File, CommandError> {
    match session
        .open_attachment(&held.sha256)
        .map_err(|error| session.classify(error))?
    {
        AttachmentContent::Present(content) => Ok(content),
        AttachmentContent::Missing => Err(KeelError::NotFound {
            entity: "attachment content",
            id: held.sha256.to_string(),
        }
        .into()),
    }
}

/// Refuses a name the system may run. `name` is the copy's, so that what is judged is what the
/// system sees: its last ending, with the dots and spaces Windows drops already gone.
fn require_opened_type(name: &str) -> Result<(), CommandError> {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    if ending.is_some_and(|ending| {
        OPENED_TYPES
            .iter()
            .any(|opened| ending.eq_ignore_ascii_case(opened))
    }) {
        return Ok(());
    }
    let refused = ending.map_or_else(
        || "a file without a type".to_owned(),
        |ending| format!(".{ending} files"),
    );
    Err(CommandError::Validation {
        message: format!(
            "invalid: Keel does not open {refused}, which may run a program. Use Save as… to \
             keep a copy"
        ),
    })
}

/// Copies the attachment into a folder of its own under `root` and hands the copy to `launch`.
/// A name that may be run is refused first. A copy that could not be made or launched is removed
/// again.
fn open_with(
    session: &Session,
    node: NodeId,
    sha256: &Sha256Hex,
    root: &Path,
    launch: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), CommandError> {
    let held = held_by(session, node, sha256)?;
    let name = safe_file_name(&held.file_name);
    require_opened_type(&name)?;
    let mut content = content_of(session, &held)?;
    let folder = root.join(SystemIdSource::new().next_v7().to_string());
    let copy = folder.join(name);
    let failed = |reason: String| CommandError::Storage {
        message: format!("cannot open {}: {reason}", held.file_name),
    };
    let opened = fs::create_dir_all(&folder)
        .and_then(|()| File::create_new(&copy))
        .and_then(|mut file| io::copy(&mut content, &mut file))
        .map_err(|error| failed(error.to_string()))
        .and_then(|_| launch(&copy).map_err(failed));
    if opened.is_err() {
        // Both are this call's own; what is reported is why the attachment did not open.
        let _ = fs::remove_file(&copy);
        let _ = fs::remove_dir(&folder);
    }
    opened
}

/// `name` as a file name Windows takes as it stands, so that the copy lands in the folder it is
/// meant for: a reference's name only rules out path separators, and names such as `..`,
/// `C:x` or `CON` would lead elsewhere. A name Windows accepts is kept.
fn safe_file_name(name: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    safe.truncate(safe.trim_end_matches(['.', ' ']).len());
    if safe.is_empty() {
        return "attachment".to_owned();
    }
    let stem = safe
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port)
            .is_some_and(|number| matches!(number.as_bytes(), [b'0'..=b'9']))
    });
    if device { format!("_{safe}") } else { safe }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use keel_core::{ChangedEntity, Command, MAX_ATTACHMENT_BYTES, NodeKind, Place};
    use tauri::async_runtime::block_on;
    use tauri::test::{MockRuntime, mock_app};

    use super::*;
    use crate::state::{Host, testdir::Dir};

    /// A mock app with a workspace open in a temporary data directory, a task in it, and a
    /// temporary folder for the files the test makes.
    struct App {
        tauri: tauri::App<MockRuntime>,
        task: NodeId,
        project: NodeId,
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
            let session = app.state::<AppState>().session().unwrap();
            let created = |command| session.execute(command).unwrap().created;
            let [ChangedEntity::Project(project)] = created(Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: None,
            })[..] else {
                panic!("a project was created");
            };
            let [ChangedEntity::Item(task)] = created(Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "Task".to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            })[..] else {
                panic!("an item was created");
            };
            Self {
                tauri: app,
                task,
                project,
                data,
                out: Dir::new(),
            }
        }

        fn state(&self) -> State<'_, AppState> {
            self.tauri.state()
        }

        fn session(&self) -> std::sync::Arc<Session> {
            self.state().session().unwrap()
        }

        fn workspace(&self) -> WorkspaceId {
            self.session().workspace_id()
        }

        /// A file in the test's folder.
        fn file(&self, name: &str, content: &[u8]) -> PathBuf {
            let path = self.out.path().join(name);
            fs::write(&path, content).unwrap();
            path
        }

        fn add(&self, path: PathBuf) -> Result<Executed, CommandError> {
            block_on(attachment_add(
                self.state(),
                self.workspace(),
                self.task,
                path,
            ))
        }

        /// Attaches a new file and gives the hash its reference names.
        fn attached(&self, name: &str, content: &[u8]) -> Sha256Hex {
            self.add(self.file(name, content)).unwrap();
            let held = self.attachments(self.task);
            held.iter()
                .find(|held| held.file_name == name)
                .unwrap()
                .sha256
                .clone()
        }

        fn attachments(&self, node: NodeId) -> Vec<AttachmentRef> {
            let session = self.session();
            match session
                .query(&Query::GetItem {
                    id: node,
                    include_deleted: false,
                })
                .unwrap()
            {
                QueryResult::Item(Some(detail)) => detail.node.attachments,
                _ => match session.query(&Query::GetProject { id: node }).unwrap() {
                    QueryResult::Project(Some(project)) => project.attachments,
                    other => panic!("no such node: {other:?}"),
                },
            }
        }

        fn blob(&self, sha256: &Sha256Hex) -> PathBuf {
            let (shard, rest) = sha256.as_str().split_at(2);
            self.session()
                .folder()
                .join("attachments")
                .join("sha256")
                .join(shard)
                .join(rest)
        }

        /// Opens through `open_with` with a launcher that records what it was given.
        fn open(&self, sha256: &Sha256Hex, root: &Path) -> Result<PathBuf, CommandError> {
            let mut launched = None;
            open_with(&self.session(), self.task, sha256, root, |copy| {
                launched = Some(copy.to_path_buf());
                Ok(())
            })?;
            Ok(launched.expect("the copy was launched"))
        }

        /// Gives the reference to `sha256` another file name, one that need not be a name a file
        /// of this system can have, as a reference from elsewhere can.
        fn rename(&self, sha256: &Sha256Hex, file_name: &str) {
            self.session()
                .execute(Command::RemoveAttachment {
                    node: self.task,
                    sha256: sha256.clone(),
                })
                .unwrap();
            self.session()
                .execute(Command::AddAttachment {
                    node: self.task,
                    sha256: sha256.clone(),
                    file_name: file_name.to_owned(),
                    media_type: "text/plain".to_owned(),
                })
                .unwrap();
        }

        fn save(&self, sha256: &Sha256Hex, path: PathBuf) -> Result<(), CommandError> {
            block_on(attachment_save(
                self.state(),
                self.workspace(),
                self.task,
                sha256.clone(),
                path,
            ))
        }

        fn missing(&self, sha256s: &[&Sha256Hex]) -> Vec<Sha256Hex> {
            let sha256s = sha256s.iter().map(|&one| one.clone()).collect();
            block_on(attachment_missing(self.state(), self.workspace(), sha256s)).unwrap()
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.state().close();
        }
    }

    /// The names of the entries of `folder`, sorted.
    fn entries(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn adding_stores_the_content_and_attaches_it_by_the_name_of_the_file() {
        let app = App::new();
        let executed = app.add(app.file("notes.txt", b"hello")).unwrap();

        let [held] = &app.attachments(app.task)[..] else {
            panic!("one attachment");
        };
        assert_eq!(held.file_name, "notes.txt");
        assert_eq!(held.size, 5);
        assert_eq!(held.media_type, "text/plain");
        assert_eq!(fs::read(app.blob(&held.sha256)).unwrap(), b"hello");
        assert!(executed.change.is_some());
        assert_eq!(executed.changed, [ChangedEntity::Item(app.task)]);
        assert_eq!(
            executed.inverse,
            Some(Command::RemoveAttachment {
                node: app.task,
                sha256: held.sha256.clone(),
            })
        );
    }

    #[test]
    fn adding_content_the_node_holds_changes_nothing() {
        let app = App::new();
        app.attached("notes.txt", b"hello");

        let executed = app.add(app.file("copy.txt", b"hello")).unwrap();
        assert!(executed.change.is_none());
        assert_eq!(app.attachments(app.task).len(), 1);
    }

    #[test]
    fn a_file_attached_although_the_write_failed_is_answered_as_made() {
        let app = App::new();
        app.session()
            .with_core(|core| core.fail_next_command_append(true));

        let error = app.add(app.file("notes.txt", b"hello")).unwrap_err();

        let CommandError::Recovered { executed, .. } = error else {
            panic!("a recovered write: {error:?}");
        };
        assert_eq!(executed.changed, [ChangedEntity::Item(app.task)]);
        assert_eq!(app.attachments(app.task).len(), 1);
        app.session().execute(executed.inverse.unwrap()).unwrap();
        assert_eq!(app.attachments(app.task), [] as [AttachmentRef; 0]);
    }

    #[test]
    fn a_file_over_the_limit_is_refused_with_the_cores_reason() {
        let app = App::new();
        let path = app.out.path().join("big.bin");
        File::create(&path)
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES + 1)
            .unwrap();

        let error = app.add(path).unwrap_err();
        assert_eq!(
            error,
            CommandError::Validation {
                message: format!(
                    "invalid: the file is larger than the {MAX_ATTACHMENT_BYTES} bytes an \
                     attachment can have"
                ),
            }
        );
        assert_eq!(app.attachments(app.task), [] as [AttachmentRef; 0]);
    }

    #[test]
    fn a_call_for_another_workspace_is_refused_and_does_nothing() {
        let app = App::new();
        let other: WorkspaceId = "018f0000-0000-7000-8000-000000000099".parse().unwrap();
        let path = app.file("notes.txt", b"hello");

        let error = block_on(attachment_add(app.state(), other, app.task, path)).unwrap_err();
        assert!(matches!(error, CommandError::WorkspaceChanged { .. }));
        assert_eq!(app.attachments(app.task), [] as [AttachmentRef; 0]);
        assert!(
            !app.session()
                .folder()
                .join("attachments")
                .join("sha256")
                .exists()
        );
    }

    #[test]
    fn opening_copies_the_content_under_its_file_name_and_launches_the_copy() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let root = app.out.path().join("opened");

        let first = app.open(&sha256, &root).unwrap();
        assert_eq!(first.file_name().unwrap(), "notes.txt");
        assert!(first.starts_with(&root));
        assert_eq!(fs::read(&first).unwrap(), b"hello");
        // What a program writes to the copy stays out of the attachment.
        fs::write(&first, b"edited").unwrap();
        let second = app.open(&sha256, &root).unwrap();
        assert_ne!(second, first);
        assert_eq!(fs::read(&second).unwrap(), b"hello");
        assert_eq!(fs::read(app.blob(&sha256)).unwrap(), b"hello");
    }

    #[test]
    fn a_copy_that_cannot_be_launched_is_removed_and_reported() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let root = app.out.path().join("opened");

        let error = open_with(&app.session(), app.task, &sha256, &root, |_| {
            Err("no program opens it".to_owned())
        })
        .unwrap_err();
        assert_eq!(
            error,
            CommandError::Storage {
                message: "cannot open notes.txt: no program opens it".to_owned(),
            }
        );
        assert_eq!(entries(&root), Vec::<String>::new());
    }

    #[test]
    fn opening_content_the_store_lost_launches_nothing() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        fs::remove_file(app.blob(&sha256)).unwrap();
        let root = app.out.path().join("opened");

        let error = app.open(&sha256, &root).unwrap_err();
        assert!(
            matches!(&error, CommandError::NotFound { entity, .. } if entity == "attachment content"),
            "{error:?}"
        );
        assert!(!root.exists());
        // The command itself refuses it the same way, before it starts any program.
        let error = block_on(attachment_open(
            app.tauri.handle().clone(),
            app.state(),
            app.workspace(),
            app.task,
            sha256,
        ))
        .unwrap_err();
        assert!(matches!(error, CommandError::NotFound { .. }), "{error:?}");
    }

    #[test]
    fn a_project_keeps_attachments_that_can_be_saved() {
        let app = App::new();
        let path = app.file("plan.pdf", b"plan");
        block_on(attachment_add(
            app.state(),
            app.workspace(),
            app.project,
            path,
        ))
        .unwrap();
        let sha256 = app.attachments(app.project)[0].sha256.clone();
        let saved = app.out.path().join("saved.pdf");

        block_on(attachment_save(
            app.state(),
            app.workspace(),
            app.project,
            sha256,
            saved.clone(),
        ))
        .unwrap();
        assert_eq!(fs::read(saved).unwrap(), b"plan");
    }

    #[test]
    fn saving_writes_the_content_over_a_file_that_is_there() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let target = app.file("elsewhere.txt", b"old");

        app.save(&sha256, target.clone()).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"hello");
        assert_eq!(entries(app.out.path()), ["elsewhere.txt", "notes.txt"]);
    }

    #[test]
    fn saving_into_the_workspace_folder_or_content_that_is_lost_writes_nothing() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let inside = app.session().folder().join("notes.txt");
        assert!(inside.starts_with(app.data.path()));

        let error = app.save(&sha256, inside.clone()).unwrap_err();
        assert!(
            matches!(error, CommandError::Validation { .. }),
            "{error:?}"
        );
        assert!(!inside.exists());

        fs::remove_file(app.blob(&sha256)).unwrap();
        let target = app.file("kept.txt", b"old");
        let error = app.save(&sha256, target.clone()).unwrap_err();
        assert!(matches!(error, CommandError::NotFound { .. }), "{error:?}");
        assert_eq!(fs::read(&target).unwrap(), b"old");
    }

    #[test]
    fn content_no_node_refers_to_is_not_an_attachment_of_it() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let target = app.out.path().join("saved.txt");

        let error = block_on(attachment_save(
            app.state(),
            app.workspace(),
            app.project,
            sha256,
            target.clone(),
        ))
        .unwrap_err();
        assert!(
            matches!(&error, CommandError::NotFound { entity, .. } if entity == "attachment"),
            "{error:?}"
        );
        assert!(!target.exists());
    }

    #[test]
    fn missing_names_the_content_the_store_does_not_hold() {
        let app = App::new();
        let kept = app.attached("kept.txt", b"kept");
        let lost = app.attached("lost.txt", b"lost");
        assert_eq!(app.missing(&[&kept, &lost]), []);

        fs::remove_file(app.blob(&lost)).unwrap();
        assert_eq!(app.missing(&[&kept, &lost]), [lost]);
    }

    #[test]
    fn a_name_windows_would_read_as_something_else_is_changed_for_the_copy() {
        for (name, safe) in [
            ("report.final.pdf", "report.final.pdf"),
            ("Übersicht 2026 (1).xlsx", "Übersicht 2026 (1).xlsx"),
            (".gitignore", ".gitignore"),
            ("console.log", "console.log"),
            ("COM10.txt", "COM10.txt"),
            ("..", "attachment"),
            (". .", "attachment"),
            ("C:evil.exe", "C_evil.exe"),
            ("a\\b/c", "a_b_c"),
            ("what?<>|*\"\n.txt", "what_______.txt"),
            ("tool.exe. ", "tool.exe"),
            ("CON", "_CON"),
            ("nul.tar.gz", "_nul.tar.gz"),
            ("com1 .txt", "_com1 .txt"),
            ("LPT9", "_LPT9"),
        ] {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn an_attachment_with_a_name_that_leaves_the_folder_is_copied_inside_it() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        app.rename(&sha256, "C:notes.txt");
        let root = app.out.path().join("opened");

        let copy = app.open(&sha256, &root).unwrap();
        assert_eq!(copy.file_name().unwrap(), "C_notes.txt");
        assert_eq!(copy.parent().unwrap().parent().unwrap(), root);
        assert_eq!(fs::read(copy).unwrap(), b"hello");
    }

    #[test]
    fn a_file_the_system_may_run_is_neither_copied_nor_launched() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let root = app.out.path().join("opened");

        for (name, refused) in [
            ("setup.exe", ".exe files"),
            ("run.BAT", ".BAT files"),
            ("tool.cmd", ".cmd files"),
            ("shortcut.lnk", ".lnk files"),
            ("install.msi", ".msi files"),
            ("script.ps1", ".ps1 files"),
            ("macros.xlsm", ".xlsm files"),
            ("page.html", ".html files"),
            (".exe", ".exe files"),
            // Two endings: the last one is the type.
            ("invoice.pdf.exe", ".exe files"),
            // Windows drops the dots and spaces at the end.
            ("setup.exe.", ".exe files"),
            ("setup.exe . . ", ".exe files"),
            ("invoice.txt.scr...", ".scr files"),
            ("setup.exe\u{a0}", ".exe\u{a0} files"),
            ("README", "a file without a type"),
            ("..", "a file without a type"),
        ] {
            app.rename(&sha256, name);
            let expected = CommandError::Validation {
                message: format!(
                    "invalid: Keel does not open {refused}, which may run a program. Use Save \
                     as… to keep a copy"
                ),
            };

            let error = app.open(&sha256, &root).unwrap_err();
            assert_eq!(error, expected, "{name:?}");
            assert!(!root.exists(), "{name:?}");
            // The command itself, which the UI calls, refuses it before it starts any program.
            let error = block_on(attachment_open(
                app.tauri.handle().clone(),
                app.state(),
                app.workspace(),
                app.task,
                sha256.clone(),
            ))
            .unwrap_err();
            assert_eq!(error, expected, "{name:?}");
        }
    }

    #[test]
    fn a_document_is_opened_whatever_its_name_holds_before_the_last_ending() {
        let app = App::new();
        let sha256 = app.attached("notes.txt", b"hello");
        let root = app.out.path().join("opened");

        for (name, copied) in [
            ("report.final.PDF", "report.final.PDF"),
            ("tool.exe.pdf", "tool.exe.pdf"),
            ("photo.jpg . ", "photo.jpg"),
            ("sheet.xlsx", "sheet.xlsx"),
            ("backup.zip", "backup.zip"),
        ] {
            app.rename(&sha256, name);
            let copy = app.open(&sha256, &root).unwrap();
            assert_eq!(copy.file_name().unwrap(), copied, "{name:?}");
        }
    }
}

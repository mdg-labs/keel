//! Creating a workspace, where workspaces live on this machine, which ones a data folder
//! holds, and making one from a backup.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use keel_domain::{
    Audit, Clock, IdSourceExt, Person, PersonKind, SYSTEM_PERSON, SystemClock, WorkspaceId,
    default_workflow_template,
};
use keel_store::{CURRENT_SCHEMA_VERSION, RestoreStage, restore_workspace};
use serde::{Deserialize, Serialize};

use super::{Env, Plan, Step, check_name};
use crate::error::{
    Candidate, Candidates, KeelError, MAX_CANDIDATES, ResolveKind, ValidationError,
};

/// The person who creates a workspace: its first human person, who is also the author of the
/// creation. Their ID is the person the creating process writes as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPerson {
    pub display_name: String,
    pub email: Option<String>,
}

/// The one commit that creates a workspace: it names the workspace and writes its first person
/// and its default workflow. Everything is checked here, before the workspace folder exists.
pub(crate) fn plan_create(
    env: &Env,
    workspace: WorkspaceId,
    name: &str,
    first: &NewPerson,
) -> Result<Plan, KeelError> {
    check_name(workspace, name, env.at, env.by)?;
    if env.by == SYSTEM_PERSON {
        return Err(ValidationError::SystemPerson.into());
    }
    let person = Person {
        id: env.by,
        kind: PersonKind::Human,
        display_name: first.display_name.clone(),
        email: first.email.clone(),
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    person.validate().map_err(ValidationError::from)?;
    if let Some(email) = &person.email {
        Person::validate_email(email).map_err(ValidationError::from)?;
    }
    let workflow =
        default_workflow_template(env.ids.next_id(), env.ids, Audit::created(env.at, env.by));
    Ok(Plan {
        name: "create_workspace",
        steps: vec![
            Step::RenameWorkspace {
                name: name.to_owned(),
            },
            Step::PutPerson(person),
            Step::PutWorkflow(workflow),
        ],
        inverse: None,
    })
}

/// The folder that holds this user's workspaces, the same for the app, the CLI and the MCP
/// server (ADR-0014, Q22): `KEEL_DATA_DIR` when it is set and not empty; otherwise `Keel` in the
/// platform's data directory (`%APPDATA%` on Windows, `XDG_DATA_HOME` or `~/.local/share`
/// elsewhere; a relative `XDG_DATA_HOME` is invalid by the XDG Base Directory specification and
/// is ignored).
///
/// It only computes a path: nothing is created, opened or listed.
///
/// # Errors
///
/// [`KeelError::Storage`] when `KEEL_DATA_DIR` is not set and the platform's data directory
/// cannot be told from the environment.
pub fn default_data_dir() -> Result<PathBuf, KeelError> {
    default_data_dir_with(|name| std::env::var_os(name))
}

/// [`default_data_dir`] for the environment `var` reads, so the lookup can be checked without
/// changing the process's own environment.
///
/// # Errors
///
/// See [`default_data_dir`].
pub fn default_data_dir_with(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, KeelError> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    if let Some(dir) = set("KEEL_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let (platform_dir, hint) = if cfg!(windows) {
        (set("APPDATA").map(PathBuf::from), "APPDATA")
    } else {
        let share = set("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local").join("share")));
        (share, "XDG_DATA_HOME or HOME")
    };
    platform_dir.map(|dir| dir.join("Keel")).ok_or_else(|| {
        KeelError::Storage(format!(
            "the data folder cannot be told: {hint} is not set; set KEEL_DATA_DIR"
        ))
    })
}

/// The folder of a data folder that holds one folder per workspace (ADR-0014).
const WORKSPACES_DIR: &str = "workspaces";

/// One workspace folder of a data folder, as [`list_workspaces`] found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WorkspaceSummary {
    /// The workspace, from the folder's `workspace.json`: the folder is not necessarily named
    /// after it. `None` when that file cannot be read (see `problem`).
    pub id: Option<WorkspaceId>,
    /// The workspace folder, to open it with [`Core::open`](crate::Core::open).
    pub dir: PathBuf,
    /// The workspace's name. `None` when the workspace cannot be read (see `problem`), and when
    /// its document has no workspace row yet.
    pub name: Option<String>,
    /// Whether [`Core::open`](crate::Core::open) opens it read-only: a newer Keel wrote the
    /// document, or `damaged_snapshot` has a reason.
    pub read_only: bool,
    /// What to tell the person when the newest snapshot is damaged or of another workspace, so
    /// that the workspace is read from an older one: the files, and that changes may be missing
    /// ([`Core::damaged_snapshot_notice`](crate::Core::damaged_snapshot_notice)). Absent for
    /// any other workspace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged_snapshot: Option<String>,
    /// Why the folder cannot be read as a workspace, in words to show a person; `None` for a
    /// workspace that can be opened. A workspace with a problem has no name, and it may not open.
    pub problem: Option<String>,
}

/// The workspaces of the data folder `data_dir`, found in `<data_dir>/workspaces/<folder>/`
/// (ADR-0014), with their name and state, without opening any of them: the listing is a read.
/// It takes no peer slot, no lock and no lock file, runs no migration, repair, compaction or
/// index rebuild, and creates, changes and removes nothing, so a workspace that another process
/// has open is listed without making that process wait or fail, and that process keeps writing
/// and compacting. A workspace that is being written meanwhile is listed with the name it
/// had at one moment, or with a `problem`, never with a name from a half-finished compaction.
/// The `keel-store` module `peek` has the details of the read.
///
/// What each folder under `workspaces/` becomes:
///
/// - A folder that holds a `workspace.json` is a workspace. Its name comes from its document,
///   `read_only` is set when the document is newer than this Keel understands (the rule
///   [`Core::open`](crate::Core::open) opens a newer document read-only by; the listing does not
///   tell whether an older build would hold an older one back from being migrated, which opens
///   read-only too). `read_only` and `damaged_snapshot` are set when the newest snapshot is
///   damaged or of another workspace and an older one loads, as `Core::open` then reads that one;
///   the name is the older state's, and is missing when that state has no workspace row.
///   `problem` is set when the folder
///   cannot be read: a `workspace.json` that is malformed, larger than 64 KiB or of a newer
///   format, a document that does not load, a file that cannot be read, or a link inside the
///   workspace. One workspace with a problem never hides the others.
/// - A folder with no `workspace.json` is skipped when it is positively not a workspace yet: it
///   is empty, carries the marker of an unfinished creation (`workspace.creating`), or holds
///   nothing but what a creation writes before that marker. A folder with no `workspace.json`
///   that holds anything else is listed with a `problem`.
/// - A link (a symbolic link or a junction) is listed with a `problem` and never followed.
/// - A file is skipped.
///
/// A missing `workspaces/` folder, and a missing `data_dir`, give an empty list. The order is
/// by name, compared as text in byte order (so an uppercase letter sorts before a lowercase
/// one), then by ID, then by folder; a workspace with no name sorts after the named ones.
///
/// # Errors
///
/// [`KeelError::Storage`] when `workspaces/` exists and cannot be listed: it is a file or a link,
/// or the file system refuses it. That is an error and not an empty list, so a folder that is
/// there but unreadable is not mistaken for a data folder with no workspaces.
pub fn list_workspaces(data_dir: &Path) -> Result<Vec<WorkspaceSummary>, KeelError> {
    let root = data_dir.join(WORKSPACES_DIR);
    let unreadable = |why: &dyn std::fmt::Display| {
        KeelError::Storage(format!(
            "cannot list the workspaces in {}: {why}",
            root.display()
        ))
    };
    match fs::symlink_metadata(&root) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(unreadable(&"it is a link; links are not followed"));
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(unreadable(&err)),
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(&root).map_err(|err| unreadable(&err))? {
        let entry = entry.map_err(|err| unreadable(&err))?;
        let dir = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            // Removed since the listing.
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                found.push(unlisted(dir, format!("cannot read the folder: {err}")));
                continue;
            }
        };
        if kind.is_symlink() {
            found.push(unlisted(
                dir,
                "the folder is a link; links are not followed".to_owned(),
            ));
        } else if kind.is_dir()
            && let Some(peek) = keel_store::peek_workspace(&dir)
        {
            found.push(WorkspaceSummary {
                id: peek.id,
                dir,
                name: peek.name,
                read_only: peek.read_only,
                damaged_snapshot: peek.damaged_snapshot,
                problem: peek.problem,
            });
        }
    }
    found.sort_by(|a, b| {
        (a.name.is_none(), &a.name, a.id, &a.dir).cmp(&(b.name.is_none(), &b.name, b.id, &b.dir))
    });
    Ok(found)
}

/// The workspace of `data_dir` that `text` names, for a client that opens one of the user's
/// workspaces without being told its folder (the CLI and the MCP server).
///
/// `text` is the ID of the workspace or its name; it is trimmed, and compared ignoring case
/// (Unicode lower-casing). A text that is the ID of a workspace names it; otherwise the
/// workspaces whose name it is are the candidates, and one candidate is chosen. A blank text is
/// no text. Without a text the choice is the only workspace there is.
///
/// Everything else is an error that says what is available (at most [`MAX_CANDIDATES`], with
/// their number), and each combination has one:
///
/// * No workspace in the data folder: [`ValidationError::NoWorkspace`].
/// * A text that names none while a workspace is read from an older snapshot (it has a
///   `damaged_snapshot`): [`ValidationError::WorkspaceNameUnknown`], whatever that workspace is
///   named now, because the name may have been given in what its older state lacks. It lists
///   those workspaces first.
/// * A text that names none otherwise: [`ValidationError::NoMatch`]; one that names several workspaces
///   (several names, or one name in several workspaces): [`ValidationError::Ambiguous`].
/// * Several workspaces and no text: [`ValidationError::WorkspaceNotChosen`], unless they are all
///   one workspace ID in several folders (see below).
/// * A workspace ID that more than one folder of the data folder holds (a workspace folder that
///   was copied): [`ValidationError::WorkspaceCopied`], which names the folders. It is raised
///   for a text that is the ID, for a name that one of the copies has, even when the other
///   copies are named otherwise, and without a text when the copies are all there is. It comes before any other error for the
///   matched workspaces, so a text that matches a copied pair and a third workspace of the same
///   name is refused, and a copy with a `problem` still counts as a folder that holds the ID.
///   Without a text, a copied pair next to other workspaces is
///   [`ValidationError::WorkspaceNotChosen`], which lists them all. A workspace that is not
///   matched by the text is not looked at: a copied pair does not stop another workspace from
///   being chosen by its name or its ID.
/// * The chosen workspace has a `problem`: [`ValidationError::WorkspaceUnreadable`], with the
///   `problem` [`list_workspaces`] reported. A workspace with a problem counts as a workspace
///   when there is no text, and is chosen only by its ID.
///
/// Nothing is created, opened or changed: the choice is made from [`list_workspaces`], which is
/// a read.
///
/// # Errors
///
/// Those above, and [`KeelError::Storage`] when the workspaces cannot be listed.
pub fn choose_workspace(
    data_dir: &Path,
    text: Option<&str>,
) -> Result<WorkspaceSummary, KeelError> {
    let found = list_workspaces(data_dir)?;
    let wanted = text.map(fold).filter(|text| !text.is_empty());
    let chosen = match wanted {
        None => match found.len() {
            0 => {
                return Err(ValidationError::NoWorkspace {
                    data_dir: data_dir.display().to_string(),
                }
                .into());
            }
            1 => 0,
            _ => {
                if found.iter().all(|summary| summary.id == found[0].id)
                    && let Some(error) = copied(&found, &(0..found.len()).collect::<Vec<_>>())
                {
                    return Err(error.into());
                }
                return Err(ValidationError::WorkspaceNotChosen {
                    candidates: candidates(&found),
                }
                .into());
            }
        },
        Some(wanted) => {
            let by_id: Vec<usize> = (0..found.len())
                .filter(|at| found[*at].id.is_some_and(|id| id.to_string() == wanted))
                .collect();
            let matching: Vec<usize> = if by_id.is_empty() {
                (0..found.len())
                    .filter(|at| found[*at].name.as_deref().map(fold).as_ref() == Some(&wanted))
                    .collect()
            } else {
                by_id
            };
            if let Some(error) = copied(&found, &matching) {
                return Err(error.into());
            }
            let shown = text.map_or_else(String::new, |text| text.trim().to_owned());
            match matching[..] {
                [at] => at,
                [] if found
                    .iter()
                    .any(|summary| summary.damaged_snapshot.is_some()) =>
                {
                    let mut listed = found.clone();
                    listed.sort_by_key(|summary| summary.damaged_snapshot.is_none());
                    return Err(ValidationError::WorkspaceNameUnknown {
                        text: shown,
                        candidates: candidates(&listed),
                    }
                    .into());
                }
                [] => {
                    return Err(ValidationError::NoMatch {
                        kind: ResolveKind::Workspace,
                        text: shown,
                        candidates: candidates(&found),
                    }
                    .into());
                }
                _ => {
                    let named: Vec<WorkspaceSummary> =
                        matching.iter().map(|at| found[*at].clone()).collect();
                    return Err(ValidationError::Ambiguous {
                        kind: ResolveKind::Workspace,
                        text: shown,
                        candidates: candidates(&named),
                    }
                    .into());
                }
            }
        }
    };
    let summary = &found[chosen];
    if let Some(problem) = &summary.problem {
        let others: Vec<WorkspaceSummary> = found
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != chosen)
            .map(|(_, other)| other.clone())
            .collect();
        return Err(ValidationError::WorkspaceUnreadable {
            workspace: label(summary),
            problem: problem.clone(),
            available: candidates(&others),
        }
        .into());
    }
    Ok(summary.clone())
}

/// What [`restore`] is asked for besides the backup and the data folder. The default refuses a
/// workspace that is there already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RestoreOptions {
    /// Move the folder that holds the backup's workspace already to the data folder's
    /// `replaced/`, instead of refusing. Nothing is deleted.
    pub set_aside_existing: bool,
}

/// What [`restore`] made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    /// The workspace, which keeps the ID it was backed up with.
    pub workspace_id: WorkspaceId,
    pub name: Option<String>,
    /// The new workspace folder.
    pub dir: PathBuf,
    pub schema_version: u32,
    /// Whether the document is newer than this build understands, so that it opens read-only.
    pub read_only: bool,
    /// Whether the backup holds attachments. `false` for a backup of the document only, such
    /// as the one written before a migration: the restored workspace has no attachment files.
    pub attachments_in_backup: bool,
    /// How many attachment files were written.
    pub attachments: usize,
    /// Where the folders that held the workspace were moved to, with everything they held.
    pub set_aside: Vec<PathBuf>,
}

/// Makes a workspace in the data folder `data_dir` from the backup file `file`: the same
/// workspace, with its ID, its document and history, and the attachments the backup holds. The
/// first open builds the index.
///
/// The backup is checked whole before anything is written: its manifest, the size and checksum
/// of every entry, and that the document loads and is that workspace's. The folder comes into
/// being as a creation's does, so a restore that fails or is killed leaves no workspace: a
/// failed one clears what it wrote and leaves its folder with only `workspace.lock`, which is
/// never removed because a waiting process has it open already, and the next restore or
/// creation at that place clears what a killed one left. The folder is named `<id>-restored`,
/// never by the bare ID, so that a workspace created in what a stopped restore left has an ID
/// of its own. A workspace that is there already is refused, or, when `options` says so, moved
/// to `replaced/` first, which only happens while no process has it open. No workspace folder
/// is deleted. The `restore` module of `keel-store` has the sequence.
///
/// This is a write to the data folder and not a [`Command`](crate::Command): it makes no commit
/// and records no author.
///
/// # Errors
///
/// [`ValidationError::BadBackup`] for a file that is not a whole backup,
/// [`ValidationError::NewerBackup`] for a newer backup format,
/// [`ValidationError::WorkspaceExists`] when the workspace is there and is not to be set aside,
/// and [`ValidationError::WorkspaceInUse`] when it is to be and a process has it open: nothing
/// of the backup is written by any of them. [`KeelError::Storage`] when a file operation fails
/// or another process is restoring the same workspace.
pub fn restore(
    data_dir: &Path,
    file: &Path,
    options: RestoreOptions,
) -> Result<RestoreReport, KeelError> {
    restore_hooked(data_dir, file, options, &|_| {})
}

/// [`restore`] that calls `hook` at each stage, so that a test can stop it, for instance by
/// aborting the process, at a point it chooses. Not part of the API.
///
/// # Errors
///
/// Those of [`restore`].
#[doc(hidden)]
pub fn restore_hooked(
    data_dir: &Path,
    file: &Path,
    options: RestoreOptions,
    hook: &dyn Fn(RestoreStage),
) -> Result<RestoreReport, KeelError> {
    let outcome = restore_workspace(
        data_dir,
        file,
        keel_store::RestoreOptions {
            set_aside_existing: options.set_aside_existing,
        },
        SystemClock.now(),
        hook,
    )?;
    Ok(RestoreReport {
        workspace_id: outcome.workspace,
        name: outcome.name,
        dir: outcome.dir,
        schema_version: outcome.schema_version,
        read_only: outcome.schema_version > CURRENT_SCHEMA_VERSION,
        attachments_in_backup: outcome.attachments_in_backup,
        attachments: outcome.attachments,
        set_aside: outcome.set_aside,
    })
}

/// The error for the first of the workspaces `among` (indexes into `found`) whose ID more than
/// one of all the `found` folders holds, if there is one.
fn copied(found: &[WorkspaceSummary], among: &[usize]) -> Option<ValidationError> {
    among.iter().find_map(|at| {
        let id = found[*at].id?;
        let folders: Vec<String> = found
            .iter()
            .filter(|other| other.id == Some(id))
            .map(|other| other.dir.display().to_string())
            .collect();
        (folders.len() > 1).then(|| ValidationError::WorkspaceCopied {
            workspace: id.to_string(),
            folders,
        })
    })
}

fn fold(text: &str) -> String {
    text.trim().to_lowercase()
}

/// How a workspace is named in a message: its ID, or its folder when the ID cannot be read.
fn label(summary: &WorkspaceSummary) -> String {
    summary
        .id
        .map_or_else(|| summary.dir.display().to_string(), |id| id.to_string())
}

fn candidates(found: &[WorkspaceSummary]) -> Candidates {
    Candidates {
        shown: found
            .iter()
            .take(MAX_CANDIDATES)
            .map(|summary| {
                let name = match (&summary.name, &summary.problem) {
                    (Some(name), _) => name.clone(),
                    (None, Some(problem)) => format!("(cannot be read: {problem})"),
                    (None, None) => "(no name)".to_owned(),
                };
                Candidate {
                    id: label(summary),
                    name: match &summary.damaged_snapshot {
                        Some(notice) => format!("{name} (read-only: {notice})"),
                        None => name,
                    },
                }
            })
            .collect(),
        total: found.len(),
    }
}

fn unlisted(dir: PathBuf, problem: String) -> WorkspaceSummary {
    WorkspaceSummary {
        id: None,
        dir,
        name: None,
        read_only: false,
        damaged_snapshot: None,
        problem: Some(problem),
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let vars: BTreeMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(*value)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn a_relative_xdg_data_home_is_ignored() {
        let found = default_data_dir_with(env(&[
            ("XDG_DATA_HOME", "relative/share"),
            ("HOME", "/home/someone"),
        ]))
        .unwrap();
        assert_eq!(found, PathBuf::from("/home/someone/.local/share/Keel"));

        // With no home to fall back on there is no folder to name.
        let error = default_data_dir_with(env(&[("XDG_DATA_HOME", "relative/share")])).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
    }

    #[test]
    fn an_absolute_xdg_data_home_and_the_explicit_override_are_kept() {
        let found = default_data_dir_with(env(&[
            ("XDG_DATA_HOME", "/data/share"),
            ("HOME", "/home/someone"),
        ]))
        .unwrap();
        assert_eq!(found, PathBuf::from("/data/share/Keel"));

        let found = default_data_dir_with(env(&[
            ("KEEL_DATA_DIR", "relative/keel"),
            ("XDG_DATA_HOME", "relative/share"),
        ]))
        .unwrap();
        assert_eq!(found, PathBuf::from("relative/keel"));
    }
}

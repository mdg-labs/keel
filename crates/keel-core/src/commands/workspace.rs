//! Creating a workspace, and where workspaces live on this machine.

use std::ffi::OsString;
use std::path::PathBuf;

use keel_domain::{
    Audit, IdSourceExt, Person, PersonKind, SYSTEM_PERSON, WorkspaceId, default_workflow_template,
};
use serde::{Deserialize, Serialize};

use super::{Env, Plan, Step, check_name};
use crate::error::{KeelError, ValidationError};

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
    })
}

/// The folder that holds this user's workspaces, the same for the app, the CLI and the MCP
/// server (ADR-0014, Q22): `KEEL_DATA_DIR` when it is set and not empty; otherwise `Keel` in the
/// platform's data directory (`%APPDATA%` on Windows, `XDG_DATA_HOME` or `~/.local/share`
/// elsewhere).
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
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local").join("share")));
        (share, "XDG_DATA_HOME or HOME")
    };
    platform_dir.map(|dir| dir.join("Keel")).ok_or_else(|| {
        KeelError::Storage(format!(
            "the data folder cannot be told: {hint} is not set; set KEEL_DATA_DIR"
        ))
    })
}

//! The Tauri command that tells whether the data directory lies in a synced folder (Q22). Like
//! the other commands it is a thin adapter: what counts as a synced folder is `keel-core`'s
//! decision, and the shell only says which directory the app runs on.

use std::ffi::OsString;

use keel_core::{SyncedFolder, synced_folder_hazard_with};
use tauri::State;

use crate::commands::CommandError;
use crate::state::AppState;
use crate::workspaces::run;

/// The synced folder the data directory lies in, or `None` when it lies in none, read from the
/// environment `var` reads.
fn hazard_of(
    state: &AppState,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<Option<SyncedFolder>, CommandError> {
    Ok(synced_folder_hazard_with(state.data_dir()?, var))
}

/// The `OneDrive` or Dropbox folder the data directory lies in, or `None` when it lies in neither.
/// Fails when the data directory cannot be told.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `State` by value only.
pub async fn data_dir_hazard(
    state: State<'_, AppState>,
) -> Result<Option<SyncedFolder>, CommandError> {
    run(state, |state| {
        hazard_of(state, |name| std::env::var_os(name))
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use keel_core::SyncProvider;

    use super::*;
    use crate::state::{Host, testdir::Dir};

    fn state_on(data_dir: Result<&Path, CommandError>) -> AppState {
        AppState::new(Host {
            data_dir: data_dir.map(Path::to_path_buf),
            attach: Box::new(drop),
            look_every: None,
        })
    }

    /// An environment of `OneDrive` set to `root` and nothing else.
    fn one_drive(root: &Path) -> impl Fn(&str) -> Option<OsString> {
        let root = root.as_os_str().to_owned();
        move |name| (name == "OneDrive").then(|| root.clone())
    }

    #[test]
    fn a_data_directory_inside_the_one_drive_folder_is_reported_with_its_provider_and_root() {
        let root = Dir::new();
        let data = root.path().join("Keel");
        let state = state_on(Ok(&data));
        let hazard = hazard_of(&state, one_drive(root.path())).unwrap();
        assert_eq!(
            hazard,
            Some(SyncedFolder {
                provider: SyncProvider::OneDrive,
                root: root.path().to_path_buf(),
            })
        );
    }

    #[test]
    fn a_data_directory_outside_every_synced_folder_is_not_reported() {
        let root = Dir::new();
        let elsewhere = Dir::new();
        let state = state_on(Ok(elsewhere.path()));
        assert_eq!(hazard_of(&state, one_drive(root.path())).unwrap(), None);
        assert_eq!(hazard_of(&state, |_| None).unwrap(), None);
    }

    #[test]
    fn a_data_directory_that_cannot_be_told_is_an_error_not_no_hazard() {
        let state = state_on(Err(CommandError::Startup {
            message: "no data directory".to_owned(),
        }));
        assert!(matches!(
            hazard_of(&state, |_| None),
            Err(CommandError::Startup { .. })
        ));
    }
}

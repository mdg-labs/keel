//! The Tauri shell: thin adapters from Tauri commands to `keel-core`. No business logic lives here.
//!
//! Commands and events are registered on a tauri-specta builder, which also generates their
//! TypeScript bindings (`apps/desktop/src/lib/bindings.gen.ts`, ADR-0008).

mod attachments;
mod commands;
mod export;
mod hazard;
mod import;
mod state;
mod workspaces;

use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::{Builder, ErrorHandlingMode, Event, collect_commands, collect_events};

use commands::CoreChanged;
use state::{AppState, Host};

/// The app's name and version, and whether this build looks for newer ones.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    /// Set in a release build only; a development or CI build never asks for updates.
    pub checks_for_updates: bool,
}

/// Returns the product name and version the app was built with (`tauri.conf.json`).
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `AppHandle` by value only.
fn app_info<R: Runtime>(app: AppHandle<R>) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
        checks_for_updates: cfg!(feature = "updates"),
    }
}

/// The commands and events the shell exposes, with the settings their bindings are generated with.
///
/// Wide integers (`u64`, `i64`, `usize`) stay forbidden, the exporter's default, so each one that
/// crosses the boundary needs an explicit wire type (ADR-0008).
fn bindings<R: Runtime>() -> Builder<R> {
    Builder::<R>::new()
        .error_handling(ErrorHandlingMode::Result)
        .commands(collect_commands![
            app_info::<R>,
            commands::workspace_info,
            commands::core_execute,
            commands::core_query,
            workspaces::workspaces_list,
            workspaces::workspace_create,
            workspaces::workspace_open,
            workspaces::workspace_current,
            workspaces::update_prepare,
            workspaces::workspace_backup,
            workspaces::workspace_restore,
            workspaces::backups_folder,
            export::export_json,
            export::export_csv,
            import::import_csv_plan,
            import::import_csv_apply,
            import::import_csv_discard,
            attachments::attachment_add,
            attachments::attachment_open::<R>,
            attachments::attachment_save,
            attachments::attachment_missing,
            hazard::data_dir_hazard,
        ])
        .events(collect_events![CoreChanged])
}

/// Sends one `core-changed` event to the UI for every change event of the core, on a thread of
/// its own so that it never takes the core's lock. The thread ends when the core is dropped.
fn forward_changes<R: Runtime>(
    app: AppHandle<R>,
    changes: keel_core::Subscription,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn_blocking(move || {
        while let Some(change) = changes.recv() {
            if let Err(err) = CoreChanged(change).emit(&app) {
                eprintln!("keel: could not send core-changed: {err}");
            }
        }
    })
}

/// How often an open workspace is looked at for the changes other local processes (the CLI, the
/// MCP server) wrote (ADR-0012).
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What the state needs from the app: the data directory, the forwarding of the change events of
/// every workspace it opens to the UI (`kept` gets the thread that does it), and the look for the
/// changes of other processes, whose events take the same way.
fn host<R: Runtime>(
    handle: AppHandle<R>,
    data_dir: Result<PathBuf, commands::CommandError>,
    kept: impl Fn(tauri::async_runtime::JoinHandle<()>) + Send + Sync + 'static,
) -> Host {
    Host {
        data_dir,
        attach: Box::new(move |changes| kept(forward_changes(handle.clone(), changes))),
        look_every: Some(LOOK_EVERY),
    }
}

/// The plugins of the app. The updater takes its public key and endpoint from `tauri.conf.json`
/// and installs a package only when it is signed with the matching private key. The dialog plugin
/// gives the native save and open dialogs, which answer with a path; reading and writing the file
/// is the shell's, so the webview gets no file-system permission. The opener plugin opens web
/// links and shows an exported file in its folder; the shell also uses it to open the copy of an
/// attachment, which needs no permission of the webview.
fn plugins<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
}

/// Builds and runs the desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime fails to start.
pub fn run() {
    let bindings = bindings::<tauri::Wry>();
    let builder = plugins(tauri::Builder::default())
        .invoke_handler(bindings.invoke_handler())
        .setup(move |app| {
            bindings.mount_events(app)?;
            let handle = app.handle().clone();
            let state = AppState::new(host(
                handle,
                keel_core::default_data_dir().map_err(commands::CommandError::from),
                drop,
            ));
            app.manage(state.clone());
            // Opening can take seconds: not on the main thread, which has to show the window.
            tauri::async_runtime::spawn_blocking(move || state.run_start());
            Ok(())
        });

    #[cfg(feature = "e2e")]
    let builder = builder.plugin(tauri_plugin_wdio_webdriver::init());

    builder
        .run(tauri::generate_context!())
        .expect("error while running the Keel desktop app");
}

#[cfg(test)]
mod tests {
    use specta_typescript::Typescript;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    /// The plugins read their configuration when the app is built, and an app whose plugin
    /// refuses it does not start.
    #[test]
    fn the_app_builds_with_its_plugins_on_the_shipped_configuration() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(
            config.plugins.0["updater"]["endpoints"],
            serde_json::json!([
                "https://github.com/mdg-labs/keel/releases/latest/download/latest.json"
            ])
        );
        let mut context = mock_context(noop_assets());
        context.config_mut().plugins = config.plugins;

        super::plugins(mock_builder()).build(context).unwrap();
    }

    #[test]
    fn only_the_release_configuration_makes_updater_artifacts_and_turns_the_check_on() {
        let value = |text| serde_json::from_str::<serde_json::Value>(text).unwrap();
        for plain in [
            include_str!("../tauri.conf.json"),
            include_str!("../tauri.installer.conf.json"),
        ] {
            let config = value(plain);
            assert!(config.pointer("/bundle/createUpdaterArtifacts").is_none());
            assert!(config.pointer("/build/features").is_none());
        }
        let release = value(include_str!("../tauri.release.conf.json"));
        assert_eq!(
            release.pointer("/bundle/createUpdaterArtifacts"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(
            release.pointer("/build/features"),
            Some(&serde_json::json!(["updates"]))
        );
    }

    /// The webview may ask for a path and nothing more: no other dialog, and no access to files.
    #[test]
    fn the_webview_may_open_the_save_and_open_dialogs_and_reach_no_file() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let granted: Vec<&str> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one.as_str().or_else(|| one["identifier"].as_str()).unwrap())
            .collect();
        let of = |plugin: &str| -> Vec<&str> {
            granted
                .iter()
                .copied()
                .filter(|one| one.starts_with(plugin))
                .collect()
        };
        assert_eq!(of("dialog:"), ["dialog:allow-save", "dialog:allow-open"]);
        assert_eq!(of("fs:"), Vec::<&str>::new());
    }

    /// Of the opener plugin the webview may open a web address and show a file in its folder, and
    /// open no file or folder.
    #[test]
    fn the_webview_may_show_a_file_in_its_folder_and_open_none() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let granted: Vec<&str> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one.as_str().or_else(|| one["identifier"].as_str()).unwrap())
            .filter(|one| one.starts_with("opener:"))
            .collect();
        assert_eq!(
            granted,
            ["opener:allow-reveal-item-in-dir", "opener:allow-open-url"]
        );
    }

    #[cfg(not(feature = "updates"))]
    #[test]
    fn a_build_without_the_release_configuration_does_not_check_for_updates() {
        let app = tauri::test::mock_app();
        assert!(!super::app_info(app.handle().clone()).checks_for_updates);
    }

    /// Writes the TypeScript bindings to the file named by `KEEL_BINDINGS_OUT`. Ignored by a plain
    /// `cargo test`, which must not write files; `scripts/check-bindings.sh` runs it.
    #[test]
    #[ignore = "writes the bindings file; run through scripts/check-bindings.sh"]
    fn export_bindings() {
        let out = std::env::var_os("KEEL_BINDINGS_OUT")
            .expect("KEEL_BINDINGS_OUT must name the file to write the bindings to");
        super::bindings::<tauri::Wry>()
            .export(
                Typescript::default().header(
                    "// Regenerate with `bash scripts/check-bindings.sh` from the repository root.",
                ),
                out,
            )
            .expect("exporting the TypeScript bindings failed");
    }
}

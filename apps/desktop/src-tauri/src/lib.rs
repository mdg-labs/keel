//! The Tauri shell: thin adapters from Tauri commands to `keel-core`. No business logic lives here.
//!
//! Commands and events are registered on a tauri-specta builder, which also generates their
//! TypeScript bindings (`apps/desktop/src/lib/bindings.gen.ts`, ADR-0008).

mod commands;
mod state;

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::{Builder, ErrorHandlingMode, Event, collect_commands, collect_events};

use commands::CoreChanged;
use state::AppState;

/// The app's name and version.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// Returns the product name and version the app was built with (`tauri.conf.json`).
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `AppHandle` by value only.
fn app_info<R: Runtime>(app: AppHandle<R>) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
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
            commands::projects_list,
            commands::project_create,
            commands::items_query,
            commands::item_create,
            commands::item_update,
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
            let event = CoreChanged {
                entities: change.entities,
            };
            if let Err(err) = event.emit(&app) {
                eprintln!("keel: could not send core-changed: {err}");
            }
        }
    })
}

/// What opens the workspace through `open` and forwards its changes to the UI.
fn starter<R: Runtime>(
    app: AppHandle<R>,
    open: impl Fn() -> Result<(state::Session, keel_core::Subscription), commands::CommandError>
    + Send
    + Sync
    + 'static,
) -> state::Starter {
    Arc::new(move || {
        let (session, changes) = open()?;
        drop(forward_changes(app.clone(), changes));
        Ok(session)
    })
}

/// Builds and runs the desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime fails to start.
pub fn run() {
    let bindings = bindings::<tauri::Wry>();
    let builder = tauri::Builder::default()
        .invoke_handler(bindings.invoke_handler())
        .setup(move |app| {
            bindings.mount_events(app)?;
            let state = AppState::new(starter(app.handle().clone(), || {
                state::open_default(|name| std::env::var_os(name))
            }));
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

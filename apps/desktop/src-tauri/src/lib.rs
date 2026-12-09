//! The Tauri shell: thin adapters from Tauri commands to `keel-core`. No business logic lives here.
//!
//! Commands and events are registered on a tauri-specta builder, which also generates their
//! TypeScript bindings (`apps/desktop/src/lib/bindings.gen.ts`, ADR-0008).

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::{Builder, ErrorHandlingMode, Event, collect_commands, collect_events};

/// The app's name and version.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// Returns the product name and version the app was built with (`tauri.conf.json`).
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects `AppHandle` by value only.
fn app_info(app: tauri::AppHandle) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
    }
}

/// Tells the UI that workspace data changed. Nothing emits it yet: the shell has no core commands
/// before M1.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct WorkspaceChanged;

/// The commands and events the shell exposes, with the settings their bindings are generated with.
///
/// Wide integers (`u64`, `i64`, `usize`) stay forbidden, the exporter's default, so each one that
/// crosses the boundary needs an explicit wire type (ADR-0008).
fn bindings() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Result)
        .commands(collect_commands![app_info])
        .events(collect_events![WorkspaceChanged])
}

/// Builds and runs the desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime fails to start.
pub fn run() {
    let bindings = bindings();
    let builder = tauri::Builder::default()
        .invoke_handler(bindings.invoke_handler())
        .setup(move |app| {
            bindings.mount_events(app)?;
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
        super::bindings()
            .export(
                Typescript::default().header(
                    "// Regenerate with `bash scripts/check-bindings.sh` from the repository root.",
                ),
                out,
            )
            .expect("exporting the TypeScript bindings failed");
    }
}

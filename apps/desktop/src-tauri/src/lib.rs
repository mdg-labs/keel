//! The Tauri shell: thin adapters from Tauri commands to `keel-core`. No business logic lives here.

/// Builds and runs the desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime fails to start.
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running the Keel desktop app");
}

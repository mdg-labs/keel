//! The Tauri shell: thin adapters from Tauri commands to `keel-core`. No business logic lives here.

/// Builds and runs the desktop app.
///
/// # Panics
///
/// Panics when the Tauri runtime fails to start.
pub fn run() {
    let builder = tauri::Builder::default();

    #[cfg(feature = "e2e")]
    let builder = builder.plugin(tauri_plugin_wdio_webdriver::init());

    builder
        .run(tauri::generate_context!())
        .expect("error while running the Keel desktop app");
}

//! Minimal Tauri shell for the description editor spike: one window on the spike's Vite server.
//! It exists to run the page in WebView2, the engine the product uses.

use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // The WebView2 profile lives next to the debug binary (ignored build output), never in
            // the product app's profile.
            let profile = std::env::current_exe()?
                .parent()
                .ok_or("executable has no parent directory")?
                .join("webview2-profile");
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Keel description editor spike")
                .inner_size(1280.0, 900.0)
                .data_directory(profile)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the description editor spike shell");
}

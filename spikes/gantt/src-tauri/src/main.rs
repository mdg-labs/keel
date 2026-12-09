//! Minimal Tauri shell for the Gantt library spike: one window on the spike's Vite server and one
//! mock command standing in for a keel-core write.

use std::time::Duration;

use serde_json::Value;
use tauri::{WebviewUrl, WebviewWindowBuilder};

/// Mock of a core write command. Waits 20 ms, then answers like the core would:
/// `echo` accepts the change as sent, `adjust` accepts it but moves `start` and `end` one day
/// later (the core may correct a request), `fail` rejects it.
#[tauri::command(async)]
fn apply_change(change: Value, mode: &str) -> Result<Value, String> {
    std::thread::sleep(Duration::from_millis(20));
    match mode {
        "echo" => Ok(change),
        "adjust" => {
            let mut adjusted = change;
            for key in ["start", "end"] {
                if let Some(day) = adjusted.get(key).and_then(Value::as_i64) {
                    adjusted[key] = Value::from(day + 1);
                }
            }
            Ok(adjusted)
        }
        "fail" => Err("rejected by the mock core".to_owned()),
        other => Err(format!("unknown mock mode {other}")),
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![apply_change])
        .setup(|app| {
            // The WebView2 profile lives next to the debug binary (ignored build output), never in
            // the product app's profile.
            let profile = std::env::current_exe()?
                .parent()
                .ok_or("executable has no parent directory")?
                .join("webview2-profile");
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Keel Gantt spike")
                .inner_size(1280.0, 800.0)
                .data_directory(profile)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the Gantt spike shell");
}

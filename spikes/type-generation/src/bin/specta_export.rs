//! Exports the sample commands and event with tauri-specta in four configurations, one file each,
//! into the directory given as the only argument. A configuration the exporter rejects prints its
//! error instead of a file.
//!
//! Usage: cargo run --features specta --bin specta_export -- <out-dir>

use std::{path::PathBuf, process::ExitCode};

use keel_type_generation_spike::{WorkspaceChanged, commands};
use specta_typescript::{Typescript, semantic};
// The generated bindings do not depend on the runtime. Tauri's mock runtime keeps WebView2 out of
// this binary, which has no Windows app manifest and would otherwise not start
// (STATUS_ENTRYPOINT_NOT_FOUND).
use tauri::test::MockRuntime;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands, collect_events};

fn builder() -> Builder<MockRuntime> {
    Builder::<MockRuntime>::new()
        .commands(collect_commands![
            commands::execute,
            commands::list_tasks,
            commands::get_task,
        ])
        .events(collect_events![WorkspaceChanged])
}

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: specta_export <out-dir>");
        return ExitCode::FAILURE;
    };

    let configurations: [(&str, Builder<MockRuntime>); 4] = [
        ("default", builder()),
        (
            "throw-number",
            builder().dangerously_cast_bigints_to_number(),
        ),
        (
            "result-number",
            builder()
                .error_handling(ErrorHandlingMode::Result)
                .dangerously_cast_bigints_to_number(),
        ),
        (
            "result-bigint",
            builder()
                .error_handling(ErrorHandlingMode::Result)
                .semantic_types(semantic::Configuration::default().enable_lossless_bigints()),
        ),
    ];

    for (name, builder) in configurations {
        let path = out.join(format!("{name}.ts"));
        match builder.export(Typescript::default(), &path) {
            Ok(()) => println!("{name}: wrote {}", path.display()),
            Err(error) => println!("{name}: export failed: {error}"),
        }
    }
    ExitCode::SUCCESS
}

//! Exports the sample types with ts-rs into `<out-dir>/default/` (`u64` as ts-rs's default
//! `bigint`) and `<out-dir>/number/` (`u64` as `number`), one file per type. ts-rs has no notion of
//! commands, so nothing here produces a function per command.
//!
//! Usage: cargo run --features ts-rs --bin ts_rs_export -- <out-dir>

use std::{path::PathBuf, process::ExitCode};

use keel_type_generation_spike::{
    Command, CommandOutcome, KeelError, Query, Task, TaskPage, WorkspaceChanged,
};
use ts_rs::{Config, ExportError, TS};

fn export_all(cfg: &Config) -> Result<(), ExportError> {
    Command::export_all(cfg)?;
    Query::export_all(cfg)?;
    Task::export_all(cfg)?;
    TaskPage::export_all(cfg)?;
    CommandOutcome::export_all(cfg)?;
    KeelError::export_all(cfg)?;
    WorkspaceChanged::export_all(cfg)
}

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: ts_rs_export <out-dir>");
        return ExitCode::FAILURE;
    };

    let configurations = [
        ("default", Config::new().with_out_dir(out.join("default"))),
        (
            "number",
            Config::new()
                .with_out_dir(out.join("number"))
                .with_large_int("number"),
        ),
    ];

    let mut failed = false;
    for (name, cfg) in configurations {
        match export_all(&cfg) {
            Ok(()) => println!("{name}: wrote {}", out.join(name).display()),
            Err(error) => {
                println!("{name}: export failed: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

//! `keel`: reads and changes a Keel workspace through `keel-core`, as text for people or as JSON
//! for scripts and agents. This module is the process: it reads the command line and the
//! environment, runs the command, and writes the answer, the notes and the exit code. The rules
//! of the product are the core's; see `read` and `write` for what each command asks of it.

mod args;
mod dependencies;
mod json;
mod output;
mod read;
#[cfg(test)]
#[path = "../../keel-core/tests/common/temp_dir.rs"]
mod temp_dir;
mod when;
mod write;

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::Parser;
use keel_core::{CsvImportPlan, KeelError};
use serde_json::json;

use crate::args::Cli;
use crate::output::{Answer, clean};
use crate::read::{DEFAULT_AGENT, Settings};

/// Why a command did not answer.
#[derive(Debug)]
enum Failure {
    /// A failure or a refusal of the core.
    Keel(KeelError),
    /// Wrong usage: exit code 2.
    Usage(String),
    /// The JSON of `keel query` or `keel exec` is not a query or a command: exit code 1, as a
    /// refusal of the core.
    Input(String),
    /// The answer could not be written.
    Output(String),
    /// A `task create` that made the task and could not describe it.
    Partial(Box<write::Partial>),
    /// An `import csv` of a file with problems, which imported nothing: exit code 1.
    Import(Box<CsvImportPlan>),
}

impl Failure {
    fn code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Keel(_)
            | Self::Input(_)
            | Self::Output(_)
            | Self::Partial(_)
            | Self::Import(_) => 1,
        }
    }

    /// The error as one JSON object, `{"kind": .., "message": ..}`.
    fn json(&self) -> String {
        match self {
            Self::Keel(error) => serde_json::to_string(error).unwrap_or_else(|_| {
                json!({"kind": "storage", "message": error.to_string()}).to_string()
            }),
            Self::Usage(message) => json!({"kind": "usage", "message": message}).to_string(),
            Self::Input(message) => json!({"kind": "validation", "message": message}).to_string(),
            Self::Output(message) => json!({"kind": "output", "message": message}).to_string(),
            Self::Partial(partial) => partial.json(),
            Self::Import(plan) => write::refused_import_json(plan),
        }
    }

    fn text(&self) -> String {
        let message = match self {
            Self::Keel(error) => error.to_string(),
            Self::Usage(message) | Self::Output(message) => message.clone(),
            Self::Input(message) => format!("invalid: {message}"),
            Self::Partial(partial) => partial.message(),
            Self::Import(plan) => write::refused_import_message(plan),
        };
        let lines: Vec<String> = message.lines().map(clean).collect();
        format!("keel: {}\n", lines.join("\n"))
    }
}

impl From<KeelError> for Failure {
    fn from(error: KeelError) -> Self {
        Self::Keel(error)
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    // Whether the error of a command line that cannot be read is told as JSON: the parser has
    // not said what `--json` was by then.
    let json_wanted = args
        .iter()
        .skip(1)
        .take_while(|arg| arg.as_os_str() != "--")
        .any(|arg| arg.as_os_str() == "--json");
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) if !error.use_stderr() => {
            // `--help` and `--version` are answers, not errors.
            return finish(write_stdout(&error.render().to_string()), json_wanted);
        }
        Err(error) => {
            let failure = Failure::Usage(error.render().to_string().trim_end().to_owned());
            return fail(&failure, json_wanted);
        }
    };
    let (notes, result) = execute(&cli);
    // The notes of an open that succeeded are told whether or not the read then answered.
    for note in &notes {
        tell(&note_line(note, cli.json));
    }
    match result {
        Ok(stdout) => finish(write_stdout(&stdout), cli.json),
        Err(failure) => fail(&failure, cli.json),
    }
}

/// What the command prints on standard output, or why it does not, and the notes of the open.
fn execute(cli: &Cli) -> (Vec<String>, Result<String, Failure>) {
    let settings = match settings(cli) {
        Ok(settings) => settings,
        Err(failure) => return (Vec::new(), Err(failure)),
    };
    let done = match &cli.command {
        args::Command::Query(_) | args::Command::Exec(_) => json::run(&cli.command, &settings),
        command if command.writes() => write::run(command, &settings),
        command => read::run(command, &settings),
    };
    let answer = match done.answer {
        Ok(answer) => answer,
        Err(failure) => return (done.notes, Err(failure)),
    };
    // An answer that went into a file leaves standard output empty, and CSV stays CSV, with
    // --json too.
    let as_json = cli.json || matches!(answer, Answer::Json(_));
    let stdout = if as_json && !matches!(answer, Answer::InFile | Answer::Csv(_)) {
        match answer.json() {
            Ok(mut json) => {
                json.push('\n');
                Ok(json)
            }
            Err(error) => Err(Failure::Output(format!(
                "cannot write the answer as JSON: {error}"
            ))),
        }
    } else {
        Ok(answer.text())
    };
    (done.notes, stdout)
}

/// The workspace and the agent from the options and, for what they leave out, the environment.
fn settings(cli: &Cli) -> Result<Settings, Failure> {
    if cli.workspace.is_some()
        && matches!(
            cli.command,
            args::Command::Workspace {
                command: args::WorkspaceCommand::List
            }
        )
    {
        return Err(Failure::Usage(
            "`workspace list` lists every workspace of the data folder; --workspace does not apply"
                .to_owned(),
        ));
    }
    if (cli.workspace.is_some() || cli.agent.is_some())
        && matches!(
            cli.command,
            args::Command::Workspace {
                command: args::WorkspaceCommand::Restore { .. }
            }
        )
    {
        return Err(Failure::Usage(
            "`workspace restore` restores the workspace of the backup file and runs as no agent; \
             --workspace and --agent do not apply"
                .to_owned(),
        ));
    }
    if let args::Command::Exec(exec) = &cli.command
        && exec.list
        && (cli.workspace.is_some() || cli.agent.is_some())
    {
        return Err(Failure::Usage(
            "`exec --list` opens no workspace and runs nothing; --workspace and --agent do not apply"
                .to_owned(),
        ));
    }
    let workspace = match &cli.workspace {
        Some(text) => Some(given("--workspace", text)?),
        None => env_text("KEEL_WORKSPACE")?,
    };
    let agent = match &cli.agent {
        Some(text) => given("--agent", text)?,
        None => env_text("KEEL_AGENT")?.unwrap_or_else(|| DEFAULT_AGENT.to_owned()),
    };
    Ok(Settings { workspace, agent })
}

/// An option's value, which has to say something.
fn given(option: &str, text: &str) -> Result<String, Failure> {
    if text.trim().is_empty() {
        return Err(Failure::Usage(format!(
            "{option} needs a value that is not blank"
        )));
    }
    Ok(text.to_owned())
}

/// An environment variable's value: unset and empty (or blank) count as not set, and one that is
/// not valid Unicode is refused rather than read as something else.
fn env_text(name: &str) -> Result<Option<String>, Failure> {
    match std::env::var_os(name) {
        None => Ok(None),
        Some(value) => match value.into_string() {
            Ok(text) if text.trim().is_empty() => Ok(None),
            Ok(text) => Ok(Some(text)),
            Err(_) => Err(Failure::Usage(format!(
                "the environment variable {name} is not valid Unicode"
            ))),
        },
    }
}

fn note_line(note: &str, json: bool) -> String {
    if json {
        format!("{}\n", json!({"kind": "note", "message": note}))
    } else {
        format!("keel: note: {}\n", clean(note))
    }
}

fn fail(failure: &Failure, json: bool) -> ExitCode {
    tell(&if json {
        format!("{}\n", failure.json())
    } else {
        failure.text()
    });
    ExitCode::from(failure.code())
}

/// Writes to standard error; a standard error that cannot be written to has nowhere to say so.
fn tell(text: &str) {
    let mut stderr = io::stderr().lock();
    let _ = stderr.write_all(text.as_bytes());
    let _ = stderr.flush();
}

fn write_stdout(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

/// The exit code of a command whose answer was written, or not. A reader that went away
/// (`keel task list | head -1`) is not told about, but the answer did not reach it, so the
/// command did not succeed.
fn finish(written: io::Result<()>, json: bool) -> ExitCode {
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::from(1),
        Err(error) => fail(
            &Failure::Output(format!("cannot write the output: {error}")),
            json,
        ),
    }
}

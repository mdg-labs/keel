//! `keel-mcp`: a Model Context Protocol server on standard input and output that reads a Keel
//! workspace through `keel-core`. Claude Code starts it; it answers until its standard input is
//! closed. Standard output carries protocol messages and nothing else; whatever the server has to
//! tell a person goes to standard error.
//!
//! This module is the process: it reads the options and the environment, chooses and opens the
//! workspace, and runs the server on it. `server` is the server and what it does about the other
//! processes of the workspace, `read` the tools.

mod read;
mod server;
#[cfg(test)]
#[path = "../../keel-core/tests/common/temp_dir.rs"]
mod temp_dir;
mod when;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use keel_core::{
    AgentIdentity, Client, CompactionPolicy, Core, KeelError, WorkspaceSummary, choose_workspace,
    default_data_dir,
};
use rmcp::ServiceExt;
use rmcp::service::{QuitReason, ServerInitializeError};

use crate::server::Server;

/// The name the agent reads as when `--agent` and `KEEL_AGENT` name none.
const DEFAULT_AGENT: &str = "Claude";

/// How long the process waits for a call that is still running when the connection ends, before
/// it ends without it.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

const AFTER_HELP: &str = "\
Environment:
  KEEL_DATA_DIR   the folder that holds the workspaces (default: the Keel folder of the user's
                  data directory, the same the app uses)
  KEEL_WORKSPACE  --workspace; an empty value counts as not set
  KEEL_AGENT      --agent; an empty value counts as not set

The server reads: projects, tasks, search, workflows, fields, people, views and history. It
edits nothing and writes no person. Like the app, opening a workspace migrates a document of an
older version, rewrites a schema version that a merge left low and repairs the states a merge left
(commits of the system author; only the repairs are reported, in a note), and takes in the same
repairs after other processes' changes. It keeps the workspace open until its standard input is
closed and looks for the changes other processes (the app, `keel`) make before every call.
A workspace that cannot be chosen or opened ends the server with a message on standard error that
says which workspaces there are.";

/// `keel-mcp`: reads a Keel workspace over the Model Context Protocol, on stdio.
#[derive(Debug, Parser)]
#[command(name = "keel-mcp", version, about, after_help = AFTER_HELP)]
struct Cli {
    /// The workspace to read, by name or ID. Without it the only workspace of the data folder is
    /// used; with several, the server does not start and lists them
    #[arg(long, value_name = "NAME_OR_ID")]
    workspace: Option<String>,
    /// The name of the agent that reads; its person is "<name> via MCP" [default: Claude]
    #[arg(long, value_name = "NAME")]
    agent: Option<String>,
}

/// The workspace and the agent from the options and, for what they leave out, the environment.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    workspace: Option<String>,
    agent: String,
}

/// Reads the settings; `env` is the environment, so that a test can give its own.
fn settings(cli: Cli, env: impl Fn(&str) -> Option<OsString>) -> Result<Settings, String> {
    let workspace = match cli.workspace {
        Some(text) => Some(given("--workspace", text)?),
        None => env_text(&env, "KEEL_WORKSPACE")?,
    };
    let agent = match cli.agent {
        Some(text) => given("--agent", text)?,
        None => env_text(&env, "KEEL_AGENT")?.unwrap_or_else(|| DEFAULT_AGENT.to_owned()),
    };
    Ok(Settings { workspace, agent })
}

/// An option's value, which has to say something.
fn given(option: &str, text: String) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err(format!("{option} needs a value that is not blank"));
    }
    Ok(text)
}

/// An environment variable's value: unset and empty (or blank) count as not set, and one that is
/// not valid Unicode is refused rather than read as something else.
fn env_text(env: &impl Fn(&str) -> Option<OsString>, name: &str) -> Result<Option<String>, String> {
    match env(name) {
        None => Ok(None),
        Some(value) => match value.into_string() {
            Ok(text) if text.trim().is_empty() => Ok(None),
            Ok(text) => Ok(Some(text)),
            Err(_) => Err(format!(
                "the environment variable {name} is not valid Unicode"
            )),
        },
    }
}

/// `text` with every control character, line break and direction mark written as an escape, so
/// that a name from the workspace stays on its line of standard error.
fn clean(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control()
                || matches!(
                    c,
                    '\u{200e}'
                        | '\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{2028}'
                        | '\u{2029}'
                ) =>
            {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// Writes a line to standard error; a standard error that cannot be written to has nowhere to
/// say so.
fn tell(line: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "keel-mcp: {}", clean(line));
    let _ = stderr.flush();
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let settings = match settings(cli, |name| std::env::var_os(name)) {
        Ok(settings) => settings,
        Err(message) => {
            tell(&message);
            return ExitCode::from(2);
        }
    };
    let (core, identity) = match open(&settings) {
        Ok(opened) => opened,
        Err(error) => {
            tell(&error.to_string());
            return ExitCode::from(1);
        }
    };
    for note in notes(&core) {
        tell(&format!("note: {note}"));
    }
    match serve(core, &identity) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tell(&message);
            ExitCode::from(1)
        }
    }
}

/// The workspace `settings` names, opened as the agent, and the name the agent writes as. The
/// server edits nothing and never compacts; opening can migrate and repair, as the `server`
/// module docs say.
fn open(settings: &Settings) -> Result<(Core, String), KeelError> {
    let data_dir = default_data_dir()?;
    let summary: WorkspaceSummary = choose_workspace(&data_dir, settings.workspace.as_deref())?;
    let identity = AgentIdentity::new(&settings.agent, Client::Mcp)?;
    let core = Core::open_as_agent_with(&summary, &identity, |config| {
        config.with_compaction(CompactionPolicy::never())
    })?;
    Ok((core, identity.display_name()))
}

/// What the open of the workspace has to tell.
fn notes(core: &Core) -> Vec<String> {
    let mut notes = Vec::new();
    if core.is_read_only() {
        notes.push(
            "this workspace was written by a newer Keel and is opened read-only; what this \
             version understands is shown"
                .to_owned(),
        );
    }
    let repaired = core.normalization();
    if repaired.commits > 0 {
        notes.push(format!(
            "opening the workspace repaired it with {} commit(s) of the system author",
            repaired.commits
        ));
    }
    if let Some(error) = &repaired.error {
        notes.push(format!(
            "opening the workspace could not repair it: {error}"
        ));
    }
    notes
}

/// Runs the server on standard input and output until the client closes its end. The workspace
/// is released when this returns.
fn serve(core: Core, identity: &str) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))?;
    let server = Server::new(core, identity);
    let ended = runtime.block_on(async move {
        let service = match server.serve(rmcp::transport::stdio()).await {
            Ok(service) => service,
            // The client went away before it said anything: nothing was asked.
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(error) => return Err(format!("the connection could not be set up: {error}")),
        };
        match service.waiting().await {
            Ok(QuitReason::Closed | QuitReason::Cancelled) => Ok(()),
            Ok(other) => Err(format!("the connection ended unexpectedly: {other:?}")),
            Err(error) => Err(format!("the server failed: {error}")),
        }
    });
    // A call that is still running holds the workspace until it is done; one that does not end
    // in time is left to the end of the process.
    runtime.shutdown_timeout(SHUTDOWN_WAIT);
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(workspace: Option<&str>, agent: Option<&str>) -> Cli {
        Cli {
            workspace: workspace.map(str::to_owned),
            agent: agent.map(str::to_owned),
        }
    }

    fn env(pairs: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn an_option_wins_over_the_environment_and_the_agent_defaults_to_claude() {
        let both = &[("KEEL_WORKSPACE", "FromEnv"), ("KEEL_AGENT", "EnvBot")];
        assert_eq!(
            settings(cli(Some("Opt"), Some("OptBot")), env(both)).unwrap(),
            Settings {
                workspace: Some("Opt".to_owned()),
                agent: "OptBot".to_owned()
            }
        );
        assert_eq!(
            settings(cli(None, None), env(both)).unwrap(),
            Settings {
                workspace: Some("FromEnv".to_owned()),
                agent: "EnvBot".to_owned()
            }
        );
        assert_eq!(
            settings(cli(None, None), env(&[])).unwrap(),
            Settings {
                workspace: None,
                agent: "Claude".to_owned()
            }
        );
    }

    #[test]
    fn an_empty_variable_is_not_set_and_a_blank_option_is_refused() {
        let blank = &[("KEEL_WORKSPACE", ""), ("KEEL_AGENT", "  ")];
        assert_eq!(
            settings(cli(None, None), env(blank)).unwrap(),
            Settings {
                workspace: None,
                agent: "Claude".to_owned()
            }
        );
        assert!(settings(cli(Some(" "), None), env(&[])).is_err());
        assert!(settings(cli(None, Some("")), env(&[])).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_variable_that_is_not_unicode_is_refused() {
        use std::os::windows::ffi::OsStringExt;
        let broken = |name: &str| (name == "KEEL_AGENT").then(|| OsString::from_wide(&[0xd800]));
        let refused = settings(cli(None, None), broken).unwrap_err();
        assert!(refused.contains("KEEL_AGENT"), "{refused}");
    }

    #[test]
    fn a_name_from_the_workspace_stays_on_its_line() {
        assert_eq!(clean("a\nb\u{1b}[0m\u{202e}"), "a\\nb\\u{1b}[0m\\u{202e}");
    }
}

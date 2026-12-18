//! `keel query` and `keel exec`: one core query or command given as JSON. The text goes to the
//! core's own reader, which refuses a key the type does not have and a key an object repeats (a
//! `serde_json::Value` in between would already have dropped the repeated key), and what runs is
//! exactly a [`Query`] or a [`Command`]: there is no way here to hand the core a raw document
//! update, to export the document or to run SQL.
//!
//! The text is read before the workspace is opened, so input that is refused opens nothing. A
//! command then runs like every other write of the CLI: as the agent the core was opened as, which
//! is one commit, with the core's refusals, and the agent's person is written by the core only for
//! a command that changes something.

use std::path::Path;

use keel_core::{Command, Query};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Failure;
use crate::args::Command as Cli;
use crate::output::Answer;
use crate::read::{self, Done, Settings};
use crate::write::read_text;

type Result<T> = std::result::Result<T, Failure>;

pub fn run(command: &Cli, settings: &Settings) -> Done {
    let mut notes = Vec::new();
    let answer = answer(command, settings, &mut notes);
    Done { answer, notes }
}

fn answer(command: &Cli, settings: &Settings, notes: &mut Vec<String>) -> Result<Answer> {
    match command {
        Cli::Query(args) => {
            let text = input(args.json_text.as_deref(), args.file.as_deref())?;
            let query: Query =
                read_as::<_, Command>(&text, ("query", "keel query"), ("command", "keel exec"))?;
            let (core, _) = read::connect(settings, notes)?;
            json(&core.query(&query)?)
        }
        Cli::Exec(args) if args.list => Ok(Answer::Names(Command::NAMES)),
        Cli::Exec(args) => {
            let text = input(args.json_text.as_deref(), args.file.as_deref())?;
            let command: Command =
                read_as::<_, Query>(&text, ("command", "keel exec"), ("query", "keel query"))?;
            let (mut core, _) = read::connect(settings, notes)?;
            let author = core.author();
            json(&core.execute(&author, command)?)
        }
        _ => Err(Failure::Input(
            "a command that is not JSON was run as one".to_owned(),
        )),
    }
}

/// The JSON text: the argument, a file, or standard input for `-` as the argument or the file. A
/// UTF-8 byte order mark in front of it is not part of it.
fn input(argument: Option<&str>, file: Option<&Path>) -> Result<String> {
    let text = match (argument, file) {
        (Some("-"), None) => read_text(Path::new("-"))?,
        (Some(text), None) => text.to_owned(),
        (None, Some(path)) => read_text(path)?,
        // The argument group takes exactly one of them.
        _ => {
            return Err(Failure::Usage(
                "give the JSON, or --file with its path".to_owned(),
            ));
        }
    };
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    })
}

/// `text` as a `T`, as the core reads it. When it is not one but is an `Other`, the failure says
/// so and names the command that runs it. `wanted` and `other` are a kind and its `keel` command.
fn read_as<T, Other>(text: &str, wanted: (&str, &str), other: (&str, &str)) -> Result<T>
where
    T: DeserializeOwned,
    Other: DeserializeOwned,
{
    serde_json::from_str::<T>(text).map_err(|error| {
        if serde_json::from_str::<Other>(text).is_ok() {
            Failure::Input(format!(
                "this is a {}, not a {}: run it with `{}`; `{}` runs {}s only",
                other.0, wanted.0, other.1, wanted.1, wanted.0
            ))
        } else {
            Failure::Input(format!("not a valid {}: {error}", wanted.0))
        }
    })
}

fn json<T: Serialize>(value: &T) -> Result<Answer> {
    serde_json::to_string(value)
        .map(Answer::Json)
        .map_err(|error| Failure::Output(format!("cannot write the answer as JSON: {error}")))
}

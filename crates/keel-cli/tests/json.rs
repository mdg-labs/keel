//! The built `keel` binary's `query` and `exec` on temporary data folders: one core query or
//! command given as JSON, what they refuse and what a refusal leaves alone. Each test makes the
//! workspace it works on with `keel-core` (as the app would) and runs the binary as a process of
//! its own.

mod common;

use std::io::Write as _;
use std::path::Path;
use std::process::Stdio;

use common::{
    Out, TempDir, config, create, dir, finish, folder, human, item, keel, project, run_keel,
};
use keel_core::{Command as CoreCommand, Core, NodeKind, Version};
use serde_json::{Value, json};

/// A workspace "Home" with the project KEEL and the epic KEEL-1 under it, made by a human.
fn setup(data: &TempDir) {
    let mut core = create(data, "Home", 1);
    let keel = project(&mut core, "Keel", "KEEL");
    item(&mut core, NodeKind::Epic, keel, "Launch");
}

fn version(data: &TempDir) -> Version {
    Core::open(&folder(data, "Home"), config(77))
        .unwrap()
        .version()
        .unwrap()
}

fn history(data: &TempDir) -> Vec<Value> {
    let out = run_keel(data, &["--json", "history", "--limit", "1000"]);
    assert_eq!(out.code, 0, "{out:?}");
    out.json()["entries"].as_array().unwrap().clone()
}

fn people(data: &TempDir) -> Vec<String> {
    let out = run_keel(data, &["--json", "person", "list"]);
    assert_eq!(out.code, 0, "{out:?}");
    out.json()
        .as_array()
        .unwrap()
        .iter()
        .map(|person| person["display_name"].as_str().unwrap().to_owned())
        .collect()
}

fn project_id(data: &TempDir, key: &str) -> String {
    let out = run_keel(data, &["--json", "project", "show", key]);
    assert_eq!(out.code, 0, "{out:?}");
    out.json()["id"].as_str().unwrap().to_owned()
}

fn exec(data: &TempDir, json: &Value) -> Out {
    run_keel(data, &["exec", &json.to_string()])
}

/// Runs `keel args` with `input` on standard input.
fn with_stdin(data: &TempDir, args: &[&str], input: &[u8]) -> Out {
    let mut child = keel(&dir(data))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    finish(child.wait_with_output().unwrap())
}

/// A refusal that changed nothing: exit code 1, nothing on standard output, the workspace at the
/// version it had and no person of the agent.
fn refused(data: &TempDir, out: &Out, before: &Version) {
    assert_eq!(out.code, 1, "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(!out.stderr.is_empty(), "{out:?}");
    assert_eq!(&version(data), before, "{out:?}");
    assert!(
        !people(data).contains(&"Claude via CLI".to_owned()),
        "{out:?}"
    );
}

// ---- keel query ----------------------------------------------------------------------------

#[test]
fn a_query_comes_from_an_argument_a_file_or_standard_input_and_prints_the_core_result() {
    let data = TempDir::new();
    setup(&data);
    let text = json!({"type": "list_projects"}).to_string();
    let before = version(&data);

    let by_argument = run_keel(&data, &["query", &text]);
    assert_eq!(by_argument.code, 0, "{by_argument:?}");
    let result = by_argument.json();
    assert_eq!(result["type"], "projects");
    assert_eq!(result["value"].as_array().unwrap().len(), 1);
    assert_eq!(result["value"][0]["title"], "Keel");

    let path = data.path("query.json");
    std::fs::write(&path, &text).unwrap();
    let by_file = run_keel(&data, &["query", "--file", path.to_str().unwrap()]);
    assert_eq!(by_file.json(), result);

    let by_stdin = with_stdin(&data, &["query", "-"], text.as_bytes());
    assert_eq!(by_stdin.json(), result);
    let by_file_stdin = with_stdin(&data, &["query", "--file", "-"], text.as_bytes());
    assert_eq!(by_file_stdin.json(), result);

    // JSON is printed with and without --json, as one value on a line.
    let flagged = run_keel(&data, &["--json", "query", &text]);
    assert_eq!(flagged.stdout, by_argument.stdout);
    assert_eq!(by_argument.stdout.lines().count(), 1);

    // A read writes nothing: no commit and no person of the agent.
    assert_eq!(version(&data), before);
    assert!(!people(&data).contains(&"Claude via CLI".to_owned()));
}

#[test]
fn a_query_refuses_a_command_and_names_exec() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    let command = json!({"type": "create_project", "name": "Garden", "key_prefix": "GRD",
        "workflow": null});

    let out = run_keel(&data, &["--json", "query", &command.to_string()]);
    refused(&data, &out, &before);
    let error = out.error();
    assert_eq!(error["kind"], "validation");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("command") && message.contains("keel exec"),
        "{message}"
    );
}

#[test]
fn an_exec_refuses_a_query_and_names_query() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);

    let out = exec(&data, &json!({"type": "list_projects"}));
    refused(&data, &out, &before);
    assert!(out.stderr.starts_with("keel: invalid: "), "{out:?}");
    assert!(
        out.stderr.contains("query") && out.stderr.contains("keel query"),
        "{out:?}"
    );
}

#[test]
fn a_query_with_an_unknown_field_a_repeated_key_or_a_wrong_type_is_refused() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    for text in [
        r#"{"type": "list_projects", "pgae": 1}"#,
        r#"{"type": "list_projects", "include_deleted": false, "include_deleted": true}"#,
        r#"{"type": "list_projects", "include_deleted": "yes"}"#,
        r#"{"type": "no_such_query"}"#,
        r#"{"type": "list_projects"} {"type": "list_projects"}"#,
        r#"[{"type": "list_projects"}]"#,
        "",
    ] {
        let out = run_keel(&data, &["--json", "query", text]);
        refused(&data, &out, &before);
        assert_eq!(out.error()["kind"], "validation", "{text}: {out:?}");
    }
}

// ---- keel exec -----------------------------------------------------------------------------

#[test]
fn a_command_runs_as_the_agent_in_one_commit_and_prints_what_the_core_did() {
    let data = TempDir::new();
    setup(&data);
    let setup_entries = history(&data);
    let command = json!({"type": "create_project", "name": "Garden", "key_prefix": "GRD",
        "workflow": null});

    let out = exec(&data, &command);
    assert_eq!(out.code, 0, "{out:?}");
    let executed = out.json();
    assert!(executed["change"].is_object(), "{executed}");
    assert_eq!(executed["created"].as_array().unwrap().len(), 1);
    assert_eq!(executed["inverse"]["type"], "delete_project");

    let entries = history(&data);
    let new = &entries[..entries.len() - setup_entries.len()];
    // The agent's person is written first, as a commit of its own, and then the command.
    let commands: Vec<&str> = new
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .collect();
    assert_eq!(commands, ["create_project", "create_person"], "{new:?}");
    assert!(
        new.iter().all(|entry| {
            entry["client"] == "cli" && entry["author"]["name"] == "Claude via CLI"
        })
    );
    assert_eq!(
        run_keel(&data, &["--json", "project", "show", "GRD"]).json()["name"],
        "Garden"
    );

    // The same command, as the inverse the core returned, undoes it; another agent is another
    // person.
    let undone = run_keel(
        &data,
        &["--agent", "Other", "exec", &executed["inverse"].to_string()],
    );
    assert_eq!(undone.code, 0, "{undone:?}");
    assert!(people(&data).contains(&"Other via CLI".to_owned()));
}

#[test]
fn a_command_comes_from_a_file_or_standard_input_with_or_without_a_byte_order_mark() {
    let data = TempDir::new();
    setup(&data);
    let text = |name: &str, key: &str| {
        json!({"type": "create_project", "name": name, "key_prefix": key, "workflow": null})
            .to_string()
    };

    let path = data.path("command.json");
    std::fs::write(&path, text("Garden", "GRD")).unwrap();
    let out = run_keel(&data, &["exec", "--file", path.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{out:?}");

    let out = with_stdin(&data, &["exec", "-"], text("Shed", "SHD").as_bytes());
    assert_eq!(out.code, 0, "{out:?}");

    let mut with_mark = b"\xEF\xBB\xBF".to_vec();
    with_mark.extend_from_slice(text("Pond", "PND").as_bytes());
    let out = with_stdin(&data, &["exec", "--file", "-"], &with_mark);
    assert_eq!(out.code, 0, "{out:?}");
    std::fs::write(&path, &with_mark).unwrap();
    let from_file = run_keel(&data, &["query", "--file", path.to_str().unwrap()]);
    // The mark is dropped before the text is read; a command in a query is still a command.
    assert_eq!(from_file.code, 1, "{from_file:?}");
    assert!(from_file.stderr.contains("keel exec"), "{from_file:?}");

    for key in ["GRD", "SHD", "PND"] {
        let shown = run_keel(&data, &["project", "show", key]);
        assert_eq!(shown.code, 0, "{shown:?}");
    }
}

#[test]
fn input_that_cannot_be_read_is_wrong_usage() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);

    let missing = data.path("missing.json");
    let out = run_keel(&data, &["exec", "--file", missing.to_str().unwrap()]);
    assert_eq!(out.code, 2, "{out:?}");
    let out = with_stdin(&data, &["exec", "-"], b"\xFF\xFE{}");
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.contains("not valid UTF-8"), "{out:?}");
    for args in [
        &["exec"][..],
        &["query"][..],
        &["exec", "{}", "--file", "x.json"][..],
        &["exec", "--list", "{}"][..],
        &["exec", "--list", "--file", "x.json"][..],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
    }
    assert_eq!(version(&data), before);
}

#[test]
fn an_unknown_option_is_wrong_usage_and_not_json_input() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);

    for command in ["query", "exec"] {
        let out = run_keel(&data, &[command, "--bogus"]);
        assert_eq!(out.code, 2, "{command}: {out:?}");
        assert!(out.stderr.contains("--bogus"), "{command}: {out:?}");
        assert!(
            out.stderr.contains("unexpected argument"),
            "{command}: {out:?}"
        );
        assert!(out.stdout.is_empty(), "{command}: {out:?}");
    }
    assert_eq!(version(&data), before);

    let out = with_stdin(&data, &["query", "-"], br#"{"type": "list_projects"}"#);
    assert_eq!(out.code, 0, "{out:?}");
}

#[test]
fn a_command_with_an_unknown_field_a_repeated_key_or_a_wrong_type_changes_nothing() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    let id = project_id(&data, "KEEL");
    for text in [
        // an unknown field, at the top and nested in a batch
        format!(r#"{{"type": "rename_project", "id": "{id}", "name": "X", "nmae": "Y"}}"#),
        format!(
            r#"{{"type": "batch", "commands": [{{"type": "rename_project", "id": "{id}", "name": "X", "extra": 1}}]}}"#
        ),
        // a repeated key, at the top and nested
        format!(r#"{{"type": "rename_project", "id": "{id}", "name": "X", "name": "Y"}}"#),
        format!(
            r#"{{"type": "batch", "commands": [{{"type": "rename_project", "id": "{id}", "id": "{id}", "name": "X"}}]}}"#
        ),
        // a wrong type
        format!(r#"{{"type": "rename_project", "id": "{id}", "name": 7}}"#),
        r#"{"type": "rename_project", "id": 7, "name": "X"}"#.to_owned(),
        r#"{"type": "rename_project"}"#.to_owned(),
        r#"{"type": "no_such_command"}"#.to_owned(),
        // not an object, or more than one
        r#""rename_project""#.to_owned(),
        r"[]".to_owned(),
        String::new(),
        format!(
            r#"{{"type": "rename_project", "id": "{id}", "name": "X"}} {{"type": "rename_project", "id": "{id}", "name": "Y"}}"#
        ),
        // what the core has no command for: raw updates, the document, SQL
        r#"{"type": "import_updates", "updates": []}"#.to_owned(),
        r#"{"type": "export_document"}"#.to_owned(),
        r#"{"type": "sql", "statement": "delete from nodes"}"#.to_owned(),
    ] {
        let out = run_keel(&data, &["--json", "exec", &text]);
        refused(&data, &out, &before);
        assert_eq!(out.error()["kind"], "validation", "{text}: {out:?}");
        let text_out = run_keel(&data, &["exec", &text]);
        refused(&data, &text_out, &before);
        assert!(
            text_out.stderr.starts_with("keel: invalid: "),
            "{text_out:?}"
        );
    }
    // The name is the one it was.
    assert_eq!(
        run_keel(&data, &["--json", "project", "show", "KEEL"]).json()["name"],
        "Keel"
    );
}

#[test]
fn a_refusal_of_the_core_is_printed_as_the_core_words_it() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    let id = project_id(&data, "KEEL");

    let out = run_keel(
        &data,
        &[
            "--json",
            "exec",
            &json!({"type": "rename_project", "id": "01900000-0000-7000-8000-0000000000ff",
                "name": "X"})
            .to_string(),
        ],
    );
    refused(&data, &out, &before);
    assert_eq!(out.error()["kind"], "not_found");

    // A project that is deleted cannot be renamed.
    let deleted = exec(&data, &json!({"type": "delete_project", "id": id}));
    assert_eq!(deleted.code, 0, "{deleted:?}");
    let after_delete = version(&data);
    let out = exec(
        &data,
        &json!({"type": "rename_project", "id": id, "name": "X"}),
    );
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(version(&data), after_delete);
}

#[test]
fn a_batch_whose_second_command_is_refused_changes_nothing() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    let id = project_id(&data, "KEEL");
    let batch = json!({"type": "batch", "commands": [
        {"type": "rename_project", "id": id, "name": "Renamed"},
        {"type": "rename_project", "id": "01900000-0000-7000-8000-0000000000ff", "name": "X"},
    ]});

    let out = run_keel(&data, &["--json", "exec", &batch.to_string()]);
    refused(&data, &out, &before);
    assert_eq!(out.error()["kind"], "not_found");
    assert_eq!(
        run_keel(&data, &["--json", "project", "show", "KEEL"]).json()["name"],
        "Keel"
    );
}

#[test]
fn a_batch_that_succeeds_is_one_commit_of_the_agents_person() {
    let data = TempDir::new();
    setup(&data);
    let before = history(&data).len();
    let id = project_id(&data, "KEEL");
    let batch = json!({"type": "batch", "commands": [
        {"type": "rename_project", "id": id, "name": "Renamed"},
        {"type": "create_project", "name": "Garden", "key_prefix": "GRD", "workflow": null},
        {"type": "create_project", "name": "Shed", "key_prefix": "SHD", "workflow": null},
    ]});

    let out = exec(&data, &batch);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.json()["created"].as_array().unwrap().len(), 2);

    // Each entity the batch changed has an entry, and every one of them was written by the
    // command "batch": a rename and two creations that ran as commands of their own would carry
    // their own names. The agent's person, written first, is the only other entry.
    let entries = history(&data);
    let new = &entries[..entries.len() - before];
    let mut commands: Vec<&str> = new
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .collect();
    commands.sort_unstable();
    assert_eq!(
        commands,
        ["batch", "batch", "batch", "create_person"],
        "{new:?}"
    );
    assert!(
        new.iter().all(|entry| {
            entry["client"] == "cli" && entry["author"]["name"] == "Claude via CLI"
        })
    );
    for key in ["KEEL", "GRD", "SHD"] {
        assert_eq!(run_keel(&data, &["project", "show", key]).code, 0, "{key}");
    }
    assert_eq!(
        run_keel(&data, &["--json", "project", "show", "KEEL"]).json()["name"],
        "Renamed"
    );
}

#[test]
fn a_workspace_written_by_a_newer_keel_refuses_exec_and_still_answers_query() {
    let data = TempDir::new();
    setup(&data);
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let before = version(&data);

    let out = run_keel(
        &data,
        &[
            "--json",
            "exec",
            &json!({"type": "create_project", "name": "Garden", "key_prefix": "GRD",
                "workflow": null})
            .to_string(),
        ],
    );
    assert_eq!(out.code, 1, "{out:?}");
    let last: Value = serde_json::from_str(out.stderr.lines().last().unwrap()).unwrap();
    assert_eq!(last["kind"], "read_only");
    assert_eq!(version(&data), before);

    let out = run_keel(&data, &["query", r#"{"type": "list_projects"}"#]);
    assert_eq!(out.code, 0, "{out:?}");
}

// ---- keel exec --list ------------------------------------------------------------------------

#[test]
fn the_list_prints_the_names_of_all_commands_and_opens_no_workspace() {
    // No workspace exists in this data folder.
    let data = TempDir::new();
    let names = CoreCommand::NAMES;
    assert!(names.contains(&"batch") && names.contains(&"create_project"));

    let out = run_keel(&data, &["exec", "--list"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout.lines().collect::<Vec<_>>(), names);
    assert!(!Path::new(&dir(&data)).join("workspaces").exists());

    let out = run_keel(&data, &["--json", "exec", "--list"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.json(), json!(names));

    for args in [
        &["--workspace", "Home", "exec", "--list"][..],
        &["--agent", "Other", "exec", "--list"][..],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
    }
}

#[test]
fn the_help_says_where_the_payloads_are_described_and_how_the_json_is_given() {
    let data = TempDir::new();
    for (command, described) in [
        ("exec", "crates/keel-core/src/commands/mod.rs"),
        ("query", "crates/keel-core/src/query.rs"),
    ] {
        let out = run_keel(&data, &[command, "--help"]);
        assert_eq!(out.code, 0, "{out:?}");
        for needle in [described, "--file", "standard input", "byte order mark"] {
            assert!(out.stdout.contains(needle), "{command}: {needle}: {out:?}");
        }
    }
    let out = run_keel(&data, &["exec", "--help"]);
    assert!(out.stdout.contains("--list"), "{out:?}");
}

#[test]
fn the_refusal_of_a_bad_key_says_which_key_it_is() {
    let data = TempDir::new();
    setup(&data);
    let id = project_id(&data, "KEEL");
    for (text, expected) in [
        (
            format!(r#"{{"type": "rename_project", "id": "{id}", "name": "X", "nmae": "Y"}}"#),
            "unknown field `nmae`",
        ),
        (
            format!(r#"{{"type": "rename_project", "id": "{id}", "name": "X", "name": "Y"}}"#),
            "duplicate field `name`",
        ),
    ] {
        let out = run_keel(&data, &["exec", &text]);
        assert_eq!(out.code, 1, "{out:?}");
        assert!(out.stderr.contains(expected), "{expected}: {out:?}");
    }
}

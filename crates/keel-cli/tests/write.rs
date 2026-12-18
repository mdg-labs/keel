//! The built `keel` binary's write commands on temporary data folders: who they write as, what
//! they refuse and what a refusal leaves alone. Each test makes the workspace it writes to with
//! `keel-core` (as the app would), runs the binary as a process of its own and reads the result
//! back through the binary and through the core.

#![allow(clippy::too_many_lines)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use common::{
    Out, TempDir, config, create, dir, finish, folder, human, item, keel, person, project, run,
    run_keel,
};
use keel_core::{
    ChangedEntity, Command as CoreCommand, Core, FieldType, NewStatus, NodeKind, StatusCategory,
    Version,
};
use serde_json::Value;

const WAIT: Duration = Duration::from_secs(60);

/// What a workspace "Home" holds: the project KEEL with the epic KEEL-1 and the task KEEL-2
/// under it, the project OPS, the person Bea and four custom fields enabled for KEEL.
fn setup(data: &TempDir) {
    let mut core = create(data, "Home", 1);
    let keel = project(&mut core, "Keel", "KEEL");
    project(&mut core, "Operations", "OPS");
    let epic = item(&mut core, NodeKind::Epic, keel, "Launch");
    item(&mut core, NodeKind::Task, epic, "Write docs");
    person(&mut core, "Bea");
    run(
        &mut core,
        CoreCommand::CreateWorkflow {
            name: "Simple".to_owned(),
            statuses: vec![
                NewStatus {
                    name: "Open".to_owned(),
                    category: StatusCategory::Todo,
                    color: "gray".to_owned(),
                },
                NewStatus {
                    name: "Closed".to_owned(),
                    category: StatusCategory::Done,
                    color: "green".to_owned(),
                },
            ],
        },
    );
    for (name, field_type, options) in [
        ("Estimate", FieldType::Number, vec![]),
        ("Area", FieldType::SingleSelect, vec!["Web", "Api"]),
        ("Labels", FieldType::MultiSelect, vec!["red", "blue"]),
        ("Note", FieldType::Text, vec![]),
    ] {
        let created = run(
            &mut core,
            CoreCommand::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.into_iter().map(str::to_owned).collect(),
            },
        );
        let Some(ChangedEntity::Field(field)) = created
            .into_iter()
            .find(|entity| matches!(entity, ChangedEntity::Field(_)))
        else {
            panic!("no field created");
        };
        run(
            &mut core,
            CoreCommand::EnableFieldForProject {
                field,
                project: keel,
            },
        );
    }
}

fn ok(data: &TempDir, args: &[&str]) -> Out {
    let out = run_keel(data, args);
    assert_eq!(out.code, 0, "{args:?}: {out:?}");
    out
}

fn refused(data: &TempDir, args: &[&str]) -> Out {
    let out = run_keel(data, args);
    assert_eq!(out.code, 1, "{args:?}: {out:?}");
    assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    out
}

/// The ID of the workspace called `name`, as `workspace list` says it.
fn workspace_id(data: &TempDir, name: &str) -> String {
    ok(data, &["--json", "workspace", "list"])
        .json()
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Runs a command line the CLI printed, as printed, in a process whose environment chooses the
/// workspace `chosen`.
fn replay(data: &TempDir, printed: &str, chosen: &str) -> Out {
    let words: Vec<&str> = printed.split_whitespace().collect();
    assert_eq!(words[0], "keel", "{printed}");
    finish(
        keel(&dir(data))
            .env("KEEL_WORKSPACE", chosen)
            .args(&words[1..])
            .output()
            .unwrap(),
    )
}

fn shown(data: &TempDir, task: &str) -> Value {
    ok(data, &["--json", "task", "show", task]).json()
}

/// The document version of the workspace, read by opening it as the human.
fn version(data: &TempDir) -> Version {
    Core::open(&folder(data, "Home"), config(77))
        .unwrap()
        .version()
        .unwrap()
}

fn person_names(data: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = ok(data, &["--json", "person", "list"])
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|person| person["display_name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn history(data: &TempDir) -> Vec<Value> {
    ok(data, &["--json", "history", "--limit", "1000"]).json()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

// ---- what the commands do ---------------------------------------------------------------------

#[test]
fn a_project_is_created_renamed_deleted_and_restored() {
    let data = TempDir::new();
    setup(&data);

    let created = ok(
        &data,
        &["--json", "project", "create", "Garden", "--key", "grd"],
    )
    .json();
    assert_eq!(created["changed"], true);
    assert_eq!(created["action"], "created");
    assert_eq!(created["kind"], "project");
    assert_eq!(created["key"], "GRD");
    let id = created["id"].as_str().unwrap().to_owned();
    assert!(created["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert_eq!(
        ok(&data, &["--json", "project", "show", "GRD"]).json()["name"],
        "Garden"
    );

    let renamed = ok(&data, &["--json", "project", "rename", "grd", "Allotment"]).json();
    assert_eq!(
        (renamed["action"].as_str(), renamed["id"].as_str()),
        (Some("renamed"), Some(&*id))
    );
    assert_eq!(
        ok(&data, &["--json", "project", "show", "GRD"]).json()["name"],
        "Allotment"
    );

    let text = ok(&data, &["project", "delete", "GRD"]).stdout;
    let home = workspace_id(&data, "Home");
    assert!(
        text.contains("Deleted project GRD")
            && text.contains(&format!("keel --workspace {home} project restore {id}\n")),
        "{text}"
    );
    let deleted = ok(&data, &["--json", "project", "list"]).json();
    assert!(
        !deleted
            .as_array()
            .unwrap()
            .iter()
            .any(|project| project["key"] == "GRD")
    );
    let restored = ok(&data, &["--json", "project", "restore", "GRD"]).json();
    assert_eq!(restored["action"], "restored");
    assert_eq!(
        ok(&data, &["--json", "project", "show", "GRD"]).json()["name"],
        "Allotment"
    );

    let own_workflow = ok(
        &data,
        &[
            "--json",
            "project",
            "create",
            "Mill",
            "--key",
            "MLL",
            "--workflow",
            "simple",
        ],
    )
    .json();
    assert_eq!(own_workflow["key"], "MLL");
    assert_eq!(
        ok(&data, &["--json", "project", "show", "MLL"]).json()["workflow"]["name"],
        "Simple"
    );
    assert_eq!(
        ok(&data, &["--json", "project", "show", "GRD"]).json()["workflow"]["name"],
        "Default"
    );
    let no_workflow = refused(
        &data,
        &[
            "project",
            "create",
            "X",
            "--key",
            "XXX",
            "--workflow",
            "nothing",
        ],
    );
    assert!(no_workflow.stderr.contains("nothing"), "{no_workflow:?}");
    let taken = refused(&data, &["project", "create", "Again", "--key", "keel"]);
    assert!(taken.stderr.contains("KEEL"), "{taken:?}");
}

#[test]
fn a_task_is_created_with_every_option_and_read_back() {
    let data = TempDir::new();
    setup(&data);

    let out = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "Ship it",
            "--parent",
            "KEEL-1",
            "--kind",
            "task",
            "--description",
            "Line one\nline two",
            "--status",
            "in progress",
            "--assignee",
            "Bea",
            "--priority",
            "high",
            "--start-date",
            "2026-12-01",
            "--due-date",
            "2026-12-24",
            "--field",
            "Estimate=3.5",
            "--field",
            "Area=Api",
            "--field",
            "Labels=[\"red\",\"blue\"]",
            "--field",
            "Note=numbers like 12 stay text",
            "--first",
        ],
    )
    .json();
    assert_eq!(out["changed"], true);
    assert_eq!(out["action"], "created");
    assert_eq!(out["kind"], "task");
    assert_eq!(out["key"], "KEEL-3");

    let task = shown(&data, "KEEL-3");
    assert_eq!(task["id"], out["id"]);
    assert_eq!(task["title"], "Ship it");
    assert_eq!(task["description"], "Line one\nline two");
    assert_eq!(task["status"]["name"], "In progress");
    assert_eq!(task["assignees"][0]["name"], "Bea");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["start_date"], "2026-12-01");
    assert_eq!(task["due_date"], "2026-12-24");
    assert_eq!(task["parent"]["key"], "KEEL-1");
    let fields: BTreeMap<String, Value> = task["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| {
            (
                field["field"]["name"].as_str().unwrap().to_owned(),
                field.clone(),
            )
        })
        .collect();
    assert_eq!(fields["Estimate"]["value"]["value"], 3.5);
    assert_eq!(fields["Area"]["options"][0]["name"], "Api");
    assert_eq!(fields["Labels"]["options"].as_array().unwrap().len(), 2);
    assert_eq!(
        fields["Note"]["value"]["value"],
        "numbers like 12 stay text"
    );
    let siblings = ok(&data, &["--json", "task", "children", "KEEL-1"]).keys();
    assert_eq!(siblings, ["KEEL-3", "KEEL-2"]);

    let epic = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "Big",
            "--project",
            "keel",
            "--kind",
            "epic",
        ],
    )
    .json();
    assert_eq!(
        (epic["kind"].as_str(), epic["key"].as_str()),
        (Some("epic"), Some("KEEL-4"))
    );
    let after = ok(
        &data,
        &[
            "--json", "task", "create", "Between", "--parent", "KEEL-1", "--after", "KEEL-3",
        ],
    )
    .json();
    assert_eq!(after["key"], "KEEL-5");
    assert_eq!(
        ok(&data, &["--json", "task", "children", "KEEL-1"]).keys(),
        ["KEEL-3", "KEEL-5", "KEEL-2"]
    );
    let sub = ok(
        &data,
        &[
            "--json", "task", "create", "Part", "--parent", "KEEL-2", "--kind", "subtask",
        ],
    )
    .json();
    assert_eq!(sub["kind"], "subtask");

    let text = ok(&data, &["task", "create", "Plain", "--project", "OPS"]).stdout;
    assert!(text.starts_with("Created task OPS-1 ("), "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
}

#[test]
fn a_description_keeps_its_line_breaks_whether_it_comes_from_an_argument_a_file_or_stdin() {
    let data = TempDir::new();
    setup(&data);
    let dir_path = data.path("input");
    fs::create_dir(&dir_path).unwrap();
    let file = dir_path.join("notes.md");
    let text = "# Title\r\n\r\nfirst\nsecond\r\n\n  indented\n\ttabbed\nlast without a break";
    fs::write(&file, text).unwrap();

    ok(&data, &["task", "describe", "KEEL-2", text]);
    assert_eq!(shown(&data, "KEEL-2")["description"], text);

    ok(
        &data,
        &[
            "task",
            "describe",
            "KEEL-1",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert_eq!(shown(&data, "KEEL-1")["description"], text);

    let mut child = keel(&dir(&data))
        .args([
            "--json",
            "task",
            "create",
            "From stdin",
            "--project",
            "KEEL",
            "--description-file",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let created = finish(child.wait_with_output().unwrap());
    assert_eq!(created.code, 0, "{created:?}");
    assert_eq!(
        shown(&data, created.json()["key"].as_str().unwrap())["description"],
        text
    );

    let mut child = keel(&dir(&data))
        .args(["task", "describe", "KEEL-2", "--file", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"replaced\n")
        .unwrap();
    assert_eq!(finish(child.wait_with_output().unwrap()).code, 0);
    assert_eq!(shown(&data, "KEEL-2")["description"], "replaced\n");

    let again = ok(
        &data,
        &["--json", "task", "describe", "KEEL-2", "replaced\n"],
    )
    .json();
    assert_eq!(again["changed"], false);
    let emptied = ok(&data, &["--json", "task", "describe", "KEEL-2", ""]).json();
    assert_eq!(emptied["changed"], true);
    assert_eq!(shown(&data, "KEEL-2")["description"], "");

    let missing = run_keel(
        &data,
        &[
            "task",
            "describe",
            "KEEL-2",
            "--file",
            dir_path.join("nope.md").to_str().unwrap(),
        ],
    );
    assert_eq!(missing.code, 2, "{missing:?}");
    assert!(missing.stderr.contains("cannot read"), "{missing:?}");
    let binary = dir_path.join("binary");
    fs::write(&binary, [0xff_u8, 0xfe, 0x00]).unwrap();
    let not_text = run_keel(
        &data,
        &[
            "task",
            "describe",
            "KEEL-2",
            "--file",
            binary.to_str().unwrap(),
        ],
    );
    assert_eq!(not_text.code, 2, "{not_text:?}");
    assert!(not_text.stderr.contains("UTF-8"), "{not_text:?}");
    let both = run_keel(
        &data,
        &["task", "describe", "KEEL-2", "text", "--file", "x"],
    );
    assert_eq!(both.code, 2, "{both:?}");
    let neither = run_keel(&data, &["task", "describe", "KEEL-2"]);
    assert_eq!(neither.code, 2, "{neither:?}");
}

#[test]
fn the_restore_command_names_the_workspace_and_the_entity() {
    let data = TempDir::new();
    setup(&data);
    let mut work = create(&data, "Work", 2);
    let work_project = project(&mut work, "Keel", "KEEL");
    item(&mut work, NodeKind::Task, work_project, "Work task");
    drop(work);
    let home = workspace_id(&data, "Home");

    // The printed command, run as printed, restores what the delete took.
    let run_printed = |printed: &str| {
        let words: Vec<&str> = printed.split_whitespace().collect();
        assert_eq!(words[0], "keel", "{printed}");
        run_keel(&data, &words[1..])
    };
    for (delete, kind) in [
        (&["task", "delete", "KEEL-2"][..], "task"),
        (&["project", "delete", "OPS"][..], "project"),
    ] {
        let mut args = vec!["--json", "--workspace", "Home"];
        args.extend_from_slice(delete);
        let deleted = ok(&data, &args).json();
        let printed = deleted["restore"].as_str().unwrap().to_owned();
        let id = deleted["id"].as_str().unwrap().to_owned();
        assert_eq!(
            printed,
            format!("keel --workspace {home} {kind} restore {id}")
        );
        let mut args = vec!["--workspace", "Home"];
        args.extend_from_slice(delete);
        // The text names it too (deleting again changes nothing, so restore first).
        let restored = run_printed(&printed);
        assert_eq!(restored.code, 0, "{restored:?}");
        let text = ok(&data, &args).stdout;
        assert!(
            text.contains(&format!(
                "Restore it with: keel --workspace {home} {kind} restore {id}"
            )),
            "{text}"
        );
        assert_eq!(
            run_printed(
                text.lines()
                    .last()
                    .unwrap()
                    .trim_start_matches("Restore it with: ")
            )
            .code,
            0
        );
    }
    let shown = ok(
        &data,
        &["--json", "--workspace", "Home", "task", "show", "KEEL-2"],
    )
    .json();
    assert!(
        shown["deleted"].is_null() || shown["deleted"] == false,
        "{shown}"
    );

    // Without the option the hint names the workspace the command chose, and the other
    // workspace is as it was.
    let single = TempDir::new();
    setup(&single);
    let deleted = ok(&single, &["--json", "task", "delete", "KEEL-2"]).json();
    assert_eq!(
        deleted["restore"],
        format!(
            "keel --workspace {} task restore {}",
            workspace_id(&single, "Home"),
            deleted["id"].as_str().unwrap()
        )
    );
    let work_task = ok(
        &data,
        &["--json", "--workspace", "Work", "task", "show", "KEEL-1"],
    )
    .json();
    assert_eq!(work_task["title"], "Work task");
}

#[test]
fn a_printed_restore_command_acts_on_the_workspace_and_entities_it_names() {
    let data = TempDir::new();
    setup(&data);
    // A second workspace with the same keys: KEEL, KEEL-1 and KEEL-2.
    let mut work = create(&data, "Work", 2);
    let work_project = project(&mut work, "Keel", "KEEL");
    let work_epic = item(&mut work, NodeKind::Epic, work_project, "Work epic");
    item(&mut work, NodeKind::Task, work_epic, "Work task");
    drop(work);
    let (home, work) = (workspace_id(&data, "Home"), workspace_id(&data, "Work"));

    // What a delete prints in one workspace names that workspace, not the one a run chooses.
    let deleted = ok(
        &data,
        &["--json", "--workspace", "Home", "task", "delete", "KEEL-2"],
    )
    .json();
    let home_restore = deleted["restore"].as_str().unwrap().to_owned();
    let home_task = deleted["id"].as_str().unwrap().to_owned();
    assert_eq!(
        home_restore,
        format!("keel --workspace {home} task restore {home_task}")
    );
    let deleted = ok(
        &data,
        &["--json", "--workspace", "Work", "task", "delete", "KEEL-2"],
    )
    .json();
    assert_eq!(
        deleted["restore"],
        format!(
            "keel --workspace {work} task restore {}",
            deleted["id"].as_str().unwrap()
        )
    );

    // Restored from a run whose environment chooses Work, the Home task is back and the Work task
    // of the same key stays deleted.
    let restored = replay(&data, &home_restore, "Work");
    assert_eq!(restored.code, 0, "{restored:?}");
    let in_home = ok(&data, &["--json", "--workspace", "Home", "task", "list"]).keys();
    let in_work = ok(&data, &["--json", "--workspace", "Work", "task", "list"]).keys();
    assert!(in_home.contains(&"KEEL-2".to_owned()), "{in_home:?}");
    assert!(!in_work.contains(&"KEEL-2".to_owned()), "{in_work:?}");
    assert_ne!(home, work);
}

#[test]
fn a_task_created_with_an_empty_description_says_it_was_created() {
    let data = TempDir::new();
    setup(&data);
    let empty_file = data.path("empty.md");
    fs::write(&empty_file, "").unwrap();

    let by_argument = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "Empty",
            "--project",
            "KEEL",
            "--description",
            "",
        ],
    )
    .json();
    assert_eq!(by_argument["changed"], true, "{by_argument}");
    assert_eq!(by_argument["action"], "created");
    assert_eq!(
        shown(&data, by_argument["key"].as_str().unwrap())["title"],
        "Empty"
    );

    let by_file = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "Empty file",
            "--project",
            "KEEL",
            "--description-file",
            empty_file.to_str().unwrap(),
        ],
    )
    .json();
    assert_eq!(by_file["changed"], true, "{by_file}");
    assert_ne!(by_file["key"], by_argument["key"]);

    let text = ok(
        &data,
        &[
            "task",
            "create",
            "Empty text",
            "--project",
            "KEEL",
            "--description",
            "",
        ],
    );
    assert!(text.stdout.starts_with("Created task "), "{text:?}");
}

#[test]
fn a_text_that_begins_with_a_dash_is_taken_as_given() {
    let data = TempDir::new();
    setup(&data);
    let list = "- [ ] a step\n- [ ] another";

    let created = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "Steps",
            "--project",
            "KEEL",
            "--description",
            list,
        ],
    )
    .json();
    let key = created["key"].as_str().unwrap();
    assert_eq!(shown(&data, key)["description"], list);

    ok(&data, &["task", "describe", "KEEL-2", "- a", "--json"]);
    assert_eq!(shown(&data, "KEEL-2")["description"], "- a");

    ok(&data, &["task", "edit", key, "--title", "- dashed title"]);
    assert_eq!(shown(&data, key)["title"], "- dashed title");

    // Positional text that takes dashes does not swallow the options after it.
    let plain = ok(
        &data,
        &["--json", "task", "create", "T", "--project", "KEEL"],
    )
    .json();
    assert_eq!(plain["changed"], true);
    let dashed = ok(
        &data,
        &["--json", "task", "create", "- T", "--project", "KEEL"],
    )
    .json();
    assert_eq!(
        shown(&data, dashed["key"].as_str().unwrap())["title"],
        "- T"
    );
    ok(&data, &["project", "rename", "OPS", "- Ops", "--json"]);
    ok(&data, &["task", "describe", "KEEL-2", "--json", "- b"]);
    assert_eq!(shown(&data, "KEEL-2")["description"], "- b");

    let rule = ok(
        &data,
        &[
            "task",
            "create",
            "Ruled",
            "--project",
            "KEEL",
            "--description",
            "---",
        ],
    );
    assert_eq!(rule.code, 0);

    // A person's name that begins with a dash is looked up, not read as an option.
    let nobody = refused(&data, &["task", "assign", key, "--add", "- nobody"]);
    assert!(nobody.stderr.contains("- nobody"), "{nobody:?}");

    // `-h` and `--help` still show the help.
    let help = ok(&data, &["task", "create", "--help"]);
    assert!(help.stdout.contains("--description"), "{help:?}");
    let short = ok(&data, &["task", "create", "-h"]);
    assert!(short.stdout.contains("--description"), "{short:?}");
}

#[test]
fn an_option_that_lost_its_value_is_not_stored_as_the_text() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    // A flag that follows takes the place of the value, and clap refuses what is left over.
    for args in [
        &[
            "task",
            "create",
            "Lost",
            "--project",
            "KEEL",
            "--description",
            "--status",
            "Done",
        ][..],
        &["task", "edit", "KEEL-2", "--title", "--priority", "high"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
    }
    // A flag or an unknown option that would be stored as the text is refused.
    for args in [
        &[
            "task",
            "create",
            "Lost",
            "--project",
            "KEEL",
            "--description",
            "--json",
        ][..],
        &[
            "task",
            "create",
            "Lost",
            "--project",
            "KEEL",
            "--description",
            "-h",
        ],
        &["task", "edit", "KEEL-2", "--title", "--json"],
        &["task", "assign", "KEEL-2", "--add", "--clear"],
        &["task", "describe", "KEEL-2", "--bogus"],
        &["task", "create", "--bogus", "--project", "KEEL"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
        assert!(
            out.stderr.contains("looks like an option"),
            "{args:?}: {out:?}"
        );
    }
    assert_eq!(version(&data), before);
    assert_eq!(
        ok(&data, &["--json", "task", "list", "--project", "KEEL"]).json()["total"],
        2
    );
}

#[test]
fn an_unknown_option_glued_to_its_value_is_not_stored_as_the_text() {
    let data = TempDir::new();
    setup(&data);
    let before = version(&data);
    for args in [
        &[
            "task",
            "describe",
            "KEEL-2",
            "--description=Steps to reproduce the bug",
        ][..],
        &[
            "task",
            "describe",
            "KEEL-2",
            "--description=line one\nline two",
        ],
        &[
            "task",
            "create",
            "--project",
            "KEEL",
            "--title=Fix the login bug",
        ],
        &[
            "task",
            "create",
            "--title=Fix the login bug",
            "--project",
            "KEEL",
        ],
        &[
            "task",
            "create",
            "T",
            "--project",
            "KEEL",
            "--description",
            "--title=a b",
        ],
        &["task", "edit", "KEEL-2", "--title", "-t=a b"],
        &["task", "assign", "KEEL-2", "--add", "--name=a b"],
        &[
            "project",
            "create",
            "--name=Renamed project",
            "--key",
            "REN",
        ],
        &["project", "rename", "OPS", "--name=Renamed project"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
        assert!(
            out.stderr.contains("looks like an option")
                || out.stderr.contains("begins like an option"),
            "{args:?}: {out:?}"
        );
    }
    assert_eq!(version(&data), before);

    // A text that only contains an option-shaped name, or has a space before the =, is text.
    for text in [
        "--force flag",
        "- [ ] a step",
        "---",
        "a --b=c",
        "--x y=z",
        "- a=b",
    ] {
        ok(&data, &["task", "describe", "KEEL-2", text]);
        assert_eq!(shown(&data, "KEEL-2")["description"], text);
    }

    // The way out for a description that really begins with an option and a value.
    let file = data.path("description.md");
    fs::write(&file, "--description=Steps to reproduce the bug").unwrap();
    ok(
        &data,
        &[
            "task",
            "describe",
            "KEEL-2",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert_eq!(
        shown(&data, "KEEL-2")["description"],
        "--description=Steps to reproduce the bug"
    );
    let created = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "From file",
            "--project",
            "KEEL",
            "--description-file",
            file.to_str().unwrap(),
        ],
    )
    .json();
    assert_eq!(
        shown(&data, created["key"].as_str().unwrap())["description"],
        "--description=Steps to reproduce the bug"
    );
}

#[test]
fn edit_changes_the_title_priority_and_dates_and_clears_each_optional_one() {
    let data = TempDir::new();
    setup(&data);
    ok(
        &data,
        &[
            "task",
            "create",
            "Dated",
            "--project",
            "KEEL",
            "--priority",
            "low",
            "--start-date",
            "2026-01-01",
            "--due-date",
            "2026-02-01",
        ],
    );

    let edited = ok(
        &data,
        &[
            "--json",
            "task",
            "edit",
            "KEEL-3",
            "--title",
            "Renamed",
            "--priority",
            "urgent",
            "--due-date",
            "2026-03-01",
        ],
    )
    .json();
    assert_eq!(
        (edited["action"].as_str(), edited["key"].as_str()),
        (Some("edited"), Some("KEEL-3"))
    );
    let task = shown(&data, "KEEL-3");
    assert_eq!(task["title"], "Renamed");
    assert_eq!(task["priority"], "urgent");
    assert_eq!(task["start_date"], "2026-01-01");
    assert_eq!(task["due_date"], "2026-03-01");

    ok(
        &data,
        &[
            "task",
            "edit",
            "KEEL-3",
            "--clear-priority",
            "--clear-start-date",
            "--clear-due-date",
        ],
    );
    let task = shown(&data, "KEEL-3");
    assert_eq!(task["title"], "Renamed");
    assert_eq!(task["priority"], Value::Null);
    assert_eq!(task["start_date"], Value::Null);
    assert_eq!(task["due_date"], Value::Null);

    ok(
        &data,
        &["task", "edit", "KEEL-3", "--start-date", "2026-05-05"],
    );
    assert_eq!(shown(&data, "KEEL-3")["start_date"], "2026-05-05");
    let same = ok(
        &data,
        &["--json", "task", "edit", "KEEL-3", "--title", "Renamed"],
    )
    .json();
    assert_eq!(same["changed"], false);

    for args in [
        &["task", "edit", "KEEL-3"][..],
        &[
            "task",
            "edit",
            "KEEL-3",
            "--priority",
            "low",
            "--clear-priority",
        ],
        &[
            "task",
            "edit",
            "KEEL-3",
            "--due-date",
            "2026-01-01",
            "--clear-due-date",
        ],
        &["task", "edit", "KEEL-3", "--due-date", "tomorrow"],
        &["task", "edit", "KEEL-3", "--priority", "huge"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
    }
    let order = refused(
        &data,
        &[
            "task",
            "edit",
            "KEEL-3",
            "--start-date",
            "2027-01-01",
            "--due-date",
            "2026-01-01",
        ],
    );
    assert_ne!(order.stderr, "");
}

#[test]
fn status_assign_move_delete_and_restore_each_run_one_core_command() {
    let data = TempDir::new();
    setup(&data);

    let moved = ok(&data, &["--json", "task", "status", "KEEL-2", "Done"]).json();
    assert_eq!(moved["action"], "status_set");
    assert_eq!(shown(&data, "KEEL-2")["status"]["name"], "Done");
    assert_eq!(
        ok(&data, &["--json", "task", "status", "KEEL-2", "done"]).json()["changed"],
        false
    );

    ok(
        &data,
        &["task", "assign", "KEEL-2", "--set", "Bea", "--set", "Ada"],
    );
    let names = |data: &TempDir| -> Vec<String> {
        let mut names: Vec<String> = shown(data, "KEEL-2")["assignees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|person| person["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(&data), ["Ada", "Bea"]);
    ok(&data, &["task", "assign", "KEEL-2", "--remove", "ada"]);
    assert_eq!(names(&data), ["Bea"]);
    ok(
        &data,
        &[
            "task", "assign", "KEEL-2", "--add", "Ada", "--remove", "Bea",
        ],
    );
    assert_eq!(names(&data), ["Ada"]);
    ok(&data, &["task", "assign", "KEEL-2", "--clear"]);
    assert_eq!(names(&data), Vec::<String>::new());
    let none = ok(&data, &["--json", "task", "assign", "KEEL-2", "--clear"]).json();
    assert_eq!(none["changed"], false);
    for args in [
        &["task", "assign", "KEEL-2"][..],
        &["task", "assign", "KEEL-2", "--clear", "--add", "Bea"],
        &["task", "assign", "KEEL-2", "--set", "Bea", "--add", "Ada"],
        &[
            "task", "assign", "KEEL-2", "--add", "Bea", "--remove", "Bea",
        ],
    ] {
        assert_eq!(run_keel(&data, args).code, 2, "{args:?}");
    }
    let nobody = refused(&data, &["task", "assign", "KEEL-2", "--add", "Nobody"]);
    assert!(nobody.stderr.contains("Nobody"), "{nobody:?}");

    let into_ops = refused(&data, &["task", "move", "KEEL-2", "--parent", "OPS"]);
    assert_ne!(into_ops.stderr, "");
    ok(
        &data,
        &[
            "task",
            "create",
            "Other epic",
            "--project",
            "KEEL",
            "--kind",
            "epic",
        ],
    );
    let moved = ok(
        &data,
        &["--json", "task", "move", "KEEL-2", "--parent", "KEEL-3"],
    )
    .json();
    assert_eq!(moved["action"], "moved");
    assert_eq!(shown(&data, "KEEL-2")["parent"]["key"], "KEEL-3");
    ok(&data, &["task", "create", "Sibling", "--parent", "KEEL-3"]);
    ok(
        &data,
        &["task", "move", "KEEL-4", "--parent", "KEEL-3", "--first"],
    );
    assert_eq!(
        ok(&data, &["--json", "task", "children", "KEEL-3"]).keys(),
        ["KEEL-4", "KEEL-2"]
    );
    ok(
        &data,
        &[
            "task", "move", "KEEL-4", "--parent", "KEEL-3", "--after", "KEEL-2",
        ],
    );
    assert_eq!(
        ok(&data, &["--json", "task", "children", "KEEL-3"]).keys(),
        ["KEEL-2", "KEEL-4"]
    );

    let deleted = ok(&data, &["--json", "task", "delete", "KEEL-3"]).json();
    assert_eq!(deleted["action"], "deleted");
    assert_eq!(
        deleted["restore"],
        format!(
            "keel --workspace {} task restore {}",
            workspace_id(&data, "Home"),
            deleted["id"].as_str().unwrap()
        )
    );
    let text = ok(&data, &["task", "show", "KEEL-3", "--deleted"]).stdout;
    assert!(text.contains("Deleted:"), "{text}");
    assert!(
        !ok(&data, &["--json", "task", "list"])
            .keys()
            .contains(&"KEEL-2".to_owned()),
        "a task below a deleted one is deleted with it"
    );
    let text = ok(&data, &["task", "restore", "KEEL-3"]).stdout;
    assert!(text.starts_with("Restored epic KEEL-3 ("), "{text}");
    assert!(
        ok(&data, &["--json", "task", "list"])
            .keys()
            .contains(&"KEEL-2".to_owned())
    );

    let again = refused(&data, &["task", "restore", "KEEL-3"]);
    assert!(again.stderr.contains("not deleted"), "{again:?}");
    ok(&data, &["task", "delete", "KEEL-3"]);
    let twice = refused(&data, &["task", "delete", "KEEL-3"]);
    assert!(twice.stderr.contains("already deleted"), "{twice:?}");
    let edit_deleted = refused(&data, &["task", "edit", "KEEL-3", "--title", "x"]);
    assert!(edit_deleted.stderr.contains("deleted"), "{edit_deleted:?}");
}

#[test]
fn field_values_are_set_and_cleared_as_one_commit_and_a_field_is_given_once() {
    let data = TempDir::new();
    setup(&data);
    let before = history(&data).len();

    let out = ok(
        &data,
        &[
            "--json",
            "task",
            "field",
            "KEEL-2",
            "Estimate=8",
            "Area=Web",
            "Labels=red",
            "Note=hello",
        ],
    )
    .json();
    assert_eq!(
        (out["action"].as_str(), out["changed"].as_bool()),
        (Some("fields_set"), Some(true))
    );
    let task = shown(&data, "KEEL-2");
    assert_eq!(task["fields"].as_array().unwrap().len(), 4);

    let entries = history(&data);
    let fresh: Vec<&Value> = entries[..entries.len() - before.min(entries.len())]
        .iter()
        .collect();
    // The agent's person is written by its first command, as a commit of its own.
    let commands: Vec<&str> = fresh
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .filter(|command| *command != "create_person")
        .collect();
    assert!(
        !commands.is_empty() && commands.iter().all(|command| *command == "batch"),
        "{commands:?}"
    );

    ok(
        &data,
        &[
            "task", "field", "KEEL-2", "--clear", "Estimate", "--clear", "Note", "Area=Api",
        ],
    );
    let task = shown(&data, "KEEL-2");
    let held: Vec<&str> = task["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|field| !field["value"].is_null())
        .map(|field| field["field"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(held, ["Area", "Labels"], "{}", task["fields"]);
    let api = &task["fields"][1];
    assert_eq!(api["options"][0]["name"], "Api");

    let one = ok(&data, &["--json", "task", "field", "KEEL-2", "Note=single"]).json();
    assert_eq!(one["changed"], true);
    let unchanged = ok(&data, &["--json", "task", "field", "KEEL-2", "Note=single"]).json();
    assert_eq!(unchanged["changed"], false);

    let version_before = version(&data);
    for args in [
        &["task", "field", "KEEL-2", "Note=a", "Note=b"][..],
        &["task", "field", "KEEL-2", "Note=a", "--clear", "Note"],
        &["task", "field", "KEEL-2", "Note=a", "note=b"],
        &["task", "field", "KEEL-2", "Estimate=1", "Estimate=2"],
        &[
            "task",
            "create",
            "Twice",
            "--project",
            "KEEL",
            "--field",
            "Note=a",
            "--field",
            "Note=b",
        ],
    ] {
        let out = run_keel(&data, args);
        assert!(out.code == 1 || out.code == 2, "{args:?}: {out:?}");
        assert!(
            out.stdout.is_empty() && !out.stderr.is_empty(),
            "{args:?}: {out:?}"
        );
    }
    assert_eq!(
        version(&data),
        version_before,
        "a field given twice wrote something"
    );
    let held_before = version(&data);
    let bad = refused(
        &data,
        &["task", "field", "KEEL-2", "Note=not kept", "Estimate=lots"],
    );
    assert_eq!(version(&data), held_before, "half of a batch was written");
    let note = shown(&data, "KEEL-2")["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["field"]["name"] == "Note")
        .unwrap()["value"]["value"]
        .clone();
    assert_eq!(note, "single");
    assert_ne!(bad.stderr, "");
    let unknown = refused(&data, &["task", "field", "KEEL-2", "Colour=red"]);
    assert!(unknown.stderr.contains("Colour"), "{unknown:?}");
    assert_eq!(
        run_keel(&data, &["task", "field", "KEEL-2", "Estimate"]).code,
        2
    );
    assert_eq!(run_keel(&data, &["task", "field", "KEEL-2"]).code, 2);
}

// ---- what a write is attributed to -----------------------------------------------------------

#[test]
fn every_change_is_written_by_the_agents_person_through_the_cli_and_none_by_the_human() {
    let data = TempDir::new();
    setup(&data);
    let setup_entries = history(&data);
    let human_id = human().person.to_string();
    assert!(
        setup_entries
            .iter()
            .any(|entry| entry["author"]["id"] == human_id)
    );

    ok(&data, &["project", "create", "Garden", "--key", "GRD"]);
    ok(&data, &["project", "rename", "GRD", "Allotment"]);
    ok(
        &data,
        &[
            "task",
            "create",
            "New",
            "--project",
            "KEEL",
            "--description",
            "text",
        ],
    );
    ok(&data, &["task", "edit", "KEEL-3", "--title", "Newer"]);
    ok(&data, &["task", "status", "KEEL-3", "Done"]);
    ok(&data, &["task", "assign", "KEEL-3", "--set", "Bea"]);
    ok(&data, &["task", "field", "KEEL-3", "Note=x"]);
    ok(&data, &["task", "move", "KEEL-3", "--parent", "KEEL-1"]);
    ok(&data, &["task", "delete", "KEEL-3"]);
    ok(&data, &["task", "restore", "KEEL-3"]);
    ok(&data, &["project", "delete", "GRD"]);
    ok(&data, &["project", "restore", "GRD"]);
    ok(
        &data,
        &[
            "--agent",
            "Other",
            "task",
            "describe",
            "KEEL-2",
            "by another agent",
        ],
    );

    let entries = history(&data);
    let new = entries.len() - setup_entries.len();
    assert!(new >= 14, "{new} new entries");
    let mut authors: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &entries[..new] {
        assert_eq!(entry["client"], "cli", "{entry}");
        *authors
            .entry(entry["author"]["name"].as_str().unwrap().to_owned())
            .or_default() += 1;
    }
    assert_eq!(
        authors.keys().map(String::as_str).collect::<Vec<_>>(),
        ["Claude via CLI", "Other via CLI"]
    );
    assert_eq!(entries[new..], setup_entries, "an earlier entry changed");
    assert!(
        entries[..new]
            .iter()
            .all(|entry| entry["author"]["id"] != human_id),
        "an entry of the human"
    );
    let people = person_names(&data);
    assert_eq!(people, ["Ada", "Bea", "Claude via CLI", "Other via CLI"]);
}

// ---- what a refusal and a no-op leave alone --------------------------------------------------

#[test]
fn a_refused_command_leaves_the_document_version_and_the_people_unchanged() {
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Warm up", "--project", "KEEL"]);
    let before = version(&data);
    let people = person_names(&data);

    // An agent that has never written: a refusal must not write its person either.
    let fresh = ["--agent", "Fresh"];
    let refusals: Vec<Vec<&str>> = vec![
        vec!["task", "status", "KEEL-2", "Nonexistent"],
        vec!["task", "move", "KEEL-1", "--parent", "KEEL-2"],
        vec!["task", "move", "KEEL-2", "--parent", "OPS"],
        vec!["task", "create", "", "--project", "KEEL"],
        vec![
            "task",
            "create",
            "",
            "--project",
            "KEEL",
            "--description",
            "d",
        ],
        vec![
            "task",
            "create",
            "No parent kind",
            "--parent",
            "KEEL-2",
            "--kind",
            "epic",
        ],
        vec![
            "task",
            "create",
            "Late",
            "--project",
            "KEEL",
            "--description",
            "d",
            "--status",
            "Nonexistent",
        ],
        vec!["task", "edit", "KEEL-99", "--title", "x"],
        vec!["task", "assign", "KEEL-2", "--add", "Nobody"],
        vec!["task", "delete", "KEEL-99"],
        vec!["task", "restore", "KEEL-2"],
        vec!["project", "rename", "NOPE", "x"],
        vec!["project", "create", "Dup", "--key", "KEEL"],
        vec!["project", "restore", "KEEL"],
    ];
    for refusal in &refusals {
        let mut args = fresh.to_vec();
        args.extend_from_slice(refusal);
        let out = refused(&data, &args);
        assert!(!out.stderr.is_empty(), "{args:?}");
        assert_eq!(version(&data), before, "{args:?} changed the document");
        assert_eq!(
            person_names(&data),
            people,
            "{args:?} wrote the agent's person"
        );
    }

    // A command that changes nothing leaves them alone as well, and says so.
    let same = ok(
        &data,
        &[
            fresh[0], fresh[1], "--json", "task", "status", "KEEL-3", "To do",
        ],
    )
    .json();
    assert_eq!(same["changed"], false);
    assert_eq!(same["key"], "KEEL-3");
    assert_eq!(version(&data), before);
    assert_eq!(person_names(&data), people);
    let text = ok(
        &data,
        &["--agent", "Fresh", "task", "status", "KEEL-3", "To do"],
    )
    .stdout;
    assert!(text.starts_with("No change: task KEEL-3 ("), "{text}");

    // The first command that does change something writes the person, and the document moves.
    ok(
        &data,
        &["--agent", "Fresh", "task", "status", "KEEL-3", "Done"],
    );
    assert_ne!(version(&data), before);
    assert!(person_names(&data).contains(&"Fresh via CLI".to_owned()));
}

#[test]
fn a_workspace_written_by_a_newer_keel_refuses_every_write() {
    let data = TempDir::new();
    setup(&data);
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let before = version(&data);

    let writes: Vec<Vec<&str>> = vec![
        vec!["project", "create", "Garden", "--key", "GRD"],
        vec!["project", "rename", "KEEL", "Other"],
        vec!["project", "delete", "OPS"],
        vec!["project", "restore", "OPS"],
        vec!["task", "create", "New", "--project", "KEEL"],
        vec![
            "task",
            "create",
            "New",
            "--project",
            "KEEL",
            "--description",
            "d",
        ],
        vec!["task", "edit", "KEEL-2", "--title", "x"],
        vec!["task", "describe", "KEEL-2", "text"],
        vec!["task", "status", "KEEL-2", "Done"],
        vec!["task", "assign", "KEEL-2", "--set", "Bea"],
        vec!["task", "field", "KEEL-2", "Note=x"],
        vec!["task", "move", "KEEL-2", "--parent", "KEEL"],
        vec!["task", "depend", "KEEL-2", "--on", "KEEL-1"],
        vec!["task", "undepend", "KEEL-2", "--on", "KEEL-1"],
        vec!["task", "delete", "KEEL-2"],
        vec!["task", "restore", "KEEL-2"],
    ];
    for args in writes {
        let mut json = vec!["--json"];
        json.extend_from_slice(&args);
        let out = run_keel(&data, &json);
        assert_eq!(out.code, 1, "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let lines: Vec<Value> = out
            .stderr
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines[0]["kind"], "note", "{args:?}: {out:?}");
        assert_eq!(
            lines.last().unwrap()["kind"],
            "read_only",
            "{args:?}: {out:?}"
        );
        let text = run_keel(&data, &args);
        assert_eq!(text.code, 1, "{args:?}: {text:?}");
        assert!(text.stderr.contains("read-only"), "{args:?}: {text:?}");
    }
    assert_eq!(version(&data), before);
    assert!(!person_names(&data).contains(&"Claude via CLI".to_owned()));
}

// ---- other processes -----------------------------------------------------------------------

/// The peers that have a log folder in the workspace folder.
fn peers(data: &TempDir) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder(data, "Home").join("doc").join("updates")) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    found
}

/// The segments of the log of one peer, with their bytes.
fn log_of(data: &TempDir, peer: &str) -> BTreeMap<String, Vec<u8>> {
    let dir: PathBuf = folder(data, "Home").join("doc").join("updates").join(peer);
    fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            Path::new(&entry.file_name())
                .extension()
                .is_some_and(|e| e == "seg")
        })
        .map(|entry| {
            (
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How many times the two processes are started again when one of them wrote before the other
/// had read the document, which the test cannot observe from outside.
const RACE_ATTEMPTS: usize = 12;

#[test]
fn two_processes_that_create_tasks_at_the_same_time_both_succeed_with_different_keys() {
    let mut concurrent = false;
    for _ in 0..RACE_ATTEMPTS {
        if two_processes_create_a_task_each() {
            concurrent = true;
            break;
        }
    }
    assert!(
        concurrent,
        "in {RACE_ATTEMPTS} attempts the two processes never created their tasks from the same \
         document"
    );
}

/// Runs two `task create` processes on a new workspace and checks what the item asks of them:
/// both succeed, and the next open shows both tasks under different keys. Returns whether the two
/// were concurrent, that is whether both were given the same key by the document they had read
/// when they wrote.
fn two_processes_create_a_task_each() -> bool {
    let data = TempDir::new();
    setup(&data);
    let known = peers(&data);

    // Each process opens the workspace, then waits for its description on standard input. The
    // test starts them writing together once both have a peer folder and a pause has let them
    // read the document; a process that reads after the other has written is not concurrent
    // with it, and the caller starts the pair again.
    let mut children: Vec<Killed> = ["First", "Second"]
        .iter()
        .map(|title| {
            Killed(
                keel(&dir(&data))
                    .args([
                        "--json",
                        "task",
                        "create",
                        title,
                        "--project",
                        "KEEL",
                        "--description-file",
                        "-",
                    ])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap(),
            )
        })
        .collect();
    let deadline = Instant::now() + WAIT;
    while peers(&data).len() < known.len() + 2 {
        assert!(
            Instant::now() < deadline,
            "the two processes did not both open the workspace"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
    for child in &mut children {
        let mut stdin = child.0.stdin.take().unwrap();
        stdin.write_all(b"described").unwrap();
    }
    let outs: Vec<Out> = children
        .into_iter()
        .map(|mut child| {
            let out = child.0.stdout.take();
            let err = child.0.stderr.take();
            let status = child.0.wait().unwrap();
            let read = |source: Option<&mut dyn std::io::Read>| {
                let mut text = String::new();
                if let Some(source) = source {
                    source.read_to_string(&mut text).unwrap();
                }
                text
            };
            let (mut out, mut err) = (out, err);
            Out {
                code: status.code().unwrap(),
                stdout: read(out.as_mut().map(|o| o as &mut dyn std::io::Read)),
                stderr: read(err.as_mut().map(|e| e as &mut dyn std::io::Read)),
            }
        })
        .collect();
    for out in &outs {
        assert_eq!(out.code, 0, "{out:?}");
    }
    let concurrent = outs[0].json()["key"] == outs[1].json()["key"];

    let listed = ok(&data, &["--json", "task", "list", "--project", "KEEL"]).json();
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    for row in listed["rows"].as_array().unwrap() {
        titles.insert(
            row["title"].as_str().unwrap().to_owned(),
            row["key"].as_str().unwrap().to_owned(),
        );
    }
    assert!(
        titles.contains_key("First") && titles.contains_key("Second"),
        "{titles:?}"
    );
    assert_ne!(
        titles["First"], titles["Second"],
        "both tasks have one key: {titles:?}"
    );
    assert_eq!(listed["total"], 4);
    for title in ["First", "Second"] {
        assert_eq!(shown(&data, &titles[title])["description"], "described");
    }
    let people = person_names(&data);
    assert_eq!(
        people
            .iter()
            .filter(|name| *name == "Claude via CLI")
            .count(),
        1,
        "the agent was written twice: {people:?}"
    );
    concurrent
}

#[test]
fn a_command_runs_while_another_process_has_the_workspace_open_and_leaves_its_log_alone() {
    let data = TempDir::new();
    setup(&data);
    let mut holder = Core::open(&folder(&data, "Home"), config(5)).unwrap();
    let peer = holder.peer_id().unwrap().to_string();
    let author = holder.author();
    // The holder writes once, so it has a log to compare.
    holder
        .execute(
            &author,
            CoreCommand::RenameProject {
                id: match holder
                    .query(&keel_core::Query::ListProjects {
                        include_deleted: false,
                    })
                    .unwrap()
                {
                    keel_core::QueryResult::Projects(projects) => projects[0].id,
                    other => panic!("{other:?}"),
                },
                name: "Keel renamed".to_owned(),
            },
        )
        .unwrap();
    let log = log_of(&data, &peer);
    assert!(!log.is_empty());

    let out = ok(
        &data,
        &[
            "--json",
            "task",
            "create",
            "While open",
            "--project",
            "KEEL",
            "--description",
            "d",
        ],
    )
    .json();
    assert_eq!(out["changed"], true);
    ok(
        &data,
        &["task", "status", out["key"].as_str().unwrap(), "Done"],
    );
    assert_eq!(
        log_of(&data, &peer),
        log,
        "the log of the process that had the workspace open changed"
    );

    let taken = holder.take_in_local_changes().unwrap();
    assert!(taken.changed);
    let after = ok(
        &data,
        &["--json", "task", "show", out["key"].as_str().unwrap()],
    )
    .json();
    assert_eq!(after["status"]["name"], "Done");
    assert_eq!(after["title"], "While open");
}

// ---- the output ---------------------------------------------------------------------------

#[test]
fn a_write_prints_one_json_value_and_nothing_else() {
    let data = TempDir::new();
    setup(&data);
    for args in [
        &["project", "create", "Garden", "--key", "GRD"][..],
        &["project", "rename", "GRD", "Allotment"],
        &[
            "task",
            "create",
            "New",
            "--project",
            "GRD",
            "--description",
            "d",
        ],
        &["task", "create", "Second", "--project", "GRD"],
        &["task", "edit", "GRD-1", "--title", "Newer"],
        &["task", "describe", "GRD-1", "again"],
        &["task", "status", "GRD-1", "Done"],
        &["task", "assign", "GRD-1", "--set", "Bea"],
        &["task", "field", "GRD-1", "--clear", "Note"],
        &["task", "move", "GRD-1", "--parent", "GRD"],
        &["task", "depend", "GRD-2", "--on", "GRD-1"],
        &["task", "undepend", "GRD-2", "--on", "GRD-1"],
        &["task", "delete", "GRD-1"],
        &["task", "restore", "GRD-1"],
        &["project", "delete", "GRD"],
        &["project", "restore", "GRD"],
    ] {
        let mut json = vec!["--json"];
        json.extend_from_slice(args);
        let out = run_keel(&data, &json);
        let allowed_failure = args[1] == "field";
        if allowed_failure {
            // No field is enabled for GRD: refused, and the refusal is one JSON object.
            assert_eq!(out.code, 1, "{args:?}: {out:?}");
            assert_eq!(out.error()["kind"], "validation");
            continue;
        }
        assert_eq!(out.code, 0, "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        assert_eq!(out.stdout.matches('\n').count(), 1, "{args:?}: {out:?}");
        let value = out.json();
        for key in ["changed", "action", "kind", "key", "id", "version"] {
            assert!(value.get(key).is_some(), "{args:?}: no {key} in {value}");
        }
    }
}

#[test]
fn what_a_write_gets_wrong_on_the_command_line_is_exit_code_2() {
    let data = TempDir::new();
    setup(&data);
    for args in [
        &["task", "create"][..],
        &["task", "create", "No parent"],
        &[
            "task",
            "create",
            "Both",
            "--project",
            "KEEL",
            "--parent",
            "KEEL-1",
        ],
        &["task", "create", "T", "--project", "KEEL", "--kind", "bug"],
        &[
            "task",
            "create",
            "T",
            "--project",
            "KEEL",
            "--first",
            "--after",
            "KEEL-1",
        ],
        &[
            "task",
            "create",
            "T",
            "--project",
            "KEEL",
            "--description",
            "a",
            "--description-file",
            "b",
        ],
        &[
            "task",
            "create",
            "T",
            "--project",
            "KEEL",
            "--field",
            "novalue",
        ],
        &[
            "task",
            "create",
            "T",
            "--project",
            "KEEL",
            "--due-date",
            "31.12.2026",
        ],
        &["task", "move", "KEEL-2"],
        &["task", "depend", "KEEL-2"],
        &["task", "undepend", "--on", "KEEL-1"],
        &["task", "status", "KEEL-2"],
        &["project", "create", "No key"],
        &["project", "rename", "KEEL"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }
    let json = run_keel(&data, &["--json", "task", "create"]);
    assert_eq!(json.error()["kind"], "usage");
}

#[test]
fn the_help_describes_the_commands_it_has() {
    let data = TempDir::new();
    let task = ok(&data, &["task", "--help"]).stdout;
    for name in [
        "create", "edit", "describe", "status", "assign", "field", "move", "depend", "undepend",
        "delete", "restore",
    ] {
        assert!(task.contains(name), "{task}");
    }
    let project = ok(&data, &["project", "--help"]).stdout;
    for name in ["create", "rename", "delete", "restore"] {
        assert!(project.contains(name), "{project}");
    }
    let top = ok(&data, &["--help"]).stdout;
    assert!(
        top.contains("Writing:") && top.contains("exit code 1"),
        "{top}"
    );
}

// ---- dependencies ----------------------------------------------------------------------------

/// The `depends_on` or `blocks` of a task as `(key, state)` pairs.
fn related(task: &Value, direction: &str) -> Vec<(String, String)> {
    task[direction]
        .as_array()
        .unwrap_or_else(|| panic!("no {direction} in {task}"))
        .iter()
        .map(|other| {
            (
                other["key"].as_str().unwrap().to_owned(),
                other["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn depend_makes_the_task_wait_for_the_one_after_on_and_show_lists_both_directions() {
    let data = TempDir::new();
    setup(&data);
    // KEEL-2 is due on the 10th; KEEL-3 will start after it.
    ok(
        &data,
        &["task", "edit", "KEEL-2", "--due-date", "2026-12-10"],
    );
    ok(
        &data,
        &[
            "task",
            "create",
            "Ship",
            "--project",
            "KEEL",
            "--start-date",
            "2026-12-11",
        ],
    );

    let added = ok(
        &data,
        &["--json", "task", "depend", "KEEL-3", "--on", "KEEL-2"],
    )
    .json();
    assert_eq!(added["changed"], true, "{added}");
    assert_eq!(added["action"], "dependency_added");
    assert_eq!(added["kind"], "task");
    assert_eq!(added["key"], "KEEL-3");
    assert_eq!(added["depends_on"]["key"], "KEEL-2");
    assert!(added.get("restore").is_none(), "{added}");
    let text = ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-1"]).stdout;
    assert!(text.starts_with("Made task KEEL-3 ("), "{text}");
    assert!(text.contains(") depend on KEEL-1 ("), "{text}");
    ok(&data, &["task", "undepend", "KEEL-3", "--on", "KEEL-1"]);

    // The task that waits has the predecessor under `depends_on`, and the predecessor has the
    // task under `blocks`; never the other way round.
    let waiting = shown(&data, "KEEL-3");
    assert_eq!(
        related(&waiting, "depends_on"),
        [("KEEL-2".into(), "kept".into())]
    );
    assert_eq!(related(&waiting, "blocks"), []);
    assert_eq!(waiting["depends_on"][0]["title"], "Write docs");
    assert_eq!(waiting["depends_on"][0]["deleted"], false);
    let predecessor = shown(&data, "KEEL-2");
    assert_eq!(
        related(&predecessor, "blocks"),
        [("KEEL-3".into(), "kept".into())]
    );
    assert_eq!(related(&predecessor, "depends_on"), []);
    assert_eq!(predecessor["blocks"][0]["title"], "Ship");
    // The rest of the view is the core's, unchanged.
    assert_eq!(waiting["key"], "KEEL-3");
    assert_eq!(waiting["title"], "Ship");

    let text = ok(&data, &["task", "show", "KEEL-3"]).stdout;
    assert!(
        text.contains("\nDepends on:\n    KEEL-2  Write docs  (kept)\n"),
        "{text}"
    );
    assert!(!text.contains("Blocks:"), "{text}");
    let text = ok(&data, &["task", "show", "KEEL-2"]).stdout;
    assert!(
        text.contains("\nBlocks:\n    KEEL-3  Ship  (kept)\n"),
        "{text}"
    );
    assert!(!text.contains("Depends on:"), "{text}");

    // The state follows the dates: the same day is violated, a missing date says nothing.
    ok(
        &data,
        &["task", "edit", "KEEL-3", "--start-date", "2026-12-10"],
    );
    assert_eq!(
        related(&shown(&data, "KEEL-3"), "depends_on"),
        [("KEEL-2".into(), "violated".into())]
    );
    ok(&data, &["task", "edit", "KEEL-3", "--clear-start-date"]);
    assert_eq!(
        related(&shown(&data, "KEEL-2"), "blocks"),
        [("KEEL-3".into(), "unscheduled".into())]
    );
    let text = ok(&data, &["task", "show", "KEEL-3"]).stdout;
    assert!(text.contains("KEEL-2  Write docs  (unscheduled)"), "{text}");

    // A task with no dependencies has both lists, empty.
    let alone = shown(&data, "KEEL-1");
    assert_eq!(related(&alone, "depends_on"), []);
    assert_eq!(related(&alone, "blocks"), []);
}

#[test]
fn undepend_names_no_restore_command_when_the_pair_cannot_be_added_again() {
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Ship", "--project", "KEEL"]);
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    ok(&data, &["task", "delete", "KEEL-2"]);

    // The dependency is removed, but adding it back is refused while its end is deleted.
    let removed = ok(
        &data,
        &["--json", "task", "undepend", "KEEL-3", "--on", "KEEL-2"],
    )
    .json();
    assert_eq!(removed["changed"], true, "{removed}");
    assert_eq!(removed["action"], "dependency_removed");
    assert!(removed.get("restore").is_none(), "{removed}");
    let again = refused(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    assert!(again.stderr.contains("deleted"), "{again:?}");

    ok(&data, &["task", "restore", "KEEL-2"]);
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    let text = ok(&data, &["task", "undepend", "KEEL-3", "--on", "KEEL-2"]).stdout;
    assert!(
        text.contains("Restore it with: keel --workspace "),
        "{text}"
    );
}

#[test]
fn undepend_removes_the_dependency_says_how_to_add_it_again_and_changes_nothing_when_there_is_none()
{
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Ship", "--project", "KEEL"]);
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    let before = version(&data);

    let removed = ok(
        &data,
        &["--json", "task", "undepend", "KEEL-3", "--on", "KEEL-2"],
    )
    .json();
    assert_eq!(removed["changed"], true, "{removed}");
    assert_eq!(removed["action"], "dependency_removed");
    assert_eq!(removed["key"], "KEEL-3");
    assert_eq!(removed["depends_on"]["key"], "KEEL-2");
    let home = workspace_id(&data, "Home");
    let (task_id, on_id) = (
        removed["id"].as_str().unwrap().to_owned(),
        removed["depends_on"]["id"].as_str().unwrap().to_owned(),
    );
    let restore = format!("keel --workspace {home} task depend {task_id} --on {on_id}");
    assert_eq!(removed["restore"], restore.as_str());
    assert_ne!(version(&data), before);
    assert_eq!(related(&shown(&data, "KEEL-3"), "depends_on"), []);
    assert_eq!(related(&shown(&data, "KEEL-2"), "blocks"), []);

    // The opposite pair was never there: nothing to remove, no commit, exit code 0.
    let after = version(&data);
    let same = ok(
        &data,
        &["--json", "task", "undepend", "KEEL-2", "--on", "KEEL-3"],
    )
    .json();
    assert_eq!(same["changed"], false, "{same}");
    assert_eq!(same["version"], serde_json::to_value(&after).unwrap());
    assert!(
        same.get("restore").is_none(),
        "nothing was removed, so there is nothing to add again: {same}"
    );
    // The removed one is not there any more either.
    let text = ok(&data, &["task", "undepend", "KEEL-3", "--on", "KEEL-2"]).stdout;
    assert!(text.starts_with("No change: task KEEL-3 ("), "{text}");
    assert!(text.contains(") does not depend on KEEL-2 ("), "{text}");
    assert_eq!(version(&data), after);

    // The text names the command that adds it again, and it works.
    let text = ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]).stdout;
    assert!(text.starts_with("Made task KEEL-3 ("), "{text}");
    let text = ok(&data, &["task", "undepend", "KEEL-3", "--on", "KEEL-2"]).stdout;
    assert!(
        text.contains(&format!("Restore it with: {restore}\n")),
        "{text}"
    );
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    assert_eq!(
        related(&shown(&data, "KEEL-3"), "depends_on").len(),
        1,
        "the pair is listed once"
    );
}

#[test]
fn a_dependency_the_core_refuses_exits_with_code_1_and_writes_nothing() {
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Ship", "--project", "KEEL"]);
    ok(&data, &["task", "create", "Patch", "--project", "OPS"]);
    ok(&data, &["task", "create", "Gone", "--project", "KEEL"]);
    ok(&data, &["task", "delete", "KEEL-4"]);
    // KEEL-3 waits for KEEL-2, and KEEL-1 (the epic) for KEEL-3.
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    ok(&data, &["task", "depend", "KEEL-1", "--on", "KEEL-3"]);
    let before = version(&data);
    let people = person_names(&data);

    // (arguments, what the message has to say)
    let refusals: Vec<(Vec<&str>, &str)> = vec![
        // A task that does not exist, at either end.
        (
            vec!["task", "depend", "KEEL-99", "--on", "KEEL-2"],
            "KEEL-99",
        ),
        (
            vec!["task", "depend", "KEEL-2", "--on", "KEEL-99"],
            "KEEL-99",
        ),
        (
            vec!["task", "undepend", "KEEL-99", "--on", "KEEL-2"],
            "KEEL-99",
        ),
        // A project is not a task, at either end.
        (vec!["task", "depend", "KEEL-2", "--on", "KEEL"], "KEEL"),
        (vec!["task", "depend", "KEEL", "--on", "KEEL-2"], "KEEL"),
        // Tasks of two projects.
        (
            vec!["task", "depend", "OPS-1", "--on", "KEEL-2"],
            "different projects",
        ),
        (
            vec!["task", "depend", "KEEL-2", "--on", "OPS-1"],
            "different projects",
        ),
        // A task on itself.
        (
            vec!["task", "depend", "KEEL-2", "--on", "KEEL-2"],
            "depend on itself",
        ),
        // A pair that exists.
        (
            vec!["task", "depend", "KEEL-3", "--on", "KEEL-2"],
            "already has a dependency",
        ),
        // A cycle: KEEL-2 would wait for KEEL-3, which waits for KEEL-2; and one through KEEL-1.
        (vec!["task", "depend", "KEEL-2", "--on", "KEEL-3"], "cycle"),
        (vec!["task", "depend", "KEEL-2", "--on", "KEEL-1"], "cycle"),
        // A deleted task, at either end.
        (
            vec!["task", "depend", "KEEL-4", "--on", "KEEL-2"],
            "deleted",
        ),
        (
            vec!["task", "depend", "KEEL-2", "--on", "KEEL-4"],
            "deleted",
        ),
    ];
    for (refusal, says) in &refusals {
        // An agent that has never written: a refusal must not write its person either.
        let mut args = vec!["--agent", "Fresh"];
        args.extend_from_slice(refusal);
        let out = refused(&data, &args);
        assert!(out.stderr.contains(says), "{args:?}: {out:?}");
        assert_eq!(version(&data), before, "{args:?} changed the document");
        assert_eq!(person_names(&data), people, "{args:?} wrote the person");

        let mut json = vec!["--json"];
        json.extend_from_slice(&args);
        let out = run_keel(&data, &json);
        assert_eq!(out.code, 1, "{json:?}: {out:?}");
        let kind = out.error()["kind"].as_str().unwrap().to_owned();
        assert!(
            ["validation", "not_found"].contains(&kind.as_str()),
            "{out:?}"
        );
    }
    // The ones the core words as a validation, and no other kind.
    let cycle = run_keel(
        &data,
        &["--json", "task", "depend", "KEEL-2", "--on", "KEEL-3"],
    );
    assert_eq!(cycle.error()["kind"], "validation");

    // The dependencies are as they were.
    assert_eq!(
        related(&shown(&data, "KEEL-3"), "depends_on"),
        [("KEEL-2".into(), "unscheduled".into())]
    );
    assert_eq!(related(&shown(&data, "KEEL-2"), "depends_on"), []);
    assert_eq!(related(&shown(&data, "OPS-1"), "depends_on"), []);
}

#[test]
fn a_dependency_on_a_deleted_task_can_still_be_removed_and_a_deleted_task_shows_none_unless_asked()
{
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Ship", "--project", "KEEL"]);
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    ok(&data, &["task", "delete", "KEEL-2"]);

    // The dependency is hidden while an end is deleted, and listed when deleted tasks are asked
    // for, with the other end marked.
    assert_eq!(related(&shown(&data, "KEEL-3"), "depends_on"), []);
    let with_deleted = ok(&data, &["--json", "task", "show", "KEEL-3", "--deleted"]).json();
    assert_eq!(
        related(&with_deleted, "depends_on"),
        [("KEEL-2".into(), "unscheduled".into())]
    );
    assert_eq!(with_deleted["depends_on"][0]["deleted"], true);
    let text = ok(&data, &["task", "show", "KEEL-3", "--deleted"]).stdout;
    assert!(
        text.contains("KEEL-2  Write docs (deleted)  (unscheduled)"),
        "{text}"
    );

    let removed = ok(
        &data,
        &["--json", "task", "undepend", "KEEL-3", "--on", "KEEL-2"],
    )
    .json();
    assert_eq!(removed["changed"], true, "{removed}");
    let with_deleted = ok(&data, &["--json", "task", "show", "KEEL-3", "--deleted"]).json();
    assert_eq!(related(&with_deleted, "depends_on"), []);
    ok(&data, &["task", "restore", "KEEL-2"]);
    assert_eq!(related(&shown(&data, "KEEL-3"), "depends_on"), []);
}

#[test]
fn a_dependency_is_attributed_to_the_agent_and_the_cli_client_in_the_history() {
    let data = TempDir::new();
    setup(&data);
    ok(&data, &["task", "create", "Ship", "--project", "KEEL"]);
    ok(&data, &["task", "depend", "KEEL-3", "--on", "KEEL-2"]);
    ok(&data, &["task", "undepend", "KEEL-3", "--on", "KEEL-2"]);

    // The history of the dependency's own row, as the core's query answers it: the row was
    // written and then removed, both by the agent through the client `cli`.
    let project = ok(&data, &["--json", "project", "show", "KEEL"]).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let listed = ok(
        &data,
        &[
            "query",
            &format!(
                r#"{{"type": "list_dependencies", "project": "{project}", "include_deleted": true}}"#
            ),
        ],
    )
    .json();
    let dependencies = listed["value"]["dependencies"].as_array().unwrap();
    assert_eq!(dependencies.len(), 1, "{listed}");
    let dependency = dependencies[0]["dependency"]["id"].as_str().unwrap();
    let page = ok(
        &data,
        &[
            "query",
            &format!(
                r#"{{"type": "history", "entity": {{"type": "dependency", "id": "{dependency}"}}}}"#
            ),
        ],
    )
    .json();
    let entries = page["value"]["entries"].as_array().unwrap();
    let commands: Vec<&str> = entries
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .collect();
    assert_eq!(commands, ["remove_dependency", "add_dependency"], "{page}");

    let people = ok(&data, &["--json", "person", "list"]).json();
    let agent = people
        .as_array()
        .unwrap()
        .iter()
        .find(|person| person["display_name"] == "Claude via CLI")
        .unwrap();
    assert_eq!(agent["kind"], "agent");
    for entry in entries {
        assert_eq!(entry["author"], agent["id"], "{entry}");
        assert_eq!(entry["author_kind"], "agent", "{entry}");
        assert_eq!(entry["client"], "cli", "{entry}");
        assert_ne!(entry["author"], human().person.to_string(), "{entry}");
    }
}

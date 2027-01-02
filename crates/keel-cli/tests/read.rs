//! The built `keel` binary on temporary data folders: what it prints, what it refuses and what it
//! leaves alone. Each test makes the workspaces it reads with `keel-core` (as the app would) and
//! runs the binary as a process of its own.

#![allow(clippy::too_many_lines)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{
    Out, TempDir, add_foreign_snapshot, config, config_for, copy_dir, create, create_item,
    damage_first_compaction, damage_newest_snapshot, dir, finish, folder, human, item, keel, other,
    person, project, run, run_keel, status,
};
use keel_core::{
    Command as CoreCommand, Core, FieldType, Filter, ItemQuery, NodeId, NodeKind, PersonId, Place,
    Priority, Query, QueryResult, StatusCategory, ViewKind, ViewScope,
};

/// A workspace "Home" with two projects and a small tree of tasks.
struct Home {
    core: Core,
    keel: NodeId,
    ada: PersonId,
}

fn home(data: &TempDir) -> Home {
    let mut core = create(data, "Home", 1);
    let ada = human().person;
    let keel = project(&mut core, "Keel", "KEEL");
    let ops = project(&mut core, "Operations", "OPS");
    let bea = person(&mut core, "Bea");
    let in_progress = status(&core, "In progress");
    let done = status(&core, "Done");
    let epic = item(&mut core, NodeKind::Epic, keel, "Launch");
    let docs = create_item(
        &mut core,
        NodeKind::Task,
        epic,
        "Write docs",
        Some(Priority::High),
        Some("2026-12-24"),
        Some(in_progress),
    );
    run(
        &mut core,
        CoreCommand::SetAssignees {
            id: docs,
            persons: BTreeSet::from([ada]),
        },
    );
    run(
        &mut core,
        CoreCommand::SetDescription {
            id: docs,
            text: "First line\nsecond line".to_owned(),
        },
    );
    create_item(
        &mut core,
        NodeKind::Task,
        keel,
        "Fix bug",
        Some(Priority::Low),
        Some("2026-12-01"),
        None,
    );
    let review = create_item(
        &mut core,
        NodeKind::Subtask,
        docs,
        "Review docs",
        None,
        Some("2027-01-15"),
        Some(done),
    );
    run(
        &mut core,
        CoreCommand::SetAssignees {
            id: review,
            persons: BTreeSet::from([bea]),
        },
    );
    let gone = item(&mut core, NodeKind::Task, keel, "Deleted one");
    run(&mut core, CoreCommand::DeleteItem { id: gone });
    item(&mut core, NodeKind::Task, ops, "Patch servers");
    Home { core, keel, ada }
}

fn keys(out: &Out) -> BTreeSet<String> {
    out.keys().into_iter().collect()
}

fn set(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn ok(data: &TempDir, args: &[&str]) -> Out {
    let out = run_keel(data, args);
    assert_eq!(out.code, 0, "{args:?}: {out:?}");
    out
}

fn list(data: &TempDir, filters: &[&str]) -> Out {
    let mut args = vec!["--json", "task", "list"];
    args.extend_from_slice(filters);
    ok(data, &args)
}

fn create_item_command(parent: NodeId, title: String) -> CoreCommand {
    CoreCommand::CreateItem {
        kind: NodeKind::Task,
        parent,
        title,
        place: Place::Last,
        status: None,
        assignees: BTreeSet::new(),
        start_date: None,
        due_date: None,
        priority: None,
        fields: BTreeMap::new(),
    }
}

// ---- what every command answers -------------------------------------------------------------

#[test]
fn every_read_command_answers_with_one_json_value_and_nothing_else() {
    let data = TempDir::new();
    let mut home = home(&data);
    run(
        &mut home.core,
        CoreCommand::CreateField {
            name: "Area".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["Web".to_owned(), "Api".to_owned()],
        },
    );
    run(
        &mut home.core,
        CoreCommand::CreateView {
            name: "Board".to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        },
    );
    for args in [
        &["workspace", "list"][..],
        &["project", "list"],
        &["project", "show", "KEEL"],
        &["task", "list"],
        &["task", "show", "KEEL-2"],
        &["task", "children", "KEEL-1"],
        &["search", "docs"],
        &["workflow", "list"],
        &["field", "list"],
        &["person", "list"],
        &["view", "list"],
        &["history"],
        &["history", "KEEL-2"],
    ] {
        let mut with_json = vec!["--json"];
        with_json.extend_from_slice(args);
        let out = ok(&data, &with_json);
        out.json();
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        assert_eq!(out.stdout.matches('\n').count(), 1, "{args:?}: {out:?}");
        let text = ok(&data, args);
        assert!(
            !text.stdout.is_empty() && text.stderr.is_empty(),
            "{args:?}: {text:?}"
        );
        assert!(
            text.stdout.parse::<serde_json::Value>().is_err(),
            "{args:?} printed JSON without --json"
        );
    }
}

#[test]
fn the_json_is_the_cores_view_with_names_and_totals() {
    let data = TempDir::new();
    let _home = home(&data);

    let page = list(&data, &["--sort", "title"]).json();
    assert_eq!(page["total"], 5);
    let first = &page["rows"][0];
    assert_eq!(first["key"], "KEEL-3");
    assert_eq!(first["status"]["name"], "To do");
    assert_eq!(first["priority"], "low");
    assert_eq!(first["due_date"], "2026-12-01");
    assert_eq!(first["project"]["key"], "KEEL");

    let shown = ok(&data, &["--json", "task", "show", "keel-2"]).json();
    assert_eq!(shown["title"], "Write docs");
    assert_eq!(shown["description"], "First line\nsecond line");
    assert_eq!(shown["status"]["name"], "In progress");
    assert_eq!(shown["assignees"][0]["name"], "Ada");
    assert_eq!(shown["parent"]["key"], "KEEL-1");

    let projects = ok(&data, &["--json", "project", "list"]).json();
    let names: Vec<&str> = projects
        .as_array()
        .unwrap()
        .iter()
        .map(|project| project["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Keel", "Operations"]);
    let one = ok(&data, &["--json", "project", "show", "operations"]).json();
    assert_eq!(one["key"], "OPS");
    assert_eq!(one["workflow"]["name"], "Default");

    let workflows = ok(&data, &["--json", "workflow", "list"]).json();
    assert_eq!(workflows[0]["name"], "Default");
    assert_eq!(workflows[0]["statuses"].as_array().unwrap().len(), 3);

    let people = ok(&data, &["--json", "person", "list"]).json();
    let names: BTreeSet<&str> = people
        .as_array()
        .unwrap()
        .iter()
        .map(|person| person["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["Ada", "Bea"]));

    let workspaces = ok(&data, &["--json", "workspace", "list"]).json();
    assert_eq!(workspaces[0]["name"], "Home");
    assert_eq!(workspaces[0]["read_only"], false);
}

#[test]
fn the_text_names_what_the_json_names() {
    let data = TempDir::new();
    let _home = home(&data);

    let tasks = ok(&data, &["task", "list", "--sort", "title"]).stdout;
    let lines: Vec<&str> = tasks.lines().collect();
    assert_eq!(lines.len(), 5, "{tasks}");
    assert!(lines[0].starts_with("KEEL-3  To do"), "{tasks}");
    assert!(
        lines[0].contains("Fix bug")
            && lines[0].contains("!low")
            && lines[0].contains("due 2026-12-01"),
        "{tasks}"
    );
    assert!(
        lines[4].contains("Write docs") && lines[4].contains("@Ada"),
        "{tasks}"
    );

    let shown = ok(&data, &["task", "show", "KEEL-2"]).stdout;
    let line = |label: &str| shown.lines().find(|line| line.starts_with(label)).unwrap();
    assert!(line("Status:").ends_with("  In progress"), "{shown}");
    assert!(line("Under:").ends_with("  KEEL-1 Launch"), "{shown}");
    assert!(
        shown.contains("Description:\n    First line\n    second line\n"),
        "{shown}"
    );

    let projects = ok(&data, &["project", "list"]).stdout;
    assert!(
        projects.contains("KEEL") && projects.contains("Operations"),
        "{projects}"
    );
    let workflows = ok(&data, &["workflow", "list"]).stdout;
    assert!(
        workflows.contains("In progress") && workflows.contains("in_progress"),
        "{workflows}"
    );
}

// ---- filters, sort and paging ---------------------------------------------------------------

#[test]
fn task_list_filters() {
    let data = TempDir::new();
    let _home = home(&data);

    assert_eq!(
        keys(&list(&data, &[])),
        set(&["KEEL-1", "KEEL-2", "KEEL-3", "KEEL-4", "OPS-1"])
    );
    assert_eq!(
        keys(&list(&data, &["--project", "KEEL"])),
        set(&["KEEL-1", "KEEL-2", "KEEL-3", "KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--project", "operations"])),
        set(&["OPS-1"])
    );
    assert_eq!(
        keys(&list(
            &data,
            &["--project", "KEEL", "--status", "in progress"]
        )),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(
            &data,
            &[
                "--project",
                "KEEL",
                "--status",
                "Done",
                "--status",
                "In progress"
            ]
        )),
        set(&["KEEL-2", "KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--category", "done"])),
        set(&["KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--category", "in-progress"])),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(&data, &["--category", "in_progress"])),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(&data, &["--category", "todo"])),
        set(&["KEEL-1", "KEEL-3", "OPS-1"])
    );
    assert_eq!(keys(&list(&data, &["--assignee", "Ada"])), set(&["KEEL-2"]));
    assert_eq!(
        keys(&list(&data, &["--assignee", "bea", "--assignee", "ada"])),
        set(&["KEEL-2", "KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--unassigned"])),
        set(&["KEEL-1", "KEEL-3", "OPS-1"])
    );
    assert_eq!(keys(&list(&data, &["--kind", "subtask"])), set(&["KEEL-4"]));
    assert_eq!(
        keys(&list(&data, &["--kind", "epic", "--kind", "subtask"])),
        set(&["KEEL-1", "KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--parent", "KEEL-1"])),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(&data, &["--parent", "KEEL-2"])),
        set(&["KEEL-4"])
    );
    assert_eq!(
        keys(&list(&data, &["--parent", "KEEL"])),
        set(&["KEEL-1", "KEEL-3"])
    );
    assert_eq!(
        keys(&list(&data, &["--priority", "high"])),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(&data, &["--priority", "low", "--priority", "high"])),
        set(&["KEEL-2", "KEEL-3"])
    );
    assert_eq!(
        keys(&list(&data, &["--due-before", "2026-12-10"])),
        set(&["KEEL-3"])
    );
    assert_eq!(
        keys(&list(&data, &["--due-after", "2026-12-24"])),
        set(&["KEEL-4"])
    );
    assert_eq!(
        keys(&list(
            &data,
            &["--due-after", "2026-12-01", "--due-before", "2027-01-01"]
        )),
        set(&["KEEL-2"])
    );
    assert_eq!(
        keys(&list(&data, &["--deleted", "--project", "KEEL"])),
        set(&["KEEL-1", "KEEL-2", "KEEL-3", "KEEL-4", "KEEL-5"])
    );
    let deleted = list(&data, &["--deleted", "--parent", "KEEL"]).json();
    let flags: Vec<(String, bool)> = deleted["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["key"].as_str().unwrap().to_owned(),
                row["deleted"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(flags.contains(&("KEEL-5".to_owned(), true)), "{flags:?}");
    assert!(flags.contains(&("KEEL-3".to_owned(), false)), "{flags:?}");
}

#[test]
fn task_list_sorts_and_pages() {
    let data = TempDir::new();
    let _home = home(&data);

    assert_eq!(
        list(&data, &["--sort", "title"]).keys(),
        ["KEEL-3", "KEEL-1", "OPS-1", "KEEL-4", "KEEL-2"]
    );
    assert_eq!(
        list(&data, &["--sort", "title:desc"]).keys(),
        ["KEEL-2", "KEEL-4", "OPS-1", "KEEL-1", "KEEL-3"]
    );
    assert_eq!(
        list(&data, &["--sort", "due-date:desc"]).keys()[..3],
        ["KEEL-4", "KEEL-2", "KEEL-3"]
    );

    let page = list(&data, &["--sort", "title", "--limit", "2", "--offset", "1"]);
    assert_eq!(page.keys(), ["KEEL-1", "OPS-1"]);
    assert_eq!(page.json()["total"], 5);

    let text = ok(
        &data,
        &[
            "task", "list", "--sort", "title", "--limit", "2", "--offset", "1",
        ],
    );
    assert!(
        text.stdout
            .ends_with("Showing 2-3 of 5 tasks; --offset 3 shows the next page.\n"),
        "{text:?}"
    );
    let all = ok(&data, &["task", "list"]);
    assert!(!all.stdout.contains("Showing"), "{all:?}");
    let past = ok(&data, &["task", "list", "--offset", "40"]);
    assert_eq!(past.stdout, "No tasks at offset 40; there are 5 in all.\n");
    let none = ok(
        &data,
        &["task", "list", "--category", "done", "--project", "OPS"],
    );
    assert_eq!(none.stdout, "No tasks.\n");
}

#[test]
fn search_finds_words_and_children_lists_what_is_shown_under_a_node() {
    let data = TempDir::new();
    let _home = home(&data);

    let found = ok(&data, &["--json", "search", "docs"]);
    assert_eq!(keys(&found), set(&["KEEL-2", "KEEL-4"]));
    assert_eq!(
        keys(&ok(&data, &["--json", "search", "write", "docs"])),
        set(&["KEEL-2"])
    );
    assert!(
        keys(&ok(
            &data,
            &["--json", "search", "--project", "OPS", "docs"]
        ))
        .is_empty()
    );
    let text = ok(&data, &["search", "first"]).stdout;
    assert!(
        text.contains("KEEL-2") && text.contains("First line"),
        "{text}"
    );

    assert_eq!(
        keys(&ok(&data, &["--json", "task", "children", "KEEL"])),
        set(&["KEEL-1", "KEEL-3"])
    );
    assert_eq!(
        keys(&ok(&data, &["--json", "task", "children", "KEEL-1"])),
        set(&["KEEL-2"])
    );
}

// ---- names that are not one entity ----------------------------------------------------------

#[test]
fn a_project_named_like_an_item_key_is_found_and_an_unknown_key_names_the_item() {
    let data = TempDir::new();
    let mut home = home(&data);
    let nine = project(&mut home.core, "KEEL-9", "NINE");
    home.core
        .execute(&human(), create_item_command(nine, "Nine task".to_owned()))
        .unwrap();

    // The name reads as the key of an item, no item has it, and the project of that name is
    // the parent.
    for args in [
        &["--json", "task", "children", "KEEL-9"][..],
        &["--json", "task", "list", "--parent", "KEEL-9"][..],
    ] {
        assert_eq!(keys(&ok(&data, args)), set(&["NINE-1"]), "{args:?}");
    }
    // An item of that key wins over a project of that name.
    assert_eq!(
        keys(&ok(&data, &["--json", "task", "children", "KEEL-1"])),
        set(&["KEEL-2"])
    );

    // A key that names neither is the item's refusal, with no project candidates.
    let unknown = run_keel(&data, &["task", "children", "KEEL-98"]);
    assert_eq!(unknown.code, 1, "{unknown:?}");
    assert!(
        unknown.stderr.contains("KEEL-98") && !unknown.stderr.contains("Operations (OPS)"),
        "{unknown:?}"
    );
}

#[test]
fn an_unknown_or_ambiguous_name_prints_the_candidates() {
    let data = TempDir::new();
    let mut home = home(&data);
    project(&mut home.core, "Twin", "TWA");
    project(&mut home.core, "Twin", "TWB");

    let unknown = run_keel(&data, &["project", "show", "Nope"]);
    assert_eq!(unknown.code, 1, "{unknown:?}");
    assert_eq!(unknown.stdout, "");
    assert!(
        unknown.stderr.contains("Keel (KEEL)") && unknown.stderr.contains("Operations (OPS)"),
        "{unknown:?}"
    );

    let ambiguous = run_keel(&data, &["project", "show", "twin"]);
    assert_eq!(ambiguous.code, 1);
    assert!(
        ambiguous.stderr.contains("ambiguous")
            && ambiguous.stderr.contains("Twin (TWA)")
            && ambiguous.stderr.contains("Twin (TWB)")
            && !ambiguous.stderr.contains("Keel (KEEL)"),
        "{ambiguous:?}"
    );

    let person = run_keel(&data, &["task", "list", "--assignee", "Zed"]);
    assert_eq!(person.code, 1);
    assert!(
        person.stderr.contains("Ada") && person.stderr.contains("Bea"),
        "{person:?}"
    );

    let status = run_keel(
        &data,
        &["task", "list", "--project", "KEEL", "--status", "Blocked"],
    );
    assert_eq!(status.code, 1);
    assert!(status.stderr.contains("In progress"), "{status:?}");

    let item = run_keel(&data, &["task", "show", "KEEL-99"]);
    assert_eq!(item.code, 1);
    assert!(item.stderr.contains("KEEL-99"), "{item:?}");
    let parent = run_keel(&data, &["task", "list", "--parent", "KEEL-99"]);
    assert_eq!(parent.code, 1);
}

#[test]
fn with_json_an_error_is_one_object_on_stderr() {
    let data = TempDir::new();
    let _home = home(&data);

    let out = run_keel(&data, &["--json", "project", "show", "Nope"]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.is_empty(), "{out:?}");
    let error = out.error();
    assert_eq!(error["kind"], "validation");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Operations (OPS)")
    );
    assert_eq!(error.as_object().unwrap().len(), 2);
}

// ---- usage ----------------------------------------------------------------------------------

#[test]
fn wrong_usage_is_exit_code_2_and_with_json_one_usage_object() {
    let data = TempDir::new();
    let _home = home(&data);
    for args in [
        &["--json", "frobnicate"][..],
        &["--json"],
        &["--json", "task"],
        &["--json", "task", "list", "--limit", "0"],
        &["--json", "task", "list", "--limit", "1001"],
        &["--json", "task", "list", "--offset", "-1"],
        &[
            "--json",
            "task",
            "list",
            "--unassigned",
            "--assignee",
            "Ada",
        ],
        &["--json", "task", "list", "--status", "Done"],
        &["--json", "task", "list", "--due-before", "tomorrow"],
        &["--json", "task", "list", "--due-after", "2026-02-30"],
        &["--json", "task", "list", "--sort", "colour"],
        &["--json", "task", "list", "--kind", "project"],
        &["--json", "task", "list", "--priority", "huge"],
        &["--json", "task", "show"],
        &["task", "list", "--json", "--bogus"],
        &["--json", "history", "KEEL-2", "--since", "2026-01-01"],
        &["--json", "history", "--since", "yesterday"],
        &["--json", "workspace", "list", "--workspace", "Home"],
        &["--json", "--workspace", "", "task", "list"],
        &["--json", "--agent", "  ", "task", "list"],
        &["--json", "search"],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 2, "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let error = out.error();
        assert_eq!(error["kind"], "usage", "{args:?}");
        assert_ne!(error["message"], "");
        assert_eq!(error.as_object().unwrap().len(), 2);
    }
}

#[test]
fn wrong_usage_without_json_is_text_on_stderr() {
    let data = TempDir::new();
    let _home = home(&data);
    let out = run_keel(&data, &["task", "list", "--limit", "0"]);
    assert_eq!(out.code, 2);
    assert_eq!(out.stdout, "");
    assert!(
        out.stderr.starts_with("keel: error:") && out.stderr.contains("--limit"),
        "{out:?}"
    );

    // After `--`, `--json` is a value and not the option.
    let after = run_keel(&data, &["task", "show", "--", "--json"]);
    assert_eq!(after.code, 1, "{after:?}");
    assert!(after.stderr.starts_with("keel: "), "{after:?}");
}

#[test]
fn help_and_version_are_answers_and_say_what_the_exit_codes_are() {
    let data = TempDir::new();
    for args in [&["--help"][..], &["--json", "--help"], &["-h"]] {
        let out = ok(&data, args);
        assert!(out.stderr.is_empty(), "{out:?}");
        assert!(out.stdout.contains("Exit codes:"), "{out:?}");
        assert!(out.stdout.contains("  0  success"), "{out:?}");
        assert!(
            out.stdout.contains("  1  a refusal or a failure"),
            "{out:?}"
        );
        assert!(out.stdout.contains("  2  wrong usage"), "{out:?}");
        assert!(
            out.stdout.contains("KEEL_DATA_DIR") && out.stdout.contains("\"kind\""),
            "{out:?}"
        );
        assert!(
            out.stdout.contains("\"note\"") && out.stdout.contains("also when the command then"),
            "{out:?}"
        );
    }
    let version = ok(&data, &["--version"]);
    assert!(version.stdout.starts_with("keel "), "{version:?}");
    let json_version = ok(&data, &["--json", "--version"]);
    assert!(json_version.stdout.starts_with("keel "), "{json_version:?}");
    let sub = ok(&data, &["task", "list", "--help"]);
    assert!(sub.stdout.contains("--due-before"), "{sub:?}");
    let views = ok(&data, &["view", "list", "--help"]);
    assert!(
        views.stdout.contains("whose scope is the workspace"),
        "{views:?}"
    );
    let workflows = ok(&data, &["workflow", "list", "--help"]);
    assert!(workflows.stdout.contains("--json always"), "{workflows:?}");
    assert!(!dir(&data).exists());
}

// ---- the environment ------------------------------------------------------------------------

#[test]
fn the_workspace_comes_from_the_option_or_the_environment() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut work = create(&data, "Work", 2);
    let work_project = project(&mut work, "Chores", "CHO");
    item(&mut work, NodeKind::Task, work_project, "Sweep");

    let several = run_keel(&data, &["--json", "task", "list"]);
    assert_eq!(several.code, 1, "{several:?}");
    let message = several.error()["message"].as_str().unwrap().to_owned();
    assert!(
        message.contains("Home") && message.contains("Work"),
        "{message}"
    );

    assert_eq!(
        keys(&ok(
            &data,
            &["--json", "--workspace", "work", "task", "list"]
        )),
        set(&["CHO-1"])
    );
    let by_env = |value: &str, args: &[&str]| {
        finish(
            keel(&dir(&data))
                .env("KEEL_WORKSPACE", value)
                .args(args)
                .output()
                .unwrap(),
        )
    };
    let from_env = by_env("Work", &["--json", "task", "list"]);
    assert_eq!(from_env.code, 0, "{from_env:?}");
    assert_eq!(keys(&from_env), set(&["CHO-1"]));
    // The option wins over the environment.
    let overridden = by_env("Work", &["--json", "--workspace", "Home", "task", "list"]);
    assert_eq!(overridden.keys().len(), 5);
    // An empty value counts as not set, so several workspaces still need a choice.
    assert_eq!(by_env("", &["--json", "task", "list"]).code, 1);
    assert_eq!(by_env("  ", &["--json", "task", "list"]).code, 1);
    // A workspace that does not exist lists the ones that do.
    let missing = by_env("Nowhere", &["task", "list"]);
    assert_eq!(missing.code, 1);
    assert!(
        missing.stderr.contains("Home") && missing.stderr.contains("Work"),
        "{missing:?}"
    );
}

#[test]
fn an_empty_environment_variable_counts_as_not_set() {
    let data = TempDir::new();
    let _home = home(&data);
    let run_with = |name: &str, value: &str| {
        finish(
            keel(&dir(&data))
                .env(name, value)
                .args(["--json", "task", "list"])
                .output()
                .unwrap(),
        )
    };
    assert_eq!(run_with("KEEL_WORKSPACE", "").code, 0);
    assert_eq!(run_with("KEEL_AGENT", "").code, 0);
    assert_eq!(run_with("KEEL_AGENT", "Codex").code, 0);
}

#[test]
fn an_environment_variable_that_is_not_unicode_is_wrong_usage() {
    let data = TempDir::new();
    let _home = home(&data);
    #[cfg(windows)]
    let bad = {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0x0041, 0xD800, 0x0042])
    };
    #[cfg(unix)]
    let bad = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![b'A', 0xff, b'B'])
    };
    for name in ["KEEL_WORKSPACE", "KEEL_AGENT"] {
        let out = finish(
            keel(&dir(&data))
                .env(name, &bad)
                .args(["--json", "task", "list"])
                .output()
                .unwrap(),
        );
        assert_eq!(out.code, 2, "{name}: {out:?}");
        assert_eq!(out.stdout, "");
        let error = out.error();
        assert_eq!(error["kind"], "usage");
        assert!(error["message"].as_str().unwrap().contains(name));
    }
}

// ---- what a read leaves alone ---------------------------------------------------------------

#[test]
fn reading_creates_no_person_and_no_commit() {
    let data = TempDir::new();
    let (version, people) = {
        let home = home(&data);
        let people = home
            .core
            .query(&Query::ListPeople {
                include_deleted: true,
            })
            .unwrap();
        (home.core.version().unwrap(), people)
    };
    for args in [
        &["workspace", "list"][..],
        &["project", "list"],
        &["project", "show", "KEEL"],
        &["task", "list"],
        &["task", "show", "KEEL-2"],
        &["task", "children", "KEEL"],
        &["search", "docs"],
        &["workflow", "list"],
        &["field", "list"],
        &["person", "list"],
        &["view", "list"],
        &["history"],
        &["history", "KEEL-2"],
    ] {
        ok(&data, args);
        // As another agent too, which must not get a person either.
        let mut agent = vec!["--agent", "Codex"];
        agent.extend_from_slice(args);
        ok(&data, &agent);
    }
    let core = Core::open(&folder(&data, "Home"), config(9)).unwrap();
    assert_eq!(core.version().unwrap(), version);
    assert_eq!(
        core.query(&Query::ListPeople {
            include_deleted: true
        })
        .unwrap(),
        people
    );
    assert_eq!(core.normalization().commits, 0);
}

#[test]
fn a_data_folder_without_a_workspace_is_an_error_and_creates_nothing() {
    let data = TempDir::new();
    let missing = run_keel(&data, &["task", "list"]);
    assert_eq!(missing.code, 1, "{missing:?}");
    assert_eq!(missing.stdout, "");
    assert!(missing.stderr.contains("no workspace"), "{missing:?}");
    assert!(!dir(&data).exists());

    let json = run_keel(&data, &["--json", "search", "x"]);
    assert_eq!(json.code, 1);
    let error = json.error();
    assert_eq!(error["kind"], "validation");
    assert!(error["message"].as_str().unwrap().contains("no workspace"));
    assert!(!dir(&data).exists());

    std::fs::create_dir_all(dir(&data).join("workspaces")).unwrap();
    let empty = run_keel(&data, &["person", "list"]);
    assert_eq!(empty.code, 1);
    assert_eq!(std::fs::read_dir(dir(&data)).unwrap().count(), 1);
    assert_eq!(
        std::fs::read_dir(dir(&data).join("workspaces"))
            .unwrap()
            .count(),
        0
    );

    // Listing the workspaces of such a folder is an answer.
    let listed = ok(&data, &["--json", "workspace", "list"]);
    assert_eq!(listed.json(), serde_json::json!([]));
    assert_eq!(ok(&data, &["workspace", "list"]).stdout, "No workspaces.\n");
    assert_eq!(
        std::fs::read_dir(dir(&data).join("workspaces"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn a_workspace_another_process_has_open_and_is_writing_to_can_be_read() {
    let data = TempDir::new();
    let mut home = home(&data);
    assert_eq!(list(&data, &["--project", "KEEL"]).keys().len(), 4);

    let later = item(
        &mut home.core,
        NodeKind::Task,
        home.keel,
        "Written while open",
    );
    run(
        &mut home.core,
        CoreCommand::SetAssignees {
            id: later,
            persons: BTreeSet::from([home.ada]),
        },
    );
    let after = list(&data, &["--project", "KEEL", "--assignee", "Ada"]);
    assert_eq!(keys(&after), set(&["KEEL-2", "KEEL-6"]));
    let shown = ok(&data, &["--json", "task", "show", "KEEL-6"]).json();
    assert_eq!(shown["title"], "Written while open");
}

#[test]
fn a_workspace_written_by_a_newer_keel_is_read_with_a_note() {
    let data = TempDir::new();
    drop(home(&data));
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();

    let text = ok(&data, &["task", "list"]);
    assert!(text.stdout.contains("Write docs"), "{text:?}");
    assert!(
        text.stderr.contains("newer Keel") && text.stderr.contains("read-only"),
        "{text:?}"
    );

    let json = ok(&data, &["--json", "task", "list"]);
    assert_eq!(json.keys().len(), 5);
    let note = json.error();
    assert_eq!(note["kind"], "note");
    assert!(note["message"].as_str().unwrap().contains("newer Keel"));

    let listed = ok(&data, &["--json", "workspace", "list"]).json();
    assert_eq!(listed[0]["read_only"], true);
}

#[test]
fn a_damaged_newest_snapshot_is_told_in_a_note_and_nothing_is_written() {
    let data = TempDir::new();
    drop(home(&data));
    let (damaged, older) = damage_newest_snapshot(&folder(&data, "Home"));
    let told = |message: &str| {
        message.contains(&format!("doc/{damaged} is damaged"))
            && message.contains(&format!("the older doc/{older}"))
            && message.contains("changes made after that older snapshot may be missing")
    };

    let text = ok(&data, &["project", "list"]);
    assert!(
        text.stdout.contains("Older") && !text.stdout.contains("Newer"),
        "{text:?}"
    );
    assert!(
        text.stderr.starts_with("keel: note: ") && told(&text.stderr),
        "{text:?}"
    );

    let json = ok(&data, &["--json", "project", "list"]);
    let note = json.error();
    assert_eq!(note["kind"], "note");
    assert!(told(note["message"].as_str().unwrap()), "{json:?}");

    let write = run_keel(
        &data,
        &["--json", "project", "create", "Orchard", "--key", "ORC"],
    );
    assert_eq!(write.code, 1, "{write:?}");
    let lines: Vec<serde_json::Value> = write
        .stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{write:?}");
    assert_eq!(lines[0]["kind"], "note", "{write:?}");
    assert_eq!(lines[1]["kind"], "read_only", "{write:?}");
    assert!(told(lines[1]["message"].as_str().unwrap()), "{write:?}");
}

#[test]
fn the_listing_marks_a_workspace_whose_name_is_only_in_a_damaged_snapshot() {
    let data = TempDir::new();
    drop(create(&data, "My workspace", 1));
    damage_first_compaction(&folder(&data, "My workspace"));
    let reason = "the newest snapshot doc/snapshot-2.bin is damaged";

    let listed = ok(&data, &["--json", "workspace", "list"]).json();
    assert_eq!(listed[0]["name"], serde_json::Value::Null);
    assert_eq!(listed[0]["problem"], serde_json::Value::Null);
    assert_eq!(listed[0]["read_only"], true, "{listed}");
    let told = listed[0]["damaged_snapshot"].as_str().unwrap();
    assert!(
        told.contains(reason) && told.contains("the older doc/snapshot-1.bin"),
        "{told}"
    );
    let text = ok(&data, &["workspace", "list"]);
    assert!(
        text.stdout.contains(&format!("read-only: {reason}"))
            && !text.stdout.contains("newer Keel"),
        "{text:?}"
    );
}

#[test]
fn a_name_that_is_only_in_a_damaged_snapshot_fails_with_the_reason() {
    let data = TempDir::new();
    drop(create(&data, "My workspace", 1));
    damage_first_compaction(&folder(&data, "My workspace"));
    // A second workspace, so that the name is what has to choose.
    drop(create(&data, "Work", 2));
    let reason = "the newest snapshot doc/snapshot-2.bin is damaged";

    let chosen = run_keel(&data, &["--workspace", "My workspace", "project", "list"]);
    assert_eq!(chosen.code, 1, "{chosen:?}");
    assert!(
        chosen.stderr.contains(reason) && !chosen.stderr.contains("no workspace matches"),
        "{chosen:?}"
    );
    // A healthy workspace is chosen by its name as ever, and the damaged one by its ID,
    // read-only and with the reason.
    let healthy = ok(&data, &["--workspace", "Work", "project", "list"]);
    assert!(healthy.stderr.is_empty(), "{healthy:?}");
    let listed = ok(&data, &["--json", "workspace", "list"]).json();
    let id = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|workspace| workspace["name"].is_null())
        .and_then(|workspace| workspace["id"].as_str())
        .unwrap();
    let by_id = ok(&data, &["--workspace", id, "project", "list"]);
    assert!(by_id.stderr.contains(reason), "{by_id:?}");
}

#[test]
fn a_name_the_older_snapshot_holds_still_chooses_the_workspace() {
    let data = TempDir::new();
    drop(home(&data));
    let (damaged, _) = damage_newest_snapshot(&folder(&data, "Home"));

    let listed = ok(&data, &["--json", "workspace", "list"]).json();
    assert_eq!(listed[0]["name"], "Home");
    assert_eq!(listed[0]["read_only"], true, "{listed}");
    let read = ok(&data, &["--workspace", "Home", "project", "list"]);
    assert!(
        read.stderr.contains(&format!("doc/{damaged} is damaged")),
        "{read:?}"
    );
}

#[test]
fn a_newest_snapshot_of_another_workspace_is_listed_and_opens_read_only() {
    let data = TempDir::new();
    drop(home(&data));
    add_foreign_snapshot(&data, &folder(&data, "Home"));
    let reason = "the newest snapshot doc/snapshot-9.bin belongs to another workspace";

    let listed = ok(&data, &["--json", "workspace", "list"]).json();
    assert_eq!(listed[0]["name"], "Home");
    assert_eq!(listed[0]["read_only"], true, "{listed}");
    assert!(
        listed[0]["damaged_snapshot"]
            .as_str()
            .unwrap()
            .contains(reason),
        "{listed}"
    );
    let read = ok(&data, &["--workspace", "Home", "project", "list"]);
    assert!(read.stderr.contains(reason), "{read:?}");
    let write = run_keel(&data, &["project", "create", "Orchard", "--key", "ORC"]);
    assert_eq!(write.code, 1, "{write:?}");
    assert!(write.stderr.contains(reason), "{write:?}");
}

#[test]
fn the_notes_of_an_open_are_told_when_the_read_then_fails() {
    let data = TempDir::new();
    drop(home(&data));
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();

    let text = run_keel(&data, &["task", "show", "KEEL-9"]);
    assert_eq!(text.code, 1, "{text:?}");
    assert!(text.stdout.is_empty(), "{text:?}");
    let lines: Vec<&str> = text.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{text:?}");
    assert!(
        lines[0].starts_with("keel: note:") && lines[0].contains("newer Keel"),
        "{text:?}"
    );
    assert!(lines[1].contains("KEEL-9"), "{text:?}");

    let json = run_keel(&data, &["--json", "task", "show", "KEEL-9"]);
    assert_eq!(json.code, 1, "{json:?}");
    assert!(json.stdout.is_empty(), "{json:?}");
    let objects: Vec<serde_json::Value> = json
        .stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(objects.len(), 2, "{json:?}");
    assert_eq!(objects[0]["kind"], "note");
    assert!(
        objects[0]["message"]
            .as_str()
            .unwrap()
            .contains("newer Keel")
    );
    assert_eq!(objects[1]["kind"], "validation");
    assert!(objects[1]["message"].as_str().unwrap().contains("KEEL-9"));

    // A failure before the workspace is open has no note to tell.
    let before = run_keel(&data, &["--json", "--workspace", "Nope", "task", "list"]);
    assert_eq!(before.code, 1, "{before:?}");
    assert_eq!(before.error()["kind"], "validation");
}

#[test]
fn a_repair_made_by_the_open_is_told_when_the_read_then_fails() {
    let data = TempDir::new();
    let mut a = create(&data, "Home", 1);
    let keel_project = project(&mut a, "Keel", "KEEL");
    for n in 1..=6 {
        item(
            &mut a,
            NodeKind::Task,
            keel_project,
            &format!("Existing {n}"),
        );
    }
    drop(a);
    let other_dir = data.path("other");
    copy_dir(&folder(&data, "Home"), &other_dir);
    let mut a = Core::open(&folder(&data, "Home"), config(11)).unwrap();
    let mut b = Core::open(&other_dir, config_for(other(), 22)).unwrap();
    // One replica renames the prefix while the other makes a task under the old one; the import
    // of that task is saved, and the repair that renumbers it is left for the next open.
    run(
        &mut a,
        CoreCommand::SetProjectKeyPrefix {
            project: keel_project,
            key_prefix: "NEW".to_owned(),
        },
    );
    b.execute(
        &other(),
        create_item_command(keel_project, "Late".to_owned()),
    )
    .unwrap();
    let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
    a.fail_next_repair(0, 1, 4);
    let imported = a.import_updates(&for_a).unwrap();
    assert!(imported.normalized.error.is_some(), "{imported:?}");
    drop(a);
    drop(b);

    let text = run_keel(&data, &["task", "show", "KEEL-99"]);
    assert_eq!(text.code, 1, "{text:?}");
    let lines: Vec<&str> = text.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{text:?}");
    assert!(
        lines[0].starts_with("keel: note:") && lines[0].contains("repaired it with 1 commit"),
        "{text:?}"
    );
    assert!(lines[1].contains("KEEL-99"), "{text:?}");

    // The repair is saved: the next open has nothing to repair.
    let again = ok(&data, &["task", "show", "NEW-7"]);
    assert!(again.stderr.is_empty(), "{again:?}");
}

#[test]
fn a_missing_index_is_rebuilt_without_a_commit() {
    let data = TempDir::new();
    let version = {
        let home = home(&data);
        home.core.version().unwrap()
    };
    let before = list(&data, &["--sort", "title"]).json();
    let index = folder(&data, "Home").join(keel_core::index_file_name());
    assert!(index.exists());
    std::fs::remove_file(&index).unwrap();
    let after = ok(&data, &["--json", "task", "list", "--sort", "title"]);
    assert_eq!(after.json(), before);
    assert!(after.stderr.is_empty(), "{after:?}");
    let core = Core::open(&folder(&data, "Home"), config(9)).unwrap();
    assert_eq!(core.version().unwrap(), version);
}

// ---- history --------------------------------------------------------------------------------

#[test]
fn history_shows_one_entity_or_the_workspace_since_an_instant() {
    let data = TempDir::new();
    let _home = home(&data);

    let item = ok(&data, &["--json", "history", "KEEL-2"]).json();
    let commands: Vec<&str> = item["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .collect();
    assert_eq!(
        commands,
        ["set_description", "set_assignees", "create_item"]
    );
    assert_eq!(item["entries"][2]["author"]["name"], "Ada");
    assert_eq!(item["entries"][2]["client"], "app");
    let by_project = ok(&data, &["--json", "history", "Keel"]).json();
    assert!(by_project["total"].as_u64().unwrap() > 0);

    let all = ok(&data, &["--json", "history"]).json();
    let total = all["total"].as_u64().unwrap();
    assert!(total > 10);
    let times: Vec<i64> = all["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["time"].as_i64().unwrap())
        .collect();
    assert!(times.windows(2).all(|pair| pair[0] >= pair[1]));

    let every = ok(&data, &["--json", "history", "--since", "2000-01-01"]).json();
    assert_eq!(every["total"].as_u64().unwrap(), total);
    let none = ok(&data, &["--json", "history", "--since", "2999-01-01"]).json();
    assert_eq!(none["total"], 0);
    assert_eq!(none["entries"], serde_json::json!([]));

    // The clock of the tests starts at 2025-10-09T08:53:20Z and ticks a second per reading.
    let base = 1_760_000_000_000_i64;
    let third = times[2];
    let seconds = (third - base) / 1_000 + 20;
    let (minute, second) = (53 + seconds / 60, seconds % 60);
    let expected = times.iter().filter(|time| **time >= third).count() as u64;
    assert!(expected >= 3 && expected < total);
    let at = format!("2025-10-09T08:{minute:02}:{second:02}Z");
    let since = ok(&data, &["--json", "history", "--since", &at]).json();
    assert_eq!(since["total"].as_u64().unwrap(), expected);
    // The same instant in another zone.
    let zoned = format!("2025-10-09T10:{minute:02}:{second:02}+02:00");
    let same = ok(&data, &["--json", "history", "--since", &zoned]).json();
    assert_eq!(same["total"].as_u64().unwrap(), expected);

    let text = ok(&data, &["history", "KEEL-2"]).stdout;
    assert!(
        text.contains("create_item") && text.contains("Ada (human, app)"),
        "{text}"
    );
    assert!(text.contains("node KEEL-2 Write docs"), "{text}");
    assert!(text.contains("description: changed (+22 -0)"), "{text}");
    assert!(!text.contains("null -> null"), "{text}");
    let paged = ok(&data, &["history", "--limit", "2"]).stdout;
    assert!(
        paged.contains(&format!(
            "of {total} entries; --offset 2 shows the next page."
        )),
        "{paged}"
    );
}

// ---- the other lists ------------------------------------------------------------------------

#[test]
fn fields_views_and_people_list_what_the_workspace_holds() {
    let data = TempDir::new();
    let mut home = home(&data);
    run(
        &mut home.core,
        CoreCommand::CreateField {
            name: "Area".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["Web".to_owned(), "Api".to_owned()],
        },
    );
    let keel = home.keel;
    run(
        &mut home.core,
        CoreCommand::CreateView {
            name: "Sprint".to_owned(),
            kind: ViewKind::List,
            scope: ViewScope::Project { project: keel },
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        },
    );

    let fields = ok(&data, &["--json", "field", "list"]).json();
    assert_eq!(fields[0]["name"], "Area");
    assert_eq!(fields[0]["options"].as_array().unwrap().len(), 2);
    let text = ok(&data, &["field", "list"]).stdout;
    assert!(
        text.contains("Area")
            && text.contains("single_select")
            && text.contains("options: Web, Api"),
        "{text}"
    );
    assert_eq!(
        ok(&data, &["--json", "field", "list", "--project", "KEEL"]).json(),
        serde_json::json!([])
    );

    assert_eq!(
        ok(&data, &["--json", "view", "list"]).json()["views"],
        serde_json::json!([])
    );
    let views = ok(&data, &["--json", "view", "list", "--project", "keel"]).json();
    assert_eq!(views["views"][0]["name"], "Sprint");
    assert!(
        ok(&data, &["view", "list", "--project", "KEEL"])
            .stdout
            .contains("Sprint")
    );
    assert_eq!(ok(&data, &["view", "list"]).stdout, "No saved views.\n");

    let people = ok(&data, &["person", "list"]).stdout;
    assert!(
        people.contains("Ada") && people.contains("ada@example.com") && people.contains("Bea"),
        "{people}"
    );
}

#[test]
fn deleted_statuses_and_options_are_shown_in_text_with_deleted_and_always_in_json() {
    let data = TempDir::new();
    let mut home = home(&data);
    let QueryResult::Workflows(workflows) = home
        .core
        .query(&Query::ListWorkflows {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not workflows");
    };
    let workflow = workflows[0].id;
    let done = status(&home.core, "Done");
    let created = run(
        &mut home.core,
        CoreCommand::AddStatus {
            workflow,
            name: "Review".to_owned(),
            category: StatusCategory::InProgress,
            color: "blue".to_owned(),
            after: None,
        },
    );
    let review = created
        .into_iter()
        .find_map(|entity| match entity {
            keel_core::ChangedEntity::Status(id) => Some(id),
            _ => None,
        })
        .unwrap();
    run(
        &mut home.core,
        CoreCommand::DeleteStatus {
            status: review,
            move_items_to: done,
        },
    );
    run(
        &mut home.core,
        CoreCommand::CreateField {
            name: "Area".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["Web".to_owned(), "Api".to_owned()],
        },
    );
    let QueryResult::Fields(fields) = home
        .core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not fields");
    };
    let api = fields[0]
        .options
        .iter()
        .find(|option| option.name == "Api")
        .unwrap()
        .id;
    run(
        &mut home.core,
        CoreCommand::DeleteFieldOption {
            field: fields[0].id,
            option: api,
        },
    );

    let plain = ok(&data, &["workflow", "list"]).stdout;
    assert!(!plain.contains("Review"), "{plain}");
    let shown = ok(&data, &["workflow", "list", "--deleted"]).stdout;
    assert!(shown.contains("Review (deleted)"), "{shown}");
    assert!(shown.contains("Done"), "{shown}");
    let json = ok(&data, &["--json", "workflow", "list"]).json();
    let deleted_status = json[0]["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|status| status["name"] == "Review")
        .unwrap();
    assert!(!deleted_status["tombstone"].is_null());

    let plain = ok(&data, &["field", "list"]).stdout;
    assert!(
        plain.contains("options: Web") && !plain.contains("Api"),
        "{plain}"
    );
    let shown = ok(&data, &["field", "list", "--deleted"]).stdout;
    assert!(shown.contains("options: Web, Api (deleted)"), "{shown}");
    let json = ok(&data, &["--json", "field", "list"]).json();
    let deleted_option = json[0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["name"] == "Api")
        .unwrap();
    assert!(!deleted_option["tombstone"].is_null());
}

// ---- data written by someone else -----------------------------------------------------------

const HOSTILE_TITLE: &str =
    "Evil\n  KEEL-99  Done  Forged \u{1b}[31mred\u{1b}]0;pwned\u{7}\u{202e}";

#[test]
fn a_title_cannot_forge_lines_or_drive_the_terminal_in_text_and_stays_exact_in_json() {
    let data = TempDir::new();
    let mut home = home(&data);
    let evil = person(&mut home.core, "Mallory\nKEEL-1  Done");
    let hostile = item(&mut home.core, NodeKind::Task, home.keel, HOSTILE_TITLE);
    run(
        &mut home.core,
        CoreCommand::SetAssignees {
            id: hostile,
            persons: BTreeSet::from([evil]),
        },
    );
    run(
        &mut home.core,
        CoreCommand::SetDescription {
            id: hostile,
            text: "ok\r\nKEEL-98  Done\n\u{1b}[2J".to_owned(),
        },
    );

    let tasks = ok(&data, &["task", "list", "--project", "KEEL"]).stdout;
    assert_eq!(tasks.lines().count(), 5, "{tasks}");
    assert!(
        !tasks.contains('\u{1b}') && !tasks.contains('\u{7}') && !tasks.contains('\u{202e}'),
        "{tasks:?}"
    );
    assert!(
        tasks
            .lines()
            .all(|line| !line.starts_with("KEEL-99") && !line.starts_with("KEEL-1  Done")),
        "{tasks}"
    );
    assert!(tasks.contains("Evil\\n  KEEL-99"), "{tasks}");

    let shown = ok(&data, &["task", "show", "KEEL-6"]).stdout;
    assert!(
        !shown.contains('\u{1b}') && !shown.contains('\u{7}'),
        "{shown:?}"
    );
    let (head, description) = shown.split_once("Description:\n").unwrap();
    assert!(
        head.lines().all(|line| !line.starts_with("KEEL-99")),
        "{shown}"
    );
    assert!(
        description.lines().all(|line| line.starts_with("    ")),
        "{shown:?}"
    );
    assert!(
        description.contains("\\u{1b}[2J") && description.contains("KEEL-98  Done"),
        "{shown:?}"
    );

    for args in [
        &["person", "list"][..],
        &["history"],
        &["history", "KEEL-6"],
        &["search", "evil"],
    ] {
        let out = ok(&data, args).stdout;
        assert!(
            !out.contains('\u{1b}') && !out.contains('\u{7}') && !out.contains('\u{202e}'),
            "{args:?}: {out:?}"
        );
    }
    let people = ok(&data, &["person", "list"]).stdout;
    assert!(
        people.lines().all(|line| !line.starts_with("KEEL-1")),
        "{people}"
    );

    let json = ok(&data, &["--json", "task", "show", "KEEL-6"]).json();
    assert_eq!(json["title"], HOSTILE_TITLE);
    assert_eq!(json["description"], "ok\r\nKEEL-98  Done\n\u{1b}[2J");
    assert_eq!(json["assignees"][0]["name"], "Mallory\nKEEL-1  Done");

    // What a person typed comes back in an error, and gets the same care.
    let echoed = run_keel(&data, &["project", "show", "\u{1b}[31mx\ny"]);
    assert_eq!(echoed.code, 1);
    assert!(!echoed.stderr.contains('\u{1b}'), "{echoed:?}");
    assert!(echoed.stderr.starts_with("keel: "), "{echoed:?}");
    assert_eq!(echoed.stderr.lines().count(), 1, "{echoed:?}");
}

// ---- a reader that goes away ----------------------------------------------------------------

#[test]
fn a_reader_that_goes_away_is_neither_a_panic_nor_a_success() {
    let data = TempDir::new();
    let mut home = home(&data);
    let title = "x".repeat(400);
    for chunk in (0..300).collect::<Vec<_>>().chunks(100) {
        let commands = chunk
            .iter()
            .map(|n| create_item_command(home.keel, format!("{title} {n}")))
            .collect();
        run(&mut home.core, CoreCommand::Batch { commands });
    }
    let QueryResult::Items(page) = home
        .core
        .query(&Query::Items(ItemQuery::default()))
        .unwrap()
    else {
        panic!("not items");
    };
    assert!(page.total > 300);

    for json in [true, false] {
        let mut command = keel(&dir(&data));
        if json {
            command.arg("--json");
        }
        let mut child = command
            .args(["task", "list", "--limit", "1000"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // The reader closes its end before the first byte is read.
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!stderr.contains("panicked"), "{stderr}");
        assert_eq!(out.status.code(), Some(1), "json={json}: {stderr}");
        assert!(stderr.is_empty(), "{stderr}");
    }
}

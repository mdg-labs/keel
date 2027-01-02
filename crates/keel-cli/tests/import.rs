//! `keel import csv` of the built binary on temporary data folders: what it prints, what it
//! writes and what it refuses. The reading of a file is pinned by the tests of `keel-core`.

mod common;

use std::fs;

use common::{
    Out, TempDir, config_for, copy_dir, create, folder, keel, other, person, project, run, run_keel,
};
use keel_core::{Command, Core, FieldType, Query, QueryResult};
use serde_json::json;

/// A workspace "Home" with the project `Keel` and the person Bea.
fn home(data: &TempDir) -> Core {
    let mut core = create(data, "Home", 1);
    project(&mut core, "Keel", "KEEL");
    person(&mut core, "Bea");
    core
}

/// The path of a file with `content` next to the data folder.
fn file(data: &TempDir, name: &str, content: &str) -> String {
    let path = data.path(name);
    fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

fn ok(data: &TempDir, args: &[&str]) -> Out {
    let out = run_keel(data, args);
    assert_eq!(out.code, 0, "{args:?}: {out:?}");
    assert_eq!(out.stderr, "", "{args:?}");
    out
}

/// The document version and the people, after taking in what the `keel` processes wrote.
fn state(core: &mut Core) -> (keel_core::Version, usize) {
    core.take_in_local_changes().unwrap();
    let QueryResult::People(people) = core
        .query(&Query::ListPeople {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not people");
    };
    (core.version().unwrap(), people.len())
}

fn titles(data: &TempDir) -> Vec<String> {
    ok(data, &["--json", "task", "list", "--project", "KEEL"]).json()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect()
}

const GOOD: &str = "key,title,type,parent,assignees,due,Sprint\n\
                    1,Launch,epic,,,,7\n\
                    2,Write docs,task,1,Bea,2026-12-31,7\n";

#[test]
fn a_dry_run_prints_the_plan_and_writes_nothing() {
    let data = TempDir::new();
    let mut core = home(&data);
    let good = file(&data, "good.csv", GOOD);
    let before = state(&mut core);

    let text = ok(
        &data,
        &["import", "csv", &good, "--project", "KEEL", "--dry-run"],
    )
    .stdout;

    assert_eq!(
        text,
        "Dry run: 2 items would be created; nothing is written.\n\
         Columns read: key, title, type, parent, assignees, due\n\
         Ignored columns: Sprint\n\
         \x20 row 2  epic  Launch\n\
         \x20 row 3  task  Write docs  under row 2  assignees Bea  due 2026-12-31\n"
    );
    let value = ok(
        &data,
        &[
            "--json",
            "import",
            "csv",
            &good,
            "--project",
            "KEEL",
            "--dry-run",
        ],
    )
    .json();
    assert_eq!(value["ignored_columns"], json!(["Sprint"]));
    assert_eq!(value["problems"], json!([]));
    assert_eq!(value["rows"][1]["title"], "Write docs");

    let bad = file(&data, "bad.csv", "title,status\nA,Nowhere\n");
    let text = ok(
        &data,
        &["import", "csv", &bad, "--project", "KEEL", "--dry-run"],
    )
    .stdout;
    assert!(
        text.starts_with(
            "Dry run: the import has 1 problem(s) and would be refused; nothing is written.\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "row 2, column \"status\": no status of the project's workflow is named \"Nowhere\"\n"
        ),
        "{text}"
    );
    assert_eq!(state(&mut core), before);
}

#[test]
fn import_creates_the_tasks_in_one_commit_of_the_agent() {
    let data = TempDir::new();
    let mut core = home(&data);
    let good = file(&data, "good.csv", GOOD);

    let text = ok(&data, &["import", "csv", &good, "--project", "Keel"]).stdout;

    assert_eq!(
        text,
        "Imported 2 items into KEEL (KEEL-1 to KEEL-2).\nIgnored columns: Sprint\n"
    );
    assert_eq!(titles(&data), ["Launch", "Write docs"]);
    let value = ok(
        &data,
        &["--json", "import", "csv", &good, "--project", "KEEL"],
    )
    .json();
    assert_eq!(value["changed"], true);
    assert_eq!(value["project"], "KEEL");
    assert_eq!(value["items"][0]["key"], "KEEL-3");
    assert_eq!(value["items"][1]["row"], 3);
    assert_eq!(value["ignored_columns"], json!(["Sprint"]));
    let history = ok(&data, &["--json", "history"]).json();
    let batches: Vec<_> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["command"] == "batch")
        .collect();
    assert_ne!(batches.len(), 0);
    assert!(
        batches
            .iter()
            .all(|entry| entry["client"] == "cli" && entry["author"]["name"] == "Claude via CLI"),
        "{batches:?}"
    );
    core.take_in_local_changes().unwrap();

    let empty = file(&data, "empty.csv", "title\n");
    assert_eq!(
        ok(&data, &["import", "csv", &empty, "--project", "KEEL"]).stdout,
        "No change: the file has no rows to import.\n"
    );
}

#[test]
fn a_file_with_a_problem_is_refused_and_writes_nothing() {
    let data = TempDir::new();
    let mut core = home(&data);
    let bad = file(
        &data,
        "bad.csv",
        "title,assignees\nFine,Bea\nBroken,Nobody\n",
    );
    let before = state(&mut core);

    let out = run_keel(&data, &["import", "csv", &bad, "--project", "KEEL"]);

    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(out.stdout, "");
    assert_eq!(
        out.stderr,
        "keel: the import has 1 problem(s), so nothing is imported\n\
         row 3, column \"assignees\": no person is named \"Nobody\"\n"
    );
    let out = run_keel(
        &data,
        &["--json", "import", "csv", &bad, "--project", "KEEL"],
    );
    assert_eq!(out.code, 1, "{out:?}");
    let error = out.error();
    assert_eq!(error["kind"], "validation");
    assert_eq!(
        error["problems"],
        json!([{"row": 3, "column": "assignees", "reason": "no person is named \"Nobody\""}])
    );
    assert_eq!(state(&mut core), before);
    assert_eq!(titles(&data), Vec::<String>::new());
}

#[test]
fn map_and_delimiter_say_how_the_file_is_read() {
    let data = TempDir::new();
    let _core = home(&data);
    let other = file(
        &data,
        "other.csv",
        "Summary;Owner;x,y,z,w\nFirst;Bea;1,2,3,4\n",
    );

    let text = ok(
        &data,
        &[
            "import",
            "csv",
            &other,
            "--project",
            "KEEL",
            "--map",
            "Summary=title",
            "--map",
            "Owner=assignees",
            "--delimiter",
            ";",
        ],
    )
    .stdout;

    assert_eq!(
        text,
        "Imported 1 item into KEEL (KEEL-1).\nIgnored columns: x,y,z,w\n"
    );
    assert_eq!(titles(&data), ["First"]);

    for (option, value) in [
        ("--map", "Summary"),
        ("--map", "=title"),
        ("--delimiter", "\t"),
    ] {
        let out = run_keel(
            &data,
            &["import", "csv", &other, "--project", "KEEL", option, value],
        );
        assert_eq!(out.code, 2, "{option} {value}: {out:?}");
    }
}

#[test]
fn an_empty_map_target_leaves_the_column_out() {
    let data = TempDir::new();
    let mut core = home(&data);
    let csv = file(&data, "other.csv", "title,status,x\nFirst,Nowhere,1\n");
    let import = |extra: &[&str]| {
        let mut args = vec!["import", "csv", &csv, "--project", "KEEL"];
        args.extend(extra);
        ok(&data, &args)
    };
    let before = state(&mut core);

    let text = import(&["--map", "Status=", "--dry-run"]).stdout;

    assert_eq!(
        text,
        "Dry run: 1 item would be created; nothing is written.\n\
         Columns read: title\n\
         Columns left out by --map: status\n\
         Ignored columns: x\n\
         \x20 row 2  task  First\n"
    );
    let out = run_keel(
        &data,
        &[
            "--json",
            "import",
            "csv",
            &csv,
            "--project",
            "KEEL",
            "--dry-run",
            "--map",
            "status=",
        ],
    );
    assert_eq!(
        out.json()["columns"][1],
        json!({"column": "status", "kind": "ignored", "target": null, "field": null})
    );
    let out = run_keel(
        &data,
        &[
            "import",
            "csv",
            &csv,
            "--project",
            "KEEL",
            "--map",
            "title=",
        ],
    );
    assert_eq!(out.code, 1, "{out:?}");
    assert!(
        out.stderr.contains(
            "row 1, column \"title\": the import needs a title and this column is ignored"
        ),
        "{out:?}"
    );
    assert_eq!(state(&mut core), before);

    let text = import(&["--map", "status="]).stdout;

    assert_eq!(
        text,
        "Imported 1 item into KEEL (KEEL-1).\nIgnored columns: x\n"
    );
    let rows = ok(&data, &["--json", "task", "list", "--project", "KEEL"]).json();
    assert_eq!(rows["rows"][0]["status"]["name"], "To do");

    let help = keel(&data.path("data"))
        .args(["import", "csv", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("(COLUMN=)"), "{help}");
}

#[test]
fn a_problem_that_map_puts_right_says_which_map_to_give() {
    let data = TempDir::new();
    let mut core = home(&data);
    // Two fields of one name are what a merge of two copies can produce; a command refuses the
    // second.
    copy_dir(&folder(&data, "Home"), &data.path("copy"));
    // Another author, so that the two copies write as different peers.
    let mut copy = Core::open(&data.path("copy"), config_for(other(), 2)).unwrap();
    let field = |name: &str| Command::CreateField {
        name: name.to_owned(),
        field_type: FieldType::Number,
        options: Vec::new(),
    };
    run(&mut core, field("Points"));
    copy.execute(&other(), field("points")).unwrap();
    let updates = copy.export_updates_since(&core.version().unwrap()).unwrap();
    core.import_updates(&updates).unwrap();
    let refusal = |name: &str, content: &str, map: &[&str]| {
        let path = file(&data, name, content);
        let mut args = vec!["import", "csv", &path, "--project", "KEEL"];
        for one in map {
            args.extend(["--map", one]);
        }
        let out = run_keel(&data, &args);
        assert_eq!(out.code, 1, "{out:?}");
        out.stderr
            .strip_prefix("keel: the import has 1 problem(s), so nothing is imported\n")
            .unwrap_or_else(|| panic!("{out:?}"))
            .to_owned()
    };

    assert_eq!(
        refusal("none.csv", "name\nA\n", &[]),
        "row 1: no column is the title; name one with --map \"<column>=title\"\n"
    );
    assert_eq!(
        refusal("ignored.csv", "title\nA\n", &["title="]),
        "row 1, column \"title\": the import needs a title and this column is ignored; read it, \
         or name another with --map \"<column>=title\"\n"
    );
    assert_eq!(
        refusal("columns.csv", "title,x,X\nA,1,2\n", &["x="]),
        "row 1, column \"x\": more than one column is named \"x\", so --map cannot tell them \
         apart\n"
    );

    // A project that has both fields, which only their IDs tell apart.
    let QueryResult::Fields(fields) = core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not fields");
    };
    let QueryResult::Projects(projects) = core
        .query(&Query::ListProjects {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not projects");
    };
    for field in &fields {
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: field.id,
                project: projects[0].id,
            },
        );
    }
    assert_eq!(
        refusal("fields.csv", "title,x\nA,1\n", &["x=Points"]),
        "row 1, column \"x\": more than one field of the project is named \"Points\"; name one \
         with field:<ID> in --map\n"
    );

    // The JSON of a plan holds the reason as the core gives it, and which fault it is.
    let path = file(&data, "none.csv", "name\nA\n");
    let value = ok(
        &data,
        &[
            "--json",
            "import",
            "csv",
            &path,
            "--project",
            "KEEL",
            "--dry-run",
        ],
    )
    .json();
    assert_eq!(
        value["problems"],
        json!([{"row": 1, "column": null, "reason": "no column is the title", "fault": "no_title"}])
    );
}

#[test]
fn a_file_that_cannot_be_taken_is_refused_with_the_reason() {
    let data = TempDir::new();
    let mut core = home(&data);
    let long: String = std::iter::once("title\n".to_owned())
        .chain((0..5_001).map(|n| format!("Task {n}\n")))
        .collect();
    let long = file(&data, "long.csv", &long);
    let good = file(&data, "good.csv", GOOD);
    let before = state(&mut core);

    let out = run_keel(&data, &["import", "csv", &long, "--project", "KEEL"]);
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(
        out.stderr,
        "keel: invalid: the file cannot be imported: it has more than 5000 rows; split it into \
         files of at most 5000\n"
    );

    let missing = data.path("missing.csv");
    let out = run_keel(
        &data,
        &[
            "import",
            "csv",
            missing.to_str().unwrap(),
            "--project",
            "KEEL",
        ],
    );
    assert_eq!(out.code, 2, "{out:?}");
    assert!(out.stderr.starts_with("keel: cannot read "), "{out:?}");

    let out = run_keel(&data, &["import", "csv", &good, "--project", "NOPE"]);
    assert_eq!(out.code, 1, "{out:?}");
    let out = run_keel(&data, &["import", "csv", &good]);
    assert_eq!(out.code, 2, "{out:?}");

    let help = keel(&data.path("data"))
        .args(["import", "csv", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    for option in ["--project", "--map", "--delimiter", "--dry-run", "--json"] {
        assert!(help.contains(option), "{help}");
    }
    assert_eq!(state(&mut core), before);
}

#[test]
fn priorities_go_through_export_csv_and_import_csv() {
    let data = TempDir::new();
    let mut core = home(&data);
    project(&mut core, "Copy", "COPY");
    ok(
        &data,
        &[
            "task",
            "create",
            "Pressing",
            "--project",
            "KEEL",
            "--priority",
            "urgent",
        ],
    );
    ok(&data, &["task", "create", "Whenever", "--project", "KEEL"]);
    let path = data.path("out.csv");
    let path = path.to_str().unwrap();

    ok(&data, &["export", "csv", "--project", "KEEL", "-o", path]);
    ok(&data, &["import", "csv", path, "--project", "COPY"]);

    let rows = ok(&data, &["--json", "task", "list", "--project", "COPY"]).json();
    let priorities: Vec<_> = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["title"].clone(), row["priority"].clone()))
        .collect();
    assert_eq!(
        priorities,
        [
            (json!("Pressing"), json!("urgent")),
            (json!("Whenever"), json!(null)),
        ]
    );
}

#[test]
fn a_dry_run_lists_the_priority_of_each_row() {
    let data = TempDir::new();
    let mut core = home(&data);
    let path = file(
        &data,
        "priorities.csv",
        "title,status,priority,assignees\nPressing,To do, URGENT ,Bea\nWhenever,,,\n",
    );
    let before = state(&mut core);
    let dry_run = ["import", "csv", &path, "--project", "KEEL", "--dry-run"];

    let text = ok(&data, &dry_run).stdout;

    assert_eq!(
        text,
        "Dry run: 2 items would be created; nothing is written.\n\
         Columns read: title, status, priority, assignees\n\
         \x20 row 2  task  Pressing  status To do  priority urgent  assignees Bea\n\
         \x20 row 3  task  Whenever\n"
    );
    let value = ok(&data, &[&["--json"][..], &dry_run].concat()).json();
    assert_eq!(value["rows"][0]["priority"], "urgent");
    assert_eq!(value["rows"][1].get("priority"), Some(&json!(null)));
    assert_eq!(state(&mut core), before);
}

#[test]
fn the_help_of_map_names_the_priority_target() {
    let data = TempDir::new();

    let help = ok(&data, &["import", "csv", "--help"]).stdout;

    let words = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("status, priority, assignees"), "{help}");
    assert!(
        words.contains("field:priority for a field called priority"),
        "{help}"
    );
}

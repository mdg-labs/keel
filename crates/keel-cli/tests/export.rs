//! `keel export json` and `keel export csv` of the built binary on temporary data folders: the
//! bytes it prints or writes are the core's export, its options pick what is in it, and it
//! changes nothing. The formats themselves are pinned by the tests of `keel-core`.

mod common;

use std::fs;

use common::{TempDir, config, create, dir, folder, human, item, keel, project, run, run_keel};
use keel_core::{Command as CoreCommand, Core, ExportScope, NodeId, NodeKind};

struct Home {
    core: Core,
    keel: NodeId,
}

/// A workspace "Home" with the projects `Keel` and `Operations`, a task in each, a deleted task
/// and a deleted project.
fn home(data: &TempDir) -> Home {
    let mut core = create(data, "Home", 1);
    let keel = project(&mut core, "Keel", "KEEL");
    let ops = project(&mut core, "Operations", "OPS");
    item(&mut core, NodeKind::Task, keel, "Write docs");
    item(&mut core, NodeKind::Task, ops, "Patch servers");
    let gone = item(&mut core, NodeKind::Task, keel, "Dropped task");
    run(&mut core, CoreCommand::DeleteItem { id: gone });
    let shelved = project(&mut core, "Shelved", "OLD");
    run(&mut core, CoreCommand::DeleteProject { id: shelved });
    Home { core, keel }
}

/// The bytes the format has for `scope`.
fn expected(core: &Core, scope: ExportScope) -> String {
    serde_json::to_string_pretty(&core.export_json(scope).unwrap()).unwrap() + "\n"
}

fn ok(data: &TempDir, args: &[&str]) -> String {
    let out = run_keel(data, args);
    assert_eq!(out.code, 0, "{args:?}: {out:?}");
    assert_eq!(out.stderr, "", "{args:?}");
    out.stdout
}

fn names_in(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn export_json_prints_the_export_of_the_core_with_and_without_json() {
    let data = TempDir::new();
    let home = home(&data);
    let whole = expected(&home.core, ExportScope::default());

    assert_eq!(ok(&data, &["export", "json"]), whole);
    assert_eq!(ok(&data, &["--json", "export", "json"]), whole);
    assert!(whole.contains("Write docs") && whole.contains("Patch servers"));
    assert!(!whole.contains("Dropped task") && !whole.contains("Shelved"));

    let all = ok(&data, &["export", "json", "--include-deleted"]);
    assert_eq!(
        all,
        expected(
            &home.core,
            ExportScope {
                project: None,
                include_deleted: true,
            }
        )
    );
    assert!(all.contains("Dropped task") && all.contains("Shelved"));
}

#[test]
fn project_limits_the_export_to_one_project_by_key_or_name() {
    let data = TempDir::new();
    let home = home(&data);
    let one = expected(
        &home.core,
        ExportScope {
            project: Some(home.keel),
            include_deleted: false,
        },
    );

    assert_eq!(ok(&data, &["export", "json", "--project", "KEEL"]), one);
    assert_eq!(ok(&data, &["export", "json", "--project", "Keel"]), one);
    assert!(one.contains("Write docs") && !one.contains("Patch servers"));

    let shelved = ok(
        &data,
        &["export", "json", "--project", "OLD", "--include-deleted"],
    );
    assert!(shelved.contains("Shelved") && !shelved.contains("Write docs"));
    for refused in ["OLD", "NOPE"] {
        let out = run_keel(&data, &["--json", "export", "json", "--project", refused]);
        assert_eq!(out.code, 1, "{refused}: {out:?}");
        assert_eq!(out.stdout, "", "{refused}");
        assert_eq!(out.error()["kind"], "validation", "{refused}");
    }
}

#[test]
fn output_writes_the_same_bytes_into_the_file_and_prints_nothing() {
    let data = TempDir::new();
    let home = home(&data);
    let whole = expected(&home.core, ExportScope::default());
    let out_dir = data.path("out");
    fs::create_dir_all(&out_dir).unwrap();
    let file = out_dir.join("keel.json");
    let target = file.to_str().unwrap();

    assert_eq!(ok(&data, &["export", "json", "-o", target]), "");
    assert_eq!(fs::read_to_string(&file).unwrap(), whole);

    // A file that is there is replaced whole, a longer one too.
    fs::write(&file, "x".repeat(whole.len() * 2)).unwrap();
    assert_eq!(
        ok(&data, &["--json", "export", "json", "--output", target]),
        ""
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), whole);
    assert_eq!(names_in(&out_dir), ["keel.json"]);

    // A bare name is a file of the working directory.
    let status = keel(&dir(&data))
        .current_dir(&out_dir)
        .args(["export", "json", "-o", "bare.json"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        fs::read_to_string(out_dir.join("bare.json")).unwrap(),
        whole
    );
}

#[test]
fn an_output_that_cannot_be_written_fails_and_leaves_nothing_behind() {
    let data = TempDir::new();
    let _home = home(&data);
    let out_dir = data.path("out");
    let taken = out_dir.join("taken");
    fs::create_dir_all(&taken).unwrap();
    fs::write(taken.join("kept.txt"), "kept").unwrap();
    let nowhere = out_dir.join("missing").join("keel.json");

    for target in [&taken, &nowhere] {
        let out = run_keel(
            &data,
            &["--json", "export", "json", "-o", target.to_str().unwrap()],
        );
        assert_eq!(out.code, 1, "{out:?}");
        assert_eq!(out.stdout, "");
        assert_eq!(out.error()["kind"], "output");
    }
    assert_eq!(names_in(&out_dir), ["taken"]);
    assert_eq!(fs::read_to_string(taken.join("kept.txt")).unwrap(), "kept");
}

#[test]
fn an_export_changes_no_workspace_and_writes_no_person() {
    let data = TempDir::new();
    let home = home(&data);
    let before = home.core.canonical_export().unwrap();
    drop(home);

    ok(&data, &["--agent", "Reader", "export", "json"]);

    let core = Core::open(&folder(&data, "Home"), config(2)).unwrap();
    assert_eq!(core.canonical_export().unwrap(), before);
}

#[test]
fn a_read_only_workspace_exports_with_a_note() {
    let data = TempDir::new();
    let home = home(&data);
    let whole = expected(&home.core, ExportScope::default());
    drop(home);
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();

    let out = run_keel(&data, &["export", "json"]);

    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, whole);
    assert!(out.stderr.contains("read-only"), "{out:?}");
}

#[test]
fn export_without_a_format_is_wrong_usage() {
    let data = TempDir::new();
    let out = run_keel(&data, &["export"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert_eq!(out.stdout, "");
}

#[test]
fn export_csv_prints_the_projects_csv_with_a_byte_order_mark_unless_told_not_to() {
    let data = TempDir::new();
    let home = home(&data);
    let csv = home.core.export_csv(home.keel).unwrap();
    let plain = csv.strip_prefix('\u{feff}').unwrap();
    assert!(
        plain.starts_with("key,title,type,parent,status,"),
        "{plain}"
    );
    assert!(plain.contains("\r\nKEEL-1,Write docs,task,"), "{plain}");
    assert!(!plain.contains("Patch servers") && !plain.contains("Dropped task"));

    assert_eq!(ok(&data, &["export", "csv", "--project", "KEEL"]), csv);
    // By name too, and `--json` does not change what the subcommand prints.
    assert_eq!(
        ok(&data, &["--json", "export", "csv", "--project", "Keel"]),
        csv
    );
    assert_eq!(
        ok(&data, &["export", "csv", "--project", "KEEL", "--no-bom"]),
        plain
    );
}

#[test]
fn export_csv_writes_the_same_bytes_into_the_file_and_prints_nothing() {
    let data = TempDir::new();
    let home = home(&data);
    let csv = home.core.export_csv(home.keel).unwrap();
    let out_dir = data.path("out");
    fs::create_dir_all(&out_dir).unwrap();
    let file = out_dir.join("keel.csv");
    let target = file.to_str().unwrap();

    assert_eq!(
        ok(&data, &["export", "csv", "--project", "KEEL", "-o", target]),
        ""
    );
    assert_eq!(fs::read(&file).unwrap(), csv.as_bytes());
    assert_eq!(&fs::read(&file).unwrap()[..3], [0xEF, 0xBB, 0xBF]);

    fs::write(&file, "x".repeat(csv.len() * 2)).unwrap();
    assert_eq!(
        ok(
            &data,
            &[
                "export",
                "csv",
                "--project",
                "KEEL",
                "--no-bom",
                "--output",
                target
            ]
        ),
        ""
    );
    assert_eq!(fs::read(&file).unwrap(), &csv.as_bytes()[3..]);
    assert_eq!(names_in(&out_dir), ["keel.csv"]);

    let missing = out_dir.join("missing").join("keel.csv");
    let out = run_keel(
        &data,
        &[
            "--json",
            "export",
            "csv",
            "--project",
            "KEEL",
            "-o",
            missing.to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(out.stdout, "");
    assert_eq!(out.error()["kind"], "output");
    assert_eq!(names_in(&out_dir), ["keel.csv"]);
}

#[test]
fn export_csv_needs_one_live_project() {
    let data = TempDir::new();
    let _home = home(&data);

    let out = run_keel(&data, &["export", "csv"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert_eq!(out.stdout, "");

    for refused in ["OLD", "NOPE"] {
        let out = run_keel(&data, &["--json", "export", "csv", "--project", refused]);
        assert_eq!(out.code, 1, "{refused}: {out:?}");
        assert_eq!(out.stdout, "", "{refused}");
        assert_eq!(out.error()["kind"], "validation", "{refused}");
    }
}

#[test]
fn export_csv_reads_a_read_only_workspace_and_changes_none() {
    let data = TempDir::new();
    let home = home(&data);
    let csv = home.core.export_csv(home.keel).unwrap();
    let before = home.core.canonical_export().unwrap();
    drop(home);

    ok(
        &data,
        &["--agent", "Reader", "export", "csv", "--project", "KEEL"],
    );

    let core = Core::open(&folder(&data, "Home"), config(2)).unwrap();
    assert_eq!(core.canonical_export().unwrap(), before);
    drop(core);
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();

    let out = run_keel(&data, &["export", "csv", "--project", "KEEL"]);

    assert_eq!(out.code, 0, "{out:?}");
    assert_eq!(out.stdout, csv);
    assert!(out.stderr.contains("read-only"), "{out:?}");
}

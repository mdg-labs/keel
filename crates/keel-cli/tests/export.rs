//! `keel export json` and `keel export csv` of the built binary on temporary data folders: the
//! bytes it prints or writes are the core's export, its options pick what is in it, and it
//! changes nothing. The formats themselves are pinned by the tests of `keel-core`.

mod common;

use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use common::{
    TempDir, config, create, damage_newest_snapshot, dir, finish, folder, human, item, keel,
    project, run, run_keel,
};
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

fn names_in(path: &Path) -> Vec<String> {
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

/// Makes `at` a link to the folder `to`: a junction on Windows, which needs no privilege.
fn link_folder(at: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(at)
            .arg(to)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// Every file under `path`.
fn files_under(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            found.extend(files_under(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

/// Both exports to `target`, from the working directory `cwd`, are refused as a backup to it is.
fn refused(data: &TempDir, cwd: &Path, target: &Path) {
    for format in [
        &["export", "json"][..],
        &["export", "csv", "--project", "KEEL"][..],
    ] {
        let out = finish(
            keel(&dir(data))
                .current_dir(cwd)
                .arg("--json")
                .args(format)
                .arg("-o")
                .arg(target)
                .output()
                .unwrap(),
        );
        let shown = target.display();
        assert_eq!(out.code, 1, "{format:?} {shown}: {out:?}");
        assert_eq!(out.stdout, "", "{format:?} {shown}");
        assert_eq!(out.error()["kind"], "validation", "{format:?} {out:?}");
        assert_eq!(
            out.error()["message"],
            format!(
                "invalid: {} is inside the workspace folder; an export is written outside it",
                target.display()
            ),
            "{format:?}"
        );
    }
}

#[test]
fn an_export_to_the_workspace_file_is_refused_and_the_file_stays() {
    let data = TempDir::new();
    let _home = home(&data);
    let manifest = folder(&data, "Home").join("workspace.json");
    let before = fs::read(&manifest).unwrap();

    refused(&data, &data.path(""), &manifest);

    assert_eq!(fs::read(&manifest).unwrap(), before);
}

#[test]
fn every_way_into_the_workspace_folder_is_refused() {
    let data = TempDir::new();
    let _home = home(&data);
    let workspace = folder(&data, "Home");
    let manifest = workspace.join("workspace.json");
    let before = fs::read(&manifest).unwrap();
    let out_dir = data.path("out");
    fs::create_dir_all(&out_dir).unwrap();
    let link = out_dir.join("link");
    link_folder(&link, &workspace);

    let mut inside = vec![
        workspace.join("doc").join("..").join("workspace.json"),
        out_dir
            .join("..")
            .join("data")
            .join("workspaces")
            .join("Home")
            .join("workspace.json"),
        PathBuf::from(format!("{}{MAIN_SEPARATOR}", manifest.display())),
        workspace.join("doc").join("keel.json"),
        workspace.join("not there").join("keel.json"),
        workspace
            .join("not there")
            .join("nor this")
            .join("keel.json"),
        link.join("workspace.json"),
        link.join("not there").join("keel.json"),
        link.clone(),
    ];
    if cfg!(windows) {
        inside.push(PathBuf::from(manifest.to_str().unwrap().to_uppercase()));
        inside.push(fs::canonicalize(&workspace).unwrap().join("workspace.json"));
    }
    if cfg!(windows) {
        // Windows drops the period at the end of a folder's name.
        inside.push(
            workspace
                .parent()
                .unwrap()
                .join("Home.")
                .join("workspace.json"),
        );
    }
    for target in &inside {
        refused(&data, &out_dir, target);
    }
    if cfg!(windows) {
        // Relative to the working directory on that drive.
        let drive: String = workspace.to_str().unwrap().chars().take(2).collect();
        refused(
            &data,
            &workspace,
            Path::new(&format!("{drive}workspace.json")),
        );
    }
    refused(&data, &workspace, Path::new("workspace.json"));
    refused(&data, &workspace.join("doc"), Path::new("../keel.json"));
    refused(
        &data,
        &dir(&data),
        Path::new("workspaces/Home/workspace.json"),
    );

    assert_eq!(fs::read(&manifest).unwrap(), before);
    for file in files_under(&workspace) {
        let temporary = file.extension().is_some_and(|ext| ext == "tmp");
        let exported = file.file_name().is_some_and(|name| name == "keel.json");
        assert!(!temporary && !exported, "{}", file.display());
    }
    assert!(!workspace.join("not there").exists());
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    fs::remove_dir(&link)
        .or_else(|_| fs::remove_file(&link))
        .unwrap();

    // As for a backup, only the folder of the workspace itself is refused.
    let beside = workspace.parent().unwrap().join("beside.json");
    ok(&data, &["export", "json", "-o", beside.to_str().unwrap()]);
    assert!(beside.is_file());
}

#[test]
fn a_network_share_of_the_workspace_folder_is_the_workspace_folder() {
    let data = TempDir::new();
    let _home = home(&data);
    let workspace = folder(&data, "Home");
    let manifest = workspace.join("workspace.json");
    let real = fs::canonicalize(&manifest).unwrap();
    // The administrative share of the drive: Windows only, and not on every machine.
    let Some(shared) = real
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .and_then(|text| text.split_once(r":\"))
        .map(|(drive, rest)| PathBuf::from(format!(r"\\localhost\{drive}$\{rest}")))
        .filter(|shared| fs::metadata(shared).is_ok())
    else {
        eprintln!("skipped: no administrative share of this drive can be read here");
        return;
    };
    let source = data.path("spec.txt");
    fs::write(&source, b"abc").unwrap();
    ok(
        &data,
        &["task", "attach", "KEEL-1", source.to_str().unwrap()],
    );
    let before = fs::read(&manifest).unwrap();

    refused(&data, &data.path(""), &shared);

    let target = shared.to_str().unwrap();
    for args in [
        &["task", "attachment", "KEEL-1", "spec.txt", "-o", target][..],
        &["workspace", "backup", target, "--force"][..],
    ] {
        let out = run_keel(&data, args);
        assert_eq!(out.code, 1, "{args:?}: {out:?}");
        assert!(
            out.stderr.contains("inside the workspace folder"),
            "{args:?}: {out:?}"
        );
    }
    assert_eq!(fs::read(&manifest).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_of_the_workspace_is_refused_and_stays_a_link() {
    let data = TempDir::new();
    let _home = home(&data);
    let manifest = folder(&data, "Home").join("workspace.json");
    let before = fs::read(&manifest).unwrap();
    let link = data.path("keel.json");
    std::os::unix::fs::symlink(&manifest, &link).unwrap();

    refused(&data, &data.path(""), &link);

    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
}

#[test]
fn a_workspace_that_is_read_only_past_a_damaged_snapshot_still_refuses_its_own_folder() {
    let data = TempDir::new();
    // Not `home`: the damage adds projects under keys of its own.
    let mut core = create(&data, "Home", 1);
    let keel_project = project(&mut core, "Keel", "KEEL");
    item(&mut core, NodeKind::Task, keel_project, "Write docs");
    drop(core);
    let workspace = folder(&data, "Home");
    damage_newest_snapshot(&workspace);
    let manifest = workspace.join("workspace.json");
    let before = fs::read(&manifest).unwrap();

    let out = run_keel(&data, &["export", "json", "-o", manifest.to_str().unwrap()]);
    assert_eq!(out.code, 1, "{out:?}");
    assert!(out.stderr.contains("read-only"), "{out:?}");
    assert!(
        out.stderr
            .contains("is inside the workspace folder; an export is written outside it"),
        "{out:?}"
    );
    assert_eq!(fs::read(&manifest).unwrap(), before);

    let outside = data.path("keel.json");
    let out = run_keel(&data, &["export", "json", "-o", outside.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(fs::read_to_string(&outside).unwrap().contains("Write docs"));
}

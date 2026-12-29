//! `keel workspace backup` of the built binary on temporary data folders: what it writes and
//! prints, what it refuses, and that it changes nothing. The format and the workspace side are
//! pinned by the tests of `keel-core` and `keel-store`.

mod common;

use std::fs;
use std::path::Path;

use common::{TempDir, create, dir, finish, folder, human, keel, project, run_keel};
use keel_core::test_support::make_newer_than_this_build;

fn home(data: &TempDir) {
    let mut core = create(data, "Home", 1);
    project(&mut core, "Keel", "KEEL");
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn export(data: &TempDir) -> String {
    let out = run_keel(data, &["export", "json", "--include-deleted"]);
    assert_eq!(out.code, 0, "{out:?}");
    out.stdout
}

#[test]
fn workspace_backup_writes_the_file_and_changes_nothing() {
    let data = TempDir::new();
    home(&data);
    let before = export(&data);
    let dest = data.path("home.keelbackup");

    let out = run_keel(&data, &["workspace", "backup", text(&dest)]);

    assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{out:?}");
    let size = fs::metadata(&dest).unwrap().len();
    assert_eq!(
        out.stdout,
        format!("Backed up to {}: 2 files, {size} bytes.\n", text(&dest))
    );
    assert!(fs::read(&dest).unwrap().starts_with(b"PK"));
    assert_eq!(export(&data), before);
}

#[test]
fn workspace_backup_help_says_that_the_open_can_change_the_workspace() {
    let data = TempDir::new();

    let out = run_keel(&data, &["workspace", "backup", "--help"]);

    assert_eq!(out.code, 0, "{out:?}");
    let help = out.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("migrate"), "{out:?}");
    assert!(help.contains("repair"), "{out:?}");
    assert!(
        !help.contains("Changes nothing in the workspace"),
        "{out:?}"
    );
}

#[test]
fn workspace_backup_prints_the_report_as_json() {
    let data = TempDir::new();
    home(&data);
    let attachment = folder(&data, "Home").join("attachments").join("loose.txt");
    fs::write(&attachment, b"loose").unwrap();
    // A bare file name is written to the current folder.
    let cwd = data.path("out");
    fs::create_dir(&cwd).unwrap();
    let mut command = keel(&dir(&data));
    command
        .current_dir(&cwd)
        .args(["--json", "workspace", "backup", "home.keelbackup"]);

    let out = finish(command.output().unwrap());

    assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{out:?}");
    let report = out.json();
    assert_eq!(report["path"], "home.keelbackup");
    assert_eq!(
        report["size"],
        fs::metadata(cwd.join("home.keelbackup")).unwrap().len()
    );
    let entries: Vec<&str> = report["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        entries,
        [
            "workspace.json",
            "doc/snapshot.bin",
            "attachments/loose.txt"
        ]
    );
    assert!(report["version"].is_string());
    assert!(report["schema_version"].is_u64());
    assert_eq!(
        report["mismatched_attachments"],
        serde_json::json!(["attachments/loose.txt"])
    );
    assert_eq!(report["left_out"], serde_json::json!([]));

    let out = run_keel(
        &data,
        &["workspace", "backup", text(&cwd.join("again.keelbackup"))],
    );
    assert!(
        out.stdout
            .contains("Warning: attachments/loose.txt does not have the content its name says"),
        "{out:?}"
    );
}

#[test]
fn workspace_backup_replaces_a_file_only_with_force() {
    let data = TempDir::new();
    home(&data);
    let dest = data.path("home.keelbackup");
    fs::write(&dest, b"keep me").unwrap();

    let out = run_keel(&data, &["--json", "workspace", "backup", text(&dest)]);

    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{out:?}");
    assert_eq!(out.error()["kind"], "validation");
    assert!(
        out.error()["message"]
            .as_str()
            .unwrap()
            .contains("exists already"),
        "{out:?}"
    );
    assert_eq!(fs::read(&dest).unwrap(), b"keep me");

    let out = run_keel(&data, &["workspace", "backup", text(&dest), "--force"]);
    assert_eq!(out.code, 0, "{out:?}");
    assert!(fs::read(&dest).unwrap().starts_with(b"PK"));
}

#[test]
fn workspace_backup_refuses_to_replace_a_file_of_the_workspace() {
    let data = TempDir::new();
    home(&data);
    let inside = folder(&data, "Home").join("workspace.json");
    let before = fs::read(&inside).unwrap();

    let out = run_keel(&data, &["workspace", "backup", text(&inside), "--force"]);

    assert_eq!(out.code, 1, "{out:?}");
    assert!(
        out.stderr.contains("inside the workspace folder"),
        "{out:?}"
    );
    assert_eq!(fs::read(&inside).unwrap(), before);
}

#[test]
fn workspace_backup_works_on_a_workspace_of_a_newer_keel() {
    let data = TempDir::new();
    home(&data);
    make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let dest = data.path("home.keelbackup");

    let out = run_keel(&data, &["workspace", "backup", text(&dest)]);

    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stderr.contains("newer Keel"), "{out:?}");
    assert!(fs::read(&dest).unwrap().starts_with(b"PK"));
}

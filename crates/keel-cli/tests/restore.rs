//! `keel workspace restore` of the built binary on temporary data folders: what it makes and
//! prints, what it refuses, and what it says about the folder it sets aside. The restore itself
//! is pinned by the tests of `keel-core`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{TempDir, create, dir, finish, folder, human, keel, project, run_keel};
use keel_core::BackupOptions;
use keel_core::test_support::make_newer_than_this_build;
use serde_json::Value;

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// The workspace "Home" in the data folder of `data`, backed up to the returned file.
fn backed_up(data: &TempDir, document_only: bool) -> PathBuf {
    let mut core = create(data, "Home", 1);
    project(&mut core, "Keel", "KEEL");
    fs::write(
        folder(data, "Home").join("attachments").join("loose.txt"),
        b"loose",
    )
    .unwrap();
    let dest = data.path("home.keelbackup");
    core.backup(
        &dest,
        BackupOptions {
            replace: false,
            document_only,
        },
    )
    .unwrap();
    dest
}

fn export(data: &TempDir) -> String {
    let out = run_keel(data, &["export", "json", "--include-deleted"]);
    assert_eq!(out.code, 0, "{out:?}");
    out.stdout
}

fn workspaces(data: &TempDir) -> Vec<Value> {
    let out = run_keel(data, &["--json", "workspace", "list"]);
    assert_eq!(out.code, 0, "{out:?}");
    out.json().as_array().unwrap().clone()
}

#[test]
fn workspace_restore_makes_the_workspace_in_an_empty_data_folder() {
    let source = TempDir::new();
    let backup = backed_up(&source, false);
    let data = TempDir::new();

    let out = run_keel(&data, &["workspace", "restore", text(&backup)]);

    assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{out:?}");
    let [restored] = &workspaces(&data)[..] else {
        panic!("not one workspace");
    };
    let id = restored["id"].as_str().unwrap();
    assert_eq!(restored["name"], "Home");
    let made = dir(&data).join("workspaces").join(format!("{id}-restored"));
    assert_eq!(
        out.stdout,
        format!(
            "Restored Home ({id}) to {}.\nAttachment files: 1.\n",
            made.display()
        )
    );
    assert_eq!(
        fs::read(made.join("attachments").join("loose.txt")).unwrap(),
        b"loose"
    );
    assert_eq!(export(&data), export(&source));
}

#[test]
fn workspace_restore_refuses_a_workspace_that_is_there_and_names_the_way_on() {
    let data = TempDir::new();
    let backup = backed_up(&data, false);
    let before = export(&data);

    let out = run_keel(&data, &["workspace", "restore", text(&backup)]);

    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{out:?}");
    assert!(out.stderr.contains("\"Home\""), "{out:?}");
    assert!(
        out.stderr
            .contains(&folder(&data, "Home").display().to_string()),
        "{out:?}"
    );
    assert!(
        out.stderr.contains("keel: note: --set-aside-existing"),
        "{out:?}"
    );
    assert!(!dir(&data).join("replaced").exists());
    assert_eq!(export(&data), before);
}

#[test]
fn workspace_restore_sets_the_existing_workspace_aside() {
    let data = TempDir::new();
    let backup = backed_up(&data, false);

    let out = run_keel(
        &data,
        &[
            "--json",
            "workspace",
            "restore",
            text(&backup),
            "--set-aside-existing",
        ],
    );

    assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{out:?}");
    let report = out.json();
    assert_eq!(report["name"], "Home");
    assert_eq!(report["read_only"], false);
    assert_eq!(report["attachments_in_backup"], true);
    assert_eq!(report["attachments"], 1);
    assert!(report["schema_version"].is_u64());
    let [aside] = &report["set_aside"].as_array().unwrap()[..] else {
        panic!("{report}");
    };
    let aside = Path::new(aside.as_str().unwrap());
    assert!(aside.starts_with(dir(&data).join("replaced")), "{report}");
    assert!(aside.join("workspace.json").is_file());
    let [restored] = &workspaces(&data)[..] else {
        panic!("not one workspace");
    };
    assert_eq!(restored["id"], report["workspace_id"]);
    assert_eq!(restored["dir"], report["dir"]);

    let out = run_keel(
        &data,
        &[
            "workspace",
            "restore",
            text(&backup),
            "--set-aside-existing",
        ],
    );
    assert_eq!(out.code, 0, "{out:?}");
    assert!(
        out.stdout.contains("nothing in it was deleted.\n"),
        "{out:?}"
    );
}

#[test]
fn workspace_restore_says_that_a_backup_of_the_document_only_has_no_attachments() {
    let data = TempDir::new();
    let backup = backed_up(&data, true);

    let out = run_keel(
        &data,
        &[
            "workspace",
            "restore",
            text(&backup),
            "--set-aside-existing",
        ],
    );

    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains("the document only"), "{out:?}");
    assert!(
        out.stdout
            .contains("Any attachment files of it stay there and were not copied."),
        "{out:?}"
    );
    assert!(!out.stdout.contains("Attachment files:"), "{out:?}");
}

#[test]
fn workspace_restore_says_that_a_newer_document_is_read_only() {
    let data = TempDir::new();
    drop(create(&data, "Home", 1));
    make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let backup = data.path("newer.keelbackup");
    let out = run_keel(&data, &["workspace", "backup", text(&backup)]);
    assert_eq!(out.code, 0, "{out:?}");
    let target = TempDir::new();

    let out = run_keel(&target, &["workspace", "restore", text(&backup)]);

    assert_eq!(out.code, 0, "{out:?}");
    assert!(out.stdout.contains("opens read-only"), "{out:?}");
    assert_eq!(workspaces(&target)[0]["read_only"], true);
}

#[test]
fn workspace_restore_refuses_a_file_that_is_not_a_backup() {
    let data = TempDir::new();
    let file = data.path("broken.keelbackup");
    fs::write(&file, b"PK not a backup").unwrap();

    let out = run_keel(&data, &["--json", "workspace", "restore", text(&file)]);

    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{out:?}");
    assert_eq!(out.error()["kind"], "validation");
    assert!(!dir(&data).exists());
}

#[test]
fn workspace_restore_refuses_a_workspace_that_is_open() {
    let data = TempDir::new();
    let backup = backed_up(&data, false);
    let core = keel_core::Core::open(&folder(&data, "Home"), common::config(5)).unwrap();

    let out = run_keel(
        &data,
        &[
            "workspace",
            "restore",
            text(&backup),
            "--set-aside-existing",
        ],
    );

    assert_eq!(out.code, 1, "{out:?}");
    assert!(out.stderr.contains("has it open"), "{out:?}");
    assert!(folder(&data, "Home").join("workspace.json").is_file());
    drop(core);
}

#[test]
fn workspace_restore_takes_no_agent_but_ignores_the_environments() {
    let source = TempDir::new();
    let backup = backed_up(&source, false);
    let data = TempDir::new();

    let out = run_keel(
        &data,
        &["--agent", "Codex", "workspace", "restore", text(&backup)],
    );

    assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{out:?}");
    assert!(out.stderr.contains("--agent do not apply"), "{out:?}");
    assert!(!dir(&data).exists());

    let mut command = keel(&dir(&data));
    command
        .env("KEEL_AGENT", "Codex")
        .args(["workspace", "restore", text(&backup)]);
    let out = finish(command.output().unwrap());
    assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{out:?}");
}

#[test]
fn workspace_restore_takes_no_workspace() {
    let data = TempDir::new();
    let backup = backed_up(&data, false);

    let out = run_keel(
        &data,
        &["--workspace", "Home", "workspace", "restore", text(&backup)],
    );

    assert_eq!(out.code, 2, "{out:?}");
    assert!(
        out.stderr.contains("--workspace and --agent do not apply"),
        "{out:?}"
    );
}

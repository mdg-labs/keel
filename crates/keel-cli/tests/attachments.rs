//! `keel task attach`, `attachments`, `attachment` and `detach`: the built binary on temporary
//! data folders.

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Out, TempDir, create, folder, item, project, run_keel};
use keel_core::NodeKind;
use serde_json::{Value, json};

/// SHA-256 of `abc`.
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// A workspace "Home" with the project KEEL and the task KEEL-1.
fn setup(data: &TempDir) {
    let mut core = create(data, "Home", 1);
    let keel = project(&mut core, "Keel", "KEEL");
    item(&mut core, NodeKind::Task, keel, "Write docs");
}

fn file(data: &TempDir, name: &str, content: &[u8]) -> String {
    let path = data.path(name);
    fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

fn blob_path(data: &TempDir) -> PathBuf {
    folder(data, "Home")
        .join("attachments")
        .join("sha256")
        .join(&ABC[..2])
        .join(&ABC[2..])
}

fn ok(data: &TempDir, args: &[&str]) -> Out {
    let out = run_keel(data, args);
    assert_eq!(out.code, 0, "{args:?}: {out:?}");
    out
}

fn listed(data: &TempDir) -> Vec<Value> {
    ok(data, &["--json", "task", "attachments", "KEEL-1"])
        .json()
        .as_array()
        .unwrap()
        .clone()
}

fn commands(data: &TempDir) -> Vec<String> {
    ok(data, &["--json", "history", "KEEL-1"]).json()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_file_is_attached_listed_written_out_and_detached() {
    let data = TempDir::new();
    setup(&data);
    let source = file(&data, "spec.txt", b"abc");
    assert_eq!(
        ok(&data, &["task", "attachments", "KEEL-1"]).stdout,
        "No attachments.\n"
    );

    let attached = ok(&data, &["task", "attach", "KEEL-1", &source]);
    assert!(
        attached
            .stdout
            .starts_with("Attached spec.txt to task KEEL-1 ("),
        "{attached:?}"
    );
    assert_eq!(fs::read(blob_path(&data)).unwrap(), b"abc");

    let held = listed(&data);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["file_name"], "spec.txt");
    assert_eq!(held[0]["sha256"], ABC);
    assert_eq!(held[0]["size"], 3);
    assert_eq!(held[0]["media_type"], "text/plain");
    assert_eq!(held[0]["stored"], true);
    assert_eq!(
        ok(&data, &["task", "attachments", "KEEL-1"]).stdout,
        format!("spec.txt  3 bytes  text/plain  sha256 {ABC}\n")
    );

    let copy = data.path("copy.txt");
    fs::write(&copy, b"what was there").unwrap();
    let target = copy.to_str().unwrap();
    let out = ok(
        &data,
        &["task", "attachment", "KEEL-1", "SPEC.txt", "-o", target],
    );
    assert_eq!((out.stdout.as_str(), out.stderr.as_str()), ("", ""));
    assert_eq!(fs::read(&copy).unwrap(), b"abc");

    let again = file(&data, "other.txt", b"abc");
    let same = ok(&data, &["--json", "task", "attach", "KEEL-1", &again]).json();
    assert_eq!(same["changed"], false);
    assert_eq!(same["action"], "attached");
    assert_eq!(same["attachment"]["file_name"], "spec.txt");
    assert_eq!(listed(&data).len(), 1);

    let detached = ok(&data, &["--json", "task", "detach", "KEEL-1", ABC]).json();
    assert_eq!(detached["changed"], true);
    assert_eq!(detached["action"], "detached");
    assert_eq!(
        detached["attachment"],
        json!({"file_name": "spec.txt", "sha256": ABC, "size": 3})
    );
    assert_eq!(listed(&data), [] as [Value; 0]);
    assert_eq!(
        fs::read(blob_path(&data)).unwrap(),
        b"abc",
        "the blob stays"
    );
    assert_eq!(
        commands(&data)[..2],
        ["remove_attachment", "add_attachment"]
    );
}

#[test]
fn what_cannot_be_attached_or_named_is_refused() {
    let data = TempDir::new();
    setup(&data);
    let blobs = folder(&data, "Home").join("attachments");

    let out = run_keel(&data, &["task", "attach", "KEEL-1", "no-such-file.txt"]);
    assert_eq!(out.code, 2, "{out:?}");
    assert!(
        out.stderr.contains("cannot read no-such-file.txt"),
        "{out:?}"
    );

    let source = file(&data, "spec.txt", b"abc");
    ok(&data, &["task", "delete", "KEEL-1"]);
    let out = run_keel(&data, &["task", "attach", "KEEL-1", &source]);
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(
        fs::read_dir(&blobs).unwrap().count(),
        0,
        "nothing is stored for a task that cannot take it"
    );
    ok(&data, &["task", "restore", "KEEL-1"]);

    ok(&data, &["task", "attach", "KEEL-1", &source]);
    let out = run_keel(
        &data,
        &["--json", "task", "detach", "KEEL-1", "nothing.txt"],
    );
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(out.error()["kind"], "validation", "{out:?}");
    assert!(out.stderr.contains("no attachment matches"), "{out:?}");
}

#[test]
fn content_that_is_missing_is_said_and_writes_no_file() {
    let data = TempDir::new();
    setup(&data);
    let source = file(&data, "spec.txt", b"abc");
    ok(&data, &["task", "attach", "KEEL-1", &source]);
    fs::remove_file(blob_path(&data)).unwrap();

    assert_eq!(listed(&data)[0]["stored"], false);
    assert_eq!(
        ok(&data, &["task", "attachments", "KEEL-1"]).stdout,
        format!("spec.txt  3 bytes  text/plain  sha256 {ABC}  (content missing)\n")
    );
    ok(&data, &["task", "show", "KEEL-1"]);
    let target = data.path("copy.txt");
    let out = run_keel(
        &data,
        &[
            "--json",
            "task",
            "attachment",
            "KEEL-1",
            "spec.txt",
            "-o",
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 1, "{out:?}");
    assert_eq!(out.error()["kind"], "not_found", "{out:?}");
    assert!(!target.exists());

    // Attaching the file again puts the content back.
    ok(&data, &["task", "attach", "KEEL-1", &source]);
    assert_eq!(listed(&data)[0]["stored"], true);
}

#[test]
fn an_attachment_is_not_written_into_the_workspace_folder() {
    let data = TempDir::new();
    setup(&data);
    let source = file(&data, "spec.txt", b"abc");
    ok(&data, &["task", "attach", "KEEL-1", &source]);
    let workspace = folder(&data, "Home");
    let manifest = workspace.join("workspace.json");
    let before = fs::read(&manifest).unwrap();

    for target in [
        manifest.clone(),
        workspace.join("doc").join("..").join("workspace.json"),
        workspace.join("not there").join("copy.txt"),
    ] {
        let out = run_keel(
            &data,
            &[
                "--json",
                "task",
                "attachment",
                "KEEL-1",
                "spec.txt",
                "-o",
                target.to_str().unwrap(),
            ],
        );
        assert_eq!(out.code, 1, "{target:?}: {out:?}");
        assert_eq!(out.stdout, "", "{target:?}");
        assert_eq!(out.error()["kind"], "validation", "{out:?}");
        assert_eq!(
            out.error()["message"],
            format!(
                "invalid: {} is inside the workspace folder; an attachment is written outside it",
                target.display()
            )
        );
    }

    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert_eq!(fs::read(blob_path(&data)).unwrap(), b"abc");
}

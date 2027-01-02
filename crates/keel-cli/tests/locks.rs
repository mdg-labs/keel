//! What the built `keel` says when another process's hold on `workspace.lock` keeps it from
//! opening a workspace: held to itself, or kept open while the workspace is still to be
//! migrated. The other process is stood in for by the lock it holds. Every test works in a
//! temporary data folder it makes and removes.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use common::{Out, TempDir, create, folder, run_keel};
use serde_json::{Value, json};

/// The workspace ID of the committed fixture.
const FIXTURE_ID: &str = "01900000-0000-7000-8000-000000000001";

fn lock_file(dir: &Path) -> File {
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("workspace.lock"))
        .unwrap()
}

/// Every file below `dir` but the lock files, which hold nothing.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, into);
            } else if path.extension().is_none_or(|ext| ext != "lock") {
                into.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, &mut found);
    found
}

/// A workspace in the data folder of `data` whose document is the committed fixture of schema
/// version 4, which this build migrates. Returns its folder.
fn workspace_to_migrate(data: &TempDir) -> PathBuf {
    drop(create(data, "Home", 1));
    let dir = folder(data, "Home");
    let marker = dir.join("workspace.json");
    let mut file: Value = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    file["workspace_id"] = json!(FIXTURE_ID);
    fs::write(&marker, serde_json::to_vec(&file).unwrap()).unwrap();
    for entry in fs::read_dir(dir.join("doc")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::remove_file(path).unwrap();
        }
    }
    fs::remove_dir_all(dir.join("doc").join("updates")).unwrap();
    fs::create_dir(dir.join("doc").join("updates")).unwrap();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("index")
        {
            fs::remove_file(path).unwrap();
        }
    }
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("keel-store")
        .join("tests")
        .join("fixtures")
        .join("schema-v4.bin");
    fs::copy(fixture, dir.join("doc").join("snapshot-1.bin")).unwrap();
    dir
}

/// Asserts that `keel args` fails with the storage error `message`, as text and as JSON.
fn assert_refused(data: &TempDir, args: &[&str], message: &str) {
    let out = run_keel(data, args);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr),
        (1, "", format!("keel: {message}\n"))
    );
    let out: Out = run_keel(data, &[&["--json"], args].concat());
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{out:?}");
    assert_eq!(
        out.error(),
        json!({"kind": "storage", "message": message}),
        "{out:?}"
    );
}

#[test]
fn a_workspace_another_process_has_to_itself_is_refused_with_what_to_do() {
    let data = TempDir::new();
    drop(create(&data, "Home", 1));
    let dir = folder(&data, "Home");
    let held = lock_file(&dir);
    held.lock().unwrap();

    assert_refused(
        &data,
        &["project", "list"],
        "storage: another process has the workspace to itself; wait for it to finish, then try \
         again",
    );

    drop(held);
    let out = run_keel(&data, &["project", "list"]);
    assert_eq!(out.code, 0, "{out:?}");
}

#[test]
fn a_workspace_to_migrate_that_another_process_keeps_open_is_refused_and_left_as_it_is() {
    let data = TempDir::new();
    let dir = workspace_to_migrate(&data);
    // An older Keel between taking the workspace lock and taking its peer slot.
    let older = lock_file(&dir);
    older.lock_shared().unwrap();
    let before = files(&data.path("data"));
    let message = format!(
        "storage: {}: another process has the workspace open, so it cannot be migrated; close it \
         and open the workspace again",
        dir.join("workspace.lock").display()
    );

    assert_refused(&data, &["project", "list"], &message);
    assert_refused(
        &data,
        &["project", "create", "Garden", "--key", "GRD"],
        &message,
    );

    assert_eq!(files(&data.path("data")), before, "something was written");
    drop(older);
    let out = run_keel(&data, &["project", "list"]);
    assert_eq!(out.code, 0, "{out:?}");
    // The open that works is a migrating one, so the refused ones were too.
    let backups = data.path("data").join("backups").join(FIXTURE_ID);
    assert_eq!(fs::read_dir(backups).unwrap().count(), 1);
}

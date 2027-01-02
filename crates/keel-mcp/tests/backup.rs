//! `back_up_workspace`, over the built binary: a server that holds a document its workspace
//! folder no longer gives back (ADR-0014, point 7) saves it, and a restore of the file brings it
//! back. Every test works in temporary directories it creates and removes.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use keel_core::{Core, CoreConfig, RestoreOptions, restore};
use serde_json::{Value, json};

use common::{Mcp, TempDir, damage_newest_snapshot, dir, folder, home, human, keys, notes, titles};

/// From outside, with a server on the workspace: every snapshot of `workspace` is removed and a
/// damaged one is put above them, so that the folder gives no document back.
fn lose_the_snapshot(workspace: &Path) {
    let doc = workspace.join("doc");
    for entry in fs::read_dir(&doc).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "bin") {
            fs::remove_file(path).unwrap();
        }
    }
    fs::write(doc.join("snapshot-9.bin"), b"damaged").unwrap();
}

/// The backup files under the data folder.
fn backups(data: &TempDir) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(workspaces) = fs::read_dir(dir(data).join("backups")) else {
        return found;
    };
    for workspace in workspaces {
        for entry in fs::read_dir(workspace.unwrap().path()).unwrap() {
            found.push(entry.unwrap().path());
        }
    }
    found.sort();
    found
}

/// Starts a server on "Home", has it create a task and then takes the document away from its
/// folder.
fn server_that_keeps_its_document(data: &TempDir) -> Mcp {
    drop(home(data));
    let mut mcp = Mcp::start(data);
    mcp.ok(
        "create_task",
        &json!({"parent": "KEEL", "title": "Made by the server"}),
    );
    lose_the_snapshot(&folder(data, "Home"));
    mcp
}

/// Asserts that the folder of "Home" does not open any more and that restoring `saved` brings the
/// whole document back, the task the server created included.
fn assert_restores(data: &TempDir, saved: &Value) {
    let workspace = folder(data, "Home");
    assert!(
        Core::open(&workspace, CoreConfig::new(human())).is_err(),
        "the folder alone gives the document back"
    );
    let file = PathBuf::from(saved["path"].as_str().unwrap());
    assert!(file.is_absolute(), "{saved}");
    assert_eq!(backups(data), std::slice::from_ref(&file));
    let options = RestoreOptions {
        set_aside_existing: true,
    };
    restore(&dir(data), &file, options).unwrap();

    let mut mcp = Mcp::start(data);
    let listed = mcp.call("list_tasks", &json!({"project": "KEEL"}));
    assert_eq!(listed["isError"], false, "{listed}");
    assert!(notes(&listed).is_empty(), "{listed}");
    let page = &listed["structuredContent"];
    assert!(titles(page).contains("Made by the server"), "{page}");
    assert!(keys(page).contains(&"KEEL-3".to_owned()), "{page}");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_document_the_folder_no_longer_gives_back_is_saved_from_the_running_server() {
    let data = TempDir::new();
    let mut mcp = server_that_keeps_its_document(&data);

    // The call that finds the loss fails, and every answer from then on says how to save.
    let found = mcp.call("list_projects", &json!({}));
    assert_eq!(found["isError"], true, "{found}");
    let listed = mcp.call("list_tasks", &json!({"project": "KEEL"}));
    assert_eq!(listed["isError"], false, "{listed}");
    assert!(
        titles(&listed["structuredContent"]).contains("Made by the server"),
        "{listed}"
    );
    let refused = mcp.call("create_project", &json!({"name": "X", "key_prefix": "XX"}));
    assert_eq!(
        refused["structuredContent"]["kind"], "read_only",
        "{refused}"
    );
    for result in [&found, &listed, &refused] {
        let noted = notes(result).join("\n");
        assert!(noted.contains("kept in memory only"), "{noted}");
        assert!(noted.contains("back_up_workspace"), "{noted}");
        assert!(noted.contains("before keel-mcp ends"), "{noted}");
        assert!(noted.contains("--set-aside-existing"), "{noted}");
    }

    let saved = mcp.ok("back_up_workspace", &json!({}));
    assert_eq!(saved["left_out"], json!([]), "{saved}");
    assert!(saved["size"].as_u64().unwrap() > 0, "{saved}");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());

    assert_restores(&data, &saved);
}

#[test]
fn a_backup_saves_the_document_even_as_the_call_that_finds_the_loss() {
    let data = TempDir::new();
    let mut mcp = server_that_keeps_its_document(&data);

    let result = mcp.call("back_up_workspace", &json!({}));

    assert_eq!(result["isError"], false, "{result}");
    let noted = notes(&result).join("\n");
    assert!(noted.contains("could not look"), "{noted}");
    assert!(noted.contains("snapshot-9.bin"), "{noted}");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());

    assert_restores(&data, &result["structuredContent"]);
}

#[test]
fn a_backup_that_cannot_be_written_leaves_the_server_holding_the_document() {
    let data = TempDir::new();
    let mut mcp = server_that_keeps_its_document(&data);
    mcp.call("list_projects", &json!({}));

    // A file where the backups folder belongs.
    let in_the_way = dir(&data).join("backups");
    fs::write(&in_the_way, b"in the way").unwrap();
    let refused = mcp.call("back_up_workspace", &json!({}));
    assert_eq!(refused["isError"], true, "{refused}");
    let refusal = &refused["structuredContent"];
    assert_eq!(refusal["kind"], "storage", "{refused}");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .contains("backups folder"),
        "{refused}"
    );
    fs::remove_file(&in_the_way).unwrap();

    // The workspace's own file gone too.
    let marker = folder(&data, "Home").join("workspace.json");
    let content = fs::read(&marker).unwrap();
    fs::remove_file(&marker).unwrap();
    let refused = mcp.call("back_up_workspace", &json!({}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(backups(&data), Vec::<PathBuf>::new());
    fs::write(&marker, content).unwrap();

    let saved = mcp.ok("back_up_workspace", &json!({}));
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    assert_restores(&data, &saved);
}

#[test]
fn a_backup_takes_no_argument_and_replaces_no_file() {
    let data = TempDir::new();
    drop(home(&data));
    let mut mcp = Mcp::start(&data);

    let refused = mcp.refused("back_up_workspace", &json!({"file": "here.keelbackup"}));
    assert_eq!(refused["kind"], "usage", "{refused}");
    assert_eq!(backups(&data), Vec::<PathBuf>::new());

    let first = mcp.ok("back_up_workspace", &json!({}));
    let file = PathBuf::from(first["path"].as_str().unwrap());
    let bytes = fs::read(&file).unwrap();
    let second = mcp.ok("back_up_workspace", &json!({}));
    assert_ne!(first["path"], second["path"]);
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(backups(&data).len(), 2);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_backup_of_a_workspace_opened_past_a_damaged_snapshot_is_refused() {
    let data = TempDir::new();
    drop(home(&data));
    let (damaged, _) = damage_newest_snapshot(&folder(&data, "Home"));
    let mut mcp = Mcp::start(&data);

    let refused = mcp.refused("back_up_workspace", &json!({}));

    assert_eq!(refused["kind"], "storage", "{refused}");
    assert!(
        refused["message"].as_str().unwrap().contains(&damaged),
        "{refused}"
    );
    assert_eq!(backups(&data), Vec::<PathBuf>::new());
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

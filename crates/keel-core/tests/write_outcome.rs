//! What a command that fails after its commit was made tells its caller: that nothing was
//! written (the append failed before the record was), that the command was written all the
//! same (the reopened document holds its commit), or that this cannot be told (the workspace
//! could not be opened again). Every test works in a temporary directory it creates and removes.

mod common;

use std::fs;
use std::path::Path;

use keel_core::{ChangedEntity, Core, KeelError, Query};

use common::{
    TempDir, author, commit_metas, config, create, create_project, first_person, projects,
};

/// Puts what `from` holds over `to`, as a folder replaced by a copy of another workspace would
/// be, except for the lock files, which the process that has `to` open holds.
fn replace_with(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            replace_with(&entry.path(), &target);
        } else if !entry.file_name().to_string_lossy().ends_with(".lock") {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn keys(core: &Core) -> Vec<String> {
    projects(core, true)
        .iter()
        .map(|project| project.key.to_string())
        .collect()
}

#[test]
fn a_failure_after_the_record_was_written_is_reported_as_written() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    let subscription = core.subscribe();
    let before = core.version().unwrap();

    core.fail_next_command_append(true);
    let failed = core.execute(&author(1), create_project("Keel", "KEEL"));

    let Err(KeelError::Recovered { message, executed }) = failed else {
        panic!("not a recovered write: {failed:?}");
    };
    assert!(message.contains("an injected failure"), "{message}");
    // The command is in the document the core read again, with what a success reports.
    assert_eq!(keys(&core), ["KEEL"]);
    let id = projects(&core, true)[0].id;
    assert_eq!(executed.created, [ChangedEntity::Project(id)]);
    assert!(executed.changed.contains(&ChangedEntity::Project(id)));
    assert!(executed.change.is_some());
    assert!(executed.inverse.is_some());
    assert_eq!(executed.version, core.version().unwrap());
    assert_ne!(executed.version, before);
    // Subscribers were told of the version the reopened document holds.
    let announced: Vec<_> = std::iter::from_fn(|| subscription.try_recv()).collect();
    assert_eq!(announced.last().unwrap().version, executed.version);

    // The core goes on, and the record is what a later open reads.
    let again = core.execute(&author(1), create_project("Other", "OTH"));
    assert!(again.unwrap().change.is_some());
    drop(core);
    // The commit the change names is the one that carries the command's ID.
    let commits = commit_metas(&dir, author(1), &[&executed]);
    assert_eq!(commits[0].command_id, executed.command_id);
    assert_eq!(commits[0].command, "create_project");
    let core = Core::open(&dir, config(1, 300)).unwrap();
    assert_eq!(keys(&core), ["KEEL", "OTH"]);
}

#[test]
fn a_failure_before_the_record_was_written_is_reported_as_not_written() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    let subscription = core.subscribe();
    let version = core.version().unwrap();
    let export = core.canonical_export().unwrap();

    core.fail_next_command_append(false);
    let failed = core.execute(&author(1), create_project("Keel", "KEEL"));

    assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
    assert_eq!(core.version().unwrap(), version);
    assert_eq!(core.canonical_export().unwrap(), export);
    assert_eq!(keys(&core), Vec::<String>::new());
    assert!(subscription.try_recv().is_none());

    // Repeating the command is what the failure says to do, and makes the project once.
    let again = core
        .execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    assert!(again.change.is_some());
    assert_eq!(keys(&core), ["KEEL"]);
}

#[test]
fn a_command_that_never_reached_its_commit_is_reported_as_not_written() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);

    core.fail_next_command_after(1);
    let failed = core.execute(&author(1), create_project("Keel", "KEEL"));

    assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
    assert_eq!(keys(&core), Vec::<String>::new());
}

#[test]
fn a_failure_after_the_record_was_written_with_no_workspace_to_read_again_is_unknown() {
    let tmp = TempDir::new();
    let one = tmp.path("one");
    let two = tmp.path("two");
    let mut core = create(&one);
    Core::create(&two, "Other", &first_person(), config(1, 200)).unwrap();
    replace_with(&two, &one);

    // The record reaches the log of the folder the core has open, and the folder it is opened
    // again from now holds another workspace, which is refused.
    core.fail_next_command_append(true);
    let failed = core.execute(&author(1), create_project("Keel", "KEEL"));

    let Err(KeelError::OutcomeUnknown(message)) = failed else {
        panic!("not an unknown outcome: {failed:?}");
    };
    assert!(message.contains("an injected failure"), "{message}");
    assert!(matches!(
        core.query(&Query::Workspace),
        Err(KeelError::Storage(_))
    ));
}

#[test]
fn an_unknown_outcome_and_a_recovered_write_say_what_to_do() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut core = create(&dir);
    core.fail_next_command_append(true);
    let recovered = core
        .execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap_err();
    let text = recovered.to_string();
    assert!(text.contains("do not repeat it"), "{text}");
    let wire = serde_json::to_value(&recovered).unwrap();
    assert_eq!(wire["kind"], "recovered");
    assert_eq!(wire["changed"], true);
    assert_eq!(wire["message"], text);
    assert_eq!(wire["created"].as_array().unwrap().len(), 1);
    assert!(wire["command_id"].is_string());
    assert!(wire["version"].is_string());

    let unknown = KeelError::OutcomeUnknown("disk gone".to_owned());
    assert!(unknown.to_string().contains("read the workspace before"));
    let wire = serde_json::to_value(&unknown).unwrap();
    assert_eq!(wire["kind"], "outcome_unknown");
    assert!(wire.get("changed").is_none());
}

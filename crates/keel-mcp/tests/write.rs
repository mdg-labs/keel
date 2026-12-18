//! The write tools of the built `keel-mcp` binary, spoken to over its standard input and output on
//! temporary data folders. The workspace is made with `keel-core` as the app would make it, the
//! binary runs as a process of its own with `KEEL_DATA_DIR` set to that folder, and the test sees
//! what the server wrote by reading the workspace as another process of it (the app).

#![allow(clippy::too_many_lines)]

mod common;

use std::collections::BTreeSet;

use common::*;
use keel_core::{Command, Core, CoreConfig, FieldId, NodeId, PersonKind, Query, QueryResult};
use serde_json::{Value, json};

/// The agent's name as the workspace shows it, with the default `--agent`.
const AGENT: &str = "Claude via MCP";

/// How many tasks the pipelined test creates.
const TASKS: usize = 40;

fn field_id(core: &Core, name: &str) -> FieldId {
    let QueryResult::Fields(fields) = core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not fields");
    };
    fields.iter().find(|field| field.name == name).unwrap().id
}

/// The agent people of the workspace, as the app (this process) sees it after it has taken in
/// what other processes wrote.
fn agents(core: &mut Core) -> Vec<String> {
    core.take_in_local_changes().unwrap();
    let QueryResult::People(people) = core
        .query(&Query::ListPeople {
            include_deleted: true,
        })
        .unwrap()
    else {
        panic!("not people");
    };
    people
        .into_iter()
        .filter(|person| person.kind == PersonKind::Agent)
        .map(|person| person.display_name)
        .collect()
}

/// Asserts that no other process wrote anything since `version`, as the app (this process) sees
/// it: nothing new in any log, and the document at the version it was.
fn assert_untouched(core: &mut Core, version: &keel_core::Version) {
    let taken = core.take_in_local_changes().unwrap();
    assert!(
        !taken.changed && taken.records == 0 && taken.damage.is_empty(),
        "another process wrote: {taken:?}"
    );
    assert_eq!(&core.version().unwrap(), version);
}

/// A workspace like the one of the read tests with the field "Area" enabled for KEEL.
fn writable(data: &TempDir) -> Home {
    let mut home = home(data);
    let area = field_id(&home.core, "Area");
    let keel = home.keel;
    run(
        &mut home.core,
        Command::EnableFieldForProject {
            field: area,
            project: keel,
        },
    );
    home
}

/// Calls the tool a delete's answer names as its undo, with the arguments it names.
fn restore_with_hint(mcp: &mut Mcp, answer: &Value) -> Value {
    let restore = &answer["restore"];
    let tool = restore["tool"].as_str().expect("the answer names a tool");
    mcp.ok(tool, &restore["arguments"])
}

fn id_of(answer: &Value) -> NodeId {
    answer["id"].as_str().unwrap().parse().unwrap()
}

/// The commands the agent's commits in the workspace's activity are of, oldest first, and the
/// authors of the newest `count` entries.
fn activity(mcp: &mut Mcp, count: u64) -> Vec<Value> {
    let page = mcp.ok("get_activity", &json!({"limit": count}));
    assert!(page["total"].as_u64().unwrap() >= count, "{page}");
    let mut entries = page["entries"].as_array().unwrap().clone();
    entries.reverse();
    entries
}

// ---- every tool ---------------------------------------------------------------------------

#[test]
fn every_write_tool_runs_one_command_and_answers_what_it_did() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);
    let before = mcp.ok("get_activity", &json!({"limit": 1}))["total"]
        .as_u64()
        .unwrap();

    // Projects.
    let created = mcp.ok(
        "create_project",
        &json!({"name": "Support", "key_prefix": "sup"}),
    );
    assert_eq!(created["changed"], true);
    assert_eq!(created["action"], "created");
    assert_eq!(created["kind"], "project");
    assert_eq!(created["key"], "SUP");
    assert_eq!(created["project"]["name"], "Support");
    assert_eq!(created["project"]["id"], created["id"]);
    assert_eq!(created["project"]["workflow"]["name"], "Default");
    let renamed = mcp.ok(
        "rename_project",
        &json!({"project": "sup", "name": "Support desk"}),
    );
    assert_eq!(renamed["changed"], true);
    assert_eq!(renamed["action"], "renamed");
    assert_eq!(renamed["project"]["name"], "Support desk");
    assert_eq!(
        mcp.ok("get_project", &json!({"project": "SUP"}))["name"],
        "Support desk"
    );
    let same = mcp.ok(
        "rename_project",
        &json!({"project": "SUP", "name": "Support desk"}),
    );
    assert_eq!(same["changed"], false);
    assert_eq!(same["version"], renamed["version"]);

    // A task with everything a creation takes, and the same task as the read tools show it.
    let created = mcp.ok(
        "create_task",
        &json!({
            "parent": "KEEL", "title": "New task", "priority": "high", "due_date": "2027-02-01",
            "assignees": ["Bea"], "status": "In progress", "fields": {"Area": "Web"}
        }),
    );
    assert_eq!(created["changed"], true);
    assert_eq!(created["action"], "created");
    assert_eq!(created["kind"], "task");
    let key = created["key"].as_str().unwrap().to_owned();
    assert!(key.starts_with("KEEL-"), "{key}");
    let task = &created["task"];
    assert_eq!(task["title"], "New task");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["due_date"], "2027-02-01");
    assert_eq!(task["status"]["name"], "In progress");
    assert_eq!(task["assignees"][0]["name"], "Bea");
    assert_eq!(task["fields"][0]["options"][0]["name"], "Web");
    assert_eq!(task["id"], created["id"]);
    assert_eq!(&mcp.ok("get_task", &json!({"task": &key})), task);
    // The defaults: a task, last among its siblings, in the initial status.
    let plain = mcp.ok("create_task", &json!({"parent": "KEEL", "title": "Plain"}));
    assert_eq!(plain["kind"], "task");
    assert_eq!(plain["task"]["status"]["name"], "To do");
    let epic = mcp.ok(
        "create_task",
        &json!({"parent": "KEEL", "title": "Second epic", "kind": "epic"}),
    );
    assert_eq!(epic["kind"], "epic");
    let epic_key = epic["key"].as_str().unwrap().to_owned();
    let sub = mcp.ok(
        "create_task",
        &json!({"parent": &key, "title": "Sub", "kind": "subtask"}),
    );
    assert_eq!(sub["kind"], "subtask");
    assert_eq!(sub["task"]["parent"]["key"], json!(key));

    // Editing.
    let edited = mcp.ok(
        "update_task",
        &json!({"task": &key, "title": "Renamed task", "clear_due_date": true,
                "start_date": "2027-01-10", "clear_priority": true}),
    );
    assert_eq!(edited["changed"], true);
    assert_eq!(edited["action"], "edited");
    assert_eq!(edited["task"]["title"], "Renamed task");
    assert!(edited["task"]["due_date"].is_null(), "{edited}");
    assert!(edited["task"]["priority"].is_null(), "{edited}");
    assert_eq!(edited["task"]["start_date"], "2027-01-10");
    let again = mcp.ok(
        "update_task",
        &json!({"task": &key, "title": "Renamed task", "clear_due_date": true}),
    );
    assert_eq!(again["changed"], false);
    // Leaving everything out changes nothing, and `null` is leaving out: it clears no date.
    let nothing = mcp.ok(
        "update_task",
        &json!({"task": &key, "title": null, "start_date": null, "due_date": null, "priority": null}),
    );
    assert_eq!(nothing["changed"], false);
    assert_eq!(nothing["task"]["start_date"], "2027-01-10");

    let described = mcp.ok(
        "set_description",
        &json!({"task": &key, "text": "Line one\nLine two"}),
    );
    assert_eq!(described["changed"], true);
    assert_eq!(described["action"], "described");
    assert_eq!(described["task"]["description"], "Line one\nLine two");
    let same = mcp.ok(
        "set_description",
        &json!({"task": &key, "text": "Line one\nLine two"}),
    );
    assert_eq!(same["changed"], false);
    let emptied = mcp.ok("set_description", &json!({"task": &key, "text": ""}));
    assert_eq!(emptied["changed"], true);
    assert_eq!(emptied["task"]["description"], "");

    let status = mcp.ok("set_status", &json!({"task": &key, "status": "done"}));
    assert_eq!(status["action"], "status_set");
    assert_eq!(status["task"]["status"]["name"], "Done");
    assert_eq!(
        mcp.ok("set_status", &json!({"task": &key, "status": "Done"}))["changed"],
        false
    );

    let assigned = mcp.ok(
        "set_assignees",
        &json!({"task": &key, "assignees": ["Ada", "bea"]}),
    );
    assert_eq!(assigned["action"], "assigned");
    let names: BTreeSet<String> = assigned["task"]["assignees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|person| person["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, BTreeSet::from(["Ada".to_owned(), "Bea".to_owned()]));
    let unassigned = mcp.ok("set_assignees", &json!({"task": &key, "assignees": []}));
    assert_eq!(unassigned["task"]["assignees"], json!([]));

    let valued = mcp.ok(
        "set_field_value",
        &json!({"task": &key, "field": "Area", "value": "Api"}),
    );
    assert_eq!(valued["action"], "field_set");
    assert_eq!(valued["task"]["fields"][0]["options"][0]["name"], "Api");
    assert_eq!(
        mcp.ok(
            "set_field_value",
            &json!({"task": &key, "field": "area", "value": "Api"})
        )["changed"],
        false
    );
    let cleared = mcp.ok(
        "set_field_value",
        &json!({"task": &key, "field": "Area", "value": null}),
    );
    assert_eq!(cleared["changed"], true);
    assert_eq!(cleared["task"]["fields"][0]["options"], json!([]));
    assert!(cleared["task"]["fields"][0]["value"].is_null(), "{cleared}");

    // Moving: under the second epic, first, then again where it is.
    let moved = mcp.ok(
        "move_task",
        &json!({"task": &key, "parent": &epic_key, "first": true}),
    );
    assert_eq!(moved["action"], "moved");
    assert_eq!(moved["task"]["parent"]["key"], json!(epic_key));
    let again = mcp.ok(
        "move_task",
        &json!({"task": &key, "parent": &epic_key, "first": true}),
    );
    assert_eq!(again["changed"], false);

    // Deleting is soft, and the answer names the call that undoes it, which works as named.
    let deleted = mcp.ok("delete_task", &json!({"task": &key}));
    assert_eq!(deleted["changed"], true);
    assert_eq!(deleted["action"], "deleted");
    assert_eq!(deleted["task"]["deleted"], true);
    assert_eq!(
        deleted["restore"],
        json!({"tool": "restore_task", "arguments": {"task": key}})
    );
    let gone = mcp.ok("list_tasks", &json!({"project": "KEEL"}));
    assert!(!keys(&gone).contains(&key), "{gone}");
    let restored = restore_with_hint(&mut mcp, &deleted);
    assert_eq!(restored["changed"], true);
    assert_eq!(restored["action"], "restored");
    assert_eq!(restored["task"]["deleted"], false);
    assert!(keys(&mcp.ok("list_tasks", &json!({"project": "KEEL"}))).contains(&key));

    let deleted = mcp.ok("delete_project", &json!({"project": "SUP"}));
    assert_eq!(deleted["project"]["deleted"], true);
    assert_eq!(
        deleted["restore"],
        json!({"tool": "restore_project", "arguments": {"project": "SUP"}})
    );
    assert_eq!(keys(&mcp.ok("list_projects", &json!({}))), ["KEEL", "OPS"]);
    let restored = restore_with_hint(&mut mcp, &deleted);
    assert_eq!(restored["project"]["deleted"], false);
    assert_eq!(
        keys(&mcp.ok("list_projects", &json!({}))),
        ["KEEL", "OPS", "SUP"]
    );

    // One command, one commit each, in the order they were made, and the first is the agent's
    // person.
    let after = mcp.ok("get_activity", &json!({"limit": 1}))["total"]
        .as_u64()
        .unwrap();
    let entries = activity(&mut mcp, after - before);
    let commands: Vec<&str> = entries
        .iter()
        .map(|entry| entry["command"].as_str().unwrap())
        .collect();
    // A command that changes two entities shows as two entries, so the commands are found in
    // order and not counted.
    let mut rest = commands.iter();
    for expected in [
        "create_person",
        "create_project",
        "rename_project",
        "create_item",
        "update_item",
        "set_description",
        "set_status",
        "set_assignees",
        "set_field_value",
        "move_item",
        "delete_item",
        "restore_item",
        "delete_project",
        "restore_project",
    ] {
        assert!(
            rest.any(|command| *command == expected),
            "{expected}: {commands:?}"
        );
    }
    assert_eq!(
        commands.iter().filter(|c| **c == "create_person").count(),
        1
    );
    assert_eq!(commands[0], "create_person");
    for entry in &entries {
        assert_eq!(entry["author"]["name"], AGENT, "{entry}");
        assert_eq!(entry["author"]["kind"], "agent", "{entry}");
        assert_eq!(entry["client"], "mcp", "{entry}");
    }
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- who writes -----------------------------------------------------------------------------

#[test]
fn the_agents_person_is_written_with_the_first_change_only_and_every_change_is_its() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let version = home.core.version().unwrap();
    assert_eq!(agents(&mut home.core), Vec::<String>::new());
    let mut mcp = Mcp::start(&data);
    let before = mcp.ok("get_activity", &json!({"limit": 1}))["total"]
        .as_u64()
        .unwrap();

    // Reading, a refused call and a call that changes nothing write no person and no commit.
    mcp.ok("list_projects", &json!({}));
    mcp.refused(
        "set_status",
        &json!({"task": "KEEL-3", "status": "Nowhere"}),
    );
    mcp.refused(
        "create_task",
        &json!({"parent": "KEEL", "title": "x", "colour": "red"}),
    );
    let same = mcp.ok(
        "rename_project",
        &json!({"project": "KEEL", "name": "Keel"}),
    );
    assert_eq!(same["changed"], false);
    assert_untouched(&mut home.core, &version);
    assert_eq!(agents(&mut home.core), Vec::<String>::new());
    let people = mcp.ok("list_people", &json!({}));
    assert!(
        row_named(&people, "display_name", AGENT).is_none(),
        "{people}"
    );

    // The first change writes it, once.
    mcp.ok("create_task", &json!({"parent": "KEEL", "title": "First"}));
    assert_eq!(agents(&mut home.core), [AGENT]);
    mcp.ok("set_status", &json!({"task": "KEEL-3", "status": "Done"}));
    mcp.ok(
        "set_description",
        &json!({"task": "KEEL-3", "text": "Written"}),
    );
    mcp.ok("delete_task", &json!({"task": "KEEL-3"}));
    assert_eq!(agents(&mut home.core), [AGENT]);
    let people = mcp.ok("list_people", &json!({}));
    let agent = row_named(&people, "display_name", AGENT).unwrap();
    assert_eq!(agent["kind"], "agent", "{agent}");
    assert_eq!(agent["tombstone"], Value::Null, "{agent}");

    // Every new entry of history is the agent's, and none is the human's.
    let after = mcp.ok("get_activity", &json!({"limit": 1}))["total"]
        .as_u64()
        .unwrap();
    let entries = activity(&mut mcp, after - before);
    assert!(entries.len() >= 5, "{entries:?}");
    for entry in &entries {
        assert_eq!(entry["author"]["name"], AGENT, "{entry}");
        assert_eq!(entry["author"]["kind"], "agent", "{entry}");
        assert_eq!(entry["client"], "mcp", "{entry}");
    }
    assert_eq!(entries[0]["command"], "create_person");

    // A later session of the same agent finds the person and writes no second one.
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    let mut mcp = Mcp::start(&data);
    mcp.ok(
        "create_task",
        &json!({"parent": "KEEL", "title": "Second session"}),
    );
    assert_eq!(agents(&mut home.core), [AGENT]);
    let everything = mcp.ok("get_activity", &json!({"limit": 1000}));
    let creations = everything["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["command"] == "create_person" && entry["author"]["name"] == AGENT)
        .count();
    assert_eq!(creations, 1, "{everything}");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());

    // Another agent name is another person.
    let mut other = Mcp::spawn(&data, &["--agent", "Codex"], &[]);
    other.initialize();
    other.ok(
        "create_task",
        &json!({"parent": "KEEL", "title": "By another"}),
    );
    assert_eq!(
        agents(&mut home.core).into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([AGENT.to_owned(), "Codex via MCP".to_owned()])
    );
    assert_eq!(other.close(), 0, "{}", other.stderr());
}

// ---- refusals -------------------------------------------------------------------------------

#[test]
fn a_refused_call_is_a_tool_error_and_leaves_the_document_as_it_was() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let version = home.core.version().unwrap();
    let mut mcp = Mcp::start(&data);

    for (tool, arguments, kind) in [
        // The core's refusals: a status that is not there, a move against the hierarchy, a name
        // that is nothing, a blank text, a value the field's type does not take.
        (
            "set_status",
            json!({"task": "KEEL-3", "status": "Nowhere"}),
            "validation",
        ),
        (
            "move_task",
            json!({"task": "KEEL-1", "parent": "KEEL-2"}),
            "validation",
        ),
        (
            "move_task",
            json!({"task": "KEEL-2", "parent": "KEEL-4"}),
            "validation",
        ),
        (
            "move_task",
            json!({"task": "KEEL-3", "parent": "OPS"}),
            "validation",
        ),
        (
            "move_task",
            json!({"task": "KEEL-3", "parent": "KEEL-3"}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL-4", "title": "x"}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "kind": "subtask"}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "NOPE", "title": "x"}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "  "}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "status": "Nowhere"}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "assignees": ["Nobody"]}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "fields": {"Nope": 1}}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "fields": {"Area": "Nope"}}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "fields": {"Area": null}}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "fields": {"Area": "Web", "area": "Api"}}),
            "validation",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "after": "KEEL-999"}),
            "validation",
        ),
        (
            "update_task",
            json!({"task": "KEEL-5", "title": "Deleted"}),
            "validation",
        ),
        ("delete_task", json!({"task": "KEEL-5"}), "validation"),
        ("restore_task", json!({"task": "KEEL-3"}), "validation"),
        ("delete_project", json!({"project": "NOPE"}), "validation"),
        ("restore_project", json!({"project": "KEEL"}), "validation"),
        (
            "rename_project",
            json!({"project": "KEEL", "name": ""}),
            "validation",
        ),
        (
            "create_project",
            json!({"name": "Dup", "key_prefix": "keel"}),
            "validation",
        ),
        (
            "create_project",
            json!({"name": "X", "key_prefix": "X", "workflow": "Nope"}),
            "validation",
        ),
        (
            "set_field_value",
            json!({"task": "KEEL-3", "field": "Area", "value": "Nope"}),
            "validation",
        ),
        (
            "set_field_value",
            json!({"task": "KEEL-3", "field": "Nope", "value": 1}),
            "validation",
        ),
        (
            "set_assignees",
            json!({"task": "KEEL-3", "assignees": ["Nobody"]}),
            "validation",
        ),
        // Arguments that cannot be read or contradict each other.
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "first": true, "after": "KEEL-1"}),
            "usage",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "due_date": "soon"}),
            "usage",
        ),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "kind": "story"}),
            "usage",
        ),
        ("create_task", json!({"parent": "KEEL"}), "usage"),
        (
            "move_task",
            json!({"task": "KEEL-3", "parent": "KEEL-1", "first": true, "after": "KEEL-2"}),
            "usage",
        ),
        (
            "update_task",
            json!({"task": "KEEL-3", "due_date": "2027-01-01", "clear_due_date": true}),
            "usage",
        ),
        (
            "update_task",
            json!({"task": "KEEL-3", "priority": "high", "clear_priority": true}),
            "usage",
        ),
        (
            "set_field_value",
            json!({"task": "KEEL-3", "field": "Area"}),
            "usage",
        ),
        ("set_description", json!({"task": "KEEL-3"}), "usage"),
        ("set_assignees", json!({"task": "KEEL-3"}), "usage"),
        ("create_project", json!({"name": "X"}), "usage"),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], kind, "{tool} {arguments}: {refusal}");
    }
    // An argument the tool does not know is refused by every tool.
    for tool in WRITE_TOOLS {
        let refusal = mcp.refused(tool, &json!({"colour": "red"}));
        assert_eq!(refusal["kind"], "usage", "{tool}: {refusal}");
    }
    for (tool, arguments) in [
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "colour": "red"}),
        ),
        (
            "update_task",
            json!({"task": "KEEL-3", "title": "x", "colour": "red"}),
        ),
        (
            "set_status",
            json!({"task": "KEEL-3", "status": "Done", "colour": "red"}),
        ),
        ("delete_task", json!({"task": "KEEL-3", "hard": true})),
        ("delete_project", json!({"project": "OPS", "hard": true})),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], "usage", "{tool}: {refusal}");
        assert!(
            refusal["message"]
                .as_str()
                .unwrap()
                .contains("unknown field"),
            "{refusal}"
        );
    }

    // Nothing was written: no commit, no log record, no person; and the server goes on.
    assert_untouched(&mut home.core, &version);
    assert_eq!(agents(&mut home.core), Vec::<String>::new());
    assert_eq!(mcp.ok("list_projects", &json!({}))["total"], 2);
    assert_eq!(
        keys(&mcp.ok("list_tasks", &json!({"project": "OPS"}))),
        ["OPS-1"]
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_status_another_process_deleted_a_moment_ago_is_refused_and_not_written() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let in_progress = status(&home.core, "In progress");
    let todo = status(&home.core, "To do");
    let mut mcp = Mcp::start(&data);
    // The server has looked, and holds the status as live.
    assert_eq!(
        mcp.ok("get_task", &json!({"task": "KEEL-2"}))["status"]["name"],
        "In progress"
    );

    // The app deletes the status; the server is not told.
    run(
        &mut home.core,
        Command::DeleteStatus {
            status: in_progress,
            move_items_to: todo,
        },
    );
    let version = home.core.version().unwrap();

    for status in ["In progress", "in progress", &in_progress.to_string()] {
        let refusal = mcp.refused("set_status", &json!({"task": "KEEL-3", "status": status}));
        assert_eq!(refusal["kind"], "validation", "{status}: {refusal}");
    }
    let refusal = mcp.refused(
        "create_task",
        &json!({"parent": "KEEL", "title": "In a deleted status", "status": "In progress"}),
    );
    assert_eq!(refusal["kind"], "validation", "{refusal}");
    // Nothing was written, and the task is where it was.
    assert_untouched(&mut home.core, &version);
    assert_eq!(agents(&mut home.core), Vec::<String>::new());
    assert_eq!(
        mcp.ok("get_task", &json!({"task": "KEEL-3"}))["status"]["name"],
        "To do"
    );
    // The statuses that are there still work.
    let done = mcp.ok("set_status", &json!({"task": "KEEL-3", "status": "Done"}));
    assert_eq!(done["task"]["status"]["name"], "Done");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- order ----------------------------------------------------------------------------------

#[test]
fn calls_sent_without_waiting_run_in_the_order_they_were_sent() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);

    // Every call depends on the one before it: the project has to exist for the rename, the task
    // for the read that follows it, and the keys come in the order of the creations.
    let mut calls = vec![
        (
            "create_project",
            json!({"name": "Order", "key_prefix": "ORD"}),
        ),
        (
            "rename_project",
            json!({"project": "ORD", "name": "Order one"}),
        ),
        (
            "rename_project",
            json!({"project": "ORD", "name": "Order two"}),
        ),
    ];
    for at in 0..TASKS {
        calls.push((
            "create_task",
            json!({"parent": "ORD", "title": format!("Task {at}")}),
        ));
        calls.push(("get_task", json!({"task": format!("ORD-{}", at + 1)})));
        calls.push((
            "set_description",
            json!({"task": format!("ORD-{}", at + 1), "text": format!("Text {at}")}),
        ));
    }
    calls.push(("get_project", json!({"project": "ORD"})));
    calls.push(("list_tasks", json!({"project": "ORD", "limit": 1000})));
    let answers = mcp.pipelined(&calls);

    for (answer, (tool, arguments)) in answers.iter().zip(&calls) {
        assert!(
            answer.get("error").is_none(),
            "{tool} {arguments}: {answer}"
        );
        assert_eq!(
            answer["result"]["isError"], false,
            "{tool} {arguments}: {answer}"
        );
    }
    let structured = |at: usize| &answers[at]["result"]["structuredContent"];
    assert_eq!(structured(0)["key"], "ORD");
    for at in 0..TASKS {
        let create = structured(3 + at * 3);
        assert_eq!(create["key"], json!(format!("ORD-{}", at + 1)), "{create}");
        assert_eq!(create["task"]["title"], json!(format!("Task {at}")));
        assert_eq!(structured(4 + at * 3)["title"], json!(format!("Task {at}")));
        assert_eq!(
            structured(5 + at * 3)["task"]["description"],
            json!(format!("Text {at}"))
        );
    }
    let last = answers.len() - 1;
    assert_eq!(structured(last - 1)["name"], "Order two");
    assert_eq!(structured(last)["total"], TASKS);

    // What the workspace holds is the effect of the calls in that order.
    let history = mcp.ok("get_history", &json!({"entity": "ORD", "limit": 1000}));
    let renames: Vec<&Value> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["command"] == "rename_project")
        .collect();
    assert_eq!(renames.len(), 2);
    assert_eq!(renames[0]["changes"][0]["new"], "Order two");
    assert_eq!(renames[1]["changes"][0]["new"], "Order one");
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_request_the_protocol_layer_refuses_does_not_hold_up_the_calls_after_it() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);
    let call = |id: u64, tool: &str, arguments: Value, meta: Value| {
        json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments, "_meta": meta}
        })
    };
    // The middle request names a protocol version the server does not speak, so `rmcp` answers
    // it without running a call, and the third has to run after the first and not wait for it.
    let unsupported = json!({"io.modelcontextprotocol/protocolVersion": "1999-01-01"});
    mcp.send(&call(
        901,
        "create_project",
        json!({"name": "Pipe", "key_prefix": "PIPE"}),
        json!({}),
    ));
    mcp.send(&call(902, "list_projects", json!({}), unsupported));
    mcp.send(&call(
        903,
        "create_task",
        json!({"parent": "PIPE", "title": "After the refusal"}),
        json!({}),
    ));
    mcp.send(&call(904, "get_task", json!({"task": "PIPE-1"}), json!({})));
    let mut answers = std::collections::BTreeMap::new();
    while answers.len() < 4 {
        let message = mcp.receive();
        answers.insert(message["id"].as_u64().unwrap(), message);
    }
    assert!(answers[&902].get("error").is_some(), "{}", answers[&902]);
    for id in [901, 903, 904] {
        assert_eq!(answers[&id]["result"]["isError"], false, "{}", answers[&id]);
    }
    assert_eq!(
        answers[&904]["result"]["structuredContent"]["title"],
        "After the refusal"
    );
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

/// A `tools/call` message, with `_meta` when it is not empty.
fn call_message(id: u64, tool: &str, arguments: &Value, meta: &Value) -> Value {
    json!({
        "jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments, "_meta": meta}
    })
}

fn cancel_message(id: u64) -> Value {
    json!({
        "jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": id, "reason": "test"}
    })
}

/// Reads messages until the answer to `id`. Any other message has to be the answer to one of the
/// calls in `cancelled`, which a client that cancelled them may or may not get, and which may come
/// after the answer to a later call: the answers are written by tasks of their own.
fn answer_to(mcp: &mut Mcp, id: u64, cancelled: &[u64]) -> Value {
    loop {
        let message = mcp.receive();
        let seen = message["id"].as_u64().expect("an answer has an ID");
        if seen == id {
            return message;
        }
        assert!(
            cancelled.contains(&seen),
            "an answer nobody asked for: {message}"
        );
    }
}

#[test]
fn a_cancelled_request_the_protocol_layer_refuses_does_not_hold_up_the_calls_after_it() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);
    // `rmcp` refuses a request that names a protocol version the server does not speak before a
    // handler sees it, and drops that refusal when the cancellation was read first. Whichever of
    // the two it is, the call after it has to run.
    let mut cancelled = Vec::new();
    let unsupported = json!({"io.modelcontextprotocol/protocolVersion": "1999-01-01"});
    for trial in 0..60_u64 {
        let refused = 1000 + trial * 2;
        cancelled.push(refused);
        let after = refused + 1;
        mcp.send(&call_message(
            refused,
            "list_projects",
            &json!({}),
            &unsupported,
        ));
        mcp.send(&cancel_message(refused));
        mcp.send(&call_message(
            after,
            "list_projects",
            &json!({}),
            &json!({}),
        ));
        let answer = answer_to(&mut mcp, after, &cancelled);
        assert_eq!(
            answer["result"]["isError"], false,
            "trial {trial}: {answer}"
        );
    }
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_cancel_before_while_or_after_a_call_waits_for_its_turn_never_stops_the_calls_after_it() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);
    let none = json!({});
    let mut name = "Keel".to_owned();
    let mut cancelled = Vec::new();
    for trial in 0..60_u64 {
        let rename = 2000 + trial * 3;
        cancelled.push(rename);
        let read = rename + 1;
        let next = rename + 2;
        let renamed = format!("Keel {trial}");
        mcp.send(&call_message(
            rename,
            "rename_project",
            &json!({"project": "KEEL", "name": &renamed}),
            &none,
        ));
        // The cancellation is read before the handler has taken its place, while the call waits
        // for it or runs, or after it ended, depending on how long the client waits.
        std::thread::sleep(std::time::Duration::from_micros(trial % 6 * 400));
        mcp.send(&cancel_message(rename));
        mcp.send(&call_message(
            read,
            "get_project",
            &json!({"project": "KEEL"}),
            &none,
        ));
        let answer = answer_to(&mut mcp, read, &cancelled);
        assert_eq!(
            answer["result"]["isError"], false,
            "trial {trial}: {answer}"
        );
        // The rename ran whole or not at all.
        let seen = answer["result"]["structuredContent"]["name"]
            .as_str()
            .unwrap();
        assert!(seen == name || seen == renamed, "trial {trial}: {seen}");
        // A cancel for a call that was answered, and one for an ID nobody used, change nothing.
        mcp.send(&cancel_message(read));
        mcp.send(&cancel_message(987_654));
        mcp.send(&call_message(next, "list_projects", &none, &none));
        let answer = answer_to(&mut mcp, next, &cancelled);
        assert_eq!(
            answer["result"]["isError"], false,
            "trial {trial}: {answer}"
        );
        let seen = mcp.ok("get_project", &json!({"project": "KEEL"}))["name"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(seen == name || seen == renamed, "trial {trial}: {seen}");
        name = seen;
    }
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn an_unknown_argument_is_refused_whatever_its_value_and_nothing_is_written() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let version = home.core.version().unwrap();
    let mut mcp = Mcp::start(&data);
    for (tool, arguments) in [
        ("delete_task", json!({"task": "KEEL-3", "hard": null})),
        ("update_task", json!({"task": "KEEL-3", "titel": null})),
        (
            "create_task",
            json!({"parent": "KEEL", "title": "x", "priorty": null}),
        ),
        (
            "set_description",
            json!({"task": "KEEL-3", "text": "x", "force": null}),
        ),
        ("list_projects", json!({"inclde_deleted": null})),
        ("get_task", json!({"task": "KEEL-3", "hard": null})),
        ("list_tasks", json!({"project": null, "sorted": null})),
    ] {
        let refused = mcp.refused(tool, &arguments);
        assert_eq!(refused["kind"], "usage", "{tool} {arguments}: {refused}");
        assert!(
            refused["message"]
                .as_str()
                .unwrap()
                .contains("unknown field"),
            "{tool} {arguments}: {refused}"
        );
    }
    assert_untouched(&mut home.core, &version);
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn null_for_an_optional_argument_is_leaving_it_out_in_every_tool() {
    let data = TempDir::new();
    let home = writable(&data);
    let mut mcp = Mcp::start(&data);

    // Every optional argument of update_task, the clear_ flags included, clears nothing.
    let nothing = mcp.ok(
        "update_task",
        &json!({"task": "KEEL-3", "title": null, "start_date": null, "clear_start_date": null,
                "due_date": null, "clear_due_date": null, "priority": null,
                "clear_priority": null}),
    );
    assert_eq!(nothing["changed"], false, "{nothing}");
    assert_eq!(nothing["task"]["due_date"], "2026-12-01", "{nothing}");
    assert_eq!(nothing["task"]["priority"], "low", "{nothing}");

    // create_task and move_task: first, after, assignees, status, kind, fields.
    let created = mcp.ok(
        "create_task",
        &json!({"parent": "KEEL", "title": "Null", "kind": null, "status": null,
                "assignees": null, "priority": null, "start_date": null, "due_date": null,
                "fields": null, "first": null, "after": null}),
    );
    assert_eq!(created["changed"], true, "{created}");
    let moved = mcp.ok(
        "move_task",
        &json!({"task": created["key"], "parent": "KEEL", "first": null, "after": null}),
    );
    assert_eq!(moved["changed"], false, "{moved}");
    mcp.ok(
        "create_project",
        &json!({"name": "Null project", "key_prefix": "NUL", "workflow": null}),
    );

    // The read tools agree.
    let projects = mcp.ok(
        "list_projects",
        &json!({"include_deleted": null, "limit": null, "offset": null}),
    );
    assert_eq!(projects["total"], 3, "{projects}");
    let tasks = mcp.ok(
        "list_tasks",
        &json!({"project": null, "status": null, "unassigned": null, "sort": null,
                "include_deleted": null, "limit": null}),
    );
    assert_eq!(tasks["total"], 6, "{tasks}");

    // `null` stays a value where it means one: it clears a custom field, and the argument is
    // still required.
    let set = mcp.ok(
        "set_field_value",
        &json!({"task": "KEEL-3", "field": "Area", "value": "Web"}),
    );
    assert_eq!(set["changed"], true, "{set}");
    let cleared = mcp.ok(
        "set_field_value",
        &json!({"task": "KEEL-3", "field": "Area", "value": null}),
    );
    assert_eq!(cleared["changed"], true, "{cleared}");
    let missing = mcp.refused(
        "set_field_value",
        &json!({"task": "KEEL-3", "field": "Area"}),
    );
    assert_eq!(missing["kind"], "usage", "{missing}");
    // A required argument that is null is missing.
    let refused = mcp.refused("rename_project", &json!({"project": "KEEL", "name": null}));
    assert_eq!(refused["kind"], "usage", "{refused}");
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- durability -----------------------------------------------------------------------------

#[test]
fn a_killed_server_leaves_every_acknowledged_change_in_the_workspace() {
    let data = TempDir::new();
    let home = writable(&data);
    drop(home);
    let mut mcp = Mcp::start(&data);

    let project = mcp.ok(
        "create_project",
        &json!({"name": "Durable", "key_prefix": "DUR"}),
    );
    let mut keys_made = Vec::new();
    for at in 0..5 {
        let task = mcp.ok(
            "create_task",
            &json!({"parent": "DUR", "title": format!("Acknowledged {at}")}),
        );
        keys_made.push(task["key"].as_str().unwrap().to_owned());
    }
    mcp.ok(
        "set_description",
        &json!({"task": &keys_made[0], "text": "Acknowledged text"}),
    );
    mcp.ok(
        "set_status",
        &json!({"task": &keys_made[1], "status": "Done"}),
    );
    let deleted = mcp.ok("delete_task", &json!({"task": &keys_made[2]}));
    assert_eq!(deleted["changed"], true);

    // The process ends with no chance to flush or close anything.
    mcp.child.kill().unwrap();
    mcp.child.wait().unwrap();

    let mut core = Core::open(&folder(&data, "Home"), CoreConfig::new(human())).unwrap();
    let QueryResult::Projects(projects) = core
        .query(&Query::ListProjects {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not projects");
    };
    let durable = projects
        .iter()
        .find(|node| node.key.to_string() == "DUR")
        .unwrap();
    assert_eq!(durable.id, id_of(&project));
    for (at, key) in keys_made.iter().enumerate() {
        let item = keel_core::resolve_item(&core, key, true).unwrap();
        assert_eq!(item.node.title, format!("Acknowledged {at}"));
    }
    assert_eq!(
        keel_core::resolve_item(&core, &keys_made[0], false)
            .unwrap()
            .description,
        "Acknowledged text"
    );
    let done = keel_core::resolve_item(&core, &keys_made[1], false).unwrap();
    assert_eq!(done.node.key.to_string(), keys_made[1]);
    let done_status = keel_core::resolve_status(&core, done.project, "Done", false).unwrap();
    assert_eq!(done.node.status, Some(done_status.id));
    let untouched = keel_core::resolve_item(&core, &keys_made[0], false).unwrap();
    assert_ne!(untouched.node.status, Some(done_status.id));
    assert!(keel_core::resolve_item(&core, &keys_made[2], false).is_err());
    assert!(keel_core::resolve_item(&core, &keys_made[2], true).is_ok());
    assert_eq!(agents(&mut core), [AGENT]);
}

// ---- a workspace a newer Keel wrote -----------------------------------------------------------

#[test]
fn on_a_workspace_a_newer_keel_wrote_every_write_tool_is_read_only_and_the_read_tools_work() {
    let data = TempDir::new();
    drop(writable(&data));
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let mut mcp = Mcp::spawn(&data, &[], &[]);
    mcp.initialize();

    for (tool, arguments) in [
        (
            "create_project",
            json!({"name": "New", "key_prefix": "NEW"}),
        ),
        (
            "rename_project",
            json!({"project": "KEEL", "name": "Renamed"}),
        ),
        ("delete_project", json!({"project": "OPS"})),
        ("restore_project", json!({"project": "OPS"})),
        ("create_task", json!({"parent": "KEEL", "title": "New"})),
        ("update_task", json!({"task": "KEEL-3", "title": "Changed"})),
        ("set_description", json!({"task": "KEEL-3", "text": "Text"})),
        ("set_status", json!({"task": "KEEL-3", "status": "Done"})),
        (
            "set_assignees",
            json!({"task": "KEEL-3", "assignees": ["Ada"]}),
        ),
        (
            "set_field_value",
            json!({"task": "KEEL-3", "field": "Area", "value": "Web"}),
        ),
        ("move_task", json!({"task": "KEEL-3", "parent": "KEEL-1"})),
        (
            "add_dependency",
            json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
        ),
        (
            "remove_dependency",
            json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
        ),
        ("delete_task", json!({"task": "KEEL-3"})),
        ("restore_task", json!({"task": "KEEL-5"})),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], "read_only", "{tool}: {refusal}");
    }
    assert_eq!(WRITE_TOOLS.len(), 15);
    // The read tools work, and say that the workspace is read-only.
    let projects = mcp.call("list_projects", &json!({}));
    assert_eq!(projects["isError"], false, "{projects}");
    assert_eq!(projects["structuredContent"]["total"], 2);
    assert!(notes(&projects)[0].contains("newer Keel"), "{projects}");
    assert_eq!(
        mcp.ok("get_task", &json!({"task": "KEEL-3"}))["title"],
        "Fix bug"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- what the arguments mean ------------------------------------------------------------------

#[test]
fn a_description_replaces_the_whole_text_whatever_it_was_made_from() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let docs = id_of(&json!({"id": home_task_id(&home.core, "KEEL-2")}));
    let mut mcp = Mcp::start(&data);

    let read = mcp.ok("get_task", &json!({"task": "KEEL-2"}));
    assert_eq!(read["description"], "First line\nsecond line");
    // Someone else adds a line after that read.
    run(
        &mut home.core,
        Command::SetDescription {
            id: docs,
            text: "First line\nsecond line\nthird line by Ada".to_owned(),
        },
    );
    // A text made from the old read replaces the new one: the line of the other writer is gone.
    let written = mcp.ok(
        "set_description",
        &json!({"task": "KEEL-2", "text": "First line\nsecond line, edited"}),
    );
    assert_eq!(
        written["task"]["description"],
        "First line\nsecond line, edited"
    );
    assert_eq!(
        mcp.ok("get_task", &json!({"task": "KEEL-2"}))["description"],
        "First line\nsecond line, edited"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

fn home_task_id(core: &Core, key: &str) -> String {
    keel_core::resolve_item(core, key, false)
        .unwrap()
        .node
        .id
        .to_string()
}

#[test]
fn a_task_keeps_a_deleted_assignee_only_when_it_names_them() {
    let data = TempDir::new();
    let mut home = writable(&data);
    // KEEL-4 is assigned to Bea, who is then deleted.
    let bea = keel_core::resolve_person(&home.core, "Bea", false)
        .unwrap()
        .id;
    run(&mut home.core, Command::DeletePerson { id: bea });
    let mut mcp = Mcp::start(&data);

    let kept = mcp.ok(
        "set_assignees",
        &json!({"task": "KEEL-4", "assignees": [bea.to_string(), "Ada"]}),
    );
    assert_eq!(
        kept["task"]["assignees"].as_array().unwrap().len(),
        2,
        "{kept}"
    );
    // A deleted person a task does not have cannot be given.
    let refused = mcp.refused(
        "set_assignees",
        &json!({"task": "KEEL-3", "assignees": [bea.to_string()]}),
    );
    assert_eq!(refused["kind"], "validation", "{refused}");
    let dropped = mcp.ok(
        "set_assignees",
        &json!({"task": "KEEL-4", "assignees": ["Ada"]}),
    );
    assert_eq!(
        dropped["task"]["assignees"].as_array().unwrap().len(),
        1,
        "{dropped}"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- compaction -------------------------------------------------------------------------------

/// The snapshots of the workspace, by file name.
fn snapshots(data: &TempDir) -> BTreeSet<String> {
    std::fs::read_dir(folder(data, "Home").join("doc"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("snapshot-"))
        .collect()
}

/// The number of the newest snapshot.
fn newest(snapshots: &BTreeSet<String>) -> u64 {
    snapshots
        .iter()
        .map(|name| {
            name.trim_start_matches("snapshot-")
                .trim_end_matches(".bin")
                .parse::<u64>()
                .unwrap()
        })
        .max()
        .unwrap()
}

fn renames(from: usize, to: usize) -> Vec<(&'static str, Value)> {
    (from..to)
        .map(|at| {
            (
                "rename_project",
                json!({"project": "KEEL", "name": format!("Keel {at}")}),
            )
        })
        .collect()
}

#[test]
fn the_server_compacts_its_own_log_once_no_other_process_holds_the_workspace() {
    let data = TempDir::new();
    let home = writable(&data);
    let before = snapshots(&data);
    let mut mcp = Mcp::start(&data);

    // With the app open the compaction cannot take the lock: the attempt is refused after its
    // wait and no call fails for it.
    let calls = renames(0, 1100);
    for answer in mcp.pipelined(&calls) {
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
    assert_eq!(snapshots(&data), before);

    // Once the app has gone, the next attempt (a quarter of the threshold later) succeeds.
    drop(home);
    let calls = renames(1100, 1400);
    for answer in mcp.pipelined(&calls) {
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
    // A compaction writes the next snapshot and removes the one it holds.
    let after = snapshots(&data);
    assert!(
        newest(&after) > newest(&before),
        "before {before:?}, after {after:?}"
    );
    assert_eq!(
        mcp.ok("get_project", &json!({"project": "KEEL"}))["name"],
        "Keel 1399"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- dependencies -----------------------------------------------------------------------------

/// The `depends_on` or `blocks` of a task view as `(key, state)` pairs.
fn related(task: &Value, direction: &str) -> Vec<(String, String)> {
    task[direction]
        .as_array()
        .unwrap_or_else(|| panic!("no {direction} in {task}"))
        .iter()
        .map(|other| {
            (
                other["key"].as_str().unwrap().to_owned(),
                other["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pair(key: &str, state: &str) -> Vec<(String, String)> {
    vec![(key.to_owned(), state.to_owned())]
}

#[test]
fn add_dependency_makes_the_task_wait_for_depends_on_and_get_task_lists_both_directions() {
    let data = TempDir::new();
    let _home = writable(&data);
    let mut mcp = Mcp::start(&data);
    // KEEL-3 is due on 2026-12-01; KEEL-2 will start the day after, and so waits for it.
    mcp.ok(
        "update_task",
        &json!({"task": "KEEL-2", "start_date": "2026-12-02"}),
    );

    let added = mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-2", "depends_on": "KEEL-3"}),
    );
    assert_eq!(added["changed"], true, "{added}");
    assert_eq!(added["action"], "dependency_added");
    assert_eq!(added["kind"], "task");
    assert_eq!(added["key"], "KEEL-2");
    assert_eq!(added["predecessor"]["key"], "KEEL-3");
    assert!(added.get("restore").is_none(), "{added}");
    // The answer's task is the one that waits, with its dependencies.
    assert_eq!(added["task"]["key"], "KEEL-2");
    assert_eq!(
        related(&added["task"], "depends_on"),
        pair("KEEL-3", "kept")
    );

    // The task that waits has the predecessor under `depends_on`, and the predecessor has the
    // task under `blocks`; never the other way round.
    let waiting = mcp.ok("get_task", &json!({"task": "KEEL-2"}));
    assert_eq!(related(&waiting, "depends_on"), pair("KEEL-3", "kept"));
    assert_eq!(related(&waiting, "blocks"), []);
    assert_eq!(waiting["depends_on"][0]["title"], "Fix bug");
    assert_eq!(waiting["depends_on"][0]["deleted"], false);
    assert!(waiting["depends_on"][0]["id"].is_string(), "{waiting}");
    assert_eq!(waiting["title"], "Write docs");
    let predecessor = mcp.ok("get_task", &json!({"task": "KEEL-3"}));
    assert_eq!(related(&predecessor, "blocks"), pair("KEEL-2", "kept"));
    assert_eq!(related(&predecessor, "depends_on"), []);
    assert_eq!(predecessor["blocks"][0]["title"], "Write docs");
    // An ID names a task as a key does.
    let by_id = mcp.ok("get_task", &json!({"task": predecessor["id"]}));
    assert_eq!(by_id["blocks"], predecessor["blocks"]);

    // The state follows the dates: the waiting task starting on the due day is violated, and a
    // task without a start date says nothing.
    mcp.ok(
        "update_task",
        &json!({"task": "KEEL-2", "start_date": "2026-12-01"}),
    );
    assert_eq!(
        related(
            &mcp.ok("get_task", &json!({"task": "KEEL-2"})),
            "depends_on"
        ),
        pair("KEEL-3", "violated")
    );
    mcp.ok(
        "update_task",
        &json!({"task": "KEEL-2", "clear_start_date": true}),
    );
    assert_eq!(
        related(&mcp.ok("get_task", &json!({"task": "KEEL-3"})), "blocks"),
        pair("KEEL-2", "unscheduled")
    );

    // A task with no dependency has both lists, empty.
    let alone = mcp.ok("get_task", &json!({"task": "KEEL-1"}));
    assert_eq!(related(&alone, "depends_on"), []);
    assert_eq!(related(&alone, "blocks"), []);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn remove_dependency_is_a_soft_delete_that_add_dependency_brings_back() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );

    let removed = mcp.ok(
        "remove_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    assert_eq!(removed["changed"], true, "{removed}");
    assert_eq!(removed["action"], "dependency_removed");
    assert_eq!(removed["key"], "KEEL-3");
    assert_eq!(removed["predecessor"]["key"], "KEEL-2");
    assert_eq!(related(&removed["task"], "depends_on"), []);
    assert_eq!(
        removed["restore"],
        json!({
            "tool": "add_dependency",
            "arguments": {"task": "KEEL-3", "depends_on": "KEEL-2"},
        })
    );
    assert_eq!(
        related(&mcp.ok("get_task", &json!({"task": "KEEL-2"})), "blocks"),
        []
    );

    // Removing what is not there changes nothing: no commit, and nothing to undo.
    home.core.take_in_local_changes().unwrap();
    let version = home.core.version().unwrap();
    for (task, depends_on) in [("KEEL-3", "KEEL-2"), ("KEEL-2", "KEEL-3")] {
        let same = mcp.ok(
            "remove_dependency",
            &json!({"task": task, "depends_on": depends_on}),
        );
        assert_eq!(same["changed"], false, "{same}");
        assert!(same.get("restore").is_none(), "{same}");
    }
    assert_untouched(&mut home.core, &version);

    // The answer names how to bring it back, and that call does.
    let back = restore_with_hint(&mut mcp, &removed);
    assert_eq!(back["changed"], true, "{back}");
    assert_eq!(back["action"], "dependency_added");
    assert_eq!(
        related(
            &mcp.ok("get_task", &json!({"task": "KEEL-3"})),
            "depends_on"
        )
        .iter()
        .map(|(key, _)| key.as_str())
        .collect::<Vec<_>>(),
        ["KEEL-2"]
    );
    // It is still one dependency, not two.
    let waiting = mcp.ok("get_task", &json!({"task": "KEEL-3"}));
    assert_eq!(waiting["depends_on"].as_array().unwrap().len(), 1);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn remove_dependency_names_no_restore_while_an_end_is_deleted() {
    let data = TempDir::new();
    let _home = writable(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    mcp.ok("delete_task", &json!({"task": "KEEL-2"}));

    // The dependency is removed, but add_dependency would be refused while its end is deleted.
    let removed = mcp.ok(
        "remove_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    assert_eq!(removed["changed"], true, "{removed}");
    assert_eq!(removed["action"], "dependency_removed");
    assert!(removed.get("restore").is_none(), "{removed}");
    mcp.refused(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_dependency_the_core_refuses_is_a_tool_error_and_writes_nothing() {
    let data = TempDir::new();
    let mut home = writable(&data);
    let mut mcp = Mcp::start(&data);
    // KEEL-3 waits for KEEL-2, and KEEL-1 (the epic) waits for KEEL-3; then the agent's person
    // is there and the version is the one the refusals have to leave.
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-1", "depends_on": "KEEL-3"}),
    );
    assert_eq!(agents(&mut home.core), [AGENT]);
    let version = home.core.version().unwrap();

    for (tool, task, depends_on, kind, says) in [
        // A task that does not exist, at either end.
        (
            "add_dependency",
            "KEEL-99",
            "KEEL-2",
            "validation",
            "KEEL-99",
        ),
        (
            "add_dependency",
            "KEEL-2",
            "KEEL-99",
            "validation",
            "KEEL-99",
        ),
        (
            "remove_dependency",
            "KEEL-99",
            "KEEL-2",
            "validation",
            "KEEL-99",
        ),
        // A project is not a task, at either end.
        ("add_dependency", "KEEL-2", "KEEL", "validation", "KEEL"),
        ("add_dependency", "KEEL", "KEEL-2", "validation", "KEEL"),
        // Tasks of two projects.
        (
            "add_dependency",
            "OPS-1",
            "KEEL-2",
            "validation",
            "different projects",
        ),
        (
            "add_dependency",
            "KEEL-2",
            "OPS-1",
            "validation",
            "different projects",
        ),
        // A task on itself.
        (
            "add_dependency",
            "KEEL-2",
            "KEEL-2",
            "validation",
            "depend on itself",
        ),
        // A pair that has a dependency already.
        (
            "add_dependency",
            "KEEL-3",
            "KEEL-2",
            "validation",
            "already has a dependency",
        ),
        // A cycle, directly and through the epic.
        ("add_dependency", "KEEL-2", "KEEL-3", "validation", "cycle"),
        ("add_dependency", "KEEL-2", "KEEL-1", "validation", "cycle"),
        // A deleted task, at either end.
        (
            "add_dependency",
            "KEEL-5",
            "KEEL-2",
            "validation",
            "deleted",
        ),
        (
            "add_dependency",
            "KEEL-2",
            "KEEL-5",
            "validation",
            "deleted",
        ),
        // Arguments that cannot be read.
        ("add_dependency", "KEEL-3", "", "validation", ""),
    ] {
        let refusal = mcp.refused(tool, &json!({"task": task, "depends_on": depends_on}));
        assert_eq!(
            refusal["kind"], kind,
            "{tool} {task} {depends_on}: {refusal}"
        );
        assert!(
            refusal["message"].as_str().unwrap().contains(says),
            "{tool} {task} {depends_on}: {refusal}"
        );
        assert_untouched(&mut home.core, &version);
    }
    for (tool, arguments) in [
        ("add_dependency", json!({"task": "KEEL-3"})),
        ("add_dependency", json!({"depends_on": "KEEL-2"})),
        ("remove_dependency", json!({"task": "KEEL-3"})),
        (
            "add_dependency",
            json!({"task": "KEEL-3", "depends_on": "KEEL-2", "from": "KEEL-2"}),
        ),
        (
            "remove_dependency",
            json!({"task": "KEEL-3", "depends_on": ["KEEL-2"]}),
        ),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], "usage", "{tool} {arguments}: {refusal}");
        assert_untouched(&mut home.core, &version);
    }

    // The dependencies are as they were, and the server goes on.
    let waiting = mcp.ok("get_task", &json!({"task": "KEEL-3"}));
    assert_eq!(
        related(&waiting, "depends_on"),
        pair("KEEL-2", "unscheduled")
    );
    assert_eq!(related(&waiting, "blocks"), pair("KEEL-1", "unscheduled"));
    assert_eq!(
        related(&mcp.ok("get_task", &json!({"task": "OPS-1"})), "depends_on"),
        []
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_dependency_on_a_deleted_task_can_still_be_removed() {
    let data = TempDir::new();
    let _home = writable(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    mcp.ok("delete_task", &json!({"task": "KEEL-2"}));

    // Hidden while an end is deleted; listed, with the other end marked, when deleted tasks are
    // asked for.
    assert_eq!(
        related(
            &mcp.ok("get_task", &json!({"task": "KEEL-3"})),
            "depends_on"
        ),
        []
    );
    let with_deleted = mcp.ok(
        "get_task",
        &json!({"task": "KEEL-3", "include_deleted": true}),
    );
    assert_eq!(
        related(&with_deleted, "depends_on"),
        pair("KEEL-2", "unscheduled")
    );
    assert_eq!(with_deleted["depends_on"][0]["deleted"], true);

    let removed = mcp.ok(
        "remove_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    assert_eq!(removed["changed"], true, "{removed}");
    mcp.ok("restore_task", &json!({"task": "KEEL-2"}));
    let waiting = mcp.ok("get_task", &json!({"task": "KEEL-3"}));
    assert_eq!(related(&waiting, "depends_on"), []);
    let with_deleted = mcp.ok(
        "get_task",
        &json!({"task": "KEEL-3", "include_deleted": true}),
    );
    assert_eq!(related(&with_deleted, "depends_on"), []);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_dependency_added_by_the_agent_is_its_own_in_the_history_of_the_dependency() {
    use keel_core::{Client, HistoryEntity, Page, PersonKind};

    let data = TempDir::new();
    let mut home = writable(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok(
        "add_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );
    mcp.ok(
        "remove_dependency",
        &json!({"task": "KEEL-3", "depends_on": "KEEL-2"}),
    );

    // Read as the app (this process) after it took in what the server wrote.
    home.core.take_in_local_changes().unwrap();
    let QueryResult::Dependencies(list) = home
        .core
        .query(&Query::ListDependencies {
            project: home.keel,
            include_deleted: true,
        })
        .unwrap()
    else {
        panic!("not dependencies");
    };
    assert_eq!(list.dependencies.len(), 1);
    let dependency = list.dependencies[0].dependency.id;
    let QueryResult::History(page) = home
        .core
        .query(&Query::History {
            entity: HistoryEntity::Dependency(dependency),
            page: Page {
                limit: 100,
                offset: 0,
            },
        })
        .unwrap()
    else {
        panic!("not history");
    };
    let commands: Vec<&str> = page
        .entries
        .iter()
        .map(|entry| entry.command.as_str())
        .collect();
    assert_eq!(commands, ["remove_dependency", "add_dependency"]);

    let QueryResult::People(people) = home
        .core
        .query(&Query::ListPeople {
            include_deleted: true,
        })
        .unwrap()
    else {
        panic!("not people");
    };
    let agent = people
        .iter()
        .find(|person| person.display_name == AGENT)
        .unwrap();
    assert_eq!(agent.kind, PersonKind::Agent);
    for entry in &page.entries {
        assert_eq!(entry.author, agent.id, "{entry:?}");
        assert_ne!(entry.author, common::human().person, "{entry:?}");
        assert_eq!(entry.client, Client::Mcp, "{entry:?}");
    }
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

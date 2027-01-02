//! The built `keel-mcp` binary, spoken to over its standard input and output on temporary data
//! folders. Each test makes the workspace it reads with `keel-core` (as the app would), starts
//! the binary as a process of its own with `KEEL_DATA_DIR` set to that folder, and speaks the
//! protocol as a client does. No test runs the binary without `KEEL_DATA_DIR`, and none reads the
//! real data folder.

#![allow(clippy::too_many_lines)]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use common::*;
use keel_core::{
    AuthorContext, Client, Command, Core, CoreConfig, FieldType, NodeId, NodeKind, Patch, PeerId,
    Query, QueryResult,
};
use serde_json::{Value, json};

// ---- names that read as an item's key -----------------------------------------------------------

#[test]
fn a_project_named_like_an_item_key_is_found_and_an_unknown_key_names_the_item() {
    let data = TempDir::new();
    let mut home = home(&data);
    let nine = project(&mut home.core, "KEEL-9", "NINE");
    item(&mut home.core, NodeKind::Task, nine, "Nine task");
    let mut mcp = Mcp::start(&data);

    // The name reads as the key of an item, no item has it, and the project of that name is the
    // parent. An item of that key wins over a project of that name.
    let children = mcp.ok("list_children", &json!({"parent": "KEEL-9"}));
    assert_eq!(keys(&children), ["NINE-1"]);
    let under = mcp.ok("list_tasks", &json!({"parent": "KEEL-9"}));
    assert_eq!(keys(&under), ["NINE-1"]);
    let children = mcp.ok("list_children", &json!({"parent": "KEEL-2"}));
    assert_eq!(keys(&children), ["KEEL-4"]);

    // A key that names neither is the item's refusal, with no project candidates.
    let unknown = mcp.refused("list_children", &json!({"parent": "KEEL-998"}));
    assert_eq!(unknown["kind"], "validation");
    let message = unknown["message"].as_str().unwrap();
    assert!(
        message.contains("KEEL-998") && !message.contains("Operations (OPS)"),
        "{unknown}"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- initialize and the tool list ---------------------------------------------------------------

#[test]
fn the_server_initializes_and_lists_exactly_its_tools() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut mcp = Mcp::spawn(&data, &[], &[]);
    let initialized = mcp.initialize();
    assert_eq!(initialized["serverInfo"]["name"], "keel-mcp");
    assert!(
        initialized["capabilities"]["tools"].is_object(),
        "{initialized}"
    );
    assert!(initialized["capabilities"].get("resources").is_none());
    assert!(initialized["capabilities"].get("prompts").is_none());
    let instructions = initialized["instructions"].as_str().unwrap();
    assert!(instructions.contains("Claude via MCP"), "{instructions}");
    for tool in ["add_dependency", "remove_dependency", BACKUP_TOOL] {
        assert!(
            instructions.contains(tool),
            "{tool} is named: {instructions}"
        );
    }
    // The two refusals after which a call may not have left everything as it was.
    for exception in ["\"changed\": true", "outcome_unknown"] {
        assert!(
            instructions.contains(exception),
            "{exception} is named: {instructions}"
        );
    }

    let listed = mcp.request("tools/list", &json!({}));
    let tools = listed["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    // The explicit list: a new tool is a deliberate change of this test.
    assert_eq!(
        names,
        READ_TOOLS
            .iter()
            .chain(WRITE_TOOLS)
            .chain([&BACKUP_TOOL])
            .copied()
            .collect::<Vec<_>>()
    );
    for tool in tools {
        let name = &tool["name"];
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty()),
            "{name}"
        );
        let reads = READ_TOOLS.iter().any(|read| name == read);
        assert_eq!(tool["annotations"]["readOnlyHint"], reads, "{name}");
        assert_eq!(tool["annotations"]["openWorldHint"], false, "{name}");
        // The soft deletes and the tools that can empty a value are marked destructive; the soft
        // deletes say what they are and how they are undone.
        let name_text = name.as_str().unwrap();
        let delete = name_text.starts_with("delete_") || name_text == "remove_dependency";
        let removes = delete
            || [
                "set_description",
                "set_assignees",
                "set_field_value",
                "update_task",
            ]
            .contains(&name_text);
        assert_eq!(tool["annotations"]["destructiveHint"], removes, "{name}");
        if delete {
            let description = tool["description"].as_str().unwrap();
            let restore = if name_text == "remove_dependency" {
                "add_dependency".to_owned()
            } else {
                name_text.replace("delete_", "restore_")
            };
            assert!(description.contains("soft delete"), "{name}");
            assert!(description.contains(&restore), "{name}");
            assert!(WRITE_TOOLS.contains(&restore.as_str()), "{restore}");
        }
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        for (property, definition) in schema["properties"].as_object().unwrap() {
            assert!(
                definition["description"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty()),
                "{name}.{property}"
            );
        }
    }
    let by_name = |wanted: &str| tools.iter().find(|tool| tool["name"] == wanted).unwrap();
    assert_eq!(
        by_name("get_task")["inputSchema"]["required"],
        json!(["task"])
    );
    for name in ["add_dependency", "remove_dependency"] {
        assert_eq!(
            by_name(name)["inputSchema"]["required"],
            json!(["task", "depends_on"]),
            "{name}"
        );
        assert_eq!(by_name(name)["annotations"]["readOnlyHint"], false);
    }
    assert_eq!(
        by_name("search")["inputSchema"]["required"],
        json!(["text"])
    );
    // A list the server cannot page by cursor refuses one.
    let refused = mcp.answer("tools/list", &json!({"cursor": "x"}));
    assert!(refused.get("error").is_some(), "{refused}");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- one call of every tool -------------------------------------------------------------------

#[test]
fn every_tool_answers_with_the_cores_views() {
    let data = TempDir::new();
    let home = home(&data);
    let mut mcp = Mcp::start(&data);

    let projects = mcp.ok("list_projects", &json!({}));
    assert_eq!(projects["total"], 2);
    assert_eq!(keys(&projects), ["KEEL", "OPS"]);
    assert_eq!(projects["rows"][0]["name"], "Keel");
    assert_eq!(projects["rows"][0]["workflow"]["name"], "Default");

    let project = mcp.ok("get_project", &json!({"project": "keel"}));
    assert_eq!(
        (project["key"].as_str(), project["name"].as_str()),
        (Some("KEEL"), Some("Keel"))
    );
    assert_eq!(project["id"], projects["rows"][0]["id"]);
    let by_name = mcp.ok("get_project", &json!({"project": "Operations"}));
    assert_eq!(by_name["key"], "OPS");
    let by_id = mcp.ok("get_project", &json!({"project": home.keel.to_string()}));
    assert_eq!(by_id["key"], "KEEL");

    let tasks = mcp.ok("list_tasks", &json!({}));
    assert_eq!(tasks["total"], 5);
    assert_eq!(
        keys(&tasks).into_iter().collect::<BTreeSet<_>>(),
        set(&["KEEL-1", "KEEL-2", "KEEL-3", "KEEL-4", "OPS-1"])
    );
    let row = tasks["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == "KEEL-2")
        .unwrap();
    assert_eq!(row["status"]["name"], "In progress");
    assert_eq!(row["priority"], "high");
    assert_eq!(row["due_date"], "2026-12-24");
    assert_eq!(row["parent"]["key"], "KEEL-1");
    assert_eq!(row["assignees"][0]["name"], "Ada");

    // Filters, a sort and a page.
    let filtered = mcp.ok(
        "list_tasks",
        &json!({"project": "KEEL", "status": ["In progress"], "priority": ["high"]}),
    );
    assert_eq!(keys(&filtered), ["KEEL-2"]);
    let assigned = mcp.ok("list_tasks", &json!({"assignee": ["Bea"]}));
    assert_eq!(keys(&assigned), ["KEEL-4"]);
    let unassigned = mcp.ok("list_tasks", &json!({"unassigned": true, "kind": ["task"]}));
    assert_eq!(
        keys(&unassigned).into_iter().collect::<BTreeSet<_>>(),
        set(&["KEEL-3", "OPS-1"])
    );
    let done = mcp.ok("list_tasks", &json!({"category": ["done"]}));
    assert_eq!(keys(&done), ["KEEL-4"]);
    let due = mcp.ok(
        "list_tasks",
        &json!({"due_after": "2026-12-02", "due_before": "2027-01-01"}),
    );
    assert_eq!(keys(&due), ["KEEL-2"]);
    let under = mcp.ok("list_tasks", &json!({"parent": "KEEL-1"}));
    assert_eq!(keys(&under), ["KEEL-2"]);
    let sorted = mcp.ok(
        "list_tasks",
        &json!({"project": "KEEL", "kind": ["task"], "sort": [{"key": "due_date", "direction": "desc"}]}),
    );
    assert_eq!(keys(&sorted), ["KEEL-2", "KEEL-3"]);
    let paged = mcp.ok(
        "list_tasks",
        &json!({"sort": [{"key": "title"}], "limit": 2, "offset": 1}),
    );
    assert_eq!(paged["total"], 5);
    assert_eq!(
        titles(&paged),
        set(&["Launch", "Patch servers"]),
        "Fix bug, Launch, Patch servers, Review docs, Write docs: the second and the third"
    );
    let deleted = mcp.ok("list_tasks", &json!({"include_deleted": true}));
    assert_eq!(deleted["total"], 6);

    let task = mcp.ok("get_task", &json!({"task": "keel-2"}));
    assert_eq!(task["key"], "KEEL-2");
    assert_eq!(task["description"], "First line\nsecond line");
    assert_eq!(task["status"]["name"], "In progress");
    assert_eq!(task["project"]["key"], "KEEL");
    assert_eq!(task["audit"]["created_by"]["name"], "Ada");
    let by_id = mcp.ok("get_task", &json!({"task": task["id"]}));
    assert_eq!(by_id["key"], "KEEL-2");

    let children = mcp.ok("list_children", &json!({"parent": "KEEL-2"}));
    assert_eq!(keys(&children), ["KEEL-4"]);
    let under_project = mcp.ok("list_children", &json!({"parent": "Keel"}));
    assert_eq!(under_project["total"], 2, "{under_project}");
    let children_page = mcp.ok(
        "list_children",
        &json!({"parent": "KEEL", "limit": 1, "offset": 1}),
    );
    assert_eq!(children_page["rows"].as_array().unwrap().len(), 1);
    assert_eq!(children_page["total"], 2);

    let found = mcp.ok("search", &json!({"text": "docs"}));
    assert_eq!(
        keys(&found).into_iter().collect::<BTreeSet<_>>(),
        set(&["KEEL-2", "KEEL-4"])
    );
    assert!(found["rows"][0]["search"].is_object(), "{found}");
    let in_ops = mcp.ok("search", &json!({"text": "patch", "project": "OPS"}));
    assert_eq!(keys(&in_ops), ["OPS-1"]);
    let described = mcp.ok("search", &json!({"text": "second line"}));
    assert_eq!(keys(&described), ["KEEL-2"]);

    let workflows = mcp.ok("list_workflows", &json!({}));
    assert_eq!(workflows["total"], 1);
    assert_eq!(workflows["rows"][0]["name"], "Default");
    let status_names: BTreeSet<&str> = workflows["rows"][0]["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|status| status["name"].as_str().unwrap())
        .collect();
    assert!(status_names.contains("In progress") && status_names.contains("Done"));

    let fields = mcp.ok("list_fields", &json!({}));
    assert_eq!(fields["total"], 1);
    assert_eq!(fields["rows"][0]["name"], "Area");
    assert_eq!(fields["rows"][0]["options"].as_array().unwrap().len(), 2);
    let project_fields = mcp.ok("list_fields", &json!({"project": "KEEL"}));
    assert_eq!(project_fields["total"], 0, "{project_fields}");

    let people = mcp.ok("list_people", &json!({}));
    assert_eq!(people["total"], 2);
    let names: BTreeSet<&str> = people["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|person| person["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["Ada", "Bea"]));

    let views = mcp.ok("list_views", &json!({}));
    assert_eq!(views["total"], 1);
    assert_eq!(views["rows"][0]["name"], "Board");
    assert_eq!(views["unreadable"], json!([]));
    let project_views = mcp.ok("list_views", &json!({"project": "KEEL"}));
    assert_eq!(project_views["rows"][0]["name"], "Sprint");

    let history = mcp.ok("get_history", &json!({"entity": "KEEL-2"}));
    assert!(history["total"].as_u64().unwrap() >= 3, "{history}");
    let entries = history["entries"].as_array().unwrap();
    assert_eq!(entries[0]["entity"]["key"], "KEEL-2");
    assert_eq!(entries[0]["author"]["name"], "Ada");
    assert!(
        entries
            .iter()
            .any(|entry| entry["command"] == "create_item")
    );
    let project_history = mcp.ok("get_history", &json!({"entity": "KEEL", "limit": 1}));
    assert_eq!(project_history["entries"].as_array().unwrap().len(), 1);
    assert!(project_history["total"].as_u64().unwrap() >= 1);

    let activity = mcp.ok("get_activity", &json!({}));
    assert!(activity["total"].as_u64().unwrap() > history["total"].as_u64().unwrap());
    let since_the_start = mcp.ok("get_activity", &json!({"since": "2000-01-01"}));
    assert_eq!(since_the_start["total"], activity["total"]);
    let since_later = mcp.ok("get_activity", &json!({"since": "2999-01-01T00:00:00Z"}));
    assert_eq!(since_later["total"], 0);
    assert_eq!(since_later["entries"], json!([]));
    let page = mcp.ok("get_activity", &json!({"limit": 2, "offset": 1}));
    assert_eq!(page["entries"].as_array().unwrap().len(), 2);
    assert_eq!(page["total"], activity["total"]);

    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn lists_are_paged_with_a_default_limit_and_carry_their_total() {
    let data = TempDir::new();
    let mut home = home(&data);
    let keel = home.keel;
    for number in 0..101 {
        item(
            &mut home.core,
            NodeKind::Task,
            keel,
            &format!("Bulk {number}"),
        );
    }
    for number in 0..101 {
        person(&mut home.core, &format!("Person {number}"));
    }
    let mut mcp = Mcp::start(&data);

    let tasks = mcp.ok("list_tasks", &json!({}));
    assert_eq!(tasks["rows"].as_array().unwrap().len(), 100);
    assert_eq!(tasks["total"], 106);
    let rest = mcp.ok("list_tasks", &json!({"offset": 100}));
    assert_eq!(rest["rows"].as_array().unwrap().len(), 6);
    let found = mcp.ok("search", &json!({"text": "bulk"}));
    assert_eq!(found["rows"].as_array().unwrap().len(), 100);
    assert_eq!(found["total"], 101);
    let children = mcp.ok("list_children", &json!({"parent": "KEEL"}));
    assert_eq!(children["rows"].as_array().unwrap().len(), 100);
    assert_eq!(children["total"], 103);
    let people = mcp.ok("list_people", &json!({}));
    assert_eq!(people["rows"].as_array().unwrap().len(), 100);
    assert_eq!(people["total"], 103);
    let more = mcp.ok("list_people", &json!({"offset": 100}));
    assert_eq!(more["rows"].as_array().unwrap().len(), 3);
    let activity = mcp.ok("get_activity", &json!({}));
    assert_eq!(activity["entries"].as_array().unwrap().len(), 100);
    assert!(activity["total"].as_u64().unwrap() > 100);
    let all = mcp.ok("list_tasks", &json!({"limit": 1000}));
    assert_eq!(all["rows"].as_array().unwrap().len(), 106);

    // A limit outside 1 to 1000 is the core's refusal, whichever tool is asked.
    for tool in [
        "list_projects",
        "list_tasks",
        "list_workflows",
        "list_fields",
        "list_people",
        "list_views",
        "get_activity",
    ] {
        for limit in [0, 1001] {
            let refusal = mcp.refused(tool, &json!({"limit": limit}));
            assert_eq!(refusal["kind"], "validation", "{tool} {limit}: {refusal}");
            assert!(
                refusal["message"].as_str().unwrap().contains("1 to 1000"),
                "{refusal}"
            );
        }
    }
    let refusal = mcp.refused("search", &json!({"text": "bulk", "limit": 0}));
    assert_eq!(refusal["kind"], "validation");
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- refusals -------------------------------------------------------------------------------

#[test]
fn a_refusal_of_the_core_is_a_tool_error_and_the_server_goes_on() {
    let data = TempDir::new();
    let mut home = home(&data);
    let keel = home.keel;
    // Two tasks and a person that a name cannot tell apart.
    item(&mut home.core, NodeKind::Task, keel, "Twin");
    item(&mut home.core, NodeKind::Task, keel, "Twin");
    person(&mut home.core, "Bea");
    let mut mcp = Mcp::start(&data);

    let unknown = mcp.refused("get_project", &json!({"project": "NOPE"}));
    assert_eq!(unknown["kind"], "validation");
    assert!(
        unknown["message"].as_str().unwrap().contains("NOPE"),
        "{unknown}"
    );
    let unknown_task = mcp.refused("get_task", &json!({"task": "KEEL-999"}));
    assert_eq!(unknown_task["kind"], "validation");
    let ambiguous = mcp.refused("list_tasks", &json!({"assignee": ["Bea"]}));
    assert_eq!(ambiguous["kind"], "validation");
    assert!(
        ambiguous["message"].as_str().unwrap().contains("ambiguous"),
        "{ambiguous}"
    );
    let no_status = mcp.refused(
        "list_tasks",
        &json!({"project": "KEEL", "status": ["Nowhere"]}),
    );
    assert_eq!(no_status["kind"], "validation");
    let unknown_parent = mcp.refused("list_children", &json!({"parent": "KEEL-999"}));
    assert_eq!(unknown_parent["kind"], "validation");
    let too_long = mcp.refused("search", &json!({"text": "word ".repeat(100)}));
    assert_eq!(too_long["kind"], "validation");
    assert!(
        too_long["message"]
            .as_str()
            .unwrap()
            .contains("search text"),
        "{too_long}"
    );

    // After every refusal the server answers.
    assert_eq!(mcp.ok("list_projects", &json!({}))["total"], 2);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn arguments_that_do_not_fit_the_tool_are_refused_at_every_depth() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut mcp = Mcp::start(&data);

    for (tool, arguments) in [
        ("list_projects", json!({"colour": "red"})),
        ("get_project", json!({"project": "KEEL", "colour": "red"})),
        ("list_tasks", json!({"colour": "red"})),
        (
            "list_tasks",
            json!({"sort": [{"key": "title", "colour": "red"}]}),
        ),
        ("get_task", json!({"task": "KEEL-1", "colour": "red"})),
        ("list_children", json!({"parent": "KEEL", "colour": "red"})),
        ("search", json!({"text": "docs", "colour": "red"})),
        ("list_workflows", json!({"colour": "red"})),
        ("list_fields", json!({"colour": "red"})),
        ("list_people", json!({"colour": "red"})),
        ("list_views", json!({"colour": "red"})),
        ("get_history", json!({"entity": "KEEL", "colour": "red"})),
        ("get_activity", json!({"colour": "red"})),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], "usage", "{tool} {arguments}: {refusal}");
        assert!(
            refusal["message"].as_str().unwrap().contains("colour"),
            "{refusal}"
        );
    }
    for (tool, arguments) in [
        ("get_project", json!({})),
        ("get_task", json!({"task": 7})),
        ("search", json!({})),
        ("list_tasks", json!({"limit": -1})),
        ("list_tasks", json!({"limit": "ten"})),
        ("list_tasks", json!({"kind": ["story"]})),
        ("list_tasks", json!({"sort": [{"key": "colour"}]})),
        ("list_tasks", json!({"sort": [{"direction": "asc"}]})),
        ("list_tasks", json!({"due_before": "next week"})),
        ("list_tasks", json!({"status": ["Done"]})),
        (
            "list_tasks",
            json!({"unassigned": true, "assignee": ["Ada"]}),
        ),
        ("get_activity", json!({"since": "yesterday"})),
        ("get_history", json!({})),
    ] {
        let refusal = mcp.refused(tool, &arguments);
        assert_eq!(refusal["kind"], "usage", "{tool} {arguments}: {refusal}");
    }
    // A call with no arguments at all is a call with an empty object.
    let no_arguments = mcp.request("tools/call", &json!({"name": "list_projects"}));
    assert_eq!(no_arguments["isError"], false, "{no_arguments}");
    // A tool that does not exist cannot be routed: a protocol error, and the server goes on.
    let unknown = mcp.answer(
        "tools/call",
        &json!({"name": "delete_everything", "arguments": {}}),
    );
    assert!(unknown.get("error").is_some(), "{unknown}");
    assert_eq!(mcp.ok("list_projects", &json!({}))["total"], 2);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- the other processes of the workspace ---------------------------------------------------

#[test]
fn the_next_call_answers_with_what_another_process_added_and_changed() {
    let data = TempDir::new();
    let mut home = home(&data);
    let keel = home.keel;
    let mut mcp = Mcp::start(&data);

    let before = mcp.ok("list_tasks", &json!({"project": "KEEL"}));
    assert_eq!(before["total"], 4);
    let fix = before["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == "KEEL-3")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .parse::<NodeId>()
        .unwrap();

    // The app (this process) adds a task and changes another while the server runs.
    let added = item(
        &mut home.core,
        NodeKind::Task,
        keel,
        "Added while the server ran",
    );
    run(
        &mut home.core,
        Command::UpdateItem {
            id: fix,
            title: Some("Fix the bug".to_owned()),
            start_date: Patch::Keep,
            due_date: Patch::Keep,
            priority: Patch::Keep,
        },
    );
    run(
        &mut home.core,
        Command::SetDescription {
            id: added,
            text: "Written by the app".to_owned(),
        },
    );

    let after = mcp.ok("list_tasks", &json!({"project": "KEEL"}));
    assert_eq!(after["total"], 5, "{after}");
    assert!(
        titles(&after).contains("Added while the server ran"),
        "{after}"
    );
    assert!(titles(&after).contains("Fix the bug"), "{after}");
    assert!(!titles(&after).contains("Fix bug"), "{after}");
    let task = mcp.ok("get_task", &json!({"task": "KEEL-3"}));
    assert_eq!(task["title"], "Fix the bug");
    let found = mcp.ok("search", &json!({"text": "app"}));
    assert_eq!(keys(&found).len(), 1, "{found}");
    let history = mcp.ok("get_history", &json!({"entity": "KEEL-3"}));
    assert_eq!(history["entries"][0]["command"], "update_item", "{history}");
    assert_eq!(history["entries"][0]["author"]["name"], "Ada");

    // And again, after the server has looked once: a second round of changes is read as well.
    let later = item(
        &mut home.core,
        NodeKind::Task,
        keel,
        "Added after the first look",
    );
    run(&mut home.core, Command::DeleteItem { id: later });
    let third = item(&mut home.core, NodeKind::Task, keel, "A third one");
    let listed = mcp.ok(
        "list_tasks",
        &json!({"project": "KEEL", "sort": [{"key": "created", "direction": "desc"}], "limit": 1}),
    );
    assert_eq!(listed["rows"][0]["id"], json!(third.to_string()));
    assert_eq!(listed["total"], 6);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

/// The segment of the log of the peer `peer` in the workspace folder `workspace`.
fn segment(workspace: &Path, peer: PeerId) -> PathBuf {
    workspace
        .join("doc")
        .join("updates")
        .join(peer.to_string())
        .join("0.seg")
}

const SEGMENT_HEADER_LEN: usize = 56;
const RECORD_HEADER_LEN: usize = 8;

/// Another process writes three records to a log of its own, and the middle one is damaged while
/// one follows it; returns the offset of the damaged record.
fn damage_a_log_of_another_process(workspace: &Path) -> usize {
    let other = AuthorContext::new(
        "01900000-0000-7000-8000-000000000022".parse().unwrap(),
        Client::Cli,
    );
    let mut writer = Core::open(workspace, CoreConfig::new(other)).unwrap();
    for name in ["B1", "B2", "B3"] {
        writer
            .execute(
                &other,
                Command::RenameWorkspace {
                    name: name.to_owned(),
                },
            )
            .unwrap();
    }
    let peer = writer.peer_id().unwrap();
    drop(writer);
    let path = segment(workspace, peer);
    let mut bytes = fs::read(&path).unwrap();
    let mut at = SEGMENT_HEADER_LEN;
    let mut offsets = Vec::new();
    while at < bytes.len() {
        offsets.push(at);
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        at += RECORD_HEADER_LEN + len;
    }
    assert_eq!(offsets.len(), 3);
    bytes[offsets[1] + RECORD_HEADER_LEN + 3] ^= 0xff;
    fs::write(&path, &bytes).unwrap();
    offsets[1]
}

#[test]
fn damage_in_another_process_log_is_reported_with_every_answer() {
    let data = TempDir::new();
    let home = home(&data);
    let workspace = folder(&data, "Home");
    let mut mcp = Mcp::start(&data);
    assert_eq!(
        notes(&mcp.call("list_projects", &json!({}))),
        Vec::<String>::new()
    );

    let damaged_at = damage_a_log_of_another_process(&workspace);

    let first = mcp.call("list_projects", &json!({}));
    assert_eq!(first["isError"], false, "an answer is still given: {first}");
    assert_eq!(first["structuredContent"]["total"], 2);
    let told = notes(&first);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("note: the log of peer "), "{told:?}");
    assert!(
        told[0].contains(&format!("at byte {damaged_at}")),
        "{told:?}"
    );
    // The core reports damage once; the server goes on saying it.
    for tool in ["list_projects", "get_activity", "list_people"] {
        let later = mcp.call(tool, &json!({}));
        assert_eq!(notes(&later), told, "{tool}");
    }
    drop(home);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn damage_found_when_the_server_starts_is_reported_with_every_answer() {
    let data = TempDir::new();
    let home = home(&data);
    let workspace = folder(&data, "Home");
    // The log was damaged before keel-mcp started: its open reads up to the damage and stops, so
    // no later look meets the damage again.
    let damaged_at = damage_a_log_of_another_process(&workspace);
    drop(home);

    let mut mcp = Mcp::start(&data);
    let first = mcp.call("list_projects", &json!({}));
    assert_eq!(first["isError"], false, "an answer is still given: {first}");
    let told = notes(&first);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("note: the log of peer "), "{told:?}");
    assert!(
        told[0].contains(&format!("at byte {damaged_at}")),
        "{told:?}"
    );
    for tool in ["list_projects", "get_activity", "list_people"] {
        let later = mcp.call(tool, &json!({}));
        assert_eq!(notes(&later), told, "{tool}");
    }
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_workspace_a_newer_keel_wrote_is_read_with_a_note_on_every_answer() {
    let data = TempDir::new();
    drop(home(&data));
    keel_core::test_support::make_newer_than_this_build(&folder(&data, "Home"), human()).unwrap();
    let mut mcp = Mcp::spawn(&data, &[], &[]);
    mcp.initialize();
    for tool in ["list_projects", "list_tasks", "get_activity"] {
        let result = mcp.call(tool, &json!({}));
        assert_eq!(result["isError"], false, "{tool}: {result}");
        let told = notes(&result);
        assert_eq!(told.len(), 1, "{tool}: {told:?}");
        assert!(
            told[0].contains("newer Keel") && told[0].contains("read-only"),
            "{told:?}"
        );
    }
    assert_eq!(mcp.close(), 0);
    assert!(
        mcp.stderr()
            .contains("note: this workspace was written by a newer Keel"),
        "{}",
        mcp.stderr()
    );
}

#[test]
fn a_damaged_newest_snapshot_is_told_at_the_start_and_on_every_answer() {
    let data = TempDir::new();
    drop(home(&data));
    let (damaged, older) = damage_newest_snapshot(&folder(&data, "Home"));
    let told = |message: &str| {
        message.contains(&format!("doc/{damaged} is damaged"))
            && message.contains(&format!("the older doc/{older}"))
            && message.contains("changes made after that older snapshot may be missing")
    };
    let mut mcp = Mcp::start(&data);

    for tool in ["list_projects", "list_tasks", "get_activity"] {
        let result = mcp.call(tool, &json!({}));
        assert_eq!(result["isError"], false, "{tool}: {result}");
        let noted = notes(&result);
        assert_eq!(noted.len(), 1, "{tool}: {noted:?}");
        assert!(told(&noted[0]), "{tool}: {noted:?}");
        let answer = result["structuredContent"].to_string();
        assert!(!answer.contains("Newer"), "{tool}: {answer}");
    }
    let refused = mcp.call(
        "create_project",
        &json!({"name": "Orchard", "key_prefix": "ORC"}),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(
        refused["structuredContent"]["kind"], "read_only",
        "{refused}"
    );
    assert!(
        told(refused["structuredContent"]["message"].as_str().unwrap()),
        "{refused}"
    );
    assert_eq!(notes(&refused).len(), 1, "{refused}");

    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    let at_start = mcp.stderr();
    assert!(told(&at_start), "{at_start}");
}

// ---- reading changes nothing ----------------------------------------------------------------

#[test]
fn reading_creates_no_person_and_no_commit() {
    let data = TempDir::new();
    let mut home = home(&data);
    let version = home.core.version().unwrap();
    let people_before = people(&home.core);
    let mut mcp = Mcp::spawn(&data, &["--agent", "Reader"], &[]);
    mcp.initialize();
    for (tool, arguments) in [
        ("list_projects", json!({})),
        ("get_project", json!({"project": "KEEL"})),
        ("list_tasks", json!({})),
        ("get_task", json!({"task": "KEEL-2"})),
        ("list_children", json!({"parent": "KEEL"})),
        ("search", json!({"text": "docs"})),
        ("list_workflows", json!({})),
        ("list_fields", json!({})),
        ("list_people", json!({})),
        ("list_views", json!({})),
        ("get_history", json!({"entity": "KEEL"})),
        ("get_activity", json!({})),
    ] {
        mcp.ok(tool, &arguments);
    }
    // Refused calls write nothing either.
    mcp.refused("get_project", &json!({"project": "NOPE"}));
    mcp.refused("list_tasks", &json!({"colour": "red"}));
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());

    let taken = home.core.take_in_local_changes().unwrap();
    assert!(
        !taken.changed && taken.records == 0 && taken.damage.is_empty(),
        "the server appended nothing to any log: {taken:?}"
    );
    assert_eq!(home.core.version().unwrap(), version);
    assert_eq!(people(&home.core), people_before);
    let fresh = Core::open(&folder(&data, "Home"), CoreConfig::new(human())).unwrap();
    assert_eq!(fresh.version().unwrap(), version);
    assert_eq!(people(&fresh), people_before);
}

fn people(core: &Core) -> Vec<String> {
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
        .map(|person| person.display_name)
        .collect()
}

// ---- the process ----------------------------------------------------------------------------

#[test]
fn closing_standard_input_ends_the_process_and_frees_the_workspace() {
    let data = TempDir::new();
    let home = home(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok("list_projects", &json!({}));
    // Only what the app and this test hold is left once the server is gone.
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    assert_eq!(mcp.stderr(), "", "a server that ends normally says nothing");
    drop(home);
    // No handle of the server is left in the folder: Windows refuses to remove a folder that has
    // a file open.
    fs::remove_dir_all(dir(&data)).unwrap();
}

#[test]
fn a_client_that_leaves_before_it_says_anything_ends_the_server_quietly() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut mcp = Mcp::spawn(&data, &[], &[]);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    assert_eq!(mcp.stderr(), "");
}

#[test]
fn nothing_but_protocol_messages_is_written_to_standard_output() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut mcp = Mcp::start(&data);
    mcp.ok("list_tasks", &json!({}));
    mcp.refused("get_task", &json!({"task": "NOPE-1"}));
    mcp.request("tools/list", &json!({}));
    mcp.answer("tools/call", &json!({"name": "no_such_tool"}));
    let sent = mcp.next - 1;
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
    // One answer for each request, and nothing else.
    assert_eq!(mcp.seen.len() as u64, sent, "{:?}", mcp.seen);
    for line in &mcp.seen {
        let message: Value = serde_json::from_str(line).unwrap();
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        assert!(message["id"].is_u64(), "{line}");
        assert!(
            message.get("result").is_some() || message.get("error").is_some(),
            "{line}"
        );
    }
}

// ---- choosing the workspace -----------------------------------------------------------------

/// Runs `keel-mcp args` to its end with standard input at its end, and returns the exit code and
/// what it wrote to standard output and standard error.
fn run_to_end(data: &TempDir, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let output = keel_mcp(&dir(data))
        .args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn the_workspaces_the_server_lists_say_which_is_behind_a_snapshot_it_passed_over() {
    let data = TempDir::new();
    drop(create(&data, "Older name"));
    let workspace = folder(&data, "Older name");
    let (damaged, _) = damage_newest_snapshot(&workspace);
    drop(create(&data, "Work"));
    let reason = format!("read-only: the newest snapshot doc/{damaged} is damaged");

    // No choice: the server says which workspaces there are.
    let (code, stdout, stderr) = run_to_end(&data, &[], &[]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert!(stderr.contains(&reason), "{stderr}");

    // A name none of them has may be the damaged one's, so the answer says that, not that
    // nothing matches.
    let (code, stdout, stderr) = run_to_end(&data, &["--workspace", "Renamed since"], &[]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert!(
        stderr.contains(&reason)
            && stderr.contains("name it by its ID")
            && !stderr.contains("no workspace matches"),
        "{stderr}"
    );

    // The name the older state holds still chooses it.
    let mut mcp = Mcp::spawn(&data, &["--workspace", "Older name"], &[]);
    mcp.initialize();
    let answer = mcp.call("list_projects", &json!({}));
    assert!(
        notes(&answer).iter().any(|note| note.contains(&damaged)),
        "{answer}"
    );
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

#[test]
fn a_workspace_that_cannot_be_chosen_ends_the_server_and_says_what_there_is() {
    let data = TempDir::new();
    let (code, stdout, stderr) = run_to_end(&data, &[], &[]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert!(stderr.starts_with("keel-mcp: "), "{stderr}");
    assert!(stderr.contains("no workspace"), "{stderr}");

    drop(create(&data, "Alpha"));
    drop(create(&data, "Beta"));
    let (code, stdout, stderr) = run_to_end(&data, &[], &[]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert!(
        stderr.contains("Alpha") && stderr.contains("Beta"),
        "{stderr}"
    );
    assert_eq!(stderr.lines().count(), 1, "{stderr}");

    let (code, stdout, stderr) = run_to_end(&data, &["--workspace", "Gamma"], &[]);
    assert_eq!((code, stdout.as_str()), (1, ""), "{stderr}");
    assert!(
        stderr.contains("Gamma") && stderr.contains("Alpha") && stderr.contains("Beta"),
        "{stderr}"
    );

    let (code, stdout, stderr) = run_to_end(&data, &["--workspace", " "], &[]);
    assert_eq!((code, stdout.as_str()), (2, ""), "{stderr}");
    let (code, stdout, stderr) = run_to_end(&data, &["--colour"], &[]);
    assert_eq!((code, stdout.as_str()), (2, ""), "{stderr}");
    assert_ne!(stderr, "");
}

#[test]
fn the_workspace_and_the_agent_come_from_the_options_and_the_environment() {
    let data = TempDir::new();
    {
        let mut alpha = create(&data, "Alpha");
        project(&mut alpha, "Alpha project", "ALP");
        let mut beta = create(&data, "Beta");
        project(&mut beta, "Beta project", "BET");
    }
    let projects_of = |args: &[&str], envs: &[(&str, &str)]| -> (Vec<String>, String) {
        let mut mcp = Mcp::spawn(&data, args, envs);
        let initialized = mcp.initialize();
        let projects = mcp.ok("list_projects", &json!({}));
        assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
        (
            keys(&projects),
            initialized["instructions"].as_str().unwrap().to_owned(),
        )
    };
    let (found, instructions) = projects_of(&["--workspace", "Beta"], &[]);
    assert_eq!(found, ["BET"]);
    assert!(instructions.contains("Claude via MCP"), "{instructions}");
    let (found, _) = projects_of(&[], &[("KEEL_WORKSPACE", "Alpha")]);
    assert_eq!(found, ["ALP"]);
    // The option wins over the environment.
    let (found, _) = projects_of(&["--workspace", "Alpha"], &[("KEEL_WORKSPACE", "Beta")]);
    assert_eq!(found, ["ALP"]);
    // An empty variable counts as not set, and two workspaces then need a choice.
    let (code, _, stderr) = run_to_end(&data, &[], &[("KEEL_WORKSPACE", "")]);
    assert_eq!(code, 1, "{stderr}");

    let (_, instructions) = projects_of(&["--workspace", "Alpha", "--agent", "Bot"], &[]);
    assert!(instructions.contains("Bot via MCP"), "{instructions}");
    let (_, instructions) = projects_of(&["--workspace", "Alpha"], &[("KEEL_AGENT", "EnvBot")]);
    assert!(instructions.contains("EnvBot via MCP"), "{instructions}");
    let (_, instructions) = projects_of(
        &["--workspace", "Alpha", "--agent", "OptBot"],
        &[("KEEL_AGENT", "EnvBot")],
    );
    assert!(
        instructions.contains("OptBot via MCP") && !instructions.contains("EnvBot"),
        "{instructions}"
    );
    let (_, instructions) = projects_of(&["--workspace", "Alpha"], &[("KEEL_AGENT", "")]);
    assert!(instructions.contains("Claude via MCP"), "{instructions}");
}

#[test]
fn the_only_workspace_is_used_without_naming_it() {
    let data = TempDir::new();
    let _home = home(&data);
    let mut mcp = Mcp::start(&data);
    assert_eq!(mcp.ok("list_projects", &json!({}))["total"], 2);
    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

// ---- deleted rows ----------------------------------------------------------------------------

/// Whether a row of a domain type is deleted: those carry a `tombstone`, and no `deleted` field.
fn deleted_by_tombstone(row: &Value) -> bool {
    !row["tombstone"].is_null()
}

#[test]
fn deleted_rows_are_marked_the_way_the_tool_descriptions_say() {
    let data = TempDir::new();
    let mut home = home(&data);
    run(
        &mut home.core,
        Command::CreateField {
            name: "Team".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["Red".to_owned(), "Blue".to_owned()],
        },
    );
    let QueryResult::Fields(fields) = home
        .core
        .query(&Query::ListFields {
            project: None,
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not fields");
    };
    let field = |name: &str| fields.iter().find(|field| field.name == name).unwrap();
    let (area, team) = (field("Area"), field("Team"));
    run(
        &mut home.core,
        Command::DeleteFieldOption {
            field: team.id,
            option: team.options[1].id,
        },
    );
    run(&mut home.core, Command::DeleteField { field: area.id });
    let in_progress = status(&home.core, "In progress");
    let done = status(&home.core, "Done");
    run(
        &mut home.core,
        Command::DeleteStatus {
            status: in_progress,
            move_items_to: done,
        },
    );
    let QueryResult::Views(views) = home
        .core
        .query(&Query::ListViews {
            scope: None,
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not views");
    };
    run(
        &mut home.core,
        Command::DeleteView {
            id: views.views[0].id,
        },
    );
    let QueryResult::People(people) = home
        .core
        .query(&Query::ListPeople {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not people");
    };
    let bea = people
        .iter()
        .find(|person| person.display_name == "Bea")
        .unwrap();
    run(&mut home.core, Command::DeletePerson { id: bea.id });
    let QueryResult::Projects(projects) = home
        .core
        .query(&Query::ListProjects {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not projects");
    };
    let ops = projects
        .iter()
        .find(|project| project.title == "Operations")
        .unwrap();
    run(&mut home.core, Command::DeleteProject { id: ops.id });

    let mut mcp = Mcp::start(&data);

    // What the tools say about deleted rows is what the answers show.
    let listed = mcp.request("tools/list", &json!({}));
    let tool = |name: &str| {
        listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap()
            .clone()
    };
    for name in ["list_workflows", "list_fields", "list_people", "list_views"] {
        let tool = tool(name);
        let description = tool["description"].as_str().unwrap();
        let property = tool["inputSchema"]["properties"]["include_deleted"]["description"]
            .as_str()
            .unwrap();
        assert!(description.contains("`tombstone`"), "{name}: {description}");
        assert!(property.contains("`tombstone`"), "{name}: {property}");
    }
    assert!(
        tool("list_workflows")["description"]
            .as_str()
            .unwrap()
            .contains("`statuses` always holds every status"),
    );
    assert!(
        tool("list_fields")["description"]
            .as_str()
            .unwrap()
            .contains("`options` always holds every option"),
    );

    // Projects, tasks, children and search mark a deleted row with `deleted: true`.
    let live = mcp.ok("list_projects", &json!({}));
    assert_eq!(keys(&live), ["KEEL"]);
    let all = mcp.ok("list_projects", &json!({"include_deleted": true}));
    assert_eq!(keys(&all), ["KEEL", "OPS"]);
    assert_eq!(all["rows"][0]["deleted"], false);
    assert_eq!(all["rows"][1]["deleted"], true);
    let live = mcp.ok("list_tasks", &json!({"project": "KEEL"}));
    assert!(!keys(&live).contains(&"KEEL-5".to_owned()), "{live}");
    let all = mcp.ok(
        "list_tasks",
        &json!({"project": "KEEL", "include_deleted": true}),
    );
    assert_eq!(row_named(&all, "key", "KEEL-5").unwrap()["deleted"], true);
    assert_eq!(row_named(&all, "key", "KEEL-3").unwrap()["deleted"], false);
    let live = mcp.ok("list_children", &json!({"parent": "KEEL"}));
    assert!(row_named(&live, "key", "KEEL-5").is_none(), "{live}");
    let all = mcp.ok(
        "list_children",
        &json!({"parent": "KEEL", "include_deleted": true}),
    );
    assert_eq!(row_named(&all, "key", "KEEL-5").unwrap()["deleted"], true);
    let live = mcp.ok("search", &json!({"text": "deleted"}));
    assert_eq!(live["total"], 0, "{live}");
    let all = mcp.ok(
        "search",
        &json!({"text": "deleted", "include_deleted": true}),
    );
    assert_eq!(row_named(&all, "key", "KEEL-5").unwrap()["deleted"], true);

    // Workflows: the deleted status is in every answer, marked by its tombstone.
    for include_deleted in [false, true] {
        let workflows = mcp.ok(
            "list_workflows",
            &json!({"include_deleted": include_deleted}),
        );
        let workflow = &workflows["rows"][0];
        assert!(!deleted_by_tombstone(workflow), "{workflow}");
        let statuses = json!({"rows": workflow["statuses"]});
        let deleted = row_named(&statuses, "name", "In progress").unwrap();
        assert!(deleted_by_tombstone(deleted), "{deleted}");
        assert!(
            deleted["deleted"].is_null(),
            "no `deleted` field: {deleted}"
        );
        assert!(!deleted_by_tombstone(
            row_named(&statuses, "name", "Done").unwrap()
        ));
    }

    // Fields: a deleted field only with include_deleted; a live field's deleted option in both.
    let live = mcp.ok("list_fields", &json!({}));
    assert!(row_named(&live, "name", "Area").is_none(), "{live}");
    let all = mcp.ok("list_fields", &json!({"include_deleted": true}));
    assert!(deleted_by_tombstone(
        row_named(&all, "name", "Area").unwrap()
    ));
    assert!(!deleted_by_tombstone(
        row_named(&all, "name", "Team").unwrap()
    ));
    for page in [&live, &all] {
        let team = row_named(page, "name", "Team").unwrap();
        let options = json!({"rows": team["options"]});
        assert!(deleted_by_tombstone(
            row_named(&options, "name", "Blue").unwrap()
        ));
        assert!(!deleted_by_tombstone(
            row_named(&options, "name", "Red").unwrap()
        ));
    }

    // People and views: only with include_deleted, marked by the tombstone.
    let live = mcp.ok("list_people", &json!({}));
    assert!(row_named(&live, "display_name", "Bea").is_none(), "{live}");
    let all = mcp.ok("list_people", &json!({"include_deleted": true}));
    assert!(deleted_by_tombstone(
        row_named(&all, "display_name", "Bea").unwrap()
    ));
    assert!(!deleted_by_tombstone(
        row_named(&all, "display_name", "Ada").unwrap()
    ));
    let live = mcp.ok("list_views", &json!({}));
    assert_eq!(live["total"], 0, "{live}");
    let all = mcp.ok("list_views", &json!({"include_deleted": true}));
    assert!(deleted_by_tombstone(
        row_named(&all, "name", "Board").unwrap()
    ));

    assert_eq!(mcp.close(), 0, "{}", mcp.stderr());
}

//! The built `keel-mcp` binary, spoken to over its standard input and output on temporary data
//! folders. Each test makes the workspace it reads with `keel-core` (as the app would), starts
//! the binary as a process of its own with `KEEL_DATA_DIR` set to that folder, and speaks the
//! protocol as a client does. No test runs the binary without `KEEL_DATA_DIR`, and none reads the
//! real data folder.

#![allow(clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keel_core::{
    AuthorContext, ChangedEntity, Client, Command, Core, CoreConfig, FieldType, Filter, LocalDate,
    NewPerson, NodeId, NodeKind, Patch, PeerId, PersonId, PersonKind, Place, Priority, Query,
    QueryResult, StatusId, ViewKind, ViewScope,
};
use serde_json::{Value, json};

#[path = "../../keel-core/tests/common/temp_dir.rs"]
mod temp_dir;

use temp_dir::TempDir;

/// How long a test waits for the server to answer or to end.
const WAIT: Duration = Duration::from_secs(120);

// ---- the workspace of a test ------------------------------------------------------------------

fn human() -> AuthorContext {
    AuthorContext::new(
        "01900000-0000-7000-8000-000000000011".parse().unwrap(),
        Client::App,
    )
}

/// The data folder of a test: a folder inside its temporary directory, which need not exist.
fn dir(data: &TempDir) -> PathBuf {
    data.path("data")
}

fn folder(data: &TempDir, name: &str) -> PathBuf {
    dir(data).join("workspaces").join(name)
}

/// A new workspace called `name` in the data folder, made by the human.
fn create(data: &TempDir, name: &str) -> Core {
    Core::create(
        &folder(data, name),
        name,
        &NewPerson {
            display_name: "Ada".to_owned(),
            email: Some("ada@example.com".to_owned()),
        },
        CoreConfig::new(human()),
    )
    .unwrap()
}

fn run(core: &mut Core, command: Command) -> Vec<ChangedEntity> {
    core.execute(&human(), command).unwrap().created
}

fn project(core: &mut Core, name: &str, key: &str) -> NodeId {
    run(
        core,
        Command::CreateProject {
            name: name.to_owned(),
            key_prefix: key.to_owned(),
            workflow: None,
        },
    )
    .into_iter()
    .find_map(|entity| match entity {
        ChangedEntity::Project(id) => Some(id),
        _ => None,
    })
    .unwrap()
}

fn create_item(
    core: &mut Core,
    kind: NodeKind,
    parent: NodeId,
    title: &str,
    priority: Option<Priority>,
    due: Option<&str>,
    status: Option<StatusId>,
) -> NodeId {
    run(
        core,
        Command::CreateItem {
            kind,
            parent,
            title: title.to_owned(),
            place: Place::Last,
            status,
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: due.map(|date| date.parse::<LocalDate>().unwrap()),
            priority,
            fields: BTreeMap::new(),
        },
    )
    .into_iter()
    .find_map(|entity| match entity {
        ChangedEntity::Item(id) => Some(id),
        _ => None,
    })
    .unwrap()
}

fn item(core: &mut Core, kind: NodeKind, parent: NodeId, title: &str) -> NodeId {
    create_item(core, kind, parent, title, None, None, None)
}

fn person(core: &mut Core, name: &str) -> PersonId {
    run(
        core,
        Command::CreatePerson {
            kind: PersonKind::Human,
            display_name: name.to_owned(),
            email: None,
        },
    )
    .into_iter()
    .find_map(|entity| match entity {
        ChangedEntity::Person(id) => Some(id),
        _ => None,
    })
    .unwrap()
}

/// The status of the default workflow called `name`.
fn status(core: &Core, name: &str) -> StatusId {
    let QueryResult::Workflows(workflows) = core
        .query(&Query::ListWorkflows {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not workflows");
    };
    workflows[0]
        .statuses
        .iter()
        .find(|status| status.name == name)
        .unwrap()
        .id
}

/// A workspace "Home" with two projects, a small tree of tasks, a person, a field and two views.
/// KEEL-1 is the epic "Launch", KEEL-2 the task "Write docs" under it with a subtask KEEL-4, and
/// KEEL-3 the task "Fix bug"; OPS-1 is "Patch servers"; "Deleted one" is deleted.
struct Home {
    core: Core,
    keel: NodeId,
}

fn home(data: &TempDir) -> Home {
    let mut core = create(data, "Home");
    let ada = human().person;
    let keel = project(&mut core, "Keel", "KEEL");
    let ops = project(&mut core, "Operations", "OPS");
    let bea = person(&mut core, "Bea");
    let in_progress = status(&core, "In progress");
    let done = status(&core, "Done");
    let epic = item(&mut core, NodeKind::Epic, keel, "Launch");
    let docs = create_item(
        &mut core,
        NodeKind::Task,
        epic,
        "Write docs",
        Some(Priority::High),
        Some("2026-12-24"),
        Some(in_progress),
    );
    run(
        &mut core,
        Command::SetAssignees {
            id: docs,
            persons: BTreeSet::from([ada]),
        },
    );
    run(
        &mut core,
        Command::SetDescription {
            id: docs,
            text: "First line\nsecond line".to_owned(),
        },
    );
    create_item(
        &mut core,
        NodeKind::Task,
        keel,
        "Fix bug",
        Some(Priority::Low),
        Some("2026-12-01"),
        None,
    );
    let review = create_item(
        &mut core,
        NodeKind::Subtask,
        docs,
        "Review docs",
        None,
        Some("2027-01-15"),
        Some(done),
    );
    run(
        &mut core,
        Command::SetAssignees {
            id: review,
            persons: BTreeSet::from([bea]),
        },
    );
    let gone = item(&mut core, NodeKind::Task, keel, "Deleted one");
    run(&mut core, Command::DeleteItem { id: gone });
    item(&mut core, NodeKind::Task, ops, "Patch servers");
    run(
        &mut core,
        Command::CreateField {
            name: "Area".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["Web".to_owned(), "Api".to_owned()],
        },
    );
    run(
        &mut core,
        Command::CreateView {
            name: "Board".to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        },
    );
    run(
        &mut core,
        Command::CreateView {
            name: "Sprint".to_owned(),
            kind: ViewKind::List,
            scope: ViewScope::Project { project: keel },
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        },
    );
    Home { core, keel }
}

// ---- the server process ----------------------------------------------------------------------

/// A running `keel-mcp` and the protocol spoken to it. Every line it printed on standard output
/// is kept, and has to be a JSON-RPC message.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Arc<Mutex<Vec<u8>>>,
    seen: Vec<String>,
    next: u64,
}

/// The one place that makes a `keel-mcp` process: it always has its own data folder, so no test
/// can run the binary on the real one, and it never inherits the workspace or the agent from the
/// environment of the test run.
fn keel_mcp(data: &Path) -> Process {
    let mut command = Process::new(env!("CARGO_BIN_EXE_keel-mcp"));
    command
        .env("KEEL_DATA_DIR", data)
        .env_remove("KEEL_WORKSPACE")
        .env_remove("KEEL_AGENT");
    command
}

impl Mcp {
    /// Starts the server on the data folder of `data` with `args` and does not speak to it yet.
    fn spawn(data: &TempDir, args: &[&str], envs: &[(&str, &str)]) -> Self {
        let mut command = keel_mcp(&dir(data));
        command
            .args(args)
            .envs(envs.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stderr_pipe = child.stderr.take().unwrap();
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&stderr);
        thread::spawn(move || {
            let mut chunk = [0_u8; 4096];
            while let Ok(read) = stderr_pipe.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                kept.lock().unwrap().extend_from_slice(&chunk[..read]);
            }
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            stderr,
            seen: Vec::new(),
            next: 1,
        }
    }

    /// Starts the server and completes the initialization.
    fn start(data: &TempDir) -> Self {
        let mut mcp = Self::spawn(data, &[], &[]);
        mcp.initialize();
        mcp
    }

    fn initialize(&mut self) -> Value {
        let result = self.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "keel-mcp-test", "version": "0"}
            }),
        );
        self.notify("notifications/initialized");
        result
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("standard input is open");
        let mut line = message.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": method}));
    }

    /// The next message the server wrote.
    fn receive(&mut self) -> Value {
        let line = match self.lines.recv_timeout(WAIT) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => panic!("the server said nothing for {WAIT:?}"),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the server closed its output: {}", self.stderr())
            }
        };
        self.seen.push(line.clone());
        serde_json::from_str(&line).unwrap_or_else(|error| {
            panic!("a line of standard output is not JSON ({error}): {line}")
        })
    }

    /// Sends a request and returns the whole answer message (`result` or `error`).
    fn answer(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let message = self.receive();
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    /// Sends a request and returns its `result`.
    fn request(&mut self, method: &str, params: &Value) -> Value {
        let answer = self.answer(method, params);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// Calls a tool and returns the `result` of the call.
    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        self.request("tools/call", &json!({"name": tool, "arguments": arguments}))
    }

    /// Calls a tool that has to answer, and returns its structured content.
    fn ok(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], false, "{tool} {arguments}: {result}");
        assert_eq!(
            result["content"][0]["text"]
                .as_str()
                .map(|text| serde_json::from_str::<Value>(text).unwrap()),
            Some(result["structuredContent"].clone()),
            "the first text block repeats the structured content"
        );
        result["structuredContent"].clone()
    }

    /// Calls a tool that has to be refused, and returns the refusal.
    fn refused(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], true, "{tool} {arguments}: {result}");
        let refusal = result["structuredContent"].clone();
        assert!(refusal["kind"].is_string(), "{refusal}");
        assert!(refusal["message"].is_string(), "{refusal}");
        refusal
    }

    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.stderr.lock().unwrap()).into_owned()
    }

    /// Closes standard input, waits for the process to end and returns its exit code. Everything
    /// it printed on standard output has to be protocol messages, which `seen` checks.
    fn close(&mut self) -> i32 {
        drop(self.stdin.take());
        let deadline = Instant::now() + WAIT;
        let code = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status.code().unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "the server did not end after its standard input was closed"
            );
            thread::sleep(Duration::from_millis(20));
        };
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(5)) {
            self.seen.push(line);
        }
        self.check_stdout();
        code
    }

    /// Every line of standard output is one JSON-RPC message.
    fn check_stdout(&self) {
        for line in &self.seen {
            let message: Value = serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("not JSON ({error}): {line:?}"));
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
            assert!(
                message.get("id").is_some() || message.get("method").is_some(),
                "{line}"
            );
        }
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        // A test that failed leaves the process to be ended here; the handle is this test's own.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// The text of the content blocks of a result after the first, which are its notes.
fn notes(result: &Value) -> Vec<String> {
    result["content"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|block| block["text"].as_str().unwrap().to_owned())
        .collect()
}

fn keys(page: &Value) -> Vec<String> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap().to_owned())
        .collect()
}

fn titles(page: &Value) -> BTreeSet<String> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect()
}

fn set(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

// ---- initialize and the tool list ---------------------------------------------------------------

#[test]
fn the_server_initializes_and_lists_its_read_tools() {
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

    let listed = mcp.request("tools/list", &json!({}));
    let tools = listed["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list_projects",
            "get_project",
            "list_tasks",
            "get_task",
            "list_children",
            "search",
            "list_workflows",
            "list_fields",
            "list_people",
            "list_views",
            "get_history",
            "get_activity",
        ]
    );
    for tool in tools {
        let name = &tool["name"];
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty()),
            "{name}"
        );
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{name}");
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

    // Another process writes three records, and the middle one is damaged while one follows it.
    let other = AuthorContext::new(
        "01900000-0000-7000-8000-000000000022".parse().unwrap(),
        Client::Cli,
    );
    let mut writer = Core::open(&workspace, CoreConfig::new(other)).unwrap();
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
    let path = segment(&workspace, peer);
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

    let first = mcp.call("list_projects", &json!({}));
    assert_eq!(first["isError"], false, "an answer is still given: {first}");
    assert_eq!(first["structuredContent"]["total"], 2);
    let told = notes(&first);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("note: the log of peer "), "{told:?}");
    assert!(
        told[0].contains(&format!("at byte {}", offsets[1])),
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

fn row_named<'a>(page: &'a Value, name_key: &str, name: &str) -> Option<&'a Value> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[name_key] == name)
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

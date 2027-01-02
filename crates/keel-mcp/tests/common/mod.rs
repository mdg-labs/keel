//! What the test files of `keel-mcp` share: a workspace made with `keel-core` as the app would,
//! and the built `keel-mcp` binary started on it as a process of its own, spoken to over its
//! standard input and output. The one place that starts the binary always sets `KEEL_DATA_DIR`
//! to the data folder of the test, so no test can run it on the real one.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keel_core::{
    AuthorContext, ChangedEntity, Client, Command, CompactionPolicy, Core, CoreConfig, FieldType,
    Filter, LocalDate, NewPerson, NodeId, NodeKind, PersonId, PersonKind, Place, Priority, Query,
    QueryResult, StatusId, ViewKind, ViewScope,
};
use serde_json::{Value, json};

#[path = "../../../keel-core/tests/common/temp_dir.rs"]
mod temp_dir;

pub use temp_dir::TempDir;

/// How long a test waits for the server to answer or to end.
pub const WAIT: Duration = Duration::from_secs(120);

// ---- the workspace of a test ------------------------------------------------------------------

pub fn human() -> AuthorContext {
    AuthorContext::new(
        "01900000-0000-7000-8000-000000000011".parse().unwrap(),
        Client::App,
    )
}

/// The data folder of a test: a folder inside its temporary directory, which need not exist.
pub fn dir(data: &TempDir) -> PathBuf {
    data.path("data")
}

pub fn folder(data: &TempDir, name: &str) -> PathBuf {
    dir(data).join("workspaces").join(name)
}

/// A new workspace called `name` in the data folder, made by the human.
pub fn create(data: &TempDir, name: &str) -> Core {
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

pub fn run(core: &mut Core, command: Command) -> Vec<ChangedEntity> {
    core.execute(&human(), command).unwrap().created
}

pub fn project(core: &mut Core, name: &str, key: &str) -> NodeId {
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

pub fn create_item(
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

pub fn item(core: &mut Core, kind: NodeKind, parent: NodeId, title: &str) -> NodeId {
    create_item(core, kind, parent, title, None, None, None)
}

pub fn person(core: &mut Core, name: &str) -> PersonId {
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
pub fn status(core: &Core, name: &str) -> StatusId {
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
pub struct Home {
    pub core: Core,
    pub keel: NodeId,
}

pub fn home(data: &TempDir) -> Home {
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
pub struct Mcp {
    pub child: Child,
    pub stdin: Option<ChildStdin>,
    pub lines: Receiver<String>,
    pub stderr: Arc<Mutex<Vec<u8>>>,
    /// The thread that collects standard error; `close` waits for it, so that what the process
    /// wrote is all in `stderr` once the process has ended.
    stderr_reader: Option<thread::JoinHandle<()>>,
    pub seen: Vec<String>,
    pub next: u64,
}

/// The one place that makes a `keel-mcp` process: it always has its own data folder, so no test
/// can run the binary on the real one, and it never inherits the workspace or the agent from the
/// environment of the test run.
pub fn keel_mcp(data: &Path) -> Process {
    let mut command = Process::new(env!("CARGO_BIN_EXE_keel-mcp"));
    command
        .env("KEEL_DATA_DIR", data)
        .env_remove("KEEL_WORKSPACE")
        .env_remove("KEEL_AGENT");
    command
}

impl Mcp {
    /// Starts the server on the data folder of `data` with `args` and does not speak to it yet.
    pub fn spawn(data: &TempDir, args: &[&str], envs: &[(&str, &str)]) -> Self {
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
        let stderr_reader = thread::spawn(move || {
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
            stderr_reader: Some(stderr_reader),
            seen: Vec::new(),
            next: 1,
        }
    }

    /// Starts the server and completes the initialization.
    pub fn start(data: &TempDir) -> Self {
        let mut mcp = Self::spawn(data, &[], &[]);
        mcp.initialize();
        mcp
    }

    pub fn initialize(&mut self) -> Value {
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

    pub fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("standard input is open");
        let mut line = message.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    pub fn notify(&mut self, method: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": method}));
    }

    /// The next message the server wrote.
    pub fn receive(&mut self) -> Value {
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
    pub fn answer(&mut self, method: &str, params: &Value) -> Value {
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
    pub fn request(&mut self, method: &str, params: &Value) -> Value {
        let answer = self.answer(method, params);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// Calls a tool and returns the `result` of the call.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        self.request("tools/call", &json!({"name": tool, "arguments": arguments}))
    }

    /// Sends every call at once, without waiting for an answer, and returns the answers as
    /// messages (`result` or `error`) in the order of the calls.
    pub fn pipelined(&mut self, calls: &[(&str, Value)]) -> Vec<Value> {
        let first = self.next;
        self.next += calls.len() as u64;
        for (at, (tool, arguments)) in calls.iter().enumerate() {
            self.send(&json!({
                "jsonrpc": "2.0", "id": first + at as u64, "method": "tools/call",
                "params": {"name": tool, "arguments": arguments}
            }));
        }
        let mut answers: Vec<Option<Value>> = vec![None; calls.len()];
        for _ in calls {
            let message = self.receive();
            let at = usize::try_from(message["id"].as_u64().expect("an answer has an ID") - first)
                .unwrap();
            assert!(answers[at].is_none(), "answered twice: {message}");
            answers[at] = Some(message);
        }
        answers.into_iter().map(Option::unwrap).collect()
    }

    /// Calls a tool that has to answer, and returns its structured content.
    pub fn ok(&mut self, tool: &str, arguments: &Value) -> Value {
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
    pub fn refused(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], true, "{tool} {arguments}: {result}");
        let refusal = result["structuredContent"].clone();
        assert!(refusal["kind"].is_string(), "{refusal}");
        assert!(refusal["message"].is_string(), "{refusal}");
        refusal
    }

    pub fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.stderr.lock().unwrap()).into_owned()
    }

    /// Closes standard input, waits for the process to end and for its standard error to be
    /// collected, and returns its exit code. Everything it printed on standard output has to be
    /// protocol messages, which `seen` checks.
    pub fn close(&mut self) -> i32 {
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
        if let Some(reader) = self.stderr_reader.take() {
            reader.join().expect("the standard error reader panicked");
        }
        self.check_stdout();
        code
    }

    /// Every line of standard output is one JSON-RPC message.
    pub fn check_stdout(&self) {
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
pub fn notes(result: &Value) -> Vec<String> {
    result["content"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|block| block["text"].as_str().unwrap().to_owned())
        .collect()
}

pub fn keys(page: &Value) -> Vec<String> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap().to_owned())
        .collect()
}

pub fn titles(page: &Value) -> BTreeSet<String> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect()
}

pub fn set(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// The tools of the server, as `tools/list` shows them: the reads, then the writes, then the
/// backup.
pub const READ_TOOLS: &[&str] = &[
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
];

pub const WRITE_TOOLS: &[&str] = &[
    "create_project",
    "rename_project",
    "delete_project",
    "restore_project",
    "create_task",
    "update_task",
    "set_description",
    "set_status",
    "set_assignees",
    "set_field_value",
    "move_task",
    "add_dependency",
    "remove_dependency",
    "delete_task",
    "restore_task",
];

pub const BACKUP_TOOL: &str = "back_up_workspace";

pub fn row_named<'a>(page: &'a Value, name_key: &str, name: &str) -> Option<&'a Value> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[name_key] == name)
}

/// Leaves the workspace folder `dir`, which nothing has open, with a damaged newest snapshot
/// that alone holds the project "Newer", and an older one that loads and holds the project
/// "Older". Returns the names of the damaged file and of the older one.
pub fn damage_newest_snapshot(dir: &Path) -> (String, String) {
    // A core that compacts after every command, which leaves one snapshot.
    let add = |name: &str, key: &str| {
        let compacting = CoreConfig::new(human()).with_compaction(CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        });
        let mut core = Core::open(dir, compacting).unwrap();
        project(&mut core, name, key);
    };
    let snapshot = || {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir.join("doc"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "bin"))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "a compaction leaves one snapshot: {found:?}"
        );
        found.remove(0)
    };
    add("Older", "OLD");
    let older = snapshot();
    let older_bytes = std::fs::read(&older).unwrap();
    add("Newer", "NEW");
    let newest = snapshot();
    assert_ne!(older, newest);
    std::fs::write(&older, older_bytes).unwrap();
    let mut bytes = std::fs::read(&newest).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    std::fs::write(&newest, bytes).unwrap();
    let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
    (name(&newest), name(&older))
}

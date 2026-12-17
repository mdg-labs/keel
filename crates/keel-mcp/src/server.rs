//! The MCP server: lists the read tools and runs a call on the workspace.
//!
//! # One session, one call at a time
//!
//! The server holds one open workspace, a [`Core`], for as long as it runs; every client of the
//! server shares it. A call runs on a thread of tokio's blocking pool, under one mutex, so the
//! core is used by one call at a time and a slow call (a large workspace, a lock another process
//! holds) never stops the server from reading the next message, answering `tools/list` or accepting
//! the next call: that one waits for the mutex.
//!
//! # Looking for other processes' changes
//!
//! The server is a peer of its own (ADR-0012) and the core starts no thread, so every call first
//! asks the core to take in what the other processes of the workspace (the app, `keel`) wrote
//! since the last call ([`Core::take_in_local_changes`]; idle, it takes about 0.3 ms). What that
//! can come to, and what the call does, so that an answer never hides it:
//!
//! * **The look fails** (the logs cannot be listed, a write after taking changes in fails, the
//!   core is closed): the call answers with a tool error that says the look failed, with the
//!   core's `kind` and its message, and reads nothing. A failure to look is not "nothing new":
//!   an answer from the document as it was would pass for current. Two cases follow. When the
//!   core opened the workspace again after the failure, the next call looks again. When it could
//!   not, the core is closed for good: every later call fails the same way until `keel-mcp` is
//!   started again, and the tool error says so.
//! * **A log of another process is damaged** (the core reports it once, by the call that finds
//!   it, and reads that log no further): the call that found it and every later call answer as
//!   usual and carry a note in the content of the result that names the log and where the
//!   reading stopped, since what that log holds after that point is missing from every answer
//!   from then on.
//! * **The changes were repaired** (normalization after a merge made commits of the system
//!   author, or could not make them): the call carries a note once. The answer is read after the
//!   repair.
//! * **The workspace is read-only** (a newer Keel migrated it, whether before the server opened
//!   it or while it ran): the answers are those of what this version understands, and every
//!   answer carries a note that says so while it holds.
//!
//! A note is a text block after the answer's JSON in the `content` of the result
//! (`note: ...`); the structured content stays the core's view type.
//!
//! # What the server writes
//!
//! No tool edits anything, and the server writes no person. What it writes itself is what the
//! core's open and look write, all of it commits of the system author except the files:
//!
//! * opening a workspace of this version or older runs the migrations of a document of an older
//!   schema version (`Store::open`, `migrate::run_pending`), rewrites a schema version register
//!   that a merge left below the version, and repairs the states a merge left
//!   (`normalize::run`); it also takes a peer slot with a log segment of its own, removes the
//!   temporary files an interrupted write left in `doc/`, and builds or catches up the index
//!   file, which is derived data;
//! * a call that takes in other processes' changes repairs, and rewrites the register, the same
//!   way ([`Core::take_in_local_changes`]);
//! * a workspace of a newer Keel is opened read-only, and nothing is written.
//!
//! Only the repairs are reported (a note on the call, or on standard error at the open); a
//! migration and a rewrite of the register are not.
//!
//! # Compaction
//!
//! The server opens with `CompactionPolicy::never()`. Besides what it writes above, it only
//! reads, so its own log does not grow, and a compaction needs the workspace lock exclusively,
//! which fails while any other process has the workspace open: a server that is idle for hours
//! would try again and again and make a command of its own wait for the lock. A long-lived
//! process that holds the workspace open keeps the app's own compaction waiting too, which the
//! app's compaction retries later; that comes with holding the workspace open and is the same for
//! a server that compacts.

use std::sync::{Arc, Mutex};

use keel_core::{Core, KeelError, LocalChanges, LogDamage};
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::ServerHandler;
use rmcp::handler::server::common::reject_cursor;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use serde_json::{Value, json};

use crate::read::{Op, Refusal, error_json, run};

/// The workspace this server holds open, and what it has to keep telling about it.
pub struct Session {
    core: Core,
    /// The logs of other processes that could not be read to the end: one entry per log, with
    /// the place where reading stopped. Reported by every answer from the call that found it on.
    damaged: Vec<LogDamage>,
}

impl Session {
    #[must_use]
    pub const fn new(core: Core) -> Self {
        Self {
            core,
            damaged: Vec::new(),
        }
    }

    /// Looks for the other processes' changes and runs the tool.
    pub fn call(&mut self, op: Op, arguments: Option<JsonObject>) -> CallToolResult {
        let looked = self.core.take_in_local_changes();
        self.respond(looked, op, arguments)
    }

    /// The result of a call, given what the look for other processes' changes came to.
    fn respond(
        &mut self,
        looked: Result<LocalChanges, KeelError>,
        op: Op,
        arguments: Option<JsonObject>,
    ) -> CallToolResult {
        let mut notes = Vec::new();
        let outcome = match looked {
            Err(error) => {
                let mut refusal = error_json(&error);
                if let Some(message) = refusal.get("message").and_then(Value::as_str) {
                    let restart = if self.core.peer_id().is_err() {
                        "; the workspace is closed for good, so every call fails until keel-mcp \
                         is restarted"
                    } else {
                        ""
                    };
                    refusal["message"] = json!(format!(
                        "could not look for the changes other processes made, so nothing was \
                         read: {message}{restart}"
                    ));
                }
                Err(refusal)
            }
            Ok(changes) => {
                self.note_changes(&changes, &mut notes);
                run(&self.core, op, arguments).map_err(|refusal: Refusal| refusal.json())
            }
        };
        self.note_standing(&mut notes);
        let mut result = match outcome {
            Ok(answer) => CallToolResult::structured(answer),
            Err(refusal) => CallToolResult::structured_error(refusal),
        };
        result.content.extend(
            notes
                .into_iter()
                .map(|note| ContentBlock::text(format!("note: {note}"))),
        );
        result
    }

    /// What the notes of this call say about the changes it took in; damage is also kept.
    fn note_changes(&mut self, changes: &LocalChanges, notes: &mut Vec<String>) {
        for damage in &changes.damage {
            match self
                .damaged
                .iter_mut()
                .find(|known| (known.peer, known.segment) == (damage.peer, damage.segment))
            {
                Some(known) => *known = damage.clone(),
                None => self.damaged.push(damage.clone()),
            }
        }
        let repaired = &changes.normalized;
        if repaired.commits > 0 {
            notes.push(format!(
                "taking in the changes of other processes repaired the workspace with {} \
                 commit(s) of the system author",
                repaired.commits
            ));
        }
        if let Some(error) = &repaired.error {
            notes.push(format!(
                "taking in the changes of other processes could not repair the workspace: {error}"
            ));
        }
    }

    /// What every answer says while it holds.
    fn note_standing(&self, notes: &mut Vec<String>) {
        for damage in &self.damaged {
            notes.push(format!(
                "the log of peer {} (segment {}) is damaged at byte {}: {}; what it holds from \
                 there on is not in any answer",
                damage.peer, damage.segment, damage.offset, damage.detail
            ));
        }
        if self.core.is_read_only() {
            notes.push(
                "this workspace was written by a newer Keel and is read-only here; what this \
                 version understands is shown, so an answer can lack what the newer version \
                 wrote"
                    .to_owned(),
            );
        }
    }
}

/// The `tools/call` of a session that the server cannot use any more: a call panicked while it
/// held the session.
fn unusable(detail: &str) -> CallToolResult {
    CallToolResult::structured_error(json!({
        "kind": "storage",
        "message": format!(
            "the workspace session cannot be used any more ({detail}); restart keel-mcp"
        ),
    }))
}

/// The handler `rmcp` runs: the session and what the server says about itself.
pub struct Server {
    session: Arc<Mutex<Session>>,
    instructions: String,
}

impl Server {
    /// A server over `core`. `identity` is the display name the core writes as ("Claude via
    /// MCP"), which the instructions tell the client.
    #[must_use]
    pub fn new(core: Core, identity: &str) -> Self {
        Self {
            session: Arc::new(Mutex::new(Session::new(core))),
            instructions: format!(
                "Keel is a local-first project manager. These tools read one workspace of \
                 projects, epics, tasks and subtasks as {identity}; none of them edits \
                 anything, and the server itself only migrates or repairs the workspace. Name a \
                 project by its key prefix (KEEL), name or ID and a task by its key (KEEL-7) or \
                 ID. A list answers one page, {{rows, total}} (or \
                 {{entries, total}}), so ask for the next page with offset when total is more \
                 than what came back. A refusal is a tool error with a kind and a message. A \
                 result can carry notes after its JSON (lines starting with \"note:\"); they \
                 say what could make an answer incomplete."
            ),
        }
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("keel-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(self.instructions.clone())
    }

    // The listing is static: the trait asks for a future, and nothing in it waits.
    #[allow(clippy::unused_async_trait_impl)]
    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        reject_cursor(request.as_ref())?;
        Ok(ListToolsResult::with_all_items(
            Op::ALL.into_iter().map(Op::definition).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let Some(op) = Op::by_name(&request.name) else {
            return Err(McpError::invalid_params(
                format!("there is no tool called {:?}", request.name),
                None,
            ));
        };
        let session = Arc::clone(&self.session);
        let arguments = request.arguments;
        let done = tokio::task::spawn_blocking(move || match session.lock() {
            Ok(mut session) => session.call(op, arguments),
            Err(_) => unusable("an earlier call failed unexpectedly"),
        })
        .await;
        Ok(match done {
            Ok(result) => result,
            Err(error) => unusable(&format!("this call failed unexpectedly: {error}")),
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use keel_core::{
        AgentIdentity, Client, CompactionPolicy, NewPerson, Normalized, choose_workspace,
    };
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf};

    use super::*;
    use crate::temp_dir::TempDir;

    /// A workspace "Home" in a data folder of `data`, opened as the MCP agent "Claude".
    fn open(data: &TempDir) -> Core {
        let folder = data.path("workspaces").join("Home");
        let creator = keel_core::AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        );
        drop(
            Core::create(
                &folder,
                "Home",
                &NewPerson {
                    display_name: "Ada".to_owned(),
                    email: None,
                },
                keel_core::CoreConfig::new(creator),
            )
            .unwrap(),
        );
        let summary = choose_workspace(&data.path(""), None).unwrap();
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        Core::open_as_agent_with(&summary, &identity, |config| {
            config.with_compaction(CompactionPolicy::never())
        })
        .unwrap()
    }

    fn texts(result: &CallToolResult) -> Vec<String> {
        result
            .content
            .iter()
            .map(|block| block.as_text().unwrap().text.clone())
            .collect()
    }

    fn damage(peer: u64, segment: u64, offset: u64) -> LogDamage {
        LogDamage {
            peer: keel_core::PeerId::new(peer),
            segment,
            offset,
            detail: "a record does not check out".to_owned(),
        }
    }

    fn changes(session: &Session, damage: Vec<LogDamage>, normalized: Normalized) -> LocalChanges {
        LocalChanges {
            changed: true,
            records: 1,
            version: session.core.version().unwrap(),
            normalized,
            damage,
        }
    }

    #[test]
    fn a_failed_look_is_an_error_and_reads_nothing() {
        let data = TempDir::new();
        let mut session = Session::new(open(&data));
        let result = session.respond(
            Err(KeelError::Storage("the logs cannot be listed".to_owned())),
            Op::ListProjects,
            None,
        );
        assert_eq!(result.is_error, Some(true));
        let refusal = result.structured_content.as_ref().unwrap();
        assert_eq!(refusal["kind"], "storage");
        let message = refusal["message"].as_str().unwrap();
        assert!(message.contains("could not look"), "{message}");
        assert!(message.contains("the logs cannot be listed"), "{message}");
        assert!(refusal.get("rows").is_none(), "{refusal}");
        // The next call looks again and answers.
        let answered = session.call(Op::ListProjects, None);
        assert_eq!(answered.is_error, Some(false));
    }

    #[test]
    fn a_closed_core_says_that_the_server_has_to_be_restarted() {
        let data = TempDir::new();
        let mut session = Session::new(open(&data));
        // The folder stops being a workspace, and a command that fails makes the core open it
        // again, which fails too.
        fs::remove_file(data.path("workspaces").join("Home").join("workspace.json")).unwrap();
        session.core.fail_next_command_after(1);
        let author = session.core.author();
        assert!(
            session
                .core
                .execute(
                    &author,
                    keel_core::Command::RenameWorkspace {
                        name: "Fails".to_owned()
                    }
                )
                .is_err()
        );
        for _ in 0..2 {
            let result = session.call(Op::ListProjects, None);
            assert_eq!(result.is_error, Some(true));
            let refusal = result.structured_content.as_ref().unwrap();
            assert_eq!(refusal["kind"], "storage");
            let message = refusal["message"].as_str().unwrap();
            assert!(message.contains("could not look"), "{message}");
            assert!(message.contains("restarted"), "{message}");
        }
    }

    #[test]
    fn damage_is_reported_by_every_answer_from_the_call_that_found_it_on() {
        let data = TempDir::new();
        let mut session = Session::new(open(&data));
        let looked = changes(&session, vec![damage(7, 0, 120)], Normalized::default());
        let first = session.respond(Ok(looked), Op::ListProjects, None);
        assert_eq!(first.is_error, Some(false));
        let notes = texts(&first);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].starts_with("note: the log of peer 7"), "{notes:?}");
        assert!(notes[1].contains("byte 120"), "{notes:?}");
        // Later calls find nothing new, and still say it.
        let later = session.call(Op::ListProjects, None);
        assert_eq!(texts(&later).len(), 2, "{:?}", texts(&later));
        // The same log damaged further on is one note, at the new place.
        let looked = changes(&session, vec![damage(7, 0, 300)], Normalized::default());
        let moved = session.respond(Ok(looked), Op::ListProjects, None);
        let notes = texts(&moved);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].contains("byte 300"), "{notes:?}");
    }

    #[test]
    fn a_repair_is_told_once_and_a_repair_that_failed_with_its_reason() {
        let data = TempDir::new();
        let mut session = Session::new(open(&data));
        let repaired = Normalized {
            commits: 2,
            ..Normalized::default()
        };
        let looked = changes(&session, Vec::new(), repaired);
        let first = session.respond(Ok(looked), Op::ListPeople, None);
        let notes = texts(&first);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].contains("2 commit(s)"), "{notes:?}");
        assert_eq!(texts(&session.call(Op::ListPeople, None)).len(), 1);
        let failed = Normalized {
            error: Some("the log cannot be appended to".to_owned()),
            ..Normalized::default()
        };
        let looked = changes(&session, Vec::new(), failed);
        let notes = texts(&session.respond(Ok(looked), Op::ListPeople, None));
        assert!(
            notes[1].contains("could not repair") && notes[1].contains("cannot be appended"),
            "{notes:?}"
        );
    }

    /// The client side of an in-process connection to a server.
    struct Wire {
        lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
        writer: WriteHalf<DuplexStream>,
    }

    impl Wire {
        async fn send(&mut self, message: Value) {
            let mut line = message.to_string();
            line.push('\n');
            self.writer.write_all(line.as_bytes()).await.unwrap();
            self.writer.flush().await.unwrap();
        }

        async fn receive(&mut self) -> Value {
            let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
                .await
                .expect("the server answers within a minute")
                .unwrap()
                .expect("the server keeps the connection open");
            serde_json::from_str(&line).unwrap()
        }
    }

    async fn connect(server: Server) -> (Wire, tokio::task::JoinHandle<()>) {
        let (client_end, server_end) = tokio::io::duplex(1 << 20);
        let running = tokio::spawn(async move {
            use rmcp::ServiceExt;
            let service = server.serve(server_end).await.unwrap();
            let _ = service.waiting().await;
        });
        let (read, writer) = tokio::io::split(client_end);
        let mut client = Wire {
            lines: BufReader::new(read).lines(),
            writer,
        };
        client
            .send(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05", "capabilities": {},
                    "clientInfo": {"name": "test", "version": "0"}
                }
            }))
            .await;
        let initialized = client.receive().await;
        assert_eq!(initialized["id"], 1, "{initialized}");
        client
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        (client, running)
    }

    /// Deliberately holds the session while it awaits: a call that is running on the core.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_that_waits_for_the_core_does_not_stop_the_server_reading() {
        let data = TempDir::new();
        let server = Server::new(open(&data), "Claude via MCP");
        let session = Arc::clone(&server.session);
        let (mut client, _running) = connect(server).await;

        // The core is busy with a call that has not finished.
        let busy = session.lock().unwrap();
        for id in [10, 11, 12, 13] {
            client
                .send(json!({
                    "jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": {"name": "list_projects", "arguments": {}}
                }))
                .await;
        }
        client
            .send(json!({"jsonrpc": "2.0", "id": 20, "method": "tools/list"}))
            .await;
        // The first thing the server says is the answer to the message that came after the
        // calls: none of them can have finished, they all wait for the core.
        let listed = client.receive().await;
        assert_eq!(listed["id"], 20, "{listed}");
        assert_eq!(
            listed["result"]["tools"].as_array().unwrap().len(),
            Op::ALL.len()
        );

        drop(busy);
        let mut answered = Vec::new();
        for _ in 0..4 {
            let answer = client.receive().await;
            assert_eq!(answer["result"]["isError"], false, "{answer}");
            answered.push(answer["id"].as_u64().unwrap());
        }
        answered.sort_unstable();
        assert_eq!(answered, [10, 11, 12, 13]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unknown_tool_is_a_protocol_error_and_the_server_goes_on() {
        let data = TempDir::new();
        let (mut client, _running) = connect(Server::new(open(&data), "Claude via MCP")).await;
        client
            .send(json!({
                "jsonrpc": "2.0", "id": 5, "method": "tools/call",
                "params": {"name": "create_task", "arguments": {}}
            }))
            .await;
        let refused = client.receive().await;
        assert_eq!(refused["id"], 5, "{refused}");
        assert!(
            refused["error"]["message"]
                .as_str()
                .unwrap()
                .contains("create_task")
        );
        client
            .send(json!({"jsonrpc": "2.0", "id": 6, "method": "tools/list"}))
            .await;
        assert_eq!(client.receive().await["id"], 6);
    }
}

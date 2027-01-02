//! The MCP server: lists the read and write tools and `back_up_workspace`, and runs a call on the
//! workspace.
//!
//! # One session, one call at a time, in the order the calls arrived
//!
//! The server holds one open workspace, a [`Core`], for as long as it runs; every client of the
//! server shares it. A call runs on a thread of tokio's blocking pool, under one mutex, so the
//! core is used by one call at a time, and a slow call (a large workspace, a lock another process
//! holds) never stops the server from reading the next message, answering `tools/list` or
//! accepting the next call: that one waits for its turn.
//!
//! `rmcp` handles every request in a task of its own, and tasks and mutexes keep no order, so
//! two writes a client sends one after the other without waiting for the first (create a project,
//! then rename it) could run the other way round. The one place that sees the requests in the
//! order they arrive is the transport, which reads them one at a time: [`Order`] wraps it
//! ([`Server::ordered`]), numbers every `tools/call` request as it is read and hands the number to
//! the handler with the request, and a call waits until every call before it is done. Reads and
//! writes share that order, so a read sent after a write sees it. What this rests on, and what
//! ends a turn:
//!
//! * A handler takes its call's number when it begins, and the call ends its turn when the
//!   handler returns, however it returns: an answer, a refusal, a panic of the call (the session
//!   is then unusable, see below, and the next calls answer so at once) or an unknown tool.
//! * Until a handler has taken a number, nothing is running for it, so the transport ends the
//!   number when the request is answered or cancelled: `rmcp` answers a request it refuses
//!   before a handler sees it (an unsupported protocol version in `_meta`, missing inline
//!   `_meta`), and the answer passes the transport on its way out; when the client cancelled that
//!   request first, `rmcp` drops the answer and the transport has seen the cancellation instead.
//!   Taking the number and ending it are one step, so a handler that comes after the end finds its
//!   turn over, runs nothing and answers that the call was cancelled, and a handler that took the
//!   number first keeps the turn until it returns, whatever is read after. A request that reuses
//!   the ID of one no handler has taken replaces it, and the older number ends.
//! * A request whose number the handler does not find (the server was not wrapped) is refused with
//!   a protocol error rather than run out of order.
//! * A turn that is waited for is waited for without a thread: only the call that has the turn
//!   uses one of the blocking pool.
//!
//! A message that is not a `tools/call` (`tools/list`, `ping`) takes no turn and is answered at
//! once.
//!
//! # A client that cancels
//!
//! `notifications/cancelled` for a call cancels the request in `rmcp` and drops the answer; it
//! does not stop a handler that is running. The transport reads the cancellation first (see
//! above). A call whose handler has not begun does not begin: its number ends at the
//! cancellation, and the handler answers a tool error that the call was cancelled (which `rmcp`
//! drops) and runs nothing. A call whose handler has begun waits for its turn as any other; if it
//! was cancelled by then it runs nothing, and one that has begun running, a write included, runs
//! to its end and is durable as every acknowledged command is, though its answer is dropped: the
//! client that cancelled it and wants to know reads the workspace. A cancellation for a request
//! that was answered or that nobody numbered changes nothing.
//!
//! A client that closes standard input does not stop the calls it sent before: `rmcp` goes on
//! running and answering them in order for up to 5 s after the input ends. What has not begun by
//! then does not run, and a call that is running is waited for up to `SHUTDOWN_WAIT` in `main`.
//!
//! # Looking for other processes' changes
//!
//! The server is a peer of its own (ADR-0012) and the core starts no thread, so every call first
//! asks the core to take in what the other processes of the workspace (the app, `keel`) wrote
//! since the last call ([`Core::take_in_local_changes`]; idle, it takes about 0.3 ms), and then
//! runs its tool, in one hold of the session, so that no other call comes between the two: a
//! write resolves its names and runs its command on the document as the look left it. What the
//! look can come to, and what the call does, so that an answer never hides it:
//!
//! * **The look fails** (the logs cannot be listed, a write after taking changes in fails, the
//!   core is closed): the call answers with a tool error that says the look failed, with the
//!   core's `kind` and its message, and runs nothing, a write included (but for a backup, below).
//!   A failure to look is not "nothing new": an answer from the document as it was would pass
//!   for current, and a write on it could put a task into a status another process deleted. Two
//!   cases follow. When the core opened the workspace again after the failure, the next call
//!   looks again. When it could not, the core is closed for good: every later call fails the same
//!   way until `keel-mcp` is started again, and the tool error says so.
//! * **The folder no longer gives back the document** the core holds (a snapshot removed or
//!   damaged from outside, ADR-0014, point 7): the core keeps the document in memory, read-only,
//!   and every answer carries its notice and says that `back_up_workspace` saves it. The call that
//!   finds the loss fails as above, unless it is `back_up_workspace`, which runs whatever the
//!   look came to (it reads the folder itself) and notes the failure: the core keeps the document
//!   in the very look that fails, and it must not take a second call to save it.
//! * **A log of another process is damaged** (the core reports it once, by the call that finds
//!   it, and reads that log no further; damage that was there when the server opened the
//!   workspace, or when the core opened it again after a failure, is reported once by the first
//!   call that looks successfully after that): the call that found it and every later call
//!   answer as usual and carry a note in the content of the result that names the log and where
//!   the reading stopped, since what that log holds after that point is missing from every answer
//!   from then on. A record that may still be landing is not damage and is read again by the
//!   next call.
//! * **A log of another process could not be read** (an I/O error, which the core marks as
//!   retryable and reads again at the next call): only the call that met the error carries a
//!   note for it. The note is not kept: if the next call meets the error again it carries the
//!   note again, and if it reads the log, nothing more is said.
//! * **The changes were repaired** (normalization after a merge made commits of the system
//!   author, or could not make them): the call carries a note once. The answer is read after the
//!   repair.
//! * **The workspace is read-only** (a newer Keel migrated it, whether before the server opened
//!   it or while it ran; an older Keel had it open for writing when the server opened it with
//!   migrations pending; or its newest snapshot is damaged or of another workspace and it was
//!   opened from an older one, when the server started or when it read the workspace again): the answers of the read tools
//!   are those of what this version understands and loaded, every write tool answers the core's
//!   `read_only` error, and every answer carries a note that says so while it holds. For a
//!   passed-over snapshot the note names the file and says that changes made after the older one
//!   may be missing.
//!
//! A note is a text block after the answer's JSON in the `content` of the result
//! (`note: ...`); the structured content stays the answer of the tool.
//!
//! # What the server writes
//!
//! `back_up_workspace` (`backup`) writes a new file in `backups/<workspace id>/` of the data
//! folder and nothing in the workspace.
//!
//! What a client changes, it changes through a write tool, which runs one core command as the
//! agent (`write`), so every change is a commit of the agent's person: "Claude via MCP", kind
//! agent, client `mcp`. The core writes that person in a commit of its own just before the first
//! command that changes the document (it stays if that command's commit then fails); a read, a
//! refused call and a call that changes nothing make no commit of the agent's. Beyond the tools,
//! the server writes what the core's open and look write, all of it commits of the system
//! author except the files:
//!
//! * opening a workspace of this version or older runs the migrations of a document of an older
//!   schema version (`Store::open`, `migrate::run_pending`), after writing a backup of the
//!   document as it was to `backups/` in the data folder, outside the workspace folder; it
//!   rewrites a schema version register that a merge left below the version, and repairs the
//!   states a merge left (`normalize::run`); it also takes a peer slot with a log segment of its
//!   own, removes the temporary files an interrupted write left in `doc/`, and builds or catches
//!   up the index file, which is derived data; an open that is read-only (the last point below)
//!   does none of this;
//! * a call that takes in other processes' changes repairs, and rewrites the register, the same
//!   way ([`Core::take_in_local_changes`]);
//! * a workspace of a newer Keel, one an older Keel holds back from being migrated, or one
//!   whose newest snapshot is damaged or of another workspace while an older one loads, is opened
//!   read-only, and nothing is written.
//!
//! Only the repairs are reported (a note on the call, or on standard error at the open); a
//! migration and a rewrite of the register are not.
//!
//! # Compaction
//!
//! The server opens with the core's default `CompactionPolicy`: its writes grow its own log, and
//! a process that stays open for a working session would otherwise leave that log to the next
//! one. After an acknowledged command the core compacts once the log holds 1,000 records or
//! 8 MiB (ADR-0014, point 4), and a compaction that cannot run or fails never fails the command
//! (its result is not part of the command's). What it costs here: a compaction needs the
//! workspace lock exclusively, which fails while any other process has the workspace open (the
//! usual case, with the app running), but for one that stands aside: a process held back by an
//! older writer, or read-only on a newer document, holds no share of `workspace.lock` between
//! calls and holds `held-back.lock` (ADR-0014, point 7). Every call can make the attempt, a read
//! too: the core checks whether the log is due after every command and after taking in other
//! processes' changes, and the records it took in count towards the threshold, so with the app
//! writing more calls pay than the server's own writes would bring. An attempt waits up to
//! 250 ms for the lock, so that call and the calls behind it answer that much later; a compaction
//! that loses the lock in the gap between its work and taking its share back can wait up to 5 s
//! for it. A refused attempt is repeated after the log has grown by a quarter of the record
//! threshold. A process that opens the workspace while a compaction runs waits for it (up to
//! 2 s). With the server alone on the workspace the attempt succeeds and the log stays short. The
//! `keel` command, which runs once and ends, never compacts, since it would pay the wait on
//! every call.
//!
//! A long-lived process that holds the workspace open keeps the app's own compaction waiting
//! too, unless it stands aside; the app tries again later. That comes with holding the workspace
//! open and is the same whatever this server's policy.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use keel_core::{Core, KeelError, LocalChanges, LogDamage};
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::ServerHandler;
use rmcp::handler::server::common::reject_cursor;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientNotification, ClientRequest,
    ContentBlock, Implementation, JsonObject, JsonRpcMessage, ListToolsResult,
    PaginatedRequestParams, RequestId, ServerCapabilities, ServerConfig, Tool as ToolDefinition,
};
use rmcp::service::{RequestContext, RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::{IntoTransport, Transport};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::backup;
use crate::read::{self, Refusal, error_json};
use crate::write;

/// What a note on a damaged snapshot says to do in this server, after the core's notice.
const SAVE_HINT: &str = "With keel-mcp, a workspace that is kept in memory only is saved with the \
     back_up_workspace tool, which has to be called before keel-mcp ends; restore the file, with \
     keel-mcp and the app closed, with `keel workspace restore <path> --set-aside-existing` (and the \
     KEEL_DATA_DIR keel-mcp has, if it has one)";

/// Every tool of the server: the reads, then the writes, then the backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Read(read::Op),
    Write(write::Op),
    Backup,
}

impl From<read::Op> for Tool {
    fn from(op: read::Op) -> Self {
        Self::Read(op)
    }
}

impl From<write::Op> for Tool {
    fn from(op: write::Op) -> Self {
        Self::Write(op)
    }
}

impl Tool {
    /// The tools in the order `tools/list` shows them.
    pub fn all() -> impl Iterator<Item = Self> {
        read::Op::ALL
            .into_iter()
            .map(Self::Read)
            .chain(write::Op::ALL.into_iter().map(Self::Write))
            .chain([Self::Backup])
    }

    #[must_use]
    pub fn by_name(name: &str) -> Option<Self> {
        Self::all().find(|tool| tool.name() == name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read(op) => op.name(),
            Self::Write(op) => op.name(),
            Self::Backup => backup::NAME,
        }
    }

    #[must_use]
    pub fn definition(self) -> ToolDefinition {
        match self {
            Self::Read(op) => op.definition(),
            Self::Write(op) => op.definition(),
            Self::Backup => backup::definition(),
        }
    }
}

/// The workspace this server holds open, and what it has to keep telling about it.
pub struct Session {
    core: Core,
    /// Where `back_up_workspace` writes: `backups/<workspace id>` of the data folder.
    backups: PathBuf,
    /// The logs of other processes that are read no further: one entry per log, with the place
    /// where reading stopped. Reported by every answer from the call that found it on (the core
    /// hands over the damage its open found with the first successful look). A log
    /// that could not be read and is read again by the next call is not kept.
    damaged: Vec<LogDamage>,
}

impl Session {
    #[must_use]
    pub const fn new(core: Core, backups: PathBuf) -> Self {
        Self {
            core,
            backups,
            damaged: Vec::new(),
        }
    }

    /// Looks for the other processes' changes and runs the tool, in this one call.
    pub fn call(&mut self, tool: impl Into<Tool>, arguments: Option<JsonObject>) -> CallToolResult {
        let looked = self.core.take_in_local_changes();
        self.respond(looked, tool.into(), arguments)
    }

    /// The result of a call, given what the look for other processes' changes came to.
    fn respond(
        &mut self,
        looked: Result<LocalChanges, KeelError>,
        tool: impl Into<Tool>,
        arguments: Option<JsonObject>,
    ) -> CallToolResult {
        let tool = tool.into();
        let mut notes = Vec::new();
        let outcome = match (looked, tool) {
            (Err(error), Tool::Read(_) | Tool::Write(_)) => Err(self.not_looked(&error)),
            (looked, tool) => {
                match looked {
                    Ok(changes) => self.note_changes(&changes, &mut notes),
                    Err(error) => notes.push(format!(
                        "could not look for the changes other processes made before the backup, \
                         which reads the workspace folder itself: {error}"
                    )),
                }
                let ran = match tool {
                    Tool::Read(op) => read::run(&self.core, op, arguments),
                    Tool::Write(op) => write::run(&mut self.core, op, arguments),
                    Tool::Backup => backup::run(&mut self.core, &self.backups, arguments),
                };
                ran.map_err(|refusal: Refusal| refusal.json())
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

    /// The refusal of a call that was not run because the look for other processes' changes
    /// failed.
    fn not_looked(&self, error: &KeelError) -> Value {
        let mut refusal = error_json(error);
        if let Some(message) = refusal.get("message").and_then(Value::as_str) {
            let restart = if self.core.peer_id().is_err() {
                "; the workspace is closed for good, so every call fails until keel-mcp is \
                 restarted"
            } else {
                ""
            };
            refusal["message"] = json!(format!(
                "could not look for the changes other processes made, so the call was not run: \
                 {message}{restart}"
            ));
        }
        refusal
    }

    /// What the notes of this call say about the changes it took in; damage that stops the
    /// reading of a log is also kept.
    fn note_changes(&mut self, changes: &LocalChanges, notes: &mut Vec<String>) {
        for damage in &changes.damage {
            if damage.retryable {
                notes.push(format!(
                    "the log of peer {} (segment {}) could not be read: {}; what it holds from \
                     byte {} on is not in this answer, and the next call reads it again",
                    damage.peer, damage.segment, damage.detail, damage.offset
                ));
                continue;
            }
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
        if let Some(notice) = self.core.damaged_snapshot_notice() {
            notes.push(format!("{notice}. {SAVE_HINT}"));
        } else if let Some(notice) = self.core.older_writer_notice() {
            notes.push(notice);
        } else if self.core.is_read_only() {
            notes.push(
                "this workspace was written by a newer Keel and is read-only here; what this \
                 version understands is shown, so an answer can lack what the newer version \
                 wrote"
                    .to_owned(),
            );
        }
    }
}

/// The answer to a call that was cancelled before it began; `rmcp` drops it.
fn cancelled() -> CallToolResponse {
    CallToolResult::structured_error(json!({
        "kind": "cancelled",
        "message": "the client cancelled this call before it began, so nothing was run",
    }))
    .into()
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

/// The number of a `tools/call` request, in the order the transport read the requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ticket(u64);

/// The order in which the `tools/call` requests were read, and whose turn it is.
///
/// A request is numbered when the transport reads it ([`Ordered`]); its call waits until it is
/// the call with the lowest number that has not ended. A number that ends out of turn is
/// remembered until the turn gets to it. A handler takes its number (claims it) when it begins;
/// until then the transport ends the number if the request is answered or cancelled, since no
/// handler may come for it, and a handler that comes anyway finds the number over.
pub struct Order {
    state: Mutex<OrderState>,
    /// The number whose turn it is.
    turn: watch::Sender<u64>,
}

#[derive(Default)]
struct OrderState {
    /// The next number to give.
    next: u64,
    /// The number whose turn it is: every number below it has ended.
    current: u64,
    /// The numbers that ended before their turn.
    ended: BTreeSet<u64>,
    /// The numbers of the requests that were read and that no handler has claimed, by request
    /// ID.
    open: HashMap<RequestId, u64>,
}

impl Order {
    fn new() -> Self {
        Self {
            state: Mutex::new(OrderState::default()),
            turn: watch::channel(0).0,
        }
    }

    fn state(&self) -> MutexGuard<'_, OrderState> {
        // The state is a few integers that every step leaves whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Numbers the request `id` that was just read. A request that reuses the ID of one no
    /// handler has claimed yet replaces it, as it does in `rmcp`, and the older number ends.
    fn issue(&self, id: RequestId) -> Ticket {
        let mut state = self.state();
        let number = state.next;
        state.next += 1;
        if let Some(older) = state.open.insert(id, number) {
            self.end_number(&mut state, older);
        }
        Ticket(number)
    }

    /// The handler of the request `id` begins. `false` when the number is over already (the
    /// request was cancelled, or answered, before the handler began): nothing may be run then.
    /// Otherwise the number is the handler's until [`Order::end`], and an answer or a
    /// cancellation of the request no longer touches it. Checking and claiming are one step
    /// under the lock.
    fn claim(&self, ticket: Ticket, id: &RequestId) -> bool {
        let mut state = self.state();
        if ticket.0 < state.current || state.ended.contains(&ticket.0) {
            return false;
        }
        if state.open.get(id) == Some(&ticket.0) {
            state.open.remove(id);
        }
        true
    }

    /// Ends the turn of a call that has claimed its number.
    fn end(&self, ticket: Ticket) {
        let mut state = self.state();
        self.end_number(&mut state, ticket.0);
    }

    /// The request `id` is answered or cancelled: if no handler has claimed its number, none
    /// will run it, and the number ends now.
    fn end_unclaimed(&self, id: &RequestId) {
        let mut state = self.state();
        if let Some(number) = state.open.remove(id) {
            self.end_number(&mut state, number);
        }
    }

    fn end_number(&self, state: &mut OrderState, number: u64) {
        if number < state.current || !state.ended.insert(number) {
            return;
        }
        let mut current = state.current;
        while state.ended.remove(&current) {
            current += 1;
        }
        state.current = current;
        self.turn.send_replace(current);
    }

    /// Waits until every call before `ticket` has ended.
    async fn wait_for(&self, ticket: Ticket) -> Result<(), watch::error::RecvError> {
        let mut turn = self.turn.subscribe();
        turn.wait_for(|current| *current >= ticket.0)
            .await
            .map(|_| ())
    }
}

/// A transport that numbers the `tools/call` requests it reads (see [`Order`]) and tells the order
/// when a request is answered or cancelled. It passes everything else on as it is.
pub struct Ordered<T> {
    inner: T,
    order: Arc<Order>,
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for Ordered<T> {
    type Error = T::Error;

    fn name() -> Cow<'static, str> {
        T::name()
    }

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        match &item {
            JsonRpcMessage::Response(response) => self.order.end_unclaimed(&response.id),
            JsonRpcMessage::Error(error) => {
                if let Some(id) = &error.id {
                    self.order.end_unclaimed(id);
                }
            }
            JsonRpcMessage::Request(_) | JsonRpcMessage::Notification(_) => {}
        }
        self.inner.send(item)
    }

    fn receive(&mut self) -> impl Future<Output = Option<RxJsonRpcMessage<RoleServer>>> + Send {
        let order = Arc::clone(&self.order);
        let received = self.inner.receive();
        async move {
            let mut message = received.await;
            match &mut message {
                Some(JsonRpcMessage::Request(request)) => {
                    if let ClientRequest::CallToolRequest(call) = &mut request.request {
                        let ticket = order.issue(request.id.clone());
                        call.extensions.insert(ticket);
                    }
                }
                // Read here, in the order of the stream, before `rmcp` acts on it: `rmcp` drops
                // the answer to a request it was told to cancel, which would end no number.
                Some(JsonRpcMessage::Notification(notification)) => {
                    if let ClientNotification::CancelledNotification(cancelled) =
                        &notification.notification
                        && let Some(id) = &cancelled.params.request_id
                    {
                        order.end_unclaimed(id);
                    }
                }
                _ => {}
            }
            message
        }
    }

    fn close(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.inner.close()
    }
}

/// A call's place in the order, from the moment its handler claimed it until the call ends:
/// dropping it ends the turn, whatever the call did.
struct Turn {
    order: Arc<Order>,
    ticket: Ticket,
}

impl Turn {
    /// The turn of the call `ticket` of the request `id`, or `None` when its number is over
    /// already.
    fn claim(order: &Arc<Order>, ticket: Ticket, id: &RequestId) -> Option<Self> {
        order.claim(ticket, id).then(|| Self {
            order: Arc::clone(order),
            ticket,
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.order.end(self.ticket);
    }
}

/// The handler `rmcp` runs: the session and what the server says about itself.
pub struct Server {
    session: Arc<Mutex<Session>>,
    order: Arc<Order>,
    instructions: String,
}

impl Server {
    /// A server over `core`. `identity` is the display name the core writes as ("Claude via
    /// MCP"), which the instructions tell the client; `backups` is the folder
    /// `back_up_workspace` writes to.
    #[must_use]
    pub fn new(core: Core, identity: &str, backups: PathBuf) -> Self {
        Self {
            session: Arc::new(Mutex::new(Session::new(core, backups))),
            order: Arc::new(Order::new()),
            instructions: format!(
                "Keel is a local-first project manager. These tools read and change one \
                 workspace of projects, epics, tasks and subtasks as {identity}. Name a project \
                 by its key prefix (KEEL), name or ID and a task by its key (KEEL-7) or ID. A \
                 list answers one page, {{rows, total}} (or {{entries, total}}), so ask for the \
                 next page with offset when total is more than what came back. The tools that \
                 change something (create_*, update_task, set_*, move_task, rename_project, \
                 add_dependency, remove_dependency, delete_*, restore_*) each run one command \
                 and answer {{changed, action, kind, key, id, version}} and the project or task as the read tools show it; changed \
                 is false when it was already so. Deletes are soft, and so is remove_dependency: \
                 the answer names the restore tool (add_dependency for a removed dependency). \
                 set_description and set_assignees replace the whole text or set, so read the task with get_task right before. Calls run in the order they were \
                 sent. A refusal is a tool error with a kind and a message, and a refused call \
                 changes no project or task, except a tool error that carries \"changed\": true (the \
                 change was made and the call must not be repeated) and one of kind outcome_unknown, \
                 which carries no \"changed\" (the change may have been made: read the project or \
                 task before repeating the call). A result can carry notes after its \
                 JSON (lines starting with \"note:\"); they say what could make an answer \
                 incomplete. When a note says the workspace is kept in memory only, call \
                 back_up_workspace before the session ends: what keel-mcp holds is lost with it \
                 otherwise. \
                 An argument that is null counts as left out, except the value of \
                 set_field_value, where null clears the field."
            ),
        }
    }

    /// `io` (standard input and output, or any stream) as the transport this server has to be
    /// served on: it numbers the calls in the order it reads them, which the server runs them in.
    /// A server served on a transport this did not make refuses every call.
    pub fn ordered<E, A, T>(
        &self,
        io: T,
    ) -> Ordered<impl Transport<RoleServer, Error = E> + use<E, A, T>>
    where
        T: IntoTransport<RoleServer, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        Ordered {
            inner: io.into_transport(),
            order: Arc::clone(&self.order),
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
            Tool::all().map(Tool::definition).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let Some(ticket) = context.extensions.get::<Ticket>().copied() else {
            return Err(McpError::internal_error(
                "the server did not see this call arrive, so it cannot say where in the order of \
                 calls it belongs; it ran nothing",
                None,
            ));
        };
        // From here on the call ends its turn whenever it returns. A number that is over (the
        // request was cancelled before this handler began) runs nothing.
        let Some(turn) = Turn::claim(&self.order, ticket, &context.id) else {
            return Ok(cancelled());
        };
        let Some(tool) = Tool::by_name(&request.name) else {
            return Err(McpError::invalid_params(
                format!("there is no tool called {:?}", request.name),
                None,
            ));
        };
        if self.order.wait_for(ticket).await.is_err() {
            return Ok(unusable("the order of calls was lost").into());
        }
        if context.ct.is_cancelled() {
            return Ok(cancelled());
        }
        let session = Arc::clone(&self.session);
        let arguments = request.arguments;
        let done = tokio::task::spawn_blocking(move || match session.lock() {
            Ok(mut session) => session.call(tool, arguments),
            Err(_) => unusable("an earlier call failed unexpectedly"),
        })
        .await;
        drop(turn);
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
    use crate::read::Op;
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

    fn session(data: &TempDir) -> Session {
        Session::new(open(data), data.path("backups"))
    }

    fn server(core: Core, data: &TempDir) -> Server {
        Server::new(core, "Claude via MCP", data.path("backups"))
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
            retryable: false,
        }
    }

    fn unreadable(peer: u64, segment: u64, offset: u64) -> LogDamage {
        LogDamage {
            detail: "access is denied".to_owned(),
            retryable: true,
            ..damage(peer, segment, offset)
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

    /// A workspace "Home" under `data` of the document schema before this build's, which an older
    /// `keel-mcp` has open for writing: it holds the workspace lock and the lock of its peer slot,
    /// for as long as the returned files live.
    fn held_by_an_older_build(data: &std::path::Path) -> [std::fs::File; 2] {
        let dir = data.join("workspaces").join("Home");
        let slot = dir.join("doc").join("updates").join("12345");
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::write(
            dir.join("workspace.json"),
            r#"{"format_version":1,"workspace_id":"01900000-0000-7000-8000-000000000001","created_at":1}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../keel-store/tests/fixtures/schema-v4.bin"
            )),
        )
        .unwrap();
        std::fs::write(
            slot.join("owner"),
            "mcp\n01900000-0000-7000-8000-000000000011\n",
        )
        .unwrap();
        let lock = |path: std::path::PathBuf| {
            std::fs::File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)
                .unwrap()
        };
        let held = [
            lock(dir.join("workspace.lock")),
            lock(slot.join("peer.lock")),
        ];
        held[0].lock_shared().unwrap();
        held[1].lock().unwrap();
        held
    }

    #[test]
    fn a_workspace_an_older_build_holds_is_noted_at_the_open_and_on_every_answer() {
        let data = TempDir::new();
        let _older = held_by_an_older_build(&data.path("data"));
        let summary = choose_workspace(&data.path("data"), None).unwrap();
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let core = Core::open_as_agent(&summary, &identity).unwrap();

        let opened = crate::notes(&core);
        assert_eq!(opened.len(), 1, "{opened:?}");
        assert!(opened[0].contains("older Keel (keel-mcp)"), "{opened:?}");
        let answered =
            Session::new(core, data.path("data").join("backups")).call(Op::ListProjects, None);
        let notes = texts(&answered);
        assert!(
            notes[1].starts_with("note: an older Keel (keel-mcp)"),
            "{notes:?}"
        );
    }

    #[test]
    fn a_failed_look_is_an_error_and_reads_nothing() {
        let data = TempDir::new();
        let mut session = session(&data);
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
        let mut session = session(&data);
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
        let mut session = session(&data);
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
    fn a_log_that_could_not_be_read_is_noted_by_the_call_that_met_it_and_not_kept() {
        let data = TempDir::new();
        let mut session = session(&data);
        let looked = changes(&session, vec![unreadable(7, 0, 120)], Normalized::default());
        let first = session.respond(Ok(looked), Op::ListProjects, None);
        assert_eq!(first.is_error, Some(false));
        let notes = texts(&first);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            notes[1].starts_with("note: the log of peer 7")
                && notes[1].contains("access is denied"),
            "{notes:?}"
        );
        assert!(notes[1].contains("reads it again"), "{notes:?}");
        // The next call read the log, or meets the error again and says so itself.
        let later = session.call(Op::ListProjects, None);
        assert_eq!(texts(&later).len(), 1, "{:?}", texts(&later));
        let looked = changes(&session, vec![unreadable(7, 0, 120)], Normalized::default());
        let again = session.respond(Ok(looked), Op::ListProjects, None);
        assert_eq!(texts(&again).len(), 2, "{:?}", texts(&again));
        assert_eq!(texts(&session.call(Op::ListProjects, None)).len(), 1);
        // Damage that stops the reading of a log is kept next to it.
        let looked = changes(
            &session,
            vec![unreadable(7, 0, 120), damage(8, 0, 40)],
            Normalized::default(),
        );
        let both = session.respond(Ok(looked), Op::ListProjects, None);
        assert_eq!(texts(&both).len(), 3, "{:?}", texts(&both));
        assert_eq!(texts(&session.call(Op::ListProjects, None)).len(), 2);
    }

    #[test]
    fn a_repair_is_told_once_and_a_repair_that_failed_with_its_reason() {
        let data = TempDir::new();
        let mut session = session(&data);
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
            let transport = server.ordered(server_end);
            let service = server.serve(transport).await.unwrap();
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
        let server = server(open(&data), &data);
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
            Tool::all().count()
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
        let (mut client, _running) = connect(server(open(&data), &data)).await;
        client
            .send(json!({
                "jsonrpc": "2.0", "id": 5, "method": "tools/call",
                "params": {"name": "delete_everything", "arguments": {}}
            }))
            .await;
        let refused = client.receive().await;
        assert_eq!(refused["id"], 5, "{refused}");
        assert!(
            refused["error"]["message"]
                .as_str()
                .unwrap()
                .contains("delete_everything")
        );
        client
            .send(json!({"jsonrpc": "2.0", "id": 6, "method": "tools/list"}))
            .await;
        assert_eq!(client.receive().await["id"], 6);
    }

    fn ids(count: i64) -> Vec<RequestId> {
        (0..count).map(RequestId::Number).collect()
    }

    fn current(order: &Order) -> u64 {
        *order.turn.borrow()
    }

    #[test]
    fn a_turn_passes_to_the_next_call_however_the_one_before_it_ended() {
        let order = Order::new();
        let ids = ids(5);
        let tickets: Vec<Ticket> = ids.iter().cloned().map(|id| order.issue(id)).collect();
        assert_eq!(
            tickets.iter().map(|t| t.0).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4]
        );
        assert_eq!(current(&order), 0);

        // The third request is answered without reaching a handler: its turn is not waited for.
        order.end_unclaimed(&ids[2]);
        assert_eq!(current(&order), 0);
        assert!(order.claim(tickets[0], &ids[0]));
        order.end(tickets[0]);
        assert_eq!(current(&order), 1);
        assert!(order.claim(tickets[1], &ids[1]));
        order.end(tickets[1]);
        assert_eq!(
            current(&order),
            3,
            "the turn of the refused request is skipped"
        );

        // Ending a turn twice, or answering a call that has ended, changes nothing.
        order.end(tickets[1]);
        order.end_unclaimed(&ids[1]);
        order.end_unclaimed(&ids[2]);
        assert_eq!(current(&order), 3);
        // A request that is cancelled before its handler comes ends its turn, and the handler
        // that comes after finds it over and has nothing to run.
        order.end_unclaimed(&ids[3]);
        assert_eq!(current(&order), 4);
        assert!(!order.claim(tickets[3], &ids[3]));
        assert!(!order.claim(tickets[2], &ids[2]));
        assert!(order.claim(tickets[4], &ids[4]));
        order.end(tickets[4]);
        assert_eq!(current(&order), 5);
        assert!(order.state().open.is_empty() && order.state().ended.is_empty());
    }

    #[test]
    fn a_cancellation_or_an_answer_touches_a_request_only_until_its_handler_claims_it() {
        let order = Order::new();
        let ids = ids(4);
        let tickets: Vec<Ticket> = ids.iter().cloned().map(|id| order.issue(id)).collect();
        // A handler that has claimed its number keeps the turn: the cancellation of its request
        // and an answer for its ID end nothing.
        assert!(order.claim(tickets[0], &ids[0]));
        order.end_unclaimed(&ids[0]);
        assert_eq!(current(&order), 0);
        // A cancellation of an ID nobody numbered, or of one that is over, changes nothing.
        order.end_unclaimed(&RequestId::Number(999));
        assert_eq!(current(&order), 0);
        order.end(tickets[0]);
        assert_eq!(current(&order), 1);
        order.end_unclaimed(&ids[0]);
        assert_eq!(current(&order), 1);
        // Cancelled twice is cancelled once.
        order.end_unclaimed(&ids[1]);
        order.end_unclaimed(&ids[1]);
        assert_eq!(current(&order), 2);
        // A request that reuses the ID of one nobody has claimed replaces it: the older number
        // ends, so that nothing waits for a handler that cannot be told apart.
        let again = order.issue(ids[2].clone());
        assert_eq!(again.0, 4);
        assert_eq!(current(&order), 3, "the number replaced is over");
        assert!(!order.claim(tickets[2], &ids[2]));
        assert!(order.claim(tickets[3], &ids[3]));
        order.end(tickets[3]);
        assert_eq!(current(&order), 4);
        order.end_unclaimed(&ids[2]);
        assert_eq!(current(&order), 5);
        assert!(order.state().open.is_empty() && order.state().ended.is_empty());
    }

    #[tokio::test]
    async fn a_call_waits_for_every_call_before_it_and_only_for_those() {
        let order = Arc::new(Order::new());
        let ids = ids(3);
        let tickets: Vec<Ticket> = ids.iter().cloned().map(|id| order.issue(id)).collect();
        order.wait_for(tickets[0]).await.unwrap();

        let waiting = {
            let order = Arc::clone(&order);
            let ticket = tickets[2];
            tokio::spawn(async move { order.wait_for(ticket).await.unwrap() })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "the call before it has not ended");
        // The call in the middle ends first, which is not the turn of the third yet.
        order.end(tickets[1]);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "the first call has not ended");
        order.end(tickets[0]);
        tokio::time::timeout(Duration::from_secs(60), waiting)
            .await
            .expect("the turn comes")
            .unwrap();
    }

    fn call_message(id: u64, tool: &str, arguments: &Value) -> Value {
        json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}
        })
    }

    /// A workspace with the project KEEL, made by the agent itself.
    fn with_project(data: &TempDir) -> Core {
        let mut core = open(data);
        let author = core.author();
        core.execute(
            &author,
            keel_core::Command::CreateProject {
                name: "Keel".to_owned(),
                key_prefix: "KEEL".to_owned(),
                workflow: None,
            },
        )
        .unwrap();
        core
    }

    /// Deliberately holds the session while it awaits: calls that wait for the core.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_the_client_cancelled_before_it_began_does_not_begin() {
        let data = TempDir::new();
        let server = server(with_project(&data), &data);
        let session = Arc::clone(&server.session);
        let (mut client, _running) = connect(server).await;

        let busy = session.lock().unwrap();
        client
            .send(call_message(
                10,
                "rename_project",
                &json!({"project": "KEEL", "name": "First"}),
            ))
            .await;
        client
            .send(call_message(
                11,
                "rename_project",
                &json!({"project": "KEEL", "name": "Second"}),
            ))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": {"requestId": 11, "reason": "changed my mind"}
            }))
            .await;
        // The server has read the cancellation once it answers what came after it.
        client
            .send(json!({"jsonrpc": "2.0", "id": 20, "method": "tools/list"}))
            .await;
        assert_eq!(client.receive().await["id"], 20);
        drop(busy);

        // The first call, which had been read before, is answered; the second never began and
        // its answer is not sent.
        let first = client.receive().await;
        assert_eq!(first["id"], 10, "{first}");
        assert_eq!(first["result"]["isError"], false, "{first}");
        client
            .send(call_message(30, "get_project", &json!({"project": "KEEL"})))
            .await;
        client
            .send(json!({"jsonrpc": "2.0", "id": 31, "method": "tools/list"}))
            .await;
        let mut seen = Vec::new();
        while !(seen.contains(&30) && seen.contains(&31)) {
            let message = client.receive().await;
            if message["id"] == 30 {
                assert_eq!(message["result"]["structuredContent"]["name"], "First");
            }
            seen.push(message["id"].as_u64().unwrap());
        }
        assert!(!seen.contains(&11), "{seen:?}");
    }

    /// A call that panics while it holds the session makes the session unusable, and the calls
    /// that wait for it, and those after, are answered at once and not left waiting.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_that_panics_does_not_leave_the_others_waiting() {
        let data = TempDir::new();
        let server = server(with_project(&data), &data);
        let session = Arc::clone(&server.session);
        let (mut client, _running) = connect(server).await;

        let (locked, locked_signal) = std::sync::mpsc::channel();
        let (release, release_signal) = std::sync::mpsc::channel::<()>();
        let panicking = std::thread::spawn(move || {
            let _guard = session.lock().unwrap();
            locked.send(()).unwrap();
            release_signal.recv().unwrap();
            panic!("a call panicked while it held the session");
        });
        locked_signal.recv().unwrap();
        for id in [10, 11, 12] {
            client
                .send(call_message(
                    id,
                    "rename_project",
                    &json!({"project": "KEEL", "name": "X"}),
                ))
                .await;
        }
        client
            .send(json!({"jsonrpc": "2.0", "id": 20, "method": "tools/list"}))
            .await;
        assert_eq!(client.receive().await["id"], 20);
        release.send(()).unwrap();
        assert!(panicking.join().is_err());

        for _ in 0..3 {
            let answer = client.receive().await;
            assert_eq!(answer["result"]["isError"], true, "{answer}");
            let message = answer["result"]["structuredContent"]["message"]
                .as_str()
                .unwrap();
            assert!(message.contains("restart keel-mcp"), "{message}");
        }
        client
            .send(call_message(30, "list_projects", &json!({})))
            .await;
        let later = client.receive().await;
        assert_eq!(later["result"]["isError"], true, "{later}");
    }
}

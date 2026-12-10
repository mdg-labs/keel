//! Sample types shaped like the planned `keel-core` API (ARCHITECTURE.md section 2, ADR-0004,
//! ADR-0005): newtype `Uuid` (v7) IDs, a tagged `Command` enum, a `Query` with a filter struct, a
//! `KeelError` enum, timestamps, `Option` fields, `u64` counters and one event payload. Each type
//! derives `specta::Type` under the `specta` feature and `ts_rs::TS` under the `ts-rs` feature, so
//! both tools read exactly the same definitions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A project's ID (UUIDv7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct ProjectId(pub Uuid);

/// A task's ID (UUIDv7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct TaskId(pub Uuid);

/// A write command, tagged by `type` on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub enum Command {
    CreateTask {
        project_id: ProjectId,
        parent_id: Option<TaskId>,
        title: String,
        due: Option<DateTime<Utc>>,
    },
    RenameTask {
        task_id: TaskId,
        title: String,
    },
    DeleteTask {
        task_id: TaskId,
    },
}

/// Filter for `Query::ListTasks`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct TaskFilter {
    pub project_id: Option<ProjectId>,
    pub statuses: Vec<String>,
    pub text: Option<String>,
    pub due_before: Option<DateTime<Utc>>,
    pub include_deleted: bool,
}

/// A read query, tagged by `type` on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub enum Query {
    ListTasks { filter: TaskFilter, limit: u32 },
    GetTask { task_id: TaskId },
}

/// A task as a query returns it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct Task {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub parent_id: Option<TaskId>,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub due: Option<DateTime<Utc>>,
    /// Edits applied to this task (a `u64` counter).
    pub revision: u64,
}

/// One page of `Query::ListTasks`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct TaskPage {
    pub tasks: Vec<Task>,
    pub total: u64,
}

/// What a successful command returns.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct CommandOutcome {
    pub command_id: Uuid,
    /// Document version after the commit (a `u64` counter).
    pub version: u64,
    pub committed_at: DateTime<Utc>,
}

/// The error every command and query returns, tagged by `kind` on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all_fields = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub enum KeelError {
    NotFound {
        id: Uuid,
    },
    Validation {
        field: String,
        message: String,
    },
    Conflict {
        expected_version: u64,
        actual_version: u64,
    },
    Storage {
        message: String,
    },
}

/// Change notification after a commit (Rust to UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type, tauri_specta::Event))]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct WorkspaceChanged {
    pub version: u64,
    pub entity_ids: Vec<Uuid>,
    pub author: String,
    pub at: DateTime<Utc>,
}

/// Commands as the desktop shell would expose them: one Tauri command per core command or query
/// family, each returning `Result<T, KeelError>`. The bodies are placeholders; only the
/// signatures matter to the generators.
#[cfg(feature = "specta")]
pub mod commands {
    use super::{Command, CommandOutcome, KeelError, Query, Task, TaskId, TaskPage};

    #[tauri::command]
    pub fn execute(command: Command) -> Result<CommandOutcome, KeelError> {
        let _ = command;
        Err(KeelError::Storage {
            message: "spike".into(),
        })
    }

    #[tauri::command]
    pub fn list_tasks(query: Query) -> Result<TaskPage, KeelError> {
        let _ = query;
        Ok(TaskPage {
            tasks: Vec::new(),
            total: 0,
        })
    }

    #[tauri::command]
    pub fn get_task(task_id: TaskId) -> Result<Option<Task>, KeelError> {
        let _ = task_id;
        Ok(None)
    }
}

//! The dependencies of a task as `task show` prints them: the tasks it waits for and the tasks
//! that wait for it, each with its key, title and the state the two tasks' dates give the
//! dependency. The core answers them with `Query::ListDependencies` for a whole project; this
//! module filters that list by the task and names the other end, and holds no rule of its own.

use keel_core::{
    Core, DependencyRow, DependencyState, ItemDetail, ItemDetailView, KeelError, Node, NodeId,
    Query, QueryResult,
};
use serde::Serialize;

/// The task at the other end of a dependency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Related {
    pub key: String,
    pub id: NodeId,
    pub title: String,
    /// Whether that task is deleted (only a read that includes deleted tasks lists one).
    pub deleted: bool,
    /// Whether the dates keep the dependency: `kept`, `violated` or `unscheduled`.
    pub state: DependencyState,
}

/// A task as `task show` answers it: the core's view, and its dependencies in both directions.
#[derive(Debug, Clone, Serialize)]
pub struct TaskShown {
    #[serde(flatten)]
    pub task: ItemDetailView,
    /// The tasks this one waits for (its predecessors), oldest dependency first.
    pub depends_on: Vec<Related>,
    /// The tasks that wait for this one (its successors), oldest dependency first.
    pub blocks: Vec<Related>,
}

/// The view of `detail` with its dependencies, the deleted tasks' included when `include_deleted`.
///
/// # Errors
///
/// The error of a read.
pub fn shown(
    core: &Core,
    task: ItemDetailView,
    detail: &ItemDetail,
    include_deleted: bool,
) -> Result<TaskShown, KeelError> {
    let QueryResult::Dependencies(list) = core.query(&Query::ListDependencies {
        project: detail.project,
        include_deleted,
    })?
    else {
        return Err(KeelError::Storage(
            "the core answered a query with an answer of another kind".to_owned(),
        ));
    };
    let id = detail.node.id;
    let mut depends_on = Vec::new();
    let mut blocks = Vec::new();
    for row in &list.dependencies {
        // A removed dependency is not one, and a row with no task at the other end has nothing
        // to name.
        if !row.dependency.is_live() {
            continue;
        }
        if row.dependency.to == id {
            depends_on.extend(related(row, row.predecessor.as_ref()));
        }
        if row.dependency.from == id {
            blocks.extend(related(row, row.successor.as_ref()));
        }
    }
    Ok(TaskShown {
        task,
        depends_on,
        blocks,
    })
}

fn related(row: &DependencyRow, other: Option<&Node>) -> Option<Related> {
    let other = other?;
    Some(Related {
        key: other.key.to_string(),
        id: other.id,
        title: other.title.clone(),
        deleted: !other.is_live(),
        state: row.state,
    })
}

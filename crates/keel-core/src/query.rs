//! The reads of the core: typed values a client builds, and what they return.

use keel_domain::{Node, NodeId, NodeKind, PeerInfo, Person, Workspace, WorkspaceRead};
use keel_store::WorkspaceDoc;
use serde::{Deserialize, Serialize};

use crate::commands::project_nodes;
use crate::error::KeelError;

/// A read. Every query family adds the variants it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Query {
    /// The workspace row.
    Workspace,
    /// The peers that wrote to the workspace, and the person and client behind each.
    Peers,
    /// The people of the workspace, in creation order; deleted ones only with `include_deleted`
    /// (an assignee that was deleted is resolved through it).
    ListPeople {
        #[serde(default)]
        include_deleted: bool,
    },
    /// The projects, in list order; deleted ones only with `include_deleted`.
    ListProjects {
        #[serde(default)]
        include_deleted: bool,
    },
    /// One project, live or deleted: its key prefix and item counter stay readable after a
    /// delete.
    GetProject { id: NodeId },
}

/// What a [`Query`] returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QueryResult {
    /// `None` before the workspace was named.
    Workspace(Option<Workspace>),
    Peers(Vec<PeerInfo>),
    People(Vec<Person>),
    Projects(Vec<Node>),
    /// `None` when there is no project with that ID.
    Project(Option<Box<Node>>),
}

pub(crate) fn run(doc: &WorkspaceDoc, query: &Query) -> Result<QueryResult, KeelError> {
    Ok(match query {
        Query::Workspace => QueryResult::Workspace(doc.workspace()?),
        Query::Peers => QueryResult::Peers(doc.peers()?),
        Query::ListPeople { include_deleted } => QueryResult::People(
            doc.people()?
                .into_iter()
                .filter(|person| *include_deleted || person.is_live())
                .collect(),
        ),
        Query::ListProjects { include_deleted } => QueryResult::Projects(
            project_nodes(doc)?
                .into_iter()
                .filter(|project| *include_deleted || project.is_live())
                .collect(),
        ),
        Query::GetProject { id } => QueryResult::Project(
            doc.get_node(*id)?
                .filter(|node| node.kind == NodeKind::Project)
                .map(Box::new),
        ),
    })
}

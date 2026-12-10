//! The reads of the core: typed values a client builds, and what they return.

use keel_domain::{Node, NodeId, NodeKind, PeerInfo, Person, Workflow, Workspace, WorkspaceRead};
use keel_store::WorkspaceDoc;
use serde::{Deserialize, Serialize};

use crate::commands::{get_item, list_children, project_nodes};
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
    /// The workflows, oldest first (by creation time, then ID); deleted ones only with
    /// `include_deleted`. Each carries every status it ever had: the live ones in display order
    /// are `Workflow::live_statuses`.
    ListWorkflows {
        #[serde(default)]
        include_deleted: bool,
    },
    /// One project, live or deleted: its key prefix and item counter stay readable after a
    /// delete.
    GetProject { id: NodeId },
    /// One epic, task or subtask with its description. A deleted item, and one hidden by a
    /// deleted ancestor, is absent unless `include_deleted`; a project is never an item.
    GetItem {
        id: NodeId,
        #[serde(default)]
        include_deleted: bool,
    },
    /// The children of a project or item in the tree's sibling order. Without `include_deleted`
    /// the deleted children are left out, and a project or item that is deleted or hidden by a
    /// deleted ancestor has no children.
    ListChildren {
        parent: NodeId,
        #[serde(default)]
        include_deleted: bool,
    },
}

/// An item with the parts that are not on its node row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDetail {
    pub node: Node,
    pub parent: NodeId,
    /// The Markdown description, empty when none was written.
    pub description: String,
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
    Workflows(Vec<Workflow>),
    Projects(Vec<Node>),
    /// `None` when there is no project with that ID.
    Project(Option<Box<Node>>),
    /// `None` when there is no such item, or it is hidden.
    Item(Option<Box<ItemDetail>>),
    Items(Vec<Node>),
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
        Query::ListWorkflows { include_deleted } => {
            let mut workflows: Vec<Workflow> = doc
                .workflows()?
                .into_iter()
                .filter(|workflow| *include_deleted || workflow.is_live())
                .collect();
            workflows.sort_by_key(|workflow| (workflow.audit.created_at, workflow.id));
            QueryResult::Workflows(workflows)
        }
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
        Query::GetItem {
            id,
            include_deleted,
        } => QueryResult::Item(get_item(doc, *id, *include_deleted)?.map(Box::new)),
        Query::ListChildren {
            parent,
            include_deleted,
        } => QueryResult::Items(list_children(doc, *parent, *include_deleted)?),
    })
}

//! The reads of the core: typed values a client builds, and what they return.

use keel_domain::{PeerInfo, Workspace, WorkspaceRead};
use keel_store::WorkspaceDoc;
use serde::{Deserialize, Serialize};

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
}

/// What a [`Query`] returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QueryResult {
    /// `None` before the workspace was named.
    Workspace(Option<Workspace>),
    Peers(Vec<PeerInfo>),
}

pub(crate) fn run(doc: &WorkspaceDoc, query: &Query) -> Result<QueryResult, KeelError> {
    Ok(match query {
        Query::Workspace => QueryResult::Workspace(doc.workspace()?),
        Query::Peers => QueryResult::Peers(doc.peers()?),
    })
}

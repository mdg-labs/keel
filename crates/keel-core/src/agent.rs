//! Agent identities: who a CLI or MCP process writes as ("Claude via MCP"), and how that person
//! comes to exist.
//!
//! An [`AgentIdentity`] is a name and a client (`cli` or `mcp`). Its person is of kind
//! [`PersonKind::Agent`], is called "<name> via CLI" or "<name> via MCP", and has an ID that
//! [`derived_id`] computes from the workspace and a purpose made of the client and the trimmed,
//! lower-cased name (ADR-0005, rule 1, which allows a derived ID for the person of an agent
//! identity). So a process knows its person before it opens the workspace, two processes (or,
//! with sync, two devices) that use an identity for the first time at the same moment write one
//! person and not two, and renaming the person in the people settings does not make the next
//! call create another.
//!
//! [`Core::open_as_agent`](crate::Core::open_as_agent) opens a workspace as the identity. The
//! person is not written by the open: the first command that changes the document writes it,
//! right before the command, as a commit of its own (see the `core` module docs), so a process
//! that only reads, or whose first command is refused or changes nothing, leaves the people of
//! the workspace as they were.

use keel_domain::{
    Audit, AuthorContext, Client, Person, PersonError, PersonId, PersonKind, Timestamp,
    WorkspaceId, derived_id,
};

use crate::error::{KeelError, ValidationError};

/// A name and the client an agent process runs as: "Claude" through the MCP server, say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentIdentity {
    name: String,
    client: Client,
}

impl AgentIdentity {
    /// The identity `name` (trimmed) of an agent that runs as `client`.
    ///
    /// # Errors
    ///
    /// [`ValidationError::Person`] for a blank name, [`ValidationError::AgentClient`] for any
    /// client but [`Client::Cli`] and [`Client::Mcp`].
    pub fn new(name: &str, client: Client) -> Result<Self, KeelError> {
        if !matches!(client, Client::Cli | Client::Mcp) {
            return Err(ValidationError::AgentClient(client).into());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(ValidationError::Person(PersonError::EmptyDisplayName).into());
        }
        Ok(Self {
            name: name.to_owned(),
            client,
        })
    }

    /// The name, trimmed, as it was given.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn client(&self) -> Client {
        self.client
    }

    /// The display name of the identity's person: "Claude via MCP".
    #[must_use]
    pub fn display_name(&self) -> String {
        let via = match self.client {
            Client::Mcp => "MCP",
            _ => "CLI",
        };
        format!("{} via {via}", self.name)
    }

    /// The ID of the identity's person in `workspace`. Names that differ only in case or in the
    /// whitespace around them are one identity.
    #[must_use]
    pub fn person_id(&self, workspace: WorkspaceId) -> PersonId {
        let client = match self.client {
            Client::Mcp => "mcp",
            _ => "cli",
        };
        derived_id(
            workspace,
            &format!("agent-person/{client}/{}", self.name.to_lowercase()),
        )
    }

    /// The author of the identity's commands in `workspace`.
    #[must_use]
    pub fn author(&self, workspace: WorkspaceId) -> AuthorContext {
        AuthorContext::new(self.person_id(workspace), self.client)
    }

    /// The person row the identity's first command writes.
    pub(crate) fn person(&self, workspace: WorkspaceId, at: Timestamp) -> Person {
        let id = self.person_id(workspace);
        Person {
            id,
            kind: PersonKind::Agent,
            display_name: self.display_name(),
            email: None,
            audit: Audit::created(at, id),
            tombstone: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use keel_domain::{IdSourceExt, SeededIdSource};

    use super::*;

    fn workspace(seed: u64) -> WorkspaceId {
        SeededIdSource::new(seed).next_id()
    }

    #[test]
    fn a_name_is_trimmed_and_compared_ignoring_case() {
        let a = AgentIdentity::new("  Claude ", Client::Mcp).unwrap();
        let b = AgentIdentity::new("claude", Client::Mcp).unwrap();
        assert_eq!(a.name(), "Claude");
        assert_eq!(a.display_name(), "Claude via MCP");
        assert_eq!(a.person_id(workspace(1)), b.person_id(workspace(1)));
    }

    #[test]
    fn the_person_depends_on_the_workspace_the_client_and_the_name() {
        let claude = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let ids = [
            claude.person_id(workspace(1)),
            claude.person_id(workspace(2)),
            AgentIdentity::new("Claude", Client::Cli)
                .unwrap()
                .person_id(workspace(1)),
            AgentIdentity::new("Other", Client::Mcp)
                .unwrap()
                .person_id(workspace(1)),
        ];
        for (at, id) in ids.iter().enumerate() {
            assert!(!ids[..at].contains(id), "{at}");
        }
    }

    #[test]
    fn a_blank_name_and_a_client_that_is_not_an_agent_are_refused() {
        for name in ["", " \t\n"] {
            assert_eq!(
                AgentIdentity::new(name, Client::Cli),
                Err(ValidationError::Person(PersonError::EmptyDisplayName).into())
            );
        }
        for client in [Client::App, Client::System] {
            assert_eq!(
                AgentIdentity::new("Claude", client),
                Err(ValidationError::AgentClient(client).into())
            );
        }
    }
}

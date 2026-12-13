//! Who made a change: the person and the client they used.

use serde::{Deserialize, Serialize};

use crate::ids::{PersonId, SYSTEM_PERSON};

/// The kind of process a change came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum Client {
    /// The desktop app.
    App,
    /// The `keel` command line.
    Cli,
    /// The MCP server.
    Mcp,
    /// Migrations and merge normalization.
    System,
}

/// The author of one command: a person (human or agent identity) and the client that ran it.
/// Every command carries one; history shows both ("Claude via MCP").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AuthorContext {
    pub person: PersonId,
    pub client: Client,
}

impl AuthorContext {
    #[must_use]
    pub const fn new(person: PersonId, client: Client) -> Self {
        Self { person, client }
    }

    /// The identity migrations and normalization run under.
    #[must_use]
    pub const fn system() -> Self {
        Self::new(SYSTEM_PERSON, Client::System)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    #[test]
    fn author_context_serializes_as_person_and_client() {
        let person: PersonId = SeededIdSource::new(3).next_id();
        let author = AuthorContext::new(person, Client::Mcp);
        assert_eq!(
            serde_json::to_value(author).unwrap(),
            serde_json::json!({ "person": person.to_string(), "client": "mcp" })
        );
        let back: AuthorContext =
            serde_json::from_value(serde_json::to_value(author).unwrap()).unwrap();
        assert_eq!(back, author);
    }

    #[test]
    fn every_client_has_a_lowercase_name() {
        for (client, name) in [
            (Client::App, "app"),
            (Client::Cli, "cli"),
            (Client::Mcp, "mcp"),
            (Client::System, "system"),
        ] {
            assert_eq!(
                serde_json::to_value(client).unwrap(),
                serde_json::json!(name)
            );
        }
        assert!(serde_json::from_value::<Client>(serde_json::json!("MCP")).is_err());
    }

    #[test]
    fn system_author_uses_the_system_person() {
        let author = AuthorContext::system();
        assert_eq!(author.person, SYSTEM_PERSON);
        assert_eq!(author.client, Client::System);
    }
}

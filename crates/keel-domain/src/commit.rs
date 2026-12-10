//! The metadata every command's commit carries: who ran which command, from which client, when.
//!
//! The CRDT library records only an opaque peer ID per change, so the author is kept in the
//! commit itself as compact JSON ([`CommitMeta::to_message`]). The command ID makes every
//! command's message distinct, so two consecutive commands from one peer stay two changes
//! (ADR-0003).

use serde::{Deserialize, Serialize};

use crate::author::{AuthorContext, Client};
use crate::ids::{CommandId, PersonId};
use crate::time::Timestamp;

/// Why a commit message is not a [`CommitMeta`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not commit metadata: {0}")]
pub struct CommitMetaError(String);

/// What one commit records about the command that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitMeta {
    /// Names the command execution; unique per command.
    pub command_id: CommandId,
    pub author: PersonId,
    pub client: Client,
    /// The command's name, for example `create_task`.
    pub command: String,
    pub ts: Timestamp,
}

impl CommitMeta {
    #[must_use]
    pub fn new(
        command_id: CommandId,
        author: AuthorContext,
        command: impl Into<String>,
        ts: Timestamp,
    ) -> Self {
        Self {
            command_id,
            author: author.person,
            client: author.client,
            command: command.into(),
            ts,
        }
    }

    /// The compact JSON the commit message holds.
    #[must_use]
    pub fn to_message(&self) -> String {
        // Every field serializes to a string or an integer; this cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads a commit message back.
    ///
    /// # Errors
    ///
    /// [`CommitMetaError`] when the text is not the JSON [`to_message`](Self::to_message) writes.
    pub fn from_message(message: &str) -> Result<Self, CommitMetaError> {
        serde_json::from_str(message).map_err(|err| CommitMetaError(err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    fn meta() -> CommitMeta {
        let ids = SeededIdSource::new(4);
        CommitMeta::new(
            ids.next_id(),
            AuthorContext::new(ids.next_id(), Client::Cli),
            "create_task",
            Timestamp::from_millis(1_760_000_000_123),
        )
    }

    #[test]
    fn a_message_reads_back_unchanged() {
        let meta = meta();
        assert_eq!(CommitMeta::from_message(&meta.to_message()), Ok(meta));
    }

    #[test]
    fn the_message_is_compact_json_with_the_documented_fields() {
        let meta = meta();
        let message = meta.to_message();
        assert!(!message.contains(char::is_whitespace));
        let value: serde_json::Value = serde_json::from_str(&message).unwrap();
        let mut names: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["author", "client", "command", "command_id", "ts"]);
        assert_eq!(value["client"], serde_json::json!("cli"));
        assert_eq!(value["ts"], serde_json::json!(1_760_000_000_123_i64));
    }

    #[test]
    fn text_that_is_not_the_message_is_refused() {
        for text in ["", "create_task", "{}", "{\"command\":\"x\"}"] {
            assert!(CommitMeta::from_message(text).is_err(), "{text:?}");
        }
    }
}

//! People and peers. A person is an entity even in single-user mode, so an assignee, an author
//! and an agent identity ("Claude via MCP") are all `PersonId`s; a peer maps a CRDT actor to the
//! person and client that run it.

use serde::{Deserialize, Serialize};

use crate::audit::{Audit, Tombstone};
use crate::author::Client;
use crate::ids::{PeerId, PersonId};
use crate::time::Timestamp;

/// Whether a person is a human or an agent identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum PersonKind {
    Human,
    Agent,
}

/// Why a person is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PersonError {
    #[error("the display name is empty")]
    EmptyDisplayName,
    /// The email breaks [`Person::validate_email`]. `email` is the text that was given, cut after
    /// [`Person::MAX_EMAIL_CHARS`] + 1 characters so a message stays short.
    #[error(
        "the email {email:?} is not valid: it needs text before and after one @, no whitespace, and at most {} characters",
        Person::MAX_EMAIL_CHARS
    )]
    InvalidEmail { email: String },
}

/// An entry of the document's `people` map. A tombstoned person stays in the document so old
/// history and assignments still resolve to a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Person {
    pub id: PersonId,
    pub kind: PersonKind,
    pub display_name: String,
    pub email: Option<String>,
    pub audit: Audit,
    pub tombstone: Option<Tombstone>,
}

impl Person {
    /// The most characters an email may have (the length limit of an address in the SMTP
    /// standard).
    pub const MAX_EMAIL_CHARS: usize = 254;

    /// Checks the person against the domain rules. The email is not part of it: a stored email
    /// stays valid whatever it holds, and the commands check the one they write with
    /// [`validate_email`](Self::validate_email).
    ///
    /// # Errors
    ///
    /// [`PersonError::EmptyDisplayName`] when the display name is empty or only whitespace.
    pub fn validate(&self) -> Result<(), PersonError> {
        if self.display_name.trim().is_empty() {
            return Err(PersonError::EmptyDisplayName);
        }
        Ok(())
    }

    /// Checks an email a command is about to write: a light rule that catches typos without
    /// refusing addresses a strict pattern would, such as `bob@localhost`. It has a non-empty
    /// part before exactly one `@` and a non-empty part after it, no whitespace, and at most
    /// [`MAX_EMAIL_CHARS`](Self::MAX_EMAIL_CHARS) characters.
    ///
    /// # Errors
    ///
    /// [`PersonError::InvalidEmail`] when the email breaks the rule.
    pub fn validate_email(email: &str) -> Result<(), PersonError> {
        let mut parts = email.split('@');
        let shaped = matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(local), Some(domain), None) if !local.is_empty() && !domain.is_empty()
        );
        if shaped
            && !email.chars().any(char::is_whitespace)
            && email.chars().count() <= Self::MAX_EMAIL_CHARS
        {
            return Ok(());
        }
        Err(PersonError::InvalidEmail {
            email: email.chars().take(Self::MAX_EMAIL_CHARS + 1).collect(),
        })
    }

    /// Whether the person has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }
}

/// An entry of the document's `peers` map: the person and client behind a CRDT peer ID. A peer
/// belongs to one person and one client kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PeerInfo {
    pub peer: PeerId,
    pub person: PersonId,
    pub client: Client,
    pub device_label: String,
    pub first_seen: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    fn person(kind: PersonKind, display_name: &str) -> Person {
        let ids = SeededIdSource::new(2);
        Person {
            id: ids.next_id(),
            kind,
            display_name: display_name.to_owned(),
            email: None,
            audit: Audit::created(Timestamp::from_millis(5), ids.next_id()),
            tombstone: None,
        }
    }

    #[test]
    fn an_empty_or_blank_display_name_is_refused() {
        for name in ["", " ", "\t"] {
            assert_eq!(
                person(PersonKind::Human, name).validate(),
                Err(PersonError::EmptyDisplayName)
            );
        }
    }

    #[test]
    fn an_email_needs_one_at_with_text_on_both_sides_and_no_whitespace() {
        for email in [
            "ada@example.com",
            "bob@localhost",
            "cy+tag@example.org",
            "a@b",
        ] {
            assert_eq!(Person::validate_email(email), Ok(()), "{email:?}");
        }
        for email in [
            "",
            "plain",
            "@",
            "@b.c",
            "a@",
            "a@@b",
            "a@b@c",
            "a b@c",
            "a@b c",
            "a@b\t",
            "a@b\n",
            "\u{a0}a@b",
        ] {
            assert_eq!(
                Person::validate_email(email),
                Err(PersonError::InvalidEmail {
                    email: email.to_owned()
                }),
                "{email:?}"
            );
        }
    }

    #[test]
    fn an_email_is_limited_in_characters_not_bytes() {
        let of = |chars: usize, filler: &str| format!("{}@b", filler.repeat(chars - 2));
        let longest = of(Person::MAX_EMAIL_CHARS, "\u{e9}");
        assert!(longest.len() > Person::MAX_EMAIL_CHARS);
        assert_eq!(Person::validate_email(&longest), Ok(()));
        let too_long = of(Person::MAX_EMAIL_CHARS + 1, "\u{e9}");
        assert!(matches!(
            Person::validate_email(&too_long),
            Err(PersonError::InvalidEmail { email }) if email.chars().count() == Person::MAX_EMAIL_CHARS + 1
        ));
    }

    #[test]
    fn the_refusal_names_the_email_and_keeps_a_huge_one_short() {
        let message = Person::validate_email("alan at example")
            .unwrap_err()
            .to_string();
        assert!(message.contains("\"alan at example\""), "{message}");
        let huge = "x".repeat(100_000);
        let message = Person::validate_email(&huge).unwrap_err().to_string();
        assert!(message.len() < 1_000, "{}", message.len());
    }

    #[test]
    fn a_stored_email_does_not_make_a_person_invalid() {
        let mut stored = person(PersonKind::Human, "Ada");
        stored.email = Some("not an address".to_owned());
        assert_eq!(stored.validate(), Ok(()));
    }

    #[test]
    fn an_agent_named_claude_via_mcp_validates() {
        let agent = person(PersonKind::Agent, "Claude via MCP");
        assert_eq!(agent.validate(), Ok(()));
        assert_eq!(
            serde_json::to_value(&agent).unwrap()["kind"],
            serde_json::json!("agent")
        );
    }

    #[test]
    fn a_tombstoned_person_is_not_live() {
        let mut person = person(PersonKind::Human, "Ada");
        assert!(person.is_live());
        person.tombstone = Some(Tombstone::new(Timestamp::from_millis(9), person.id));
        assert!(!person.is_live());
    }

    #[test]
    fn person_and_peer_round_trip_through_json() {
        let person = person(PersonKind::Human, "Ada");
        let value = serde_json::to_value(&person).unwrap();
        assert_eq!(serde_json::from_value::<Person>(value).unwrap(), person);

        let peer = PeerInfo {
            peer: PeerId::new(u64::MAX),
            person: person.id,
            client: Client::Mcp,
            device_label: "laptop".to_owned(),
            first_seen: Timestamp::from_millis(7),
        };
        let value = serde_json::to_value(&peer).unwrap();
        assert_eq!(value["peer"], serde_json::json!(u64::MAX.to_string()));
        assert_eq!(value["client"], serde_json::json!("mcp"));
        assert_eq!(serde_json::from_value::<PeerInfo>(value).unwrap(), peer);
    }
}

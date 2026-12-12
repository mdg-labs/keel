//! Human-readable keys: a project's prefix (`KEEL`) and the key of an item in it (`KEEL-42`).
//!
//! Keys are display names, not identities: they are not unique across replicas, so a merge can
//! produce a duplicate that is repaired by renumbering (Q6). Each project node carries the
//! counter that numbers its items. The canonical text form is the only form parsing accepts, so a
//! key has exactly one spelling in the document and the index.

use std::fmt;
use std::num::NonZeroU32;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The shortest project prefix, in letters.
pub const PROJECT_KEY_MIN_LEN: usize = 2;
/// The longest project prefix, in letters.
pub const PROJECT_KEY_MAX_LEN: usize = 10;

/// Why a string is not a valid key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// The text is not 2 to 10 uppercase ASCII letters.
    #[error("not a project key (2 to 10 uppercase ASCII letters): {0:?}")]
    InvalidProjectKey(String),
    /// The text is not a project key, a hyphen and a number of 1 or more without leading zeros.
    #[error("not an item key such as KEEL-42: {0:?}")]
    InvalidItemKey(String),
}

/// A project's key prefix: 2 to 10 uppercase ASCII letters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ProjectKey(String);

impl ProjectKey {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ProjectKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let valid = (PROJECT_KEY_MIN_LEN..=PROJECT_KEY_MAX_LEN).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_uppercase());
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(KeyError::InvalidProjectKey(text.to_owned()))
        }
    }
}

impl Serialize for ProjectKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ProjectKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// The key of an item: its project's prefix and a number from 1, written `KEEL-42`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub struct ItemKey {
    project: ProjectKey,
    number: NonZeroU32,
}

impl ItemKey {
    /// Builds a key from its parts.
    ///
    /// # Errors
    ///
    /// [`KeyError::InvalidItemKey`] when `number` is 0.
    pub fn new(project: ProjectKey, number: u32) -> Result<Self, KeyError> {
        match NonZeroU32::new(number) {
            Some(number) => Ok(Self { project, number }),
            None => Err(KeyError::InvalidItemKey(format!("{project}-{number}"))),
        }
    }

    #[must_use]
    pub fn project(&self) -> &ProjectKey {
        &self.project
    }

    #[must_use]
    pub fn number(&self) -> u32 {
        self.number.get()
    }

    /// The key with the same number under another project prefix: what an item's key becomes
    /// when its project's prefix changes.
    #[must_use]
    pub fn with_project(&self, project: ProjectKey) -> Self {
        Self {
            project,
            number: self.number,
        }
    }
}

impl fmt::Display for ItemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.project, self.number)
    }
}

impl FromStr for ItemKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let invalid = || KeyError::InvalidItemKey(text.to_owned());
        let (prefix, digits) = text.split_once('-').ok_or_else(invalid)?;
        let canonical_number = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !digits.starts_with('0');
        if !canonical_number {
            return Err(invalid());
        }
        let project = prefix.parse::<ProjectKey>().map_err(|_| invalid())?;
        let number = digits.parse::<u32>().map_err(|_| invalid())?;
        Self::new(project, number).map_err(|_| invalid())
    }
}

impl Serialize for ItemKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ItemKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// The display key a node carries: a prefix on a project node, a numbered key on an item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub enum NodeKey {
    Project(ProjectKey),
    Item(ItemKey),
}

impl fmt::Display for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Project(key) => key.fmt(f),
            Self::Item(key) => key.fmt(f),
        }
    }
}

impl FromStr for NodeKey {
    type Err = KeyError;

    /// A text with a hyphen is an item key, any other text a project key.
    fn from_str(text: &str) -> Result<Self, KeyError> {
        if text.contains('-') {
            text.parse().map(Self::Item)
        } else {
            text.parse().map(Self::Project)
        }
    }
}

impl Serialize for NodeKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NodeKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_key_accepts_two_to_ten_uppercase_letters() {
        for text in ["KEEL", "AB", "ABCDEFGHIJ"] {
            assert_eq!(text.parse::<ProjectKey>().unwrap().as_str(), text);
        }
    }

    #[test]
    fn project_key_refuses_short_long_and_non_uppercase_text() {
        for text in [
            "ke",
            "K",
            "",
            "KEEL1",
            "TOOLONGPREFIX",
            "ABCDEFGHIJK",
            "keel",
            "Keel",
            "KE-EL",
            "KEEL ",
            "KÉEL",
        ] {
            assert_eq!(
                text.parse::<ProjectKey>(),
                Err(KeyError::InvalidProjectKey(text.to_owned())),
                "{text:?}"
            );
        }
    }

    #[test]
    fn item_key_round_trips_through_text_and_json() {
        let key: ItemKey = "KEEL-42".parse().unwrap();
        assert_eq!(key.project().as_str(), "KEEL");
        assert_eq!(key.number(), 42);
        assert_eq!(key.to_string(), "KEEL-42");
        assert_eq!(serde_json::to_value(&key).unwrap(), "KEEL-42");
        let back: ItemKey = serde_json::from_value(serde_json::json!("KEEL-42")).unwrap();
        assert_eq!(back, key);
    }

    #[test]
    fn item_key_refuses_zero_and_non_canonical_numbers() {
        for text in [
            "KEEL-0",
            "KEEL-x",
            "KEEL-",
            "KEEL",
            "-42",
            "KEEL-042",
            "KEEL-+42",
            "KEEL--42",
            "KEEL-4 2",
            "KEEL-42-3",
            "keel-42",
            "K-42",
            "KEEL-4294967296",
        ] {
            assert_eq!(
                text.parse::<ItemKey>(),
                Err(KeyError::InvalidItemKey(text.to_owned())),
                "{text:?}"
            );
        }
        assert!("KEEL-4294967295".parse::<ItemKey>().is_ok());
    }

    #[test]
    fn item_key_new_refuses_a_zero_number() {
        let project: ProjectKey = "KEEL".parse().unwrap();
        assert!(ItemKey::new(project.clone(), 0).is_err());
        assert_eq!(ItemKey::new(project, 7).unwrap().to_string(), "KEEL-7");
    }

    #[test]
    fn item_key_moves_to_another_prefix_with_its_number() {
        let key: ItemKey = "KEEL-42".parse().unwrap();
        let moved = key.with_project("NEW".parse().unwrap());
        assert_eq!(moved.to_string(), "NEW-42");
        assert_eq!(moved.number(), 42);
        assert_eq!(key.to_string(), "KEEL-42");
    }

    #[test]
    fn node_key_tells_projects_from_items_by_the_hyphen() {
        assert!(matches!(
            "KEEL".parse::<NodeKey>().unwrap(),
            NodeKey::Project(_)
        ));
        assert!(matches!(
            "KEEL-1".parse::<NodeKey>().unwrap(),
            NodeKey::Item(_)
        ));
        assert!("KEEL-0".parse::<NodeKey>().is_err());
        assert!("k".parse::<NodeKey>().is_err());
        assert!(serde_json::from_value::<NodeKey>(serde_json::json!("keel")).is_err());
    }
}

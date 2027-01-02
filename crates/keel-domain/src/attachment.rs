//! The reference a node keeps to a content-addressed attachment (ADR-0005, rule 6); this is the
//! type only. The blob store is in `keel-store` (`Store::store_blob`). `keel-core` puts content
//! in it with `Core::store_blob` and writes the references with the commands `AddAttachment` and
//! `RemoveAttachment`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::PersonId;
use crate::time::Timestamp;

/// Why a string is not a valid SHA-256 digest.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a SHA-256 digest (64 lowercase hex characters): {0:?}")]
pub struct Sha256Error(String);

/// A SHA-256 digest in its canonical form: 64 lowercase hexadecimal characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Sha256Hex(String);

impl Sha256Hex {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Sha256Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Sha256Hex {
    type Err = Sha256Error;

    fn from_str(text: &str) -> Result<Self, Sha256Error> {
        let valid =
            text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(Sha256Error(text.to_owned()))
        }
    }
}

impl Serialize for Sha256Hex {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Sha256Hex {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// What the document stores about an attachment: its hash, name, size and media type, and who
/// added it when. The bytes live outside the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AttachmentRef {
    pub sha256: Sha256Hex,
    pub file_name: String,
    /// Bytes; exact in a JavaScript number up to 8 PiB (ADR-0008).
    #[cfg_attr(feature = "specta", specta(type = crate::wire::FiniteNumber))]
    pub size: u64,
    pub media_type: String,
    pub added_by: PersonId,
    pub added_at: Timestamp,
}

impl AttachmentRef {
    /// Builds a reference, validating the digest.
    ///
    /// # Errors
    ///
    /// [`Sha256Error`] when `sha256` is not 64 lowercase hex characters.
    pub fn new(
        sha256: &str,
        file_name: impl Into<String>,
        size: u64,
        media_type: impl Into<String>,
        added_by: PersonId,
        added_at: Timestamp,
    ) -> Result<Self, Sha256Error> {
        Ok(Self {
            sha256: sha256.parse()?,
            file_name: file_name.into(),
            size,
            media_type: media_type.into(),
            added_by,
            added_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    const DIGEST: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn build(sha256: &str) -> Result<AttachmentRef, Sha256Error> {
        let person: PersonId = SeededIdSource::new(1).next_id();
        AttachmentRef::new(
            sha256,
            "spec.pdf",
            12,
            "application/pdf",
            person,
            Timestamp::from_millis(1),
        )
    }

    #[test]
    fn accepts_a_lowercase_sha256() {
        let reference = build(DIGEST).unwrap();
        assert_eq!(reference.sha256.as_str(), DIGEST);
    }

    #[test]
    fn refuses_a_digest_that_is_not_64_lowercase_hex() {
        for bad in [
            "",
            "abc",
            &DIGEST[..63],
            &format!("{DIGEST}0"),
            &DIGEST.to_uppercase(),
            &format!("g{}", &DIGEST[1..]),
            &format!(" {}", &DIGEST[1..]),
        ] {
            assert!(build(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(build(&format!("{DIGEST}\n")).is_err());
    }

    #[test]
    fn deserializing_validates_the_digest() {
        let reference = build(DIGEST).unwrap();
        let mut json = serde_json::to_value(&reference).unwrap();
        assert_eq!(
            serde_json::from_value::<AttachmentRef>(json.clone()).unwrap(),
            reference
        );
        json["sha256"] = serde_json::json!(DIGEST.to_uppercase());
        assert!(serde_json::from_value::<AttachmentRef>(json).is_err());
    }
}

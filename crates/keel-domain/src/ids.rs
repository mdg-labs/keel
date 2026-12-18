//! Typed `UUIDv7` identifiers and the injectable sources that generate them.
//!
//! Every entity gets a newtype over a `UUIDv7` (ADR-0005, rule 1). The canonical text form is the
//! lowercase hyphenated string and it is the only form parsing accepts, so an ID has exactly one
//! spelling in the document, the index and the bindings. Generation goes through an [`IdSource`]
//! so commands stay deterministic under test (ADR-0006).

use std::fmt;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use uuid::{Uuid, Variant};

/// Why a string is not a valid entity ID.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// The text is not a UUID in the canonical lowercase hyphenated form.
    #[error("not a canonical hyphenated UUID: {0:?}")]
    NotCanonical(String),
    /// The UUID is well formed but is not an RFC 4122 version 7 UUID.
    #[error("not a UUIDv7: {0}")]
    NotV7(Uuid),
}

const PAYLOAD_BITS: u32 = 74;
const RAND_B_BITS: u32 = 62;
const RAND_B_MASK: u128 = (1 << RAND_B_BITS) - 1;
const MAX_MILLIS: u64 = (1 << 48) - 1;

fn is_v7(uuid: &Uuid) -> bool {
    uuid.get_version_num() == 7 && uuid.get_variant() == Variant::RFC4122
}

fn parse_v7(text: &str) -> Result<Uuid, IdError> {
    let uuid = Uuid::try_parse(text).map_err(|_| IdError::NotCanonical(text.to_owned()))?;
    if uuid.hyphenated().to_string() != text {
        return Err(IdError::NotCanonical(text.to_owned()));
    }
    if !is_v7(&uuid) {
        return Err(IdError::NotV7(uuid));
    }
    Ok(uuid)
}

/// Splits a `UUIDv7` into its 48-bit millisecond timestamp and its 74 random/counter bits.
fn split_v7(uuid: Uuid) -> (u64, u128) {
    let bits = uuid.as_u128();
    let millis = u64::try_from(bits >> 80).unwrap_or(MAX_MILLIS);
    let rand_a = (bits >> 64) & 0xFFF;
    let rand_b = bits & RAND_B_MASK;
    (millis, (rand_a << RAND_B_BITS) | rand_b)
}

fn join_v7(millis: u64, payload: u128) -> Uuid {
    let rand_a = (payload >> RAND_B_BITS) & 0xFFF;
    let rand_b = payload & RAND_B_MASK;
    Uuid::from_u128(
        (u128::from(millis) << 80) | (0x7 << 76) | (rand_a << 64) | (0b10 << RAND_B_BITS) | rand_b,
    )
}

/// An ID type that wraps a `UUIDv7`. Implemented by the types [`entity_id!`] defines.
pub trait EntityId: Copy {
    /// Wraps a UUID that is already known to be a `UUIDv7`.
    #[doc(hidden)]
    fn from_v7(uuid: Uuid) -> Self;

    /// The underlying UUID.
    fn as_uuid(&self) -> Uuid;
}

macro_rules! entity_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        pub struct $name(#[cfg_attr(feature = "specta", specta(type = String))] Uuid);

        impl $name {
            /// Builds an ID from a UUID, refusing anything that is not a `UUIDv7`.
            ///
            /// # Errors
            ///
            /// [`IdError::NotV7`] when the UUID is another version or variant.
            pub fn from_uuid(uuid: Uuid) -> Result<Self, IdError> {
                if is_v7(&uuid) {
                    Ok(Self(uuid))
                } else {
                    Err(IdError::NotV7(uuid))
                }
            }

            /// Draws a fresh ID from `source`.
            pub fn generate(source: &(impl IdSource + ?Sized)) -> Self {
                Self(source.next_v7())
            }
        }

        impl EntityId for $name {
            fn from_v7(uuid: Uuid) -> Self {
                Self(uuid)
            }

            fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0.hyphenated(), f)
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, IdError> {
                parse_v7(text).map(Self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

entity_id!(
    /// A workspace.
    WorkspaceId
);
entity_id!(
    /// A person: a human or an agent identity.
    PersonId
);
entity_id!(
    /// A node of the work-item tree (project, epic, task, subtask).
    NodeId
);
entity_id!(
    /// A status workflow.
    WorkflowId
);
entity_id!(
    /// A status inside a workflow.
    StatusId
);
entity_id!(
    /// A custom field definition.
    FieldId
);
entity_id!(
    /// An option of a select field.
    OptionId
);
entity_id!(
    /// A saved view.
    ViewId
);
entity_id!(
    /// A dependency between two items.
    DependencyId
);
entity_id!(
    /// One command execution; it names the command's commit in the document.
    CommandId
);

impl PersonId {
    /// The identity migrations and merge normalization write under. Its timestamp field is zero,
    /// so no generated ID can equal it.
    pub const SYSTEM: PersonId =
        PersonId(Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0001));
}

/// The person that owns changes made by migrations and normalization, not by a user.
pub const SYSTEM_PERSON: PersonId = PersonId::SYSTEM;

/// The CRDT peer (actor) ID of one writing process. Allocation is the core's job (ADR-0005); the
/// domain only carries the value, so it needs no CRDT dependency.
///
/// Serialized as a decimal string: a `u64` does not fit a JavaScript number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub struct PeerId(u64);

impl PeerId {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for PeerId {
    type Err = IdError;

    fn from_str(text: &str) -> Result<Self, IdError> {
        let value: u64 = text
            .parse()
            .map_err(|_| IdError::NotCanonical(text.to_owned()))?;
        // `u64::from_str` also accepts a leading plus and leading zeros; the canonical form has
        // neither.
        if value.to_string() == text {
            Ok(Self(value))
        } else {
            Err(IdError::NotCanonical(text.to_owned()))
        }
    }
}

impl Serialize for PeerId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PeerId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// The millisecond field of a derived ID: one millisecond after the epoch, so a derived ID is
/// recognizable, sorts before every generated one and differs from [`SYSTEM_PERSON`], whose
/// field is zero.
const DERIVED_MILLIS: u64 = 1;

/// Separates the hash input of a derived ID from any other use of SHA-256 in Keel.
const DERIVED_DOMAIN: &[u8] = b"keel/derived-id/1\0";

/// An ID computed from the workspace and a `purpose` instead of drawn from an [`IdSource`], for
/// the two cases ADR-0005 (rule 1) allows: an entity a migration creates, and the person of an
/// agent identity ("Claude via MCP"), whose ID the process must know before it opens the
/// workspace. Two replicas that migrate the same document concurrently, or use an agent identity
/// for the first time at the same moment, derive the same ID and so write the same entity.
///
/// The millisecond field is fixed and the 74 payload bits are the leading bits of
/// `SHA-256(domain || workspace || purpose)`, so the result is a valid `UUIDv7` that parses like
/// any other. The same inputs give the same ID in every version of Keel: the value is stored in
/// documents, so this function and its constants never change. Distinct purposes within one
/// workspace must be spelled differently; the type parameter does not enter the hash.
#[must_use]
pub fn derived_id<I: EntityId>(workspace: WorkspaceId, purpose: &str) -> I {
    let mut hash = Sha256::new();
    hash.update(DERIVED_DOMAIN);
    hash.update(workspace.as_uuid().as_bytes());
    hash.update(purpose.as_bytes());
    let digest = hash.finalize();
    let mut leading = [0_u8; 16];
    leading.copy_from_slice(&digest[..16]);
    let payload = u128::from_be_bytes(leading) & ((1 << PAYLOAD_BITS) - 1);
    I::from_v7(join_v7(DERIVED_MILLIS, payload))
}

/// A source of `UUIDv7` values. Commands take one instead of reading entropy and the clock
/// themselves, so tests can replace it.
pub trait IdSource: Send + Sync {
    /// The next `UUIDv7`. Values from one source are strictly increasing.
    fn next_v7(&self) -> Uuid;
}

/// Typed generation on top of [`IdSource`].
pub trait IdSourceExt: IdSource {
    /// Draws the next ID of type `I`.
    fn next_id<I: EntityId>(&self) -> I {
        I::from_v7(self.next_v7())
    }
}

impl<T: IdSource + ?Sized> IdSourceExt for T {}

/// The last value a source handed out, kept so the next one is strictly greater.
#[derive(Debug, Default)]
struct Monotonic(Mutex<Option<(u64, u128)>>);

impl Monotonic {
    /// Returns `candidate` if it sorts after the previous value, otherwise the previous value
    /// plus one in the 74 counter bits (carrying into the millisecond field on overflow).
    fn next(&self, candidate: Uuid) -> Uuid {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (millis, payload) = split_v7(candidate);
        let (millis, payload) = match *last {
            Some((last_millis, last_payload))
                if (millis, payload) <= (last_millis, last_payload) =>
            {
                if last_payload + 1 < (1 << PAYLOAD_BITS) {
                    (last_millis, last_payload + 1)
                } else {
                    (last_millis.saturating_add(1).min(MAX_MILLIS), 0)
                }
            }
            _ => (millis, payload),
        };
        *last = Some((millis, payload));
        join_v7(millis, payload)
    }
}

/// Generates IDs from the system clock and the operating system's entropy.
#[derive(Debug, Default)]
pub struct SystemIdSource {
    last: Monotonic,
}

impl SystemIdSource {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl IdSource for SystemIdSource {
    fn next_v7(&self) -> Uuid {
        self.last.next(Uuid::now_v7())
    }
}

/// A deterministic source for tests: the same seed always yields the same sequence, and
/// different seeds yield different ones.
#[derive(Debug)]
pub struct SeededIdSource {
    state: Mutex<SeededState>,
}

#[derive(Debug)]
struct SeededState {
    random: u64,
    calls: u64,
}

/// Fixed base for the millisecond field of seeded IDs (2023-11-14), so they look like real ones.
const SEEDED_BASE_MILLIS: u64 = 1_700_000_000_000;

impl SeededIdSource {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: Mutex::new(SeededState {
                random: seed,
                calls: 0,
            }),
        }
    }
}

/// `SplitMix64`: a tiny, well-distributed generator with a one-word state.
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl IdSource for SeededIdSource {
    fn next_v7(&self) -> Uuid {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let high = u128::from(splitmix64(&mut state.random));
        let low = u128::from(splitmix64(&mut state.random));
        let payload = ((high << 64) | low) & ((1 << PAYLOAD_BITS) - 1);
        // The millisecond field counts calls, so the sequence is strictly increasing whatever
        // the seed.
        let millis = SEEDED_BASE_MILLIS + state.calls;
        state.calls += 1;
        join_v7(millis, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn generated_ids_are_v7_and_time_ordered() {
        let source = SystemIdSource::new();
        let mut previous: Option<NodeId> = None;
        for _ in 0..10_000 {
            let id: NodeId = source.next_id();
            let uuid = id.as_uuid();
            assert_eq!(uuid.get_version_num(), 7);
            assert_eq!(uuid.get_variant(), Variant::RFC4122);
            if let Some(previous) = previous {
                assert!(previous < id, "{previous} must sort before {id}");
            }
            previous = Some(id);
        }
    }

    #[test]
    fn monotonic_guard_orders_a_candidate_that_does_not_advance() {
        let monotonic = Monotonic::default();
        let first = join_v7(1_000, 500);
        let stale = join_v7(999, 900);
        let same = join_v7(1_000, 500);
        let a = monotonic.next(first);
        let b = monotonic.next(stale);
        let c = monotonic.next(same);
        assert!(a < b && b < c);
        assert_eq!(split_v7(b), (1_000, 501));
        assert!(is_v7(&b) && is_v7(&c));
    }

    #[test]
    fn monotonic_guard_carries_into_the_millisecond_field() {
        let monotonic = Monotonic::default();
        let top = join_v7(1_000, (1 << PAYLOAD_BITS) - 1);
        let first = monotonic.next(top);
        let second = monotonic.next(top);
        assert!(first < second);
        assert_eq!(split_v7(second), (1_001, 0));
        assert!(is_v7(&second));
    }

    #[test]
    fn parsing() {
        let source = SeededIdSource::new(1);
        let id: NodeId = source.next_id();
        let text = id.to_string();
        assert_eq!(text.parse::<NodeId>().unwrap(), id);

        let v4 = "550e8400-e29b-41d4-a716-446655440000";
        assert!(matches!(v4.parse::<NodeId>(), Err(IdError::NotV7(_))));
        assert!(matches!(
            "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse::<NodeId>(),
            Err(IdError::NotCanonical(_))
        ));
        assert!("not an id".parse::<NodeId>().is_err());
        assert!("".parse::<NodeId>().is_err());
        assert!(
            "00000000-0000-0000-0000-000000000000"
                .parse::<NodeId>()
                .is_err()
        );

        // Valid v7 UUIDs in a non-canonical spelling are refused, so an ID has one spelling.
        assert!(text.to_uppercase().parse::<NodeId>().is_err());
        assert!(text.replace('-', "").parse::<NodeId>().is_err());
        assert!(format!("{{{text}}}").parse::<NodeId>().is_err());
        assert!(format!("urn:uuid:{text}").parse::<NodeId>().is_err());
    }

    #[test]
    fn parsing_refuses_a_v7_uuid_with_a_foreign_variant() {
        let uuid = Uuid::from_u128(0x0123_4567_89ab_7def_c123_4567_89ab_cdef);
        assert_eq!(uuid.get_version_num(), 7);
        assert!(NodeId::from_uuid(uuid).is_err());
        assert!(uuid.to_string().parse::<NodeId>().is_err());
    }

    #[test]
    fn canonical_string_round_trips_through_serde_unchanged() {
        let text = "01890a5d-ac96-774b-bcce-b302099a8057";
        let id: PersonId = serde_json::from_value(serde_json::json!(text)).unwrap();
        assert_eq!(serde_json::to_value(id).unwrap(), serde_json::json!(text));
        assert_eq!(id.to_string(), text);
    }

    #[test]
    fn serde_refuses_ids_that_parsing_refuses() {
        for bad in [
            "550e8400-e29b-41d4-a716-446655440000",
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "hello",
            "01890A5D-AC96-774B-BCCE-B302099A8057",
        ] {
            assert!(serde_json::from_value::<NodeId>(serde_json::json!(bad)).is_err());
        }
        assert!(serde_json::from_value::<NodeId>(serde_json::json!(5)).is_err());
    }

    #[test]
    fn seeded_source_is_deterministic() {
        let take = |seed| {
            let source = SeededIdSource::new(seed);
            (0..100)
                .map(|_| source.next_id::<NodeId>())
                .collect::<Vec<_>>()
        };
        let a = take(7);
        assert_eq!(a, take(7));
        assert_ne!(a, take(8));
        assert!(a.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(a.iter().all(|id| is_v7(&id.as_uuid())));
        assert_eq!(a.iter().collect::<HashSet<_>>().len(), a.len());
    }

    #[test]
    fn system_person_is_a_valid_v7_constant() {
        assert!(is_v7(&SYSTEM_PERSON.as_uuid()));
        assert_eq!(
            SYSTEM_PERSON.to_string().parse::<PersonId>().unwrap(),
            SYSTEM_PERSON
        );
        let source = SystemIdSource::new();
        assert_ne!(source.next_id::<PersonId>(), SYSTEM_PERSON);
    }

    #[test]
    fn peer_id_is_a_decimal_string() {
        let peer = PeerId::new(u64::MAX - 1);
        let json = serde_json::to_value(peer).unwrap();
        assert_eq!(json, serde_json::json!("18446744073709551614"));
        assert_eq!(serde_json::from_value::<PeerId>(json).unwrap(), peer);
        assert!("+1".parse::<PeerId>().is_err());
        assert!("01".parse::<PeerId>().is_err());
        assert!("-1".parse::<PeerId>().is_err());
        assert!("18446744073709551616".parse::<PeerId>().is_err());
    }
}

#[cfg(test)]
mod derived {
    use super::*;

    fn workspace(seed: u64) -> WorkspaceId {
        SeededIdSource::new(seed).next_id()
    }

    #[test]
    fn the_same_inputs_give_the_same_id() {
        let first: NodeId = derived_id(workspace(1), "migrate:add-inbox");
        let second: NodeId = derived_id(workspace(1), "migrate:add-inbox");
        assert_eq!(first, second);
    }

    #[test]
    fn the_value_is_pinned() {
        // Derived IDs are stored in documents: a change here would give the same entity two IDs.
        let id: PersonId = derived_id(
            "01900000-0000-7000-8000-000000000001".parse().unwrap(),
            "pin",
        );
        assert_eq!(id.to_string(), "00000000-0001-78b6-8353-765644319235");
    }

    #[test]
    fn different_purposes_and_workspaces_give_different_ids() {
        let base: NodeId = derived_id(workspace(1), "a");
        assert_ne!(base, derived_id::<NodeId>(workspace(1), "b"));
        assert_ne!(base, derived_id::<NodeId>(workspace(2), "a"));
        assert_ne!(
            derived_id::<NodeId>(workspace(1), "ab"),
            derived_id::<NodeId>(workspace(1), "a\0b")
        );
    }

    #[test]
    fn every_result_parses_as_a_v7_id_and_never_equals_the_system_person() {
        for n in 0..200_u64 {
            let id: NodeId = derived_id(workspace(n % 7), &format!("purpose-{n}"));
            let text = id.to_string();
            assert_eq!(text.parse::<NodeId>(), Ok(id), "{text}");
            assert!(is_v7(&id.as_uuid()), "{text}");
            assert_ne!(id.as_uuid(), SYSTEM_PERSON.as_uuid());
            let (millis, _) = split_v7(id.as_uuid());
            assert_eq!(millis, DERIVED_MILLIS);
        }
    }
}

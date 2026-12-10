//! Shared test builders for the field modules.

use std::str::FromStr;

use super::{FieldDef, FieldLookup, FieldOption, FieldType};
use crate::audit::{Audit, Tombstone};
use crate::ids::{FieldId, OptionId, PersonId};
use crate::rank::Rank;
use crate::time::Timestamp;

/// A well-formed `UUIDv7` whose last byte is `n`.
pub fn id<T: FromStr>(n: u8) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("01900000-0000-7000-8000-0000000000{n:02x}")
        .parse()
        .unwrap()
}

pub fn audit() -> Audit {
    Audit::created(Timestamp::from_millis(1_000), id::<PersonId>(0x10))
}

pub fn tombstone() -> Tombstone {
    Tombstone::new(Timestamp::from_millis(2_000), id::<PersonId>(0x11))
}

/// The rank `slot` steps after the first rank.
pub fn rank(slot: u8) -> Rank {
    let mut rank = Rank::first();
    for _ in 0..slot {
        rank = Rank::after(&rank);
    }
    rank
}

/// The option with ID `n`, ranked by `n`.
pub fn option(n: u8, name: &str, deleted: bool) -> FieldOption {
    FieldOption {
        id: id::<OptionId>(n),
        name: name.to_owned(),
        rank: rank(n),
        tombstone: deleted.then(tombstone),
    }
}

/// A live, optional field with ID `n`.
pub fn def(n: u8, name: &str, field_type: FieldType) -> FieldDef {
    FieldDef {
        id: id::<FieldId>(n),
        name: name.to_owned(),
        field_type,
        options: Vec::new(),
        required: false,
        audit: audit(),
        tombstone: None,
    }
}

/// A live select field with options 1 "Low", 2 "Mid", 3 "High" and a deleted option 4 "Old".
pub fn select(n: u8, field_type: FieldType) -> FieldDef {
    FieldDef {
        options: vec![
            option(1, "Low", false),
            option(2, "Mid", false),
            option(3, "High", false),
            option(4, "Old", true),
        ],
        ..def(n, "Level", field_type)
    }
}

/// Persons `0x11` and `0x12` are live.
pub struct Persons;

impl FieldLookup for Persons {
    fn is_live_person(&self, person: PersonId) -> bool {
        person == id(0x11) || person == id(0x12)
    }
}

pub fn person_value(n: u8) -> super::FieldValue {
    super::FieldValue::Person(id(n))
}

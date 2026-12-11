//! Fractional rank keys for manual order in flat views and board columns (ADR-0005, rule 3).
//!
//! A rank is an opaque string. Comparing two ranks as strings gives the same order as comparing
//! the keys they encode, so SQLite `ORDER BY rank` and the in-memory order agree. A new rank
//! between two neighbours never changes the neighbours, so a reorder writes one entity.
//!
//! Keys come from `loro_fractional_index`, the implementation Loro uses for tree sibling order.
//! Generation is deterministic: no jitter, no randomness. Two replicas that insert between the
//! same neighbours concurrently therefore produce the same key; readers break such ties by
//! node ID. An insert adds at most one byte (two characters) to the longer neighbour, so repeated
//! inserts into one gap are bounded by [`MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS`]; a rebalance
//! of a long list is a separate command.

use std::fmt;
use std::str::FromStr;

use loro_fractional_index::FractionalIndex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The last byte of every key the generator makes.
const TERMINATOR: u8 = 0x80;

/// Upper bound, in characters of the rank string, for a key after 1,000 inserts into the same
/// gap, whichever side each insert goes to. Every insert adds at most one byte (two characters)
/// to the longer neighbour. Measured: 20 or 22 characters when each insert goes next to the same
/// neighbour, 2,002 characters (1,001 bytes) when inserts alternate sides, the worst case.
pub const MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS: usize = 2_048;

/// Why a rank could not be parsed or made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RankError {
    /// The text is not an uppercase hex key ending in the terminator byte.
    #[error("not a rank key: {0:?}")]
    Invalid(String),
    /// There is no key strictly between two ranks that are equal or given in the wrong order.
    #[error("no rank fits between {lower} and {upper}")]
    NoRoom { lower: Rank, upper: Rank },
}

/// A position among siblings, as an order-preserving string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Rank(String);

fn decode(text: &str) -> Option<Vec<u8>> {
    let valid = !text.is_empty()
        && text.len().is_multiple_of(2)
        && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'));
    if !valid {
        return None;
    }
    let bytes = text.as_bytes();
    let nibble = |b: u8| if b <= b'9' { b - b'0' } else { b - b'A' + 10 };
    let decoded: Vec<u8> = bytes
        .chunks(2)
        .map(|pair| (nibble(pair[0]) << 4) | nibble(pair[1]))
        .collect();
    (decoded.last() == Some(&TERMINATOR)).then_some(decoded)
}

impl Rank {
    fn from_key(key: &FractionalIndex) -> Self {
        Self(key.to_string())
    }

    fn key(&self) -> FractionalIndex {
        // A `Rank` is only built from `FromStr` or from the generator, so it always decodes.
        FractionalIndex::from_bytes(decode(&self.0).unwrap_or_else(|| vec![TERMINATOR]))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The rank of the first item in an empty list.
    #[must_use]
    pub fn first() -> Self {
        Self::from_key(&FractionalIndex::default())
    }

    /// A rank that sorts before `upper`.
    #[must_use]
    pub fn before(upper: &Rank) -> Self {
        Self::from_key(&FractionalIndex::new_before(&upper.key()))
    }

    /// A rank that sorts after `lower`.
    #[must_use]
    pub fn after(lower: &Rank) -> Self {
        Self::from_key(&FractionalIndex::new_after(&lower.key()))
    }

    /// A rank that sorts strictly between `lower` and `upper`.
    ///
    /// # Errors
    ///
    /// [`RankError::NoRoom`] when `lower` is not strictly less than `upper`.
    pub fn between(lower: &Rank, upper: &Rank) -> Result<Self, RankError> {
        if lower >= upper {
            return Err(RankError::NoRoom {
                lower: lower.clone(),
                upper: upper.clone(),
            });
        }
        FractionalIndex::new_between(&lower.key(), &upper.key())
            .map(|key| Self::from_key(&key))
            .ok_or_else(|| RankError::NoRoom {
                lower: lower.clone(),
                upper: upper.clone(),
            })
    }

    /// A rank for a new item next to the given neighbours: before the first (`lower` is
    /// `None`), after the last (`upper` is `None`), between two, or the first rank of an empty
    /// list.
    ///
    /// # Errors
    ///
    /// [`RankError::NoRoom`] when both neighbours are given and `lower` is not less than `upper`.
    pub fn place(lower: Option<&Rank>, upper: Option<&Rank>) -> Result<Self, RankError> {
        match (lower, upper) {
            (Some(lower), Some(upper)) => Self::between(lower, upper),
            (Some(lower), None) => Ok(Self::after(lower)),
            (None, Some(upper)) => Ok(Self::before(upper)),
            (None, None) => Ok(Self::first()),
        }
    }
}

impl fmt::Display for Rank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Rank {
    type Err = RankError;

    fn from_str(text: &str) -> Result<Self, RankError> {
        decode(text)
            .map(|_| Self(text.to_owned()))
            .ok_or_else(|| RankError::Invalid(text.to_owned()))
    }
}

impl Serialize for Rank {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Rank {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn assert_strictly_between(lower: Option<&Rank>, key: &Rank, upper: Option<&Rank>) {
        if let Some(lower) = lower {
            assert!(lower < key, "{lower} must sort before {key}");
        }
        if let Some(upper) = upper {
            assert!(key < upper, "{key} must sort before {upper}");
        }
    }

    /// How each insert into a gap picks its neighbours.
    #[derive(Debug, Clone, Copy)]
    enum Side {
        /// Between the lower neighbour and the key made last.
        TowardLower,
        /// Between the key made last and the upper neighbour.
        TowardUpper,
        /// Alternating, the worst case for key growth.
        Alternate,
    }

    /// Inserts `count` keys into the gap between `lower` and `upper`, each one between the
    /// current pair of neighbours chosen by `side`. Returns every key made, in creation order.
    fn fill_gap(lower: &Rank, upper: &Rank, count: usize, side: Side) -> Vec<Rank> {
        let mut made = Vec::with_capacity(count);
        let (mut low, mut high) = (lower.clone(), upper.clone());
        for i in 0..count {
            let key = Rank::between(&low, &high).unwrap();
            assert_strictly_between(Some(lower), &key, Some(upper));
            assert_strictly_between(Some(&low), &key, Some(&high));
            let toward_lower = match side {
                Side::TowardLower => true,
                Side::TowardUpper => false,
                Side::Alternate => i % 2 == 0,
            };
            if toward_lower {
                high = key.clone();
            } else {
                low = key.clone();
            }
            made.push(key);
        }
        made
    }

    fn assert_all_distinct(keys: &[Rank]) {
        let mut sorted = keys.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "every key must be distinct");
    }

    #[test]
    fn repeated_inserts_same_gap() {
        let lower = Rank::first();
        let upper = Rank::after(&lower);
        for side in [Side::TowardLower, Side::TowardUpper, Side::Alternate] {
            let made = fill_gap(&lower, &upper, 1_000, side);
            assert_all_distinct(&made);
            let longest = made.iter().map(|k| k.as_str().len()).max().unwrap();
            assert!(
                longest <= MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS,
                "{side:?}: key of {longest} characters exceeds the documented bound"
            );
        }
    }

    #[test]
    fn repeated_inserts_at_both_ends() {
        let first = Rank::first();
        let mut head = first.clone();
        let mut tail = first.clone();
        let mut keys = vec![first];
        for _ in 0..1_000 {
            let new_head = Rank::before(&head);
            assert!(new_head < head);
            head = new_head;
            keys.push(head.clone());
            let new_tail = Rank::after(&tail);
            assert!(tail < new_tail);
            tail = new_tail;
            keys.push(tail.clone());
        }
        assert_all_distinct(&keys);
        assert!(head.as_str().len() <= MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS);
        assert!(tail.as_str().len() <= MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS);
    }

    #[test]
    fn documented_growth_figures_hold() {
        let lower = Rank::first();
        let upper = Rank::after(&lower);
        let longest = |side| {
            fill_gap(&lower, &upper, 1_000, side)
                .iter()
                .map(|k| k.as_str().len())
                .max()
                .unwrap()
        };
        assert_eq!(longest(Side::TowardLower), 20);
        assert_eq!(longest(Side::TowardUpper), 22);
        assert_eq!(longest(Side::Alternate), 2_002);
    }

    #[test]
    fn between_refuses_equal_and_reversed_neighbours() {
        let a = Rank::first();
        let b = Rank::after(&a);
        assert!(matches!(
            Rank::between(&a, &a),
            Err(RankError::NoRoom { .. })
        ));
        assert!(matches!(
            Rank::between(&b, &a),
            Err(RankError::NoRoom { .. })
        ));
    }

    #[test]
    fn place_covers_every_neighbour_shape() {
        let a = Rank::first();
        let b = Rank::after(&a);
        assert_eq!(Rank::place(None, None).unwrap(), a);
        assert!(Rank::place(None, Some(&a)).unwrap() < a);
        assert!(Rank::place(Some(&b), None).unwrap() > b);
        let mid = Rank::place(Some(&a), Some(&b)).unwrap();
        assert_strictly_between(Some(&a), &mid, Some(&b));
        assert!(Rank::place(Some(&b), Some(&a)).is_err());
    }

    #[test]
    fn parsing_accepts_only_canonical_keys() {
        for good in ["80", "8180", "00817F80"] {
            assert_eq!(good.parse::<Rank>().unwrap().as_str(), good);
        }
        for bad in ["", "8", "81", "8o80", "7f80", "808", "80 ", "0x80", "８０"] {
            assert!(bad.parse::<Rank>().is_err(), "{bad:?} must be refused");
        }
        assert!(serde_json::from_value::<Rank>(serde_json::json!("zz")).is_err());
        let rank = Rank::first();
        let json = serde_json::to_value(&rank).unwrap();
        assert_eq!(json, serde_json::json!("80"));
        assert_eq!(serde_json::from_value::<Rank>(json).unwrap(), rank);
    }

    #[test]
    fn generation_is_deterministic() {
        let a = Rank::first();
        let b = Rank::after(&a);
        assert_eq!(Rank::between(&a, &b), Rank::between(&a, &b));
    }

    /// One step of a random edit script over a list of ranks.
    #[derive(Debug, Clone)]
    enum Edit {
        Front,
        Back,
        After(usize),
    }

    fn edit() -> impl Strategy<Value = Edit> {
        prop_oneof![
            Just(Edit::Front),
            Just(Edit::Back),
            (0usize..10_000).prop_map(Edit::After),
        ]
    }

    proptest! {
        #[test]
        fn random_edits_keep_a_strictly_ordered_list(edits in prop::collection::vec(edit(), 1..400)) {
            let mut list = vec![Rank::first()];
            for edit in edits {
                match edit {
                    Edit::Front => {
                        let key = Rank::before(&list[0]);
                        list.insert(0, key);
                    }
                    Edit::Back => {
                        let key = Rank::after(list.last().unwrap());
                        list.push(key);
                    }
                    Edit::After(n) => {
                        let at = n % list.len();
                        let upper = list.get(at + 1);
                        let key = Rank::place(Some(&list[at]), upper).unwrap();
                        list.insert(at + 1, key);
                    }
                }
            }
            prop_assert!(list.windows(2).all(|pair| pair[0] < pair[1]));
        }

        #[test]
        fn repeated_inserts_same_gap_at_any_position(
            prefix in prop::collection::vec(0usize..100, 0..20),
            side in prop_oneof![Just(Side::TowardLower), Just(Side::TowardUpper), Just(Side::Alternate)],
        ) {
            let mut list = vec![Rank::first()];
            for n in prefix {
                let at = n % list.len();
                let key = Rank::place(Some(&list[at]), list.get(at + 1)).unwrap();
                list.insert(at + 1, key);
            }
            let upper = Rank::after(list.last().unwrap());
            let lower = list.last().unwrap().clone();
            let made = fill_gap(&lower, &upper, 1_000, side);
            assert_all_distinct(&made);
            let longest = made.iter().map(|k| k.as_str().len()).max().unwrap();
            prop_assert!(longest <= MAX_KEY_LEN_AFTER_1000_SAME_GAP_INSERTS + upper.as_str().len());
        }

        #[test]
        fn an_insert_adds_at_most_one_byte(edits in prop::collection::vec(edit(), 1..200)) {
            let mut list = vec![Rank::first()];
            for edit in edits {
                let (at, lower, upper) = match edit {
                    Edit::Front => (0, None, list.first().cloned()),
                    Edit::Back => (list.len(), list.last().cloned(), None),
                    Edit::After(n) => {
                        let at = n % list.len();
                        (at + 1, Some(list[at].clone()), list.get(at + 1).cloned())
                    }
                };
                let key = Rank::place(lower.as_ref(), upper.as_ref()).unwrap();
                let longest = [&lower, &upper].into_iter().flatten().map(|r| r.as_str().len()).max().unwrap_or(2);
                prop_assert!(key.as_str().len() <= longest + 2);
                list.insert(at, key);
            }
        }

        #[test]
        fn string_order_equals_key_order(a in 0usize..64, b in 0usize..64) {
            let mut keys = vec![Rank::first()];
            for i in 0..64 {
                let key = if i % 3 == 0 {
                    Rank::before(&keys[0])
                } else {
                    Rank::place(keys.get(i % keys.len()), keys.get((i % keys.len()) + 1)).unwrap()
                };
                keys.push(key);
            }
            let (ka, kb) = (&keys[a], &keys[b]);
            prop_assert_eq!(ka.cmp(kb), ka.key().cmp(&kb.key()));
        }
    }
}

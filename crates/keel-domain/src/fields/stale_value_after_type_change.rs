//! A stored value records the type it was written as. Read against a definition whose type
//! changed since (a type change concurrent with an edit), it reads as invalid: it is never
//! reinterpreted as the new type, never panics, and stays in the document (ARCHITECTURE.md
//! section 4.1).

use proptest::prelude::*;
use serde_json::{Value, json};

use super::fixtures::{id, select};
use super::{FieldRead, FieldType, FieldValue, read_value};
use crate::ids::OptionId;
use crate::time::LocalDate;

/// A value of `field_type` as the document stores it, valid for the `select` fixture's options
/// (option 4 there is deleted, which still reads).
fn stored(field_type: FieldType) -> BoxedStrategy<Value> {
    let option = || (1u8..=4).prop_map(id::<OptionId>);
    match field_type {
        FieldType::Text => ".{0,40}".prop_map(FieldValue::Text).boxed(),
        FieldType::Number => prop_oneof![any::<i32>().prop_map(f64::from), -1.0e9..1.0e9f64]
            .prop_map(FieldValue::Number)
            .boxed(),
        FieldType::Date => (1u16..=9999, 1u8..=12, 1u8..=28)
            .prop_map(|(y, m, d)| FieldValue::Date(LocalDate::new(y, m, d).unwrap()))
            .boxed(),
        FieldType::SingleSelect => option().prop_map(FieldValue::SingleSelect).boxed(),
        FieldType::MultiSelect => prop::sample::subsequence((1u8..=4).collect::<Vec<_>>(), 0..=4)
            .prop_map(|picked| FieldValue::MultiSelect(picked.into_iter().map(id).collect()))
            .boxed(),
        FieldType::Person => (0x11u8..=0x12)
            .prop_map(|n| FieldValue::Person(id(n)))
            .boxed(),
        FieldType::Checkbox => any::<bool>().prop_map(FieldValue::Checkbox).boxed(),
        FieldType::Url => "[a-z]{1,8}"
            .prop_map(|host| FieldValue::Url(format!("https://{host}.example/")))
            .boxed(),
    }
    .prop_map(|value| value.to_json())
    .boxed()
}

/// Whether `value` holds exactly the data of `raw`. JSON writes the integer `3` and the float
/// `3.0` differently for one number, so numbers compare by value.
fn is_the_stored_data(value: &FieldValue, raw: &Value) -> bool {
    match value {
        FieldValue::Number(number) => {
            raw["type"] == json!("number") && raw["value"].as_f64() == Some(*number)
        }
        _ => value.to_json() == *raw,
    }
}

fn any_type() -> impl Strategy<Value = FieldType> {
    prop::sample::select(FieldType::ALL.to_vec())
}

/// JSON of any shape, to show nothing a document holds can make the reader panic.
fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        any::<f64>().prop_map(|n| json!(n)),
        ".{0,40}".prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::hash_map("[a-z]{1,4}", inner, 0..3)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
}

proptest! {
    /// Whatever the old type wrote, reading it as the new type yields the stored data when the
    /// type is unchanged and invalid for every other pair, including the pairs whose payloads
    /// are both plain strings.
    #[test]
    fn every_old_type_against_every_new_type(
        (old, raw) in any_type().prop_flat_map(|t| stored(t).prop_map(move |raw| (t, raw))),
        new in any_type(),
    ) {
        let read = read_value(&select(1, new), &raw);
        if old == new {
            let FieldRead::Value(value) = read else {
                return Err(TestCaseError::fail(format!("{old:?} reads as itself: {read:?}")));
            };
            prop_assert_eq!(value.field_type(), new);
            prop_assert!(is_the_stored_data(&value, &raw), "{value:?} from {raw}");
        } else {
            prop_assert_eq!(&read, &FieldRead::Invalid, "{:?} read as {:?}", old, new);
        }
    }

    #[test]
    fn json_of_any_shape_reads_without_panicking(new in any_type(), raw in any_json()) {
        let def = select(1, new);
        match read_value(&def, &raw) {
            FieldRead::Value(value) => {
                prop_assert_eq!(value.field_type(), new);
                prop_assert!(is_the_stored_data(&value, &raw), "{value:?} from {raw}");
            }
            FieldRead::Empty => prop_assert!(raw.is_null()),
            FieldRead::Invalid => {}
        }
    }
}

#[test]
fn a_stored_value_of_the_old_type_is_invalid_not_converted() {
    let read = |new, raw: Value| read_value(&select(1, new), &raw);
    let option = id::<OptionId>(1);
    let tagged = |field_type: &str, value: Value| json!({"type": field_type, "value": value});

    // A single select that became text or a person is not read as the option ID's text.
    let chosen = FieldValue::SingleSelect(option).to_json();
    assert_eq!(read(FieldType::Text, chosen.clone()), FieldRead::Invalid);
    assert_eq!(read(FieldType::Person, chosen.clone()), FieldRead::Invalid);
    assert_eq!(
        read(FieldType::SingleSelect, chosen),
        FieldRead::Value(FieldValue::SingleSelect(option))
    );
    // A text that happens to parse as the new type is still not that type's value.
    let date_text = FieldValue::Text("2026-01-05".to_owned()).to_json();
    assert_eq!(read(FieldType::Date, date_text), FieldRead::Invalid);
    let url_text = FieldValue::Text("https://example.com/".to_owned()).to_json();
    assert_eq!(read(FieldType::Url, url_text), FieldRead::Invalid);
    // A number is not turned into its text, a boolean is not turned into "true".
    assert_eq!(
        read(FieldType::Text, FieldValue::Number(42.0).to_json()),
        FieldRead::Invalid
    );
    assert_eq!(
        read(FieldType::Text, FieldValue::Checkbox(true).to_json()),
        FieldRead::Invalid
    );
    // A list is not collapsed to its first element, a scalar is not wrapped into a list.
    assert_eq!(
        read(
            FieldType::SingleSelect,
            FieldValue::MultiSelect(vec![option]).to_json()
        ),
        FieldRead::Invalid
    );
    assert_eq!(
        read(
            FieldType::MultiSelect,
            FieldValue::SingleSelect(option).to_json()
        ),
        FieldRead::Invalid
    );
    // A bare payload without the type it was written as is not a stored value.
    assert_eq!(read(FieldType::Number, json!(42)), FieldRead::Invalid);
    assert_eq!(read(FieldType::Text, json!("42")), FieldRead::Invalid);
    assert_eq!(read(FieldType::Checkbox, json!(true)), FieldRead::Invalid);
    // A malformed stored form: unknown type, extra key, missing payload.
    assert_eq!(
        read(FieldType::Text, tagged("formula", json!("x"))),
        FieldRead::Invalid
    );
    assert_eq!(
        read(
            FieldType::Text,
            json!({"type": "text", "value": "x", "extra": 1})
        ),
        FieldRead::Invalid
    );
    assert_eq!(
        read(FieldType::Text, json!({"type": "text"})),
        FieldRead::Invalid
    );
    // Right type, but the payload does not fit it.
    assert_eq!(
        read(FieldType::Date, tagged("date", json!("soon"))),
        FieldRead::Invalid
    );
    assert_eq!(
        read(
            FieldType::Date,
            tagged("date", json!("2026-01-05T10:00:00Z"))
        ),
        FieldRead::Invalid
    );
    assert_eq!(
        read(FieldType::Url, tagged("url", json!("2026-01-05"))),
        FieldRead::Invalid
    );
    assert_eq!(
        read(FieldType::Person, tagged("person", json!("alice"))),
        FieldRead::Invalid
    );
    // An option the field has never had, and an option named twice.
    assert_eq!(
        read(
            FieldType::SingleSelect,
            FieldValue::SingleSelect(id(0x77)).to_json()
        ),
        FieldRead::Invalid
    );
    assert_eq!(
        read(
            FieldType::MultiSelect,
            FieldValue::MultiSelect(vec![option, option]).to_json()
        ),
        FieldRead::Invalid
    );
}

#[test]
fn null_reads_as_empty_for_every_type() {
    for field_type in FieldType::ALL {
        assert_eq!(
            read_value(&select(1, field_type), &Value::Null),
            FieldRead::Empty
        );
    }
}

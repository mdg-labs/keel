//! Stand-in types for the TypeScript bindings (ADR-0008). A field that crosses the Tauri boundary
//! names one of them in `#[specta(type = ...)]` where its Rust type cannot be exported as it is.
//! They are never constructed: serialization does not see them.

use std::collections::BTreeMap;

use serde::Serialize;
use specta::datatype::{DataType, Enum, Field, Primitive, Variant};
use specta::{Type, Types};

/// A number that reaches JavaScript as a finite `number`: a 64-bit integer that may round past
/// 2^53 - 1 (a timestamp in milliseconds, a byte count, a count of rows). The attribute on the
/// field says so where reviewers see it. The exporter writes `number`, where a bare `f64` would
/// be `number | null` and a bare `i64` or `u64` would fail the export.
pub struct FiniteNumber;

impl Type for FiniteNumber {
    /// The shape `serde_json::Number` has for the exporter, without its 64-bit variants: an
    /// untagged number that the exporter writes as `number`.
    fn definition(_: &mut Types) -> DataType {
        let mut number = Enum::default();
        number.variants.push((
            "f64".into(),
            Variant::unnamed()
                .field(Field::new(DataType::Primitive(Primitive::f64)))
                .build(),
        ));
        number.attributes.insert("serde:container:untagged", true);
        number.attributes.insert("specta:finite_number", true);
        DataType::Enum(number)
    }
}

/// A JSON value. `serde_json::Value` cannot be exported as it is, because its numbers include
/// 64-bit integers; this type has the same shape with the numbers as `number`.
#[derive(Serialize, Type)]
#[serde(untagged)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

//! Custom fields: the definitions a workspace owns, the typed values items hold for them, and
//! the rules that keep the two consistent.
//!
//! * [`FieldDef`] and [`FieldOption`] are the stored definitions; both are soft-deleted.
//! * [`FieldValue`] is a typed value. [`FieldValue::to_json`] is the stored form an item's
//!   `field_values` holds, `{"type": <field type>, "value": <payload>}`, so a stored value
//!   records the type it was written as; [`FieldValue::from_stored`] reads it back.
//!   [`FieldValue::parse`] reads the bare payload a client sends for a field of a known type.
//! * [`validate`] and [`validate_raw`] check a value against its definition before a command
//!   writes it; [`check_required`] and [`check_name`] cover the required flag and name rules.
//! * [`read_value`] interprets a stored value read against the *current* definition. A value
//!   written as another type than the definition's now (a type change concurrent with an edit),
//!   or one that is not a well-formed stored value, reads as [`FieldRead::Invalid`]: shown
//!   empty, never reinterpreted, and left in the document (ARCHITECTURE.md section 4.1).
//! * [`convert_value`] is the explicit table a field's type change applies to existing values.
//!
//! Select options are ordered by [`Rank`], with ties (two peers inserting into the same gap)
//! broken by option ID so every replica picks the same "first" option.

use serde::{Deserialize, Serialize};

use crate::audit::{Audit, Tombstone};
use crate::ids::{FieldId, OptionId, PersonId};
use crate::rank::Rank;
use crate::time::LocalDate;

mod convert;
mod names;
mod required;
mod validate;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod stale_value_after_type_change;

pub use convert::{Conversion, DropReason, convert_value};
pub use names::check_name;
pub use required::{Completeness, Write, check_required, completeness};
pub use validate::{MAX_TEXT_CHARS, validate, validate_raw};

/// What kind of value a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Text,
    Number,
    Date,
    SingleSelect,
    MultiSelect,
    Person,
    Checkbox,
    Url,
}

impl FieldType {
    /// Every type, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Text,
        Self::Number,
        Self::Date,
        Self::SingleSelect,
        Self::MultiSelect,
        Self::Person,
        Self::Checkbox,
        Self::Url,
    ];

    /// Whether values of this type pick from the field's options.
    #[must_use]
    pub const fn has_options(self) -> bool {
        matches!(self, Self::SingleSelect | Self::MultiSelect)
    }
}

/// Why a field definition, name or value is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FieldError {
    #[error("the field name is empty")]
    EmptyName,
    #[error("another live field is already named {0:?} (names compare case-insensitively)")]
    DuplicateName(String),
    #[error("field {0} is deleted")]
    FieldDeleted(FieldId),
    #[error("a {found:?} value does not fit a {expected:?} field")]
    TypeMismatch {
        expected: FieldType,
        found: FieldType,
    },
    #[error("the value does not have the shape of a {expected:?} value")]
    WrongShape { expected: FieldType },
    #[error("a number must be finite")]
    NonFiniteNumber,
    #[error("the text has {chars} characters, more than {MAX_TEXT_CHARS}")]
    TextTooLong { chars: usize },
    #[error("a URL must be absolute and start with http:// or https://")]
    InvalidUrl,
    #[error("option {0} does not exist on the field")]
    UnknownOption(OptionId),
    #[error("option {0} is deleted")]
    DeletedOption(OptionId),
    #[error("option {0} is chosen more than once")]
    DuplicateOption(OptionId),
    #[error("person {0} is not a live person")]
    UnknownPerson(PersonId),
    #[error("field {0} is required and needs a value")]
    RequiredMissing(FieldId),
}

/// What validation needs to know about the rest of the document. It is a trait so the domain
/// stays free of storage; the command layer implements it over the document.
pub trait FieldLookup {
    fn is_live_person(&self, person: PersonId) -> bool;
}

/// One choice of a select field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FieldOption {
    pub id: OptionId,
    pub name: String,
    pub rank: Rank,
    pub tombstone: Option<Tombstone>,
}

impl FieldOption {
    /// Whether the option has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }
}

/// The definition of a custom field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FieldDef {
    pub id: FieldId,
    pub name: String,
    pub field_type: FieldType,
    /// Every option the field has ever had, deleted ones included; empty unless the type
    /// [`has_options`](FieldType::has_options). The display order is by `rank` (see
    /// [`FieldDef::live_options`]), not by position in this list.
    pub options: Vec<FieldOption>,
    pub required: bool,
    pub audit: Audit,
    pub tombstone: Option<Tombstone>,
}

impl FieldDef {
    /// Whether the field has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }

    /// The option with this ID, live or deleted.
    #[must_use]
    pub fn option(&self, id: OptionId) -> Option<&FieldOption> {
        self.options.iter().find(|option| option.id == id)
    }

    /// The live options in display order: by rank, ties by option ID.
    #[must_use]
    pub fn live_options(&self) -> Vec<&FieldOption> {
        let mut live: Vec<&FieldOption> = self.options.iter().filter(|o| o.is_live()).collect();
        live.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
        live
    }
}

/// A typed field value.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    Number(f64),
    Date(LocalDate),
    SingleSelect(OptionId),
    MultiSelect(Vec<OptionId>),
    Person(PersonId),
    Checkbox(bool),
    Url(String),
}

impl FieldValue {
    #[must_use]
    pub const fn field_type(&self) -> FieldType {
        match self {
            Self::Text(_) => FieldType::Text,
            Self::Number(_) => FieldType::Number,
            Self::Date(_) => FieldType::Date,
            Self::SingleSelect(_) => FieldType::SingleSelect,
            Self::MultiSelect(_) => FieldType::MultiSelect,
            Self::Person(_) => FieldType::Person,
            Self::Checkbox(_) => FieldType::Checkbox,
            Self::Url(_) => FieldType::Url,
        }
    }

    /// Whether the value holds nothing a user would call a value: blank text or URL, or a
    /// multi select without options. A `false` checkbox and a zero are values.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) | Self::Url(text) => text.trim().is_empty(),
            Self::MultiSelect(options) => options.is_empty(),
            Self::Number(_)
            | Self::Date(_)
            | Self::SingleSelect(_)
            | Self::Person(_)
            | Self::Checkbox(_) => false,
        }
    }

    /// The options the value points at.
    #[must_use]
    pub fn option_ids(&self) -> &[OptionId] {
        match self {
            Self::SingleSelect(option) => std::slice::from_ref(option),
            Self::MultiSelect(options) => options,
            Self::Text(_)
            | Self::Number(_)
            | Self::Date(_)
            | Self::Person(_)
            | Self::Checkbox(_)
            | Self::Url(_) => &[],
        }
    }

    /// The options the value points at that `def` has deleted. Such a value stays readable; a
    /// new value that uses one is refused by [`validate`].
    #[must_use]
    pub fn deleted_options(&self, def: &FieldDef) -> Vec<OptionId> {
        self.option_ids()
            .iter()
            .copied()
            .filter(|id| def.option(*id).is_some_and(|option| !option.is_live()))
            .collect()
    }

    /// Reads a bare JSON payload as a value of `field_type`. Only the shape is checked: text and URLs are
    /// strings, a number is a JSON number, a date is `YYYY-MM-DD` (a date-time does not parse),
    /// an option or person is an ID string, a multi select is an array of ID strings, a checkbox
    /// is a boolean. Whether the value is acceptable is [`validate`]'s question.
    ///
    /// # Errors
    ///
    /// [`FieldError::WrongShape`] when the JSON does not have the shape of the type.
    pub fn parse(field_type: FieldType, raw: &serde_json::Value) -> Result<Self, FieldError> {
        let wrong = || FieldError::WrongShape {
            expected: field_type,
        };
        let text = || raw.as_str().ok_or_else(wrong);
        Ok(match field_type {
            FieldType::Text => Self::Text(text()?.to_owned()),
            FieldType::Url => Self::Url(text()?.to_owned()),
            FieldType::Number => Self::Number(raw.as_f64().ok_or_else(wrong)?),
            FieldType::Date => Self::Date(text()?.parse().map_err(|_| wrong())?),
            FieldType::SingleSelect => Self::SingleSelect(text()?.parse().map_err(|_| wrong())?),
            FieldType::Person => Self::Person(text()?.parse().map_err(|_| wrong())?),
            FieldType::Checkbox => Self::Checkbox(raw.as_bool().ok_or_else(wrong)?),
            FieldType::MultiSelect => Self::MultiSelect(
                raw.as_array()
                    .ok_or_else(wrong)?
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .and_then(|text| text.parse().ok())
                            .ok_or_else(wrong)
                    })
                    .collect::<Result<_, _>>()?,
            ),
        })
    }

    /// The bare JSON payload of the value, without the type it was written as. A non-finite
    /// number, which [`validate`] refuses, maps to `null`.
    #[must_use]
    fn payload_json(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            Self::Text(text) | Self::Url(text) => Value::String(text.clone()),
            Self::Number(number) => {
                serde_json::Number::from_f64(*number).map_or(Value::Null, Value::Number)
            }
            Self::Date(date) => Value::String(date.to_string()),
            Self::SingleSelect(option) => Value::String(option.to_string()),
            Self::MultiSelect(options) => Value::Array(
                options
                    .iter()
                    .map(|o| Value::String(o.to_string()))
                    .collect(),
            ),
            Self::Person(person) => Value::String(person.to_string()),
            Self::Checkbox(checked) => Value::Bool(*checked),
        }
    }

    /// The raw JSON the document stores for the value: `{"type": <field type>, "value":
    /// <payload>}`. The type tag is what lets a later read tell a value written for another
    /// type from one written for the current type when both are plain strings.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let mut object = serde_json::Map::new();
        object.insert(STORED_TYPE.to_owned(), serde_json::json!(self.field_type()));
        object.insert(STORED_VALUE.to_owned(), self.payload_json());
        serde_json::Value::Object(object)
    }

    /// Reads the stored form [`to_json`](Self::to_json) writes, as a value of the type it records.
    /// `None` when the JSON is not that form: not an object with exactly a known `type` and a
    /// `value`, or a `value` that is not a well-formed payload of that type.
    #[must_use]
    pub fn from_stored(raw: &serde_json::Value) -> Option<Self> {
        let object = raw.as_object().filter(|object| object.len() == 2)?;
        let field_type =
            serde_json::from_value::<FieldType>(object.get(STORED_TYPE)?.clone()).ok()?;
        Self::parse(field_type, object.get(STORED_VALUE)?).ok()
    }
}

/// The key of the type a stored value was written as.
const STORED_TYPE: &str = "type";
/// The key of the payload of a stored value.
const STORED_VALUE: &str = "value";

/// A stored value read against the current definition.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldRead {
    /// Nothing is stored (or `null` is).
    Empty,
    Value(FieldValue),
    /// Something is stored, but not a value of the field's current type. It is shown as empty and
    /// stays in the document.
    Invalid,
}

/// Reads the raw JSON stored for a field against the field's current definition.
///
/// The value is [`FieldRead::Invalid`] when it is not a well-formed stored value (see
/// [`FieldValue::from_stored`]), when it was written as another type than the definition's
/// current one, when a URL is not an absolute `http` or `https` one, when it names an option the
/// definition has never had, or when a multi select names an option twice. A value that names a
/// *deleted* option is still a value; see [`FieldValue::deleted_options`].
#[must_use]
pub fn read_value(def: &FieldDef, raw: &serde_json::Value) -> FieldRead {
    if raw.is_null() {
        return FieldRead::Empty;
    }
    let Some(value) = FieldValue::from_stored(raw) else {
        return FieldRead::Invalid;
    };
    if value.field_type() != def.field_type {
        return FieldRead::Invalid;
    }
    if matches!(&value, FieldValue::Url(url) if !validate::is_http_url(url)) {
        return FieldRead::Invalid;
    }
    let options = value.option_ids();
    let known = options.iter().all(|id| def.option(*id).is_some());
    let distinct = options
        .iter()
        .enumerate()
        .all(|(at, id)| !options[..at].contains(id));
    if known && distinct {
        FieldRead::Value(value)
    } else {
        FieldRead::Invalid
    }
}

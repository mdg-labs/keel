//! The required flag. A required field must have a value when an item is created and cannot be
//! cleared later, but an item that has no value for a field that became required afterwards (or
//! that a merge left without one) is *incomplete*, never an error and never rewritten
//! (ARCHITECTURE.md section 4.1).
//!
//! Only live fields enabled for the item's project count; a deleted field is hidden, so it is
//! never required. Choosing which fields those are belongs to the commands.

use super::{FieldDef, FieldError, FieldRead, FieldValue};

/// The kind of write whose result is checked against the required flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    /// The item is being created.
    Create,
    /// The item exists; `had_value` says whether it holds a value for the field now.
    Update { had_value: bool },
}

/// Checks that a write leaves a required field with a value.
///
/// A create with no value, or a write that clears an existing value, is refused. An update
/// that leaves an already-empty field empty is not: the item was incomplete before and stays so.
/// A blank text or URL and a multi select without options count as no value.
///
/// # Errors
///
/// [`FieldError::RequiredMissing`] when the field is required, live, and the write leaves it
/// without a value that was not already missing.
pub fn check_required(
    def: &FieldDef,
    new_value: Option<&FieldValue>,
    write: Write,
) -> Result<(), FieldError> {
    if !def.required || !def.is_live() {
        return Ok(());
    }
    if new_value.is_some_and(|value| !value.is_empty()) {
        return Ok(());
    }
    match write {
        Write::Create | Write::Update { had_value: true } => {
            Err(FieldError::RequiredMissing(def.id))
        }
        Write::Update { had_value: false } => Ok(()),
    }
}

/// Whether an item has what a field requires of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completeness {
    Complete,
    /// A required field without a value. The value may be missing, blank, or stored in a shape
    /// the field no longer has.
    Incomplete,
}

/// How complete an item is for one field, given what [`read_value`](super::read_value) returned.
#[must_use]
pub fn completeness(def: &FieldDef, read: &FieldRead) -> Completeness {
    let has_value = matches!(read, FieldRead::Value(value) if !value.is_empty());
    if def.required && def.is_live() && !has_value {
        Completeness::Incomplete
    } else {
        Completeness::Complete
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{def, id, select, tombstone};
    use super::super::{FieldType, FieldValue, read_value};
    use super::*;

    fn required(field_type: FieldType) -> FieldDef {
        FieldDef {
            required: true,
            ..def(1, "R", field_type)
        }
    }

    #[test]
    fn creating_an_item_needs_a_value_for_a_required_field() {
        let field = required(FieldType::Number);
        assert_eq!(
            check_required(&field, None, Write::Create),
            Err(FieldError::RequiredMissing(id(1)))
        );
        assert_eq!(
            check_required(&field, Some(&FieldValue::Number(0.0)), Write::Create),
            Ok(())
        );
    }

    #[test]
    fn clearing_an_existing_value_is_refused() {
        let field = required(FieldType::Text);
        assert_eq!(
            check_required(&field, None, Write::Update { had_value: true }),
            Err(FieldError::RequiredMissing(id(1)))
        );
        assert_eq!(
            check_required(
                &field,
                Some(&FieldValue::Text("  ".to_owned())),
                Write::Update { had_value: true }
            ),
            Err(FieldError::RequiredMissing(id(1)))
        );
        assert_eq!(
            check_required(
                &field,
                Some(&FieldValue::Text("x".to_owned())),
                Write::Update { had_value: true }
            ),
            Ok(())
        );
    }

    #[test]
    fn an_update_that_leaves_an_already_empty_field_empty_is_not_an_error() {
        let field = required(FieldType::Date);
        assert_eq!(
            check_required(&field, None, Write::Update { had_value: false }),
            Ok(())
        );
    }

    #[test]
    fn a_false_checkbox_and_a_zero_are_values() {
        assert_eq!(
            check_required(
                &required(FieldType::Checkbox),
                Some(&FieldValue::Checkbox(false)),
                Write::Create
            ),
            Ok(())
        );
        let multi = FieldDef {
            required: true,
            ..select(1, FieldType::MultiSelect)
        };
        assert_eq!(
            check_required(
                &multi,
                Some(&FieldValue::MultiSelect(Vec::new())),
                Write::Create
            ),
            Err(FieldError::RequiredMissing(id(1)))
        );
    }

    #[test]
    fn optional_and_deleted_fields_never_require_a_value() {
        let optional = def(1, "O", FieldType::Text);
        assert_eq!(check_required(&optional, None, Write::Create), Ok(()));
        let mut deleted = required(FieldType::Text);
        deleted.tombstone = Some(tombstone());
        assert_eq!(check_required(&deleted, None, Write::Create), Ok(()));
        assert_eq!(
            completeness(&deleted, &FieldRead::Empty),
            Completeness::Complete
        );
    }

    #[test]
    fn an_item_without_a_value_for_a_newly_required_field_is_incomplete_not_an_error() {
        let mut field = def(1, "N", FieldType::Number);
        let raw = serde_json::Value::Null;
        assert_eq!(
            completeness(&field, &read_value(&field, &raw)),
            Completeness::Complete
        );

        field.required = true;
        assert_eq!(
            completeness(&field, &read_value(&field, &raw)),
            Completeness::Incomplete
        );
        assert_eq!(
            completeness(
                &field,
                &read_value(&field, &FieldValue::Number(3.0).to_json())
            ),
            Completeness::Complete
        );
        // A stored value of another type reads as invalid, which is incomplete too.
        assert_eq!(
            completeness(
                &field,
                &read_value(&field, &FieldValue::Text("3".to_owned()).to_json())
            ),
            Completeness::Incomplete
        );
    }
}

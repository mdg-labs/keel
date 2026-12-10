//! Field names: non-empty, and unique among live fields, compared case-insensitively. A deleted
//! field's name can be reused. Two live fields can still end up with one name after a merge;
//! that state is shown with a marker, not rejected (ARCHITECTURE.md section 4.1), so this check
//! belongs to the commands that create or rename a field.

use super::{FieldDef, FieldError};
use crate::ids::FieldId;

/// Checks that `name` can be given to a field.
///
/// `renaming` is the field being renamed, so it does not clash with its own current name; pass
/// `None` for a new field.
///
/// # Errors
///
/// [`FieldError::EmptyName`] for a blank name, [`FieldError::DuplicateName`] when another live
/// field in `defs` already has the name.
pub fn check_name(
    defs: &[FieldDef],
    name: &str,
    renaming: Option<FieldId>,
) -> Result<(), FieldError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(FieldError::EmptyName);
    }
    let wanted = name.to_lowercase();
    let taken = defs.iter().any(|def| {
        def.is_live() && Some(def.id) != renaming && def.name.trim().to_lowercase() == wanted
    });
    if taken {
        Err(FieldError::DuplicateName(name.to_owned()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::FieldType;
    use super::super::fixtures::{def, id, tombstone};
    use super::*;

    fn defs() -> Vec<FieldDef> {
        vec![
            def(1, "Estimate", FieldType::Number),
            def(2, "Customer", FieldType::Text),
        ]
    }

    #[test]
    fn a_new_name_is_accepted() {
        assert_eq!(check_name(&defs(), "Sprint", None), Ok(()));
    }

    #[test]
    fn names_are_unique_ignoring_case_and_padding() {
        for taken in ["Estimate", "estimate", "ESTIMATE", "  Estimate "] {
            assert_eq!(
                check_name(&defs(), taken, None),
                Err(FieldError::DuplicateName(taken.trim().to_owned())),
                "{taken:?}"
            );
        }
    }

    #[test]
    fn a_blank_name_is_refused() {
        for blank in ["", "   "] {
            assert_eq!(check_name(&defs(), blank, None), Err(FieldError::EmptyName));
        }
    }

    #[test]
    fn a_deleted_fields_name_can_be_reused() {
        let mut all = defs();
        all[0].tombstone = Some(tombstone());
        assert_eq!(check_name(&all, "estimate", None), Ok(()));
    }

    #[test]
    fn a_field_can_keep_or_recase_its_own_name_but_not_take_anothers() {
        let all = defs();
        assert_eq!(check_name(&all, "ESTIMATE", Some(id(1))), Ok(()));
        assert_eq!(
            check_name(&all, "customer", Some(id(1))),
            Err(FieldError::DuplicateName("customer".to_owned()))
        );
    }
}

//! What happens to a stored value when its field changes type: the "migration" of field values.
//!
//! [`convert_value`] answers for one value and one `(from, to)` pair of types. The table below is
//! the whole behaviour; the code spells out every one of the 64 pairs, with no default arm, so a
//! new [`FieldType`] cannot be added without deciding each of its conversions.
//!
//! * **Kept**: the same data in the new type, losslessly (the identical type; text to and from a
//!   URL; one option moved between single and multi select).
//! * **Converted**: re-expressed by parsing or formatting; it may lose information.
//! * **Dropped**: no meaningful value in the new type; the reason says why.
//!
//! | from \ to     | text | number | date | single | multi | person | checkbox | URL |
//! |---------------|------|--------|------|--------|-------|--------|----------|-----|
//! | text          | keep | parse  | parse| name   | name  | drop   | true/false | keep if valid |
//! | number        | format | keep | drop | drop   | drop  | drop   | drop     | drop |
//! | date          | format | drop | keep | drop   | drop  | drop   | drop     | drop |
//! | single select | name | drop   | drop | keep   | keep  | drop   | drop     | drop |
//! | multi select  | names | drop  | drop | first  | keep  | drop   | drop     | drop |
//! | person        | drop | drop   | drop | drop   | drop  | keep   | drop     | drop |
//! | checkbox      | true/false | drop | drop | drop | drop | drop  | keep     | drop |
//! | URL           | keep | drop   | drop | drop   | drop  | drop   | drop     | keep |
//!
//! Details: a text becomes a number, date or checkbox only when its trimmed form parses as one
//! (`"42"` is `42`, `"abc"` is dropped; a checkbox reads `true` or `false`, any case); a text
//! becomes a select value when it names a live option, compared case-insensitively. A select
//! becomes text through its option names, joined with `", "` in option order; a single select
//! whose option name, or a multi select whose joined names, are longer than [`MAX_TEXT_CHARS`]
//! characters is dropped, as a text of that length cannot be stored. A multi select becomes a
//! single select by keeping its first option by option rank (ties by option ID, the order
//! [`FieldDef::live_options`](super::FieldDef::live_options) uses); deleted options still have a
//! rank and a name here, because the value being converted may name one. Numbers format
//! without a trailing `.0`.
//!
//! A value that is not of the `from` type is dropped as [`DropReason::NotOfSourceType`].

use super::validate::is_writable_http_url;
use super::{FieldOption, FieldType, FieldValue, MAX_TEXT_CHARS};
use crate::ids::OptionId;
use crate::time::LocalDate;

/// The outcome of converting one value.
#[derive(Debug, Clone, PartialEq)]
pub enum Conversion {
    /// The same data, losslessly, in the new type.
    Kept(FieldValue),
    /// Re-expressed in the new type by parsing or formatting.
    Converted(FieldValue),
    /// There is no meaningful value in the new type.
    Dropped(DropReason),
}

/// Why a value has no counterpart in the new type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// The table has no conversion between the two types.
    NotConvertible,
    /// The value is not of the type it is said to be converted from.
    NotOfSourceType,
    /// The text does not parse as the new type, or is longer than [`MAX_TEXT_CHARS`] characters
    /// where the new type holds no more.
    Unparseable,
    /// The text names no live option of the field.
    NoMatchingOption,
    /// The value names no option the field has, so there is no name to carry over.
    UnknownOption,
    /// The value is empty (a multi select without options).
    NothingToKeep,
}

use Conversion::{Converted, Dropped, Kept};

/// Converts `value`, stored for a field of type `from`, for a field that now has type `to`.
///
/// `options` are the field's options (live and deleted); they supply names and ranks for the
/// conversions that involve a select.
#[must_use]
pub fn convert_value(
    from: FieldType,
    to: FieldType,
    value: &FieldValue,
    options: &[FieldOption],
) -> Conversion {
    if value.field_type() != from {
        return Dropped(DropReason::NotOfSourceType);
    }
    match value {
        FieldValue::Text(text) => from_text(to, text, options),
        FieldValue::Number(number) => from_number(to, *number),
        FieldValue::Date(date) => from_date(to, *date),
        FieldValue::SingleSelect(option) => from_single(to, *option, options),
        FieldValue::MultiSelect(chosen) => from_multi(to, chosen, options),
        FieldValue::Person(_) => from_person(to, value),
        FieldValue::Checkbox(checked) => from_checkbox(to, *checked),
        FieldValue::Url(url) => from_url(to, url),
    }
}

fn from_text(to: FieldType, text: &str, options: &[FieldOption]) -> Conversion {
    let trimmed = text.trim();
    match to {
        FieldType::Text => Kept(FieldValue::Text(text.to_owned())),
        FieldType::Number => match trimmed.parse::<f64>() {
            Ok(number) if number.is_finite() => Converted(FieldValue::Number(number)),
            Ok(_) | Err(_) => Dropped(DropReason::Unparseable),
        },
        FieldType::Date => trimmed
            .parse::<LocalDate>()
            .map_or(Dropped(DropReason::Unparseable), |date| {
                Converted(FieldValue::Date(date))
            }),
        FieldType::SingleSelect => option_named(trimmed, options)
            .map_or(Dropped(DropReason::NoMatchingOption), |id| {
                Converted(FieldValue::SingleSelect(id))
            }),
        FieldType::MultiSelect => option_named(trimmed, options)
            .map_or(Dropped(DropReason::NoMatchingOption), |id| {
                Converted(FieldValue::MultiSelect(vec![id]))
            }),
        FieldType::Person => Dropped(DropReason::NotConvertible),
        FieldType::Checkbox => {
            if trimmed.eq_ignore_ascii_case("true") {
                Converted(FieldValue::Checkbox(true))
            } else if trimmed.eq_ignore_ascii_case("false") {
                Converted(FieldValue::Checkbox(false))
            } else {
                Dropped(DropReason::Unparseable)
            }
        }
        FieldType::Url => {
            if is_writable_http_url(text) && text.chars().count() <= MAX_TEXT_CHARS {
                Kept(FieldValue::Url(text.to_owned()))
            } else {
                Dropped(DropReason::Unparseable)
            }
        }
    }
}

fn from_number(to: FieldType, number: f64) -> Conversion {
    match to {
        FieldType::Text => Converted(FieldValue::Text(number.to_string())),
        FieldType::Number => Kept(FieldValue::Number(number)),
        FieldType::Date
        | FieldType::SingleSelect
        | FieldType::MultiSelect
        | FieldType::Person
        | FieldType::Checkbox
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_date(to: FieldType, date: LocalDate) -> Conversion {
    match to {
        FieldType::Text => Converted(FieldValue::Text(date.to_string())),
        FieldType::Date => Kept(FieldValue::Date(date)),
        FieldType::Number
        | FieldType::SingleSelect
        | FieldType::MultiSelect
        | FieldType::Person
        | FieldType::Checkbox
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_single(to: FieldType, option: OptionId, options: &[FieldOption]) -> Conversion {
    match to {
        FieldType::Text => options
            .iter()
            .find(|candidate| candidate.id == option)
            .map_or(Dropped(DropReason::UnknownOption), |found| {
                if found.name.chars().count() > MAX_TEXT_CHARS {
                    Dropped(DropReason::Unparseable)
                } else {
                    Converted(FieldValue::Text(found.name.clone()))
                }
            }),
        FieldType::SingleSelect => Kept(FieldValue::SingleSelect(option)),
        FieldType::MultiSelect => Kept(FieldValue::MultiSelect(vec![option])),
        FieldType::Number
        | FieldType::Date
        | FieldType::Person
        | FieldType::Checkbox
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_multi(to: FieldType, chosen: &[OptionId], options: &[FieldOption]) -> Conversion {
    if chosen.is_empty()
        && matches!(
            to,
            FieldType::Text | FieldType::SingleSelect | FieldType::MultiSelect
        )
    {
        return match to {
            FieldType::MultiSelect => Kept(FieldValue::MultiSelect(Vec::new())),
            _ => Dropped(DropReason::NothingToKeep),
        };
    }
    match to {
        FieldType::Text => {
            let mut known: Vec<&FieldOption> = chosen
                .iter()
                .filter_map(|id| options.iter().find(|option| option.id == *id))
                .collect();
            known.sort_by(|a, b| by_rank(a, b));
            known.dedup_by_key(|option| option.id);
            if known.is_empty() {
                Dropped(DropReason::UnknownOption)
            } else {
                let names: Vec<&str> = known.iter().map(|option| option.name.as_str()).collect();
                let joined = names.join(", ");
                if joined.chars().count() > MAX_TEXT_CHARS {
                    Dropped(DropReason::Unparseable)
                } else {
                    Converted(FieldValue::Text(joined))
                }
            }
        }
        FieldType::SingleSelect => {
            let first =
                chosen
                    .iter()
                    .min_by(|a, b| match (find(options, **a), find(options, **b)) {
                        (Some(a), Some(b)) => by_rank(a, b),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => a.cmp(b),
                    });
            match first {
                Some(first) if chosen.len() == 1 => Kept(FieldValue::SingleSelect(*first)),
                Some(first) => Converted(FieldValue::SingleSelect(*first)),
                None => Dropped(DropReason::NothingToKeep),
            }
        }
        FieldType::MultiSelect => Kept(FieldValue::MultiSelect(chosen.to_vec())),
        FieldType::Number
        | FieldType::Date
        | FieldType::Person
        | FieldType::Checkbox
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_person(to: FieldType, value: &FieldValue) -> Conversion {
    match to {
        FieldType::Person => Kept(value.clone()),
        FieldType::Text
        | FieldType::Number
        | FieldType::Date
        | FieldType::SingleSelect
        | FieldType::MultiSelect
        | FieldType::Checkbox
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_checkbox(to: FieldType, checked: bool) -> Conversion {
    match to {
        FieldType::Text => Converted(FieldValue::Text(checked.to_string())),
        FieldType::Checkbox => Kept(FieldValue::Checkbox(checked)),
        FieldType::Number
        | FieldType::Date
        | FieldType::SingleSelect
        | FieldType::MultiSelect
        | FieldType::Person
        | FieldType::Url => Dropped(DropReason::NotConvertible),
    }
}

fn from_url(to: FieldType, url: &str) -> Conversion {
    match to {
        FieldType::Text => Kept(FieldValue::Text(url.to_owned())),
        FieldType::Url => Kept(FieldValue::Url(url.to_owned())),
        FieldType::Number
        | FieldType::Date
        | FieldType::SingleSelect
        | FieldType::MultiSelect
        | FieldType::Person
        | FieldType::Checkbox => Dropped(DropReason::NotConvertible),
    }
}

fn find(options: &[FieldOption], id: OptionId) -> Option<&FieldOption> {
    options.iter().find(|option| option.id == id)
}

fn by_rank(a: &FieldOption, b: &FieldOption) -> std::cmp::Ordering {
    a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id))
}

/// The live option called `name` (trimmed, case-insensitive); of several, the first by rank.
fn option_named(name: &str, options: &[FieldOption]) -> Option<OptionId> {
    let wanted = name.to_lowercase();
    options
        .iter()
        .filter(|option| option.is_live() && option.name.trim().to_lowercase() == wanted)
        .min_by(|a, b| by_rank(a, b))
        .map(|option| option.id)
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{id, option, person_value};
    use super::*;
    use FieldType as T;

    fn options() -> Vec<FieldOption> {
        vec![
            option(1, "Low", false),
            option(2, "Mid", false),
            option(3, "High", false),
            option(4, "Old", true),
        ]
    }

    fn text(s: &str) -> FieldValue {
        FieldValue::Text(s.to_owned())
    }

    fn convert(from: T, to: T, value: &FieldValue) -> Conversion {
        convert_value(from, to, value, &options())
    }

    #[test]
    fn text_to_other_types() {
        assert_eq!(
            convert(T::Text, T::Number, &text("42")),
            Converted(FieldValue::Number(42.0))
        );
        assert_eq!(
            convert(T::Text, T::Number, &text(" -1.5 ")),
            Converted(FieldValue::Number(-1.5))
        );
        for bad in ["abc", "", "NaN", "inf", "1,5"] {
            assert_eq!(
                convert(T::Text, T::Number, &text(bad)),
                Dropped(DropReason::Unparseable),
                "{bad:?}"
            );
        }
        assert_eq!(
            convert(T::Text, T::Date, &text("2026-03-09")),
            Converted(FieldValue::Date(LocalDate::new(2026, 3, 9).unwrap()))
        );
        assert_eq!(
            convert(T::Text, T::Date, &text("2026-03-09T10:00:00Z")),
            Dropped(DropReason::Unparseable)
        );
        assert_eq!(
            convert(T::Text, T::SingleSelect, &text(" mid ")),
            Converted(FieldValue::SingleSelect(id(2)))
        );
        assert_eq!(
            convert(T::Text, T::MultiSelect, &text("High")),
            Converted(FieldValue::MultiSelect(vec![id(3)]))
        );
        for unmatched in ["Old", "Nope"] {
            assert_eq!(
                convert(T::Text, T::SingleSelect, &text(unmatched)),
                Dropped(DropReason::NoMatchingOption),
                "a deleted or unknown option name does not match: {unmatched:?}"
            );
        }
        assert_eq!(
            convert(T::Text, T::Checkbox, &text("TRUE")),
            Converted(FieldValue::Checkbox(true))
        );
        assert_eq!(
            convert(T::Text, T::Checkbox, &text("false")),
            Converted(FieldValue::Checkbox(false))
        );
        assert_eq!(
            convert(T::Text, T::Checkbox, &text("yes")),
            Dropped(DropReason::Unparseable)
        );
        assert_eq!(
            convert(T::Text, T::Url, &text("https://example.com")),
            Kept(FieldValue::Url("https://example.com".to_owned()))
        );
        assert_eq!(
            convert(T::Text, T::Url, &text("example.com")),
            Dropped(DropReason::Unparseable)
        );
        assert_eq!(
            convert(T::Text, T::Url, &text("http://[::1]:8080/x")),
            Kept(FieldValue::Url("http://[::1]:8080/x".to_owned()))
        );
        assert_eq!(
            convert(T::Text, T::Url, &text("http://[not-ip]/")),
            Dropped(DropReason::Unparseable)
        );
        assert_eq!(
            convert(T::Text, T::Person, &text("Ada")),
            Dropped(DropReason::NotConvertible)
        );
        assert_eq!(convert(T::Text, T::Text, &text("x")), Kept(text("x")));
    }

    #[test]
    fn same_named_options_resolve_to_the_first_by_rank() {
        let mut twins = options();
        twins.push(option(0x20, "mid", false));
        assert_eq!(
            convert_value(T::Text, T::SingleSelect, &text("MID"), &twins),
            Converted(FieldValue::SingleSelect(id(2)))
        );
    }

    #[test]
    fn scalars_to_text() {
        assert_eq!(
            convert(T::Number, T::Text, &FieldValue::Number(42.0)),
            Converted(text("42"))
        );
        assert_eq!(
            convert(T::Number, T::Text, &FieldValue::Number(-0.5)),
            Converted(text("-0.5"))
        );
        assert_eq!(
            convert(
                T::Date,
                T::Text,
                &FieldValue::Date(LocalDate::new(2026, 3, 9).unwrap())
            ),
            Converted(text("2026-03-09"))
        );
        assert_eq!(
            convert(T::Checkbox, T::Text, &FieldValue::Checkbox(true)),
            Converted(text("true"))
        );
        assert_eq!(
            convert(T::Checkbox, T::Text, &FieldValue::Checkbox(false)),
            Converted(text("false"))
        );
        assert_eq!(
            convert(T::Url, T::Text, &FieldValue::Url("https://a.b".to_owned())),
            Kept(text("https://a.b"))
        );
    }

    #[test]
    fn single_select_keeps_its_option_as_multi_select_and_names_it_as_text() {
        let single = FieldValue::SingleSelect(id(2));
        assert_eq!(
            convert(T::SingleSelect, T::MultiSelect, &single),
            Kept(FieldValue::MultiSelect(vec![id(2)]))
        );
        assert_eq!(
            convert(T::SingleSelect, T::Text, &single),
            Converted(text("Mid"))
        );
        assert_eq!(
            convert(T::SingleSelect, T::Text, &FieldValue::SingleSelect(id(4))),
            Converted(text("Old")),
            "a deleted option still has a name"
        );
        assert_eq!(
            convert(
                T::SingleSelect,
                T::Text,
                &FieldValue::SingleSelect(id(0x77))
            ),
            Dropped(DropReason::UnknownOption)
        );
    }

    #[test]
    fn multi_select_to_single_keeps_the_first_option_by_rank() {
        let chosen = FieldValue::MultiSelect(vec![id(3), id(1), id(2)]);
        assert_eq!(
            convert(T::MultiSelect, T::SingleSelect, &chosen),
            Converted(FieldValue::SingleSelect(id(1)))
        );
        assert_eq!(
            convert(
                T::MultiSelect,
                T::SingleSelect,
                &FieldValue::MultiSelect(vec![id(2)])
            ),
            Kept(FieldValue::SingleSelect(id(2)))
        );
        assert_eq!(
            convert(
                T::MultiSelect,
                T::SingleSelect,
                &FieldValue::MultiSelect(Vec::new())
            ),
            Dropped(DropReason::NothingToKeep)
        );
    }

    #[test]
    fn options_with_equal_ranks_are_ordered_by_id() {
        let mut tied = options();
        tied[0].rank = tied[1].rank.clone();
        // Options 1 and 2 share a rank; the lower ID wins whichever way round they are listed.
        for chosen in [vec![id(2), id(1)], vec![id(1), id(2)]] {
            assert_eq!(
                convert_value(
                    T::MultiSelect,
                    T::SingleSelect,
                    &FieldValue::MultiSelect(chosen),
                    &tied
                ),
                Converted(FieldValue::SingleSelect(id(1)))
            );
        }
    }

    #[test]
    fn multi_select_to_text_joins_names_in_option_order() {
        assert_eq!(
            convert(
                T::MultiSelect,
                T::Text,
                &FieldValue::MultiSelect(vec![id(3), id(1)])
            ),
            Converted(text("Low, High"))
        );
        assert_eq!(
            convert(
                T::MultiSelect,
                T::Text,
                &FieldValue::MultiSelect(Vec::new())
            ),
            Dropped(DropReason::NothingToKeep)
        );
        assert_eq!(
            convert(
                T::MultiSelect,
                T::MultiSelect,
                &FieldValue::MultiSelect(vec![id(3), id(1)])
            ),
            Kept(FieldValue::MultiSelect(vec![id(3), id(1)]))
        );
    }

    #[test]
    fn multi_select_to_text_keeps_text_the_write_path_accepts_and_drops_longer_text() {
        // Characters are counted, not bytes: two bytes each here.
        let long = |chars: usize| "\u{e9}".repeat(chars);
        let named = |first: usize, second: usize| {
            vec![
                option(1, &long(first), false),
                option(2, &long(second), false),
            ]
        };
        let chosen = FieldValue::MultiSelect(vec![id(1), id(2)]);
        // The two names and the ", " between them make exactly MAX_TEXT_CHARS characters.
        let at_the_limit = convert_value(
            T::MultiSelect,
            T::Text,
            &chosen,
            &named(5_000, MAX_TEXT_CHARS - 5_000 - 2),
        );
        assert_eq!(
            at_the_limit,
            Converted(text(&format!(
                "{}, {}",
                long(5_000),
                long(MAX_TEXT_CHARS - 5_000 - 2)
            )))
        );
        // One character more is text that `validate` refuses, so the value is dropped.
        assert_eq!(
            convert_value(
                T::MultiSelect,
                T::Text,
                &chosen,
                &named(5_000, MAX_TEXT_CHARS - 5_000 - 1),
            ),
            Dropped(DropReason::Unparseable)
        );
    }

    #[test]
    fn single_select_to_text_keeps_text_the_write_path_accepts_and_drops_longer_text() {
        // Characters are counted, not bytes: two bytes each here.
        let named = |chars: usize| vec![option(1, &"\u{e9}".repeat(chars), false)];
        let chosen = FieldValue::SingleSelect(id(1));
        assert_eq!(
            convert_value(T::SingleSelect, T::Text, &chosen, &named(MAX_TEXT_CHARS)),
            Converted(text(&"\u{e9}".repeat(MAX_TEXT_CHARS)))
        );
        // One character more is text that `validate` refuses, so the value is dropped.
        assert_eq!(
            convert_value(
                T::SingleSelect,
                T::Text,
                &chosen,
                &named(MAX_TEXT_CHARS + 1)
            ),
            Dropped(DropReason::Unparseable)
        );
    }

    #[test]
    fn a_value_not_of_the_source_type_is_dropped() {
        assert_eq!(
            convert(T::Number, T::Text, &text("42")),
            Dropped(DropReason::NotOfSourceType)
        );
    }

    /// One sample value per type, so the table can be walked pair by pair.
    fn sample(field_type: T) -> FieldValue {
        match field_type {
            T::Text => text("42"),
            T::Number => FieldValue::Number(42.0),
            T::Date => FieldValue::Date(LocalDate::new(2026, 3, 9).unwrap()),
            T::SingleSelect => FieldValue::SingleSelect(id(2)),
            T::MultiSelect => FieldValue::MultiSelect(vec![id(2), id(3)]),
            T::Person => person_value(0x11),
            T::Checkbox => FieldValue::Checkbox(true),
            T::Url => FieldValue::Url("https://example.com".to_owned()),
        }
    }

    #[test]
    fn the_full_type_by_type_table() {
        // K = kept, C = converted, D = dropped, per the table in the module documentation, for
        // the sample values above. Rows are the source type, columns the target type in
        // `FieldType::ALL` order: text number date single multi person checkbox url.
        let expected = [
            ["K", "C", "D", "D", "D", "D", "D", "D"], // text "42": number only; not a date, option, boolean or URL
            ["C", "K", "D", "D", "D", "D", "D", "D"], // number
            ["C", "D", "K", "D", "D", "D", "D", "D"], // date
            ["C", "D", "D", "K", "K", "D", "D", "D"], // single select
            ["C", "D", "D", "C", "K", "D", "D", "D"], // multi select with two options
            ["D", "D", "D", "D", "D", "K", "D", "D"], // person
            ["C", "D", "D", "D", "D", "D", "K", "D"], // checkbox
            ["K", "D", "D", "D", "D", "D", "D", "K"], // URL
        ];
        for (row, from) in T::ALL.into_iter().enumerate() {
            for (column, to) in T::ALL.into_iter().enumerate() {
                let got = match convert(from, to, &sample(from)) {
                    Kept(_) => "K",
                    Converted(_) => "C",
                    Dropped(_) => "D",
                };
                assert_eq!(got, expected[row][column], "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn a_converted_value_is_a_value_of_the_target_type() {
        for from in T::ALL {
            for to in T::ALL {
                if let Kept(value) | Converted(value) = convert(from, to, &sample(from)) {
                    assert_eq!(value.field_type(), to, "{from:?} -> {to:?}");
                }
            }
        }
    }
}

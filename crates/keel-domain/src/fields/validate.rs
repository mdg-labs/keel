//! Checking a value against the definition it is written to.

use super::{FieldDef, FieldError, FieldLookup, FieldValue};

/// The longest text or URL, in characters.
pub const MAX_TEXT_CHARS: usize = 10_000;

/// Checks `value` for the field `def`; `None` (no value) is always acceptable here. Whether a
/// required field may be left without a value is [`check_required`](super::check_required)'s
/// question, because it depends on whether the item is new or already had a value.
///
/// A value is refused when the field is deleted, when its type is not the field's, and per type:
///
/// * number: not finite;
/// * text: more than [`MAX_TEXT_CHARS`] characters;
/// * URL: not an absolute `http` or `https` URL with a host, or longer than the text limit;
/// * single and multi select: an option that does not exist on the field, or one that is
///   deleted; in a multi select also an option chosen twice;
/// * person: not a live person.
///
/// Dates, checkboxes and the shape of every type are settled by [`FieldValue::parse`], which is
/// where a date-time or a string for a checkbox is refused.
///
/// # Errors
///
/// The [`FieldError`] naming the first rule the value breaks.
pub fn validate(
    def: &FieldDef,
    value: Option<&FieldValue>,
    lookup: &impl FieldLookup,
) -> Result<(), FieldError> {
    let Some(value) = value else {
        return Ok(());
    };
    if !def.is_live() {
        return Err(FieldError::FieldDeleted(def.id));
    }
    if value.field_type() != def.field_type {
        return Err(FieldError::TypeMismatch {
            expected: def.field_type,
            found: value.field_type(),
        });
    }
    match value {
        FieldValue::Number(number) if !number.is_finite() => Err(FieldError::NonFiniteNumber),
        FieldValue::Text(text) => check_length(text),
        FieldValue::Url(url) => {
            check_length(url)?;
            if is_writable_http_url(url) {
                Ok(())
            } else {
                Err(FieldError::InvalidUrl)
            }
        }
        FieldValue::SingleSelect(_) | FieldValue::MultiSelect(_) => check_options(def, value),
        FieldValue::Person(person) if !lookup.is_live_person(*person) => {
            Err(FieldError::UnknownPerson(*person))
        }
        FieldValue::Number(_)
        | FieldValue::Date(_)
        | FieldValue::Person(_)
        | FieldValue::Checkbox(_) => Ok(()),
    }
}

/// Parses raw JSON as the field's type and validates the result: the entry point for a value
/// that arrives as JSON from a client.
///
/// # Errors
///
/// [`FieldError::WrongShape`] when the JSON does not fit the type, otherwise whatever
/// [`validate`] refuses.
pub fn validate_raw(
    def: &FieldDef,
    raw: &serde_json::Value,
    lookup: &impl FieldLookup,
) -> Result<FieldValue, FieldError> {
    let value = FieldValue::parse(def.field_type, raw)?;
    validate(def, Some(&value), lookup)?;
    Ok(value)
}

fn check_length(text: &str) -> Result<(), FieldError> {
    let chars = text.chars().count();
    if chars > MAX_TEXT_CHARS {
        Err(FieldError::TextTooLong { chars })
    } else {
        Ok(())
    }
}

fn check_options(def: &FieldDef, value: &FieldValue) -> Result<(), FieldError> {
    let chosen = value.option_ids();
    for (at, id) in chosen.iter().enumerate() {
        let option = def.option(*id).ok_or(FieldError::UnknownOption(*id))?;
        if !option.is_live() {
            return Err(FieldError::DeletedOption(*id));
        }
        if chosen[..at].contains(id) {
            return Err(FieldError::DuplicateOption(*id));
        }
    }
    Ok(())
}

/// Whether `text` is an absolute `http` or `https` URL with a host: no whitespace or control
/// characters, a non-empty host, and a numeric port in range when there is one. This is the
/// syntax check reads use, so a value stored before the host check below still reads as a URL.
pub(super) fn is_http_url(text: &str) -> bool {
    http_url(text, false)
}

/// [`is_http_url`] and, for a bracketed host, an address that parses as an IPv6 address: what a
/// write accepts. `IPvFuture` literals and zone IDs are refused, as browsers do not open them.
pub(super) fn is_writable_http_url(text: &str) -> bool {
    http_url(text, true)
}

fn http_url(text: &str, strict_host: bool) -> bool {
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, tail)| tail);
    let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
        let (address, port) = match bracketed.split_once(']') {
            Some((address, "")) => (address, None),
            Some((address, tail)) => match tail.strip_prefix(':') {
                Some(port) => (address, Some(port)),
                None => return false,
            },
            None => return false,
        };
        if strict_host && address.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        (address, port)
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        }
    };
    let port_ok = port.is_none_or(|port| {
        !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
    });
    !host.is_empty() && port_ok
}

#[cfg(test)]
mod tests {
    use super::super::FieldType;
    use super::super::fixtures::{Persons, def, id, select};
    use super::*;
    use crate::time::LocalDate;

    fn check(def: &FieldDef, value: &FieldValue) -> Result<(), FieldError> {
        validate(def, Some(value), &Persons)
    }

    fn text(s: &str) -> FieldValue {
        FieldValue::Text(s.to_owned())
    }

    #[test]
    fn none_is_accepted_for_every_type() {
        for field_type in FieldType::ALL {
            assert_eq!(validate(&def(1, "F", field_type), None, &Persons), Ok(()));
        }
    }

    #[test]
    fn numbers_must_be_finite() {
        let number = def(1, "N", FieldType::Number);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                check(&number, &FieldValue::Number(bad)),
                Err(FieldError::NonFiniteNumber)
            );
        }
        for good in [0.0, -1.5, 1e300, f64::MIN_POSITIVE] {
            assert_eq!(check(&number, &FieldValue::Number(good)), Ok(()));
        }
    }

    #[test]
    fn a_date_is_a_calendar_date_not_a_date_time() {
        let date = def(1, "D", FieldType::Date);
        let raw = |v: serde_json::Value| validate_raw(&date, &v, &Persons);
        assert_eq!(
            raw(serde_json::json!("2026-03-09")),
            Ok(FieldValue::Date(LocalDate::new(2026, 3, 9).unwrap()))
        );
        for bad in [
            "2026-03-09T10:00:00Z",
            "2026-03-09 10:00",
            "2026-02-30",
            "09.03.2026",
            "",
        ] {
            assert_eq!(
                raw(serde_json::json!(bad)),
                Err(FieldError::WrongShape {
                    expected: FieldType::Date
                }),
                "{bad:?}"
            );
        }
        assert_eq!(
            check(&date, &text("2026-03-09")),
            Err(FieldError::TypeMismatch {
                expected: FieldType::Date,
                found: FieldType::Text
            })
        );
    }

    #[test]
    fn text_is_limited_to_ten_thousand_characters() {
        let field = def(1, "T", FieldType::Text);
        assert_eq!(check(&field, &text(&"é".repeat(10_000))), Ok(()));
        assert_eq!(
            check(&field, &text(&"é".repeat(10_001))),
            Err(FieldError::TextTooLong { chars: 10_001 })
        );
        assert_eq!(check(&field, &text("")), Ok(()));
    }

    #[test]
    fn urls_are_absolute_http_or_https() {
        let field = def(1, "U", FieldType::Url);
        let url = |s: &str| check(&field, &FieldValue::Url(s.to_owned()));
        for good in [
            "http://example.com",
            "https://example.com/a/b?c=d#e",
            "HTTPS://Example.com",
            "https://user:pw@example.com:8080/x",
            "http://localhost:3000",
            "http://127.0.0.1/",
            "http://[::1]:8080/x",
            "https://example.com?q=1",
        ] {
            assert_eq!(url(good), Ok(()), "{good:?}");
        }
        for bad in [
            "",
            "example.com",
            "www.example.com/a",
            "/relative/path",
            "//example.com/x",
            "./a",
            "ftp://example.com",
            "javascript:alert(1)",
            "mailto:a@example.com",
            "file:///etc/hosts",
            "http://",
            "https:///path",
            "http://:80/",
            "http://example.com:/",
            "http://example.com:99999/",
            "http://example.com:80a/",
            "http://exa mple.com",
            "http://example.com/a b",
            " http://example.com",
            "http://example.com\n",
            "http://[::1/",
            "http://[::1]x/",
        ] {
            assert_eq!(url(bad), Err(FieldError::InvalidUrl), "{bad:?}");
        }
        let long = format!("https://example.com/{}", "a".repeat(10_000));
        assert!(matches!(url(&long), Err(FieldError::TextTooLong { .. })));
    }

    #[test]
    fn a_bracketed_host_is_written_only_when_it_is_an_ipv6_address() {
        let field = def(1, "U", FieldType::Url);
        let url = |s: &str| check(&field, &FieldValue::Url(s.to_owned()));
        for good in [
            "http://[::1]:8080/x",
            "http://[::1]/",
            "https://[2001:db8::1]",
        ] {
            assert_eq!(url(good), Ok(()), "{good:?}");
        }
        for bad in [
            "http://[not-ip]/x",
            "http://[not-ip]:80/",
            "http://[]/",
            "http://[v1.fe80::a]/",
            "http://[fe80::1%25eth0]/",
        ] {
            assert_eq!(url(bad), Err(FieldError::InvalidUrl), "{bad:?}");
        }
        // A value stored before the host check still passes the syntax check that reads use.
        assert!(is_http_url("http://[not-ip]/x"));
        assert!(!is_writable_http_url("http://[not-ip]/x"));
    }

    #[test]
    fn checkboxes_take_booleans_only() {
        let field = def(1, "C", FieldType::Checkbox);
        assert_eq!(check(&field, &FieldValue::Checkbox(false)), Ok(()));
        assert_eq!(
            validate_raw(&field, &serde_json::json!("true"), &Persons),
            Err(FieldError::WrongShape {
                expected: FieldType::Checkbox
            })
        );
        assert_eq!(
            validate_raw(&field, &serde_json::json!(true), &Persons),
            Ok(FieldValue::Checkbox(true))
        );
    }

    #[test]
    fn single_select_needs_a_live_option_of_the_field() {
        let field = select(1, FieldType::SingleSelect);
        assert_eq!(check(&field, &FieldValue::SingleSelect(id(2))), Ok(()));
        assert_eq!(
            check(&field, &FieldValue::SingleSelect(id(0x77))),
            Err(FieldError::UnknownOption(id(0x77)))
        );
        assert_eq!(
            check(&field, &FieldValue::SingleSelect(id(4))),
            Err(FieldError::DeletedOption(id(4)))
        );
    }

    #[test]
    fn multi_select_checks_each_option_and_refuses_duplicates() {
        let field = select(1, FieldType::MultiSelect);
        assert_eq!(
            check(&field, &FieldValue::MultiSelect(vec![id(1), id(3)])),
            Ok(())
        );
        assert_eq!(check(&field, &FieldValue::MultiSelect(Vec::new())), Ok(()));
        assert_eq!(
            check(&field, &FieldValue::MultiSelect(vec![id(1), id(2), id(1)])),
            Err(FieldError::DuplicateOption(id(1)))
        );
        assert_eq!(
            check(&field, &FieldValue::MultiSelect(vec![id(1), id(0x77)])),
            Err(FieldError::UnknownOption(id(0x77)))
        );
        assert_eq!(
            check(&field, &FieldValue::MultiSelect(vec![id(1), id(4)])),
            Err(FieldError::DeletedOption(id(4)))
        );
    }

    #[test]
    fn a_person_must_be_live() {
        let field = def(1, "P", FieldType::Person);
        assert_eq!(check(&field, &FieldValue::Person(id(0x11))), Ok(()));
        assert_eq!(
            check(&field, &FieldValue::Person(id(0x55))),
            Err(FieldError::UnknownPerson(id(0x55)))
        );
    }

    #[test]
    fn a_value_of_another_type_is_refused() {
        let field = def(1, "N", FieldType::Number);
        assert_eq!(
            check(&field, &text("42")),
            Err(FieldError::TypeMismatch {
                expected: FieldType::Number,
                found: FieldType::Text
            })
        );
    }

    #[test]
    fn a_deleted_field_takes_no_new_value() {
        let mut field = def(1, "N", FieldType::Number);
        field.tombstone = Some(super::super::fixtures::tombstone());
        assert_eq!(
            check(&field, &FieldValue::Number(1.0)),
            Err(FieldError::FieldDeleted(id(1)))
        );
        assert_eq!(validate(&field, None, &Persons), Ok(()));
    }

    #[test]
    fn deleting_an_option_keeps_values_readable_and_refuses_new_ones() {
        use super::super::{FieldRead, read_value};
        let field = select(1, FieldType::SingleSelect);
        let stored = FieldValue::SingleSelect(id(4)).to_json();

        let read = read_value(&field, &stored);
        let FieldRead::Value(value) = read else {
            panic!("a value of a deleted option stays readable, got {read:?}");
        };
        assert_eq!(value.deleted_options(&field), vec![id(4)]);
        assert_eq!(check(&field, &value), Err(FieldError::DeletedOption(id(4))));
        assert_eq!(
            FieldValue::SingleSelect(id(2)).deleted_options(&field),
            Vec::<crate::ids::OptionId>::new()
        );
    }
}

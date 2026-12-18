//! The instants the command line reads (`--since`) and shows.
//!
//! Instants are UTC milliseconds (ADR-0008, Q11). A bare date, which `--since` also takes, is the
//! start of that day in UTC, so a command means the same on every machine and in every time
//! zone; a timestamp with an offset names an exact instant for any other zone.

use keel_core::{LocalDate, Timestamp};

const SECONDS_PER_DAY: i64 = 86_400;

/// The expected forms, for the message of a value that is neither.
const FORMS: &str = "a date such as 2026-12-17 (the day starts at 00:00 UTC) or a timestamp with \
a zone such as 2026-12-17T09:30:00Z or 2026-12-17T09:30:00+02:00";

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The date of a day number (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A date or an RFC 3339 timestamp as the instant it names. The `T` between date and time and
/// the `Z` of UTC may be written in either case. A second of 60 (a leap second) is not accepted.
/// A fraction finer than a millisecond rounds the instant up to the next millisecond, because
/// the instants of the history are whole milliseconds and `--since` keeps the entries at or
/// after the one named.
///
/// # Errors
///
/// A message that names the accepted forms, for a text that is neither.
pub fn parse_since(text: &str) -> Result<Timestamp, String> {
    let bad = || format!("{text:?} is not {FORMS}");
    if !text.is_ascii() {
        return Err(bad());
    }
    let (date_text, rest) = match text.split_once(['T', 't']) {
        Some((date, rest)) => (date, Some(rest)),
        None => (text, None),
    };
    let date: LocalDate = date_text.parse().map_err(|_| bad())?;
    let days = days_from_civil(
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    );
    let Some(rest) = rest else {
        return Ok(Timestamp::from_millis(days * SECONDS_PER_DAY * 1_000));
    };
    let (clock, zone_seconds) = if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        (clock, 0)
    } else {
        let at = rest.rfind(['+', '-']).ok_or_else(bad)?;
        let (clock, zone) = rest.split_at(at);
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let (hours, minutes) = zone[1..].split_once(':').ok_or_else(bad)?;
        if hours.len() != 2 || minutes.len() != 2 {
            return Err(bad());
        }
        let (hours, minutes) = (
            digits(hours).ok_or_else(bad)?,
            digits(minutes).ok_or_else(bad)?,
        );
        if hours > 23 || minutes > 59 {
            return Err(bad());
        }
        (clock, sign * (hours * 3_600 + minutes * 60))
    };
    let (whole, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut parts = whole.split(':');
    let (Some(hours), Some(minutes), Some(seconds), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    if [hours, minutes, seconds].iter().any(|part| part.len() != 2) {
        return Err(bad());
    }
    let (hours, minutes, seconds) = (
        digits(hours).ok_or_else(bad)?,
        digits(minutes).ok_or_else(bad)?,
        digits(seconds).ok_or_else(bad)?,
    );
    if hours > 23 || minutes > 59 || seconds > 59 {
        return Err(bad());
    }
    let millis = if clock.contains('.') {
        if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(bad());
        }
        let padded = format!("{fraction:0<3}");
        let (kept, discarded) = padded.split_at(3);
        let kept = digits(kept).ok_or_else(bad)?;
        kept + i64::from(discarded.bytes().any(|digit| digit != b'0'))
    } else {
        0
    };
    let seconds = days * SECONDS_PER_DAY + hours * 3_600 + minutes * 60 + seconds - zone_seconds;
    Ok(Timestamp::from_millis(seconds * 1_000 + millis))
}

/// An instant as `2026-12-17 09:30:00Z`, in UTC.
pub fn show(at: Timestamp) -> String {
    let seconds = at.as_millis().div_euclid(1_000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(SECONDS_PER_DAY));
    let of_day = seconds.rem_euclid(SECONDS_PER_DAY);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        of_day / 3_600,
        of_day % 3_600 / 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        parse_since(text).unwrap().as_millis()
    }

    #[test]
    fn a_date_is_the_start_of_its_day_in_utc() {
        assert_eq!(at("1970-01-01"), 0);
        assert_eq!(at("1970-01-02"), 86_400_000);
        assert_eq!(at("2026-12-17"), 1_797_465_600_000);
        assert_eq!(at("1969-12-31"), -86_400_000);
        assert_eq!(at("2024-02-29"), at("2024-02-28") + 86_400_000);
    }

    #[test]
    fn a_timestamp_names_an_instant_in_its_zone() {
        assert_eq!(at("2026-12-17T00:00:00Z"), at("2026-12-17"));
        assert_eq!(at("2026-12-17T02:00:00+02:00"), at("2026-12-17"));
        assert_eq!(at("2026-12-16T19:00:00-05:00"), at("2026-12-17"));
        assert_eq!(
            at("2026-12-17T00:00:00-05:00"),
            at("2026-12-17") + 5 * 3_600_000
        );
        assert_eq!(at("2026-12-17T00:00:00.250Z"), at("2026-12-17") + 250);
        assert_eq!(at("2026-12-17T00:00:00.5Z"), at("2026-12-17") + 500);
        assert_eq!(at("2026-12-17T00:00:00.123456Z"), at("2026-12-17") + 124);
    }

    #[test]
    fn the_separator_and_the_zone_may_be_lowercase() {
        assert_eq!(at("2026-12-17t09:30:00z"), at("2026-12-17T09:30:00Z"));
        assert_eq!(at("2026-12-17t09:30:00Z"), at("2026-12-17T09:30:00Z"));
        assert_eq!(at("2026-12-17T09:30:00z"), at("2026-12-17T09:30:00Z"));
        assert_eq!(
            at("2026-12-17t11:30:00.5+02:00"),
            at("2026-12-17T09:30:00.500Z")
        );
        assert!(parse_since("2026-12-17t09:30:00").is_err());
        assert!(parse_since("2026-12-17t09:30:60z").is_err());
    }

    #[test]
    fn a_finer_fraction_rounds_the_cutoff_up_to_the_next_millisecond() {
        let day = at("2026-12-17");
        assert_eq!(at("2026-12-17T00:00:00.0005Z"), day + 1);
        assert_eq!(at("2026-12-17T00:00:00.0000001Z"), day + 1);
        assert_eq!(at("2026-12-17T00:00:00.1230001Z"), day + 124);
        assert_eq!(at("2026-12-17T00:00:00.5Z"), day + 500);
        assert_eq!(at("2026-12-17T00:00:00.500Z"), day + 500);
        assert_eq!(at("2026-12-17T00:00:00.5000Z"), day + 500);
        assert_eq!(at("2026-12-17T00:00:00.500000Z"), day + 500);
        assert_eq!(at("2026-12-17T00:00:00.0000Z"), day);
        assert_eq!(at("2026-12-17T23:59:59.9995Z"), at("2026-12-18"));
        assert_eq!(at("2026-12-31T23:59:59.9995Z"), at("2027-01-01"));
        assert_eq!(at("2026-12-17T01:00:00.0005+01:00"), at("2026-12-17") + 1);
    }

    #[test]
    fn other_texts_are_refused() {
        for bad in [
            "",
            "yesterday",
            "2026-12-17T10:00:00",
            "2026-12-17T10:00Z",
            "2026-12-17T24:00:00Z",
            "2026-12-17T10:60:00Z",
            "2026-12-17T10:00:60Z",
            "2026-12-17T10:00:00+0200",
            "2026-12-17T10:00:00+2:000",
            "2026-12-17T10:00:00+24:00",
            "2026-12-17T10:00:00.Z",
            "2026-12-17T10:00:00.xZ",
            "2026-02-30",
            "2026-12-17 10:00:00Z",
            "２０２６-12-17",
            "2026-12-17T10:00:00Z\u{e9}",
        ] {
            assert!(parse_since(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_instant_is_shown_in_utc_and_reads_back() {
        for text in [
            "1970-01-01T00:00:00Z",
            "2026-12-17T09:30:05Z",
            "1969-12-31T23:59:59Z",
        ] {
            let shown = show(parse_since(text).unwrap());
            assert_eq!(shown, text.replace('T', " "));
        }
    }
}

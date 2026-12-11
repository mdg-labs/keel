//! Instants, the injectable clock and date-only values (Q11: timestamps are UTC milliseconds,
//! start and due dates are date-only ISO strings, display converts to local time).

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An instant as milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(transparent)]
pub struct Timestamp(
    // Milliseconds stay exact in a JavaScript number until the year 287396 (ADR-0008).
    #[cfg_attr(feature = "specta", specta(type = crate::wire::FiniteNumber))] i64,
);

impl Timestamp {
    #[must_use]
    pub const fn from_millis(millis: i64) -> Self {
        Self(millis)
    }

    #[must_use]
    pub const fn as_millis(self) -> i64 {
        self.0
    }
}

/// The only place commands read the time from. Merge logic never reads a clock (ADR-0006).
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// The operating system's wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
            Err(before) => i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |m| -m),
        };
        Timestamp(millis)
    }
}

/// A clock that always reports the same instant.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(Timestamp);

impl FixedClock {
    #[must_use]
    pub const fn new(at: Timestamp) -> Self {
        Self(at)
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// A clock that advances by a fixed step on every reading, starting at its first instant.
#[derive(Debug)]
pub struct SteppingClock {
    next: AtomicI64,
    step_millis: i64,
}

impl SteppingClock {
    #[must_use]
    pub const fn new(start: Timestamp, step_millis: i64) -> Self {
        Self {
            next: AtomicI64::new(start.0),
            step_millis,
        }
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Timestamp {
        Timestamp(self.next.fetch_add(self.step_millis, Ordering::Relaxed))
    }
}

/// Why a string is not a valid [`LocalDate`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not an ISO calendar date (YYYY-MM-DD): {0:?}")]
pub struct DateError(String);

/// A calendar date without a time or a zone, written `YYYY-MM-DD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub struct LocalDate {
    year: u16,
    month: u8,
    day: u8,
}

const fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl LocalDate {
    /// Builds a date from its parts.
    ///
    /// # Errors
    ///
    /// [`DateError`] when the year is 0, the month is not 1 to 12 or the day does not exist in
    /// that month.
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, DateError> {
        let valid = (1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in_month(year, month)).contains(&day);
        if valid {
            Ok(Self { year, month, day })
        } else {
            Err(DateError(format!("{year:04}-{month:02}-{day:02}")))
        }
    }

    #[must_use]
    pub const fn year(self) -> u16 {
        self.year
    }

    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    #[must_use]
    pub const fn day(self) -> u8 {
        self.day
    }
}

impl fmt::Display for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for LocalDate {
    type Err = DateError;

    fn from_str(text: &str) -> Result<Self, DateError> {
        let bad = || DateError(text.to_owned());
        let bytes = text.as_bytes();
        let shape_ok = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
        if !shape_ok {
            return Err(bad());
        }
        let year = text[0..4].parse().map_err(|_| bad())?;
        let month = text[5..7].parse().map_err(|_| bad())?;
        let day = text[8..10].parse().map_err(|_| bad())?;
        Self::new(year, month, day).map_err(|_| bad())
    }
}

impl Serialize for LocalDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for LocalDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_date() {
        let date: LocalDate = "2026-01-05".parse().unwrap();
        assert_eq!((date.year(), date.month(), date.day()), (2026, 1, 5));
        assert_eq!(date.to_string(), "2026-01-05");

        for bad in [
            "2026-02-30",
            "2026-1-5",
            "2026-01-05T10:00:00Z",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "2026-01-32",
            "2025-02-29",
            "0000-01-01",
            "+026-01-05",
            "2026/01/05",
            "20260105",
            "２０２６-01-05",
            "",
        ] {
            assert!(bad.parse::<LocalDate>().is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn local_date_knows_leap_years() {
        assert!("2024-02-29".parse::<LocalDate>().is_ok());
        assert!("2000-02-29".parse::<LocalDate>().is_ok());
        assert!("1900-02-29".parse::<LocalDate>().is_err());
        assert!("2100-02-29".parse::<LocalDate>().is_err());
    }

    #[test]
    fn local_date_orders_chronologically_and_round_trips_through_serde() {
        let earlier: LocalDate = "2025-12-31".parse().unwrap();
        let later: LocalDate = "2026-01-01".parse().unwrap();
        assert!(earlier < later);
        let json = serde_json::to_value(later).unwrap();
        assert_eq!(json, serde_json::json!("2026-01-01"));
        assert_eq!(serde_json::from_value::<LocalDate>(json).unwrap(), later);
        assert!(serde_json::from_value::<LocalDate>(serde_json::json!("2026-02-30")).is_err());
    }

    #[test]
    fn timestamp_is_plain_milliseconds_in_json() {
        let at = Timestamp::from_millis(1_700_000_000_123);
        assert_eq!(
            serde_json::to_value(at).unwrap(),
            serde_json::json!(1_700_000_000_123_i64)
        );
    }

    #[test]
    fn fixed_clock_never_moves_and_stepping_clock_advances() {
        let fixed = FixedClock::new(Timestamp::from_millis(5));
        assert_eq!(fixed.now(), fixed.now());
        let stepping = SteppingClock::new(Timestamp::from_millis(100), 10);
        assert_eq!(stepping.now().as_millis(), 100);
        assert_eq!(stepping.now().as_millis(), 110);
        assert_eq!(stepping.now().as_millis(), 120);
    }

    #[test]
    fn system_clock_reads_a_plausible_instant() {
        // 2023-11-14 in milliseconds; the clock of a working machine is past it.
        assert!(SystemClock.now().as_millis() > 1_700_000_000_000);
    }
}

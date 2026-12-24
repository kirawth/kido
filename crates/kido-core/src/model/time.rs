use std::fmt;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::param::patch_param;
use super::{Param, Patch};

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
const MICROS_PER_DAY: i64 = 86_400_000_000;

/// A moment in UTC with microsecond precision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

/// How Discord renders a timestamp in a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimestampStyle {
    /// `16:20`
    ShortTime,
    /// `16:20:30`
    LongTime,
    /// `20/04/2021`
    ShortDate,
    /// `20 April 2021`
    LongDate,
    /// `20 April 2021 16:20`
    ShortDateTime,
    /// `Tuesday, 20 April 2021 16:20`
    LongDateTime,
    /// `2 months ago`
    Relative,
}

/// The text is not an ISO 8601 timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not an ISO 8601 timestamp")]
pub struct ParseTimestampError;

impl Timestamp {
    /// The current time.
    pub fn now() -> Self {
        SystemTime::now().into()
    }

    /// From seconds since the Unix epoch.
    pub const fn from_secs(seconds: i64) -> Self {
        Self(seconds.saturating_mul(1_000_000))
    }

    /// From milliseconds since the Unix epoch.
    pub const fn from_millis(millis: i64) -> Self {
        Self(millis.saturating_mul(1_000))
    }

    /// Seconds since the Unix epoch.
    pub const fn as_secs(self) -> i64 {
        self.0.div_euclid(1_000_000)
    }

    /// Milliseconds since the Unix epoch.
    pub const fn as_millis(self) -> i64 {
        self.0.div_euclid(1_000)
    }

    pub(crate) const fn from_snowflake(id: u64) -> Self {
        Self::from_millis((id >> 22) as i64 + DISCORD_EPOCH_MS)
    }

    /// Message markup that shows this time in each reader's own timezone.
    pub fn format(self, style: TimestampStyle) -> String {
        let style = match style {
            TimestampStyle::ShortTime => 't',
            TimestampStyle::LongTime => 'T',
            TimestampStyle::ShortDate => 'd',
            TimestampStyle::LongDate => 'D',
            TimestampStyle::ShortDateTime => 'f',
            TimestampStyle::LongDateTime => 'F',
            TimestampStyle::Relative => 'R',
        };
        format!("<t:{}:{style}>", self.as_secs())
    }
}

patch_param!(Timestamp);

impl std::ops::Add<Duration> for Timestamp {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)))
    }
}

impl From<SystemTime> for Timestamp {
    fn from(time: SystemTime) -> Self {
        let micros = |duration: Duration| i64::try_from(duration.as_micros()).unwrap_or(i64::MAX);
        Self(time.duration_since(UNIX_EPOCH).map_or_else(|before| -micros(before.duration()), micros))
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_from_days(self.0.div_euclid(MICROS_PER_DAY));
        let micros = self.0.rem_euclid(MICROS_PER_DAY);
        let seconds = micros / 1_000_000;
        let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:06}+00:00", micros % 1_000_000)
    }
}

impl FromStr for Timestamp {
    type Err = ParseTimestampError;

    fn from_str(text: &str) -> Result<Self, ParseTimestampError> {
        parse(text).ok_or(ParseTimestampError)
    }
}

/// Parses `2021-04-20T16:20:30[.123456](Z|+00:00)`.
fn parse(text: &str) -> Option<Timestamp> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = text.get(range)?;
        digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse().ok())?
    };
    let bytes = text.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators.iter().any(|&(at, byte)| bytes.get(at) != Some(&byte)) {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }

    let rest = text.get(19..)?;
    let zone_at = rest.find(['Z', '+', '-'])?;
    let (fraction, zone) = rest.split_at(zone_at);
    let micros = match fraction.strip_prefix('.') {
        None if fraction.is_empty() => 0,
        Some(digits) if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) => digits
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(6)
            .fold(0, |total, digit| total * 10 + i64::from(digit - b'0')),
        _ => return None,
    };
    let offset = match zone {
        "Z" => 0,
        _ => {
            let at = 19 + zone_at;
            if zone.len() != 6 || bytes.get(at + 3) != Some(&b':') {
                return None;
            }
            let offset = number(at + 1..at + 3)? * 60 + number(at + 4..at + 6)?;
            if zone.starts_with('-') { -offset } else { offset }
        }
    };

    let seconds = hour * 3600 + minute * 60 + second - offset * 60;
    Some(Timestamp(days_from_civil(year, month, day) * MICROS_PER_DAY + seconds * 1_000_000 + micros))
}

// Both conversions follow https://howardhinnant.github.io/date_algorithms.html.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day_of_year - (153 * shifted + 2) / 5 + 1)
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <std::borrow::Cow<'de, str>>::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints_discord_timestamps() {
        for (text, micros) in [
            ("2015-01-01T00:00:00Z", DISCORD_EPOCH_MS * 1000),
            ("2017-07-11T17:27:07.299000+00:00", 1_499_794_027_299_000),
            ("2024-02-29T23:59:59.9+01:00", 1_709_247_599_900_000),
            ("1969-12-31T23:59:59.500000+00:00", -500_000),
        ] {
            let time: Timestamp = text.parse().unwrap();
            assert_eq!(time.0, micros, "{text}");
            assert_eq!(time.to_string().parse(), Ok(time));
        }
        assert_eq!(Timestamp(1_499_794_027_299_000).to_string(), "2017-07-11T17:27:07.299000+00:00");
    }

    #[test]
    fn rejects_malformed_text() {
        for text in [
            "",
            "2017",
            "2017-13-11T17:27:07Z",
            "2017-07-11 17:27:07Z",
            "2017-07-11T17:27:07",
            "2017-07-11T17:27:07.Z",
            "+017-07-11T17:27:07Z",
            "2017-07-11T17:27:07é",
            "2017-07-11T17:27:07Zx",
            "2017-07-11T17:27:07+0100",
            "2017-07-11T17:27:07+999999999999999999:00",
        ] {
            assert!(text.parse::<Timestamp>().is_err(), "{text}");
        }
    }

    #[test]
    fn reads_the_creation_time_from_an_id() {
        assert_eq!(Timestamp::from_snowflake(175_928_847_299_117_063).as_millis(), 1_462_015_105_796);
    }
}

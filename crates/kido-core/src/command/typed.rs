//! Options that users type as text, and that are more than text.

use std::fmt::Display;
use std::str::FromStr;
use std::time::Duration;

use serde_json::Value;

use super::OptionValue;
use crate::denied::Problem;
use crate::modal::Color;
use crate::model::*;
use crate::text::{InviteCode, MessageLink};

/// Reads a text option. Used by `#[derive(TextOption)]`.
#[doc(hidden)]
pub fn read_text<T: FromStr<Err: Display>>(value: &Value) -> Result<T, Problem> {
    let text = value.as_str().ok_or(Problem::Unexpected)?;
    text.trim().parse().map_err(|error: T::Err| Problem::Custom(error.to_string()))
}

macro_rules! texts {
    ($($(#[$meta:meta])* $ty:ty: |$text:ident| $read:expr;)*) => {$(
        $(#[$meta])*
        impl OptionValue for $ty {
            const KIND: CommandOptionType = CommandOptionType::String;

            fn read(value: &Value, resolved: &ResolvedData) -> Option<Self> {
                Self::try_read(value, resolved).ok()
            }

            fn try_read(value: &Value, _: &ResolvedData) -> Result<Self, Problem> {
                let $text = value.as_str().ok_or(Problem::Unexpected)?.trim();
                $read
            }
        }
    )*};
}

fn custom(problem: &str) -> Problem {
    Problem::Custom(problem.to_owned())
}

texts! {
    /// Typed as `10m`, `2h30m` or `1 day 12 hours`.
    Duration: |text| parse_duration(text).ok_or_else(|| custom("has to be a time such as `10m`, `2h30m` or `3 days`"));
    /// Typed as `in 2h`, `tomorrow 18:00`, `18:00` or `2027-01-31 18:00`. The time of day is in UTC, unless an
    /// offset such as `+02:00` follows.
    Timestamp: |text| parse_moment(text, Timestamp::now()).ok_or_else(|| custom(
        "has to be a moment such as `in 2h`, `tomorrow 18:00` or `2027-01-31 18:00`. Times are in UTC"
    ));
    /// Typed as `#ff8800`, `rgb(255, 136, 0)` or a word such as `orange`.
    Color: |text| parse_color(text).ok_or_else(|| custom("has to be a color such as `#ff8800` or `orange`"));
    /// A Unicode or custom emoji.
    PartialEmoji: |text| text.parse().map_err(|error: crate::text::NotALink| custom(&error.to_string()));
    /// A link to a message.
    MessageLink: |text| text.parse().map_err(|error: crate::text::NotALink| custom(&error.to_string()));
    /// An invite link or its code.
    InviteCode: |text| text.parse().map_err(|error: crate::text::NotALink| custom(&error.to_string()));
    /// The ID of a server.
    GuildId: |text| text.parse().map_err(|_| custom("has to be the ID of a server"));
    /// A web address with `https://` or `http://`.
    WebAddress: |text| WebAddress::new(text).ok_or_else(|| custom("has to be a web address that starts with `https://`"));
    /// Code between backticks, or the text as it is.
    CodeBlock: |text| Ok(CodeBlock::new(text));
}

/// A web address that a user typed. Only its form is checked. If the bot opens it, make sure that it does not lead
/// into your own network.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WebAddress(String);

impl WebAddress {
    fn new(text: &str) -> Option<Self> {
        let text = text.trim_start_matches('<').trim_end_matches('>');
        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))?;
        let host = rest.split(['/', '?', '#']).next()?;
        // Before an `@` is a login, which hides where a link leads.
        let fits = !host.is_empty() && !host.contains('@') && !text.contains(char::is_whitespace);
        fits.then(|| Self(text.to_owned()))
    }

    /// The address.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name of the server, without a port.
    pub fn host(&self) -> &str {
        let rest = self.0.split_once("://").map_or("", |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
            _ => host,
        }
    }
}

impl std::fmt::Display for WebAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Code that a user typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CodeBlock {
    /// The word behind the first backticks, such as `rust`.
    pub language: Option<String>,
    /// The code without the backticks.
    pub code: String,
}

impl CodeBlock {
    fn new(text: &str) -> Self {
        if let Some(inner) = text.strip_prefix("```").and_then(|text| text.strip_suffix("```")) {
            let (language, code) = match inner.split_once('\n') {
                Some((word, code)) if !word.contains(char::is_whitespace) => (Some(word), code),
                _ => (None, inner),
            };
            let language = language.filter(|language| !language.is_empty()).map(str::to_owned);
            return Self { language, code: code.trim_end_matches('\n').to_owned() };
        }
        let inline = text.strip_prefix('`').and_then(|text| text.strip_suffix('`'));
        Self { language: None, code: inline.unwrap_or(text).to_owned() }
    }
}

/// Reads numbers with units. `None` for a number without one.
pub(crate) fn parse_duration(text: &str) -> Option<Duration> {
    let (mut total, mut rest, mut found) = (0.0, text.trim(), false);
    while !rest.is_empty() {
        let end = rest.find(|letter: char| !letter.is_ascii_digit() && letter != '.')?;
        let (number, after) = rest.split_at(end);
        let after = after.trim_start();
        let end = after.find(|letter: char| !letter.is_alphabetic()).unwrap_or(after.len());
        let (unit, after) = after.split_at(end);
        let seconds = match unit.to_lowercase().as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "d" | "day" | "days" => 86_400.0,
            "w" | "week" | "weeks" => 604_800.0,
            "mo" | "month" | "months" => 2_592_000.0,
            "y" | "year" | "years" => 31_536_000.0,
            _ => return None,
        };
        total += number.parse::<f64>().ok()? * seconds;
        rest = after.trim_start_matches([',', ' ']);
        rest = rest.strip_prefix("and ").unwrap_or(rest).trim_start();
        found = true;
    }
    found.then(|| Duration::try_from_secs_f64(total).ok())?
}

/// Reads a moment as people write it.
pub(crate) fn parse_moment(text: &str, now: Timestamp) -> Option<Timestamp> {
    const DAY: i64 = 86_400;
    let text = text.trim().to_lowercase();
    if let Some(tag) = text.strip_prefix("<t:") {
        let seconds = tag.trim_end_matches('>').split(':').next()?;
        return seconds.parse().ok().map(Timestamp::from_secs);
    }
    if let Ok(exact) = text.to_uppercase().parse() {
        return Some(exact);
    }
    if text == "now" {
        return Some(now);
    }
    if let Some(duration) = parse_duration(text.strip_prefix("in ").unwrap_or(&text)) {
        return Some(now + duration);
    }
    let today = now.as_secs().div_euclid(DAY);
    let (first, rest) = text
        .split_once([' ', 't'])
        .filter(|(first, _)| first.contains('-'))
        .unwrap_or_else(|| text.split_once(' ').unwrap_or((&text, "")));
    let (day, rest) = match first {
        "today" => (Some(today), rest),
        "tomorrow" => (Some(today + 1), rest),
        _ if first.contains('-') => {
            let midnight: Timestamp = format!("{first}T00:00:00Z").parse().ok()?;
            // A day such as the 31st of February would move into the next month.
            let same = midnight.to_string().starts_with(first);
            (Some(same.then(|| midnight.as_secs() / DAY)?), rest)
        }
        _ => (None, text.as_str()),
    };
    let rest = rest.trim().strip_prefix("at ").unwrap_or(rest.trim()).trim();
    if rest.is_empty() {
        // `tomorrow` alone is the same time tomorrow, and a date alone is its start.
        let clock = if first == "tomorrow" { now.as_secs().rem_euclid(DAY) } else { 0 };
        return (first != "today").then(|| day.map(|day| Timestamp::from_secs(day * DAY + clock)))?;
    }
    let (clock, offset) = match rest.find(['+', '-']) {
        Some(at) => (rest.get(..at)?.trim(), offset(rest.get(at..)?)?),
        None => (rest.trim_end_matches("utc").trim_end_matches('z').trim(), 0),
    };
    let clock = clock.trim_end_matches("utc").trim();
    let (half, clock) = match (clock.strip_suffix("am"), clock.strip_suffix("pm")) {
        (Some(clock), _) => (Some(0), clock.trim()),
        (_, Some(clock)) => (Some(12), clock.trim()),
        _ => (None, clock),
    };
    let (hour, minute) = match clock.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute.parse().ok()?),
        None if half.is_some() => (clock, 0),
        _ => return None,
    };
    let hour: i64 = hour.parse().ok()?;
    let hour = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + half,
        None if (0..24).contains(&hour) => hour,
        _ => return None,
    };
    let in_day = hour * 3600 + minute * 60 - offset;
    if !(0..60).contains(&minute) {
        return None;
    }
    let at = |day: i64| Timestamp::from_secs(day * DAY + in_day);
    // A time alone is the next time the clock shows it.
    Some(match day {
        Some(day) => at(day),
        None => (today - 1..).map(at).find(|moment| *moment > now)?,
    })
}

/// Reads `+2`, `+02:00` or `-0530` as seconds.
fn offset(text: &str) -> Option<i64> {
    let (sign, digits) = (if text.starts_with('-') { -1 } else { 1 }, text.get(1..)?.replace(':', ""));
    let digits: i64 = digits.parse().ok().filter(|digits| (0..=1400).contains(digits))?;
    let (hours, minutes) = if digits <= 14 { (digits, 0) } else { (digits / 100, digits % 100) };
    (minutes < 60).then_some(sign * (hours * 3600 + minutes * 60))
}

fn parse_color(text: &str) -> Option<Color> {
    let text = text.trim().to_lowercase();
    let named = match text.as_str() {
        "red" => 0xed4245,
        "green" => 0x57f287,
        "blue" => 0x3498db,
        "yellow" => 0xfee75c,
        "orange" => 0xe67e22,
        "purple" => 0x9b59b6,
        "pink" | "fuchsia" => 0xeb459e,
        "teal" | "aqua" => 0x1abc9c,
        "gold" => 0xf1c40f,
        "blurple" => 0x5865f2,
        "gray" | "grey" => 0x95a5a6,
        "white" => 0xffffff,
        // Discord shows 0 as no color.
        "black" => 0x000001,
        _ => return parse_written_color(&text).map(Color),
    };
    Some(Color(named))
}

fn parse_written_color(text: &str) -> Option<u32> {
    if let Some(parts) = text.strip_prefix("rgb(").and_then(|text| text.strip_suffix(')')) {
        let parts: Vec<u8> = parts.split(',').map(|part| part.trim().parse().ok()).collect::<Option<_>>()?;
        let [red, green, blue] = parts.try_into().ok()?;
        return Some(u32::from_be_bytes([0, red, green, blue]));
    }
    let digits = text.strip_prefix('#').or_else(|| text.strip_prefix("0x")).unwrap_or(text);
    let long = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 => digits.to_owned(),
        _ => return None,
    };
    long.bytes().all(|digit| digit.is_ascii_hexdigit()).then(|| u32::from_str_radix(&long, 16).ok())?
}

/// Several values in one option, such as `@mia @tom`. With a slash, users type them into a text option.
///
/// Values end at the first word that is none. `Vec<String>` takes every word. A list needs one value, and
/// `Option<Vec<..>>` may be left out.
impl<T: OptionValue> OptionValue for Vec<T> {
    const KIND: CommandOptionType = CommandOptionType::String;
    const SIZE: usize = T::SIZE;

    fn describe(option: &mut CommandOption) {
        let mut item = CommandOption { kind: T::KIND, ..CommandOption::default() };
        T::describe(&mut item);
        option.item = Some(Box::new(item));
    }

    fn read(value: &Value, resolved: &ResolvedData) -> Option<Self> {
        Self::try_read(value, resolved).ok()
    }

    fn try_read(value: &Value, resolved: &ResolvedData) -> Result<Self, Problem> {
        let values = value.as_array().ok_or(Problem::Unexpected)?;
        values.iter().map(|value| T::try_read(value, resolved)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_read() {
        let seconds = |text| parse_duration(text).map(|duration| duration.as_secs());
        for (text, expected) in
            [("10m", 600), ("2h30m", 9000), ("1 day 12 hours", 129_600), ("1.5h", 5400), ("1w, 2d and 3s", 777_603)]
        {
            assert_eq!(seconds(text), Some(expected), "{text}");
        }
        for wrong in ["", "10", "m", "10x", "1.2.3h", "-5m", "99999999999999999999999y"] {
            assert_eq!(seconds(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn moments_are_read() {
        let now: Timestamp = "2027-01-30T12:30:00Z".parse().unwrap();
        for (text, expected) in [
            ("in 2h", "2027-01-30T14:30:00Z"),
            ("45m", "2027-01-30T13:15:00Z"),
            ("tomorrow", "2027-01-31T12:30:00Z"),
            ("tomorrow at 18:00", "2027-01-31T18:00:00Z"),
            ("today 6pm", "2027-01-30T18:00:00Z"),
            ("18:00", "2027-01-30T18:00:00Z"),
            ("09:15", "2027-01-31T09:15:00Z"),
            ("12am", "2027-01-31T00:00:00Z"),
            ("18:00 +02:00", "2027-01-30T16:00:00Z"),
            ("18:00 utc-5", "2027-01-30T23:00:00Z"),
            ("2027-02-28", "2027-02-28T00:00:00Z"),
            ("2027-02-28 07:05", "2027-02-28T07:05:00Z"),
            ("2027-02-28T07:05:09Z", "2027-02-28T07:05:09Z"),
            ("<t:1800000000:R>", "2027-01-15T08:00:00Z"),
        ] {
            assert_eq!(parse_moment(text, now), Some(expected.parse().unwrap()), "{text}");
        }
        for wrong in ["", "soon", "25:00", "18:60", "13pm", "2027-02-31", "today", "18", "2027-13-01 10:00"] {
            assert_eq!(parse_moment(wrong, now), None, "{wrong}");
        }
    }

    #[test]
    fn colors_addresses_and_code_are_read() {
        for text in ["#ff8800", "FF8800", "0xff8800", "#f80", "rgb(255, 136, 0)"] {
            assert_eq!(parse_color(text), Some(Color(0xff8800)), "{text}");
        }
        for wrong in ["#ff88", "rgb(1,2)", "rgb(256,0,0)", "redish", "#+f8800"] {
            assert_eq!(parse_color(wrong), None, "{wrong}");
        }
        let address = WebAddress::new("<https://a.b:80/c?d>").unwrap();
        assert_eq!((address.as_str(), address.host()), ("https://a.b:80/c?d", "a.b"));
        for wrong in ["a.b", "https://", "https://a@b.c", "javascript:x", "https://a b"] {
            assert_eq!(WebAddress::new(wrong), None, "{wrong}");
        }
        let block = CodeBlock::new("```rust\nlet a = 1;\n```");
        assert_eq!((block.language.as_deref(), &*block.code), (Some("rust"), "let a = 1;"));
        assert_eq!(CodeBlock::new("`x`").code, "x");
        assert_eq!(CodeBlock::new("```x y```").code, "x y");
    }
}

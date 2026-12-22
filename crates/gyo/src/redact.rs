//! Keeping secrets out of everything that is shown.
//!
//! This protects an owner from an accident, such as printing the environment in a public channel. It
//! cannot stop an owner who wants a secret to get out.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

pub(crate) const REDACTED: &str = "[redacted]";
/// Shorter values would match ordinary text.
const SHORTEST: usize = 6;
/// Shortest part of a token that is hidden on its own.
const SHORTEST_PART: usize = 8;

/// Knows every form of the secrets.
#[derive(Clone, Debug, Default)]
pub(crate) struct Redactor(Vec<String>);

/// Where a text was cut out of a longer one, so that it can start or end inside a secret.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cut {
    pub start: bool,
    pub end: bool,
}

impl Redactor {
    pub fn new(secrets: impl IntoIterator<Item = String>) -> Self {
        let secrets: BTreeSet<_> = secrets.into_iter().map(|secret| secret.trim().to_owned()).collect();
        let forms: BTreeSet<_> =
            secrets.iter().filter(|secret| secret.len() >= SHORTEST).flat_map(|secret| forms(secret)).collect();
        Self(forms.into_iter().collect())
    }

    /// Hides every secret in a text.
    pub fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        self.redact_cut(text, Cut::default())
    }

    pub fn redact_cut<'a>(&self, text: &'a str, cut: Cut) -> Cow<'a, str> {
        let mut hidden: Vec<Range<usize>> = Vec::new();
        for form in &self.0 {
            let step = form.chars().next().map_or(1, char::len_utf8);
            let mut from = 0;
            while let Some(at) = text.get(from..).and_then(|rest| rest.find(form.as_str())) {
                let start = from + at;
                hidden.push(start..start + form.len());
                from = start + step;
            }
            let lengths = || (SHORTEST..form.len()).rev();
            if cut.end
                && let Some(length) =
                    lengths().find(|&length| form.get(..length).is_some_and(|part| text.ends_with(part)))
            {
                hidden.push(text.len() - length..text.len());
            }
            if cut.start
                && let Some(length) =
                    lengths().find(|&length| form.get(form.len() - length..).is_some_and(|part| text.starts_with(part)))
            {
                hidden.push(0..length);
            }
        }
        if hidden.is_empty() {
            return Cow::Borrowed(text);
        }
        hidden.sort_by_key(|range| (range.start, range.end));
        let (mut shown, mut end) = (String::with_capacity(text.len()), 0);
        for range in hidden {
            // Secrets can overlap. Everything any of them covers has to go.
            if range.start >= end {
                shown.push_str(text.get(end..range.start).unwrap_or_default());
                shown.push_str(REDACTED);
            }
            end = end.max(range.end);
        }
        shown.push_str(text.get(end..).unwrap_or_default());
        Cow::Owned(shown)
    }
}

/// The forms a secret can take in output.
fn forms(secret: &str) -> BTreeSet<String> {
    const COMPONENT: &str = "-_.!~*'()";
    const URI: &str = "-_.!~*'();/?:@&=+$,#";
    let bytes = secret.as_bytes();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let json = serde_json::Value::from(secret).to_string();
    let mut forms = BTreeSet::from([
        secret.to_owned(),
        percent_encoded(secret, COMPONENT),
        percent_encoded(secret, URI),
        hex.to_uppercase(),
        hex,
        json.trim_start_matches('"').strip_suffix('"').unwrap_or_default().to_owned(),
    ]);
    let lower: Vec<_> = forms.iter().map(|form| lower_escapes(form)).collect();
    forms.extend(lower);
    for shift in 0..3 {
        forms.extend(base64_inside(bytes, shift));
    }
    // A bot token is its user ID, a time and a signature. Each long part gives something away.
    let parts: Vec<_> = secret.split('.').collect();
    if parts.len() >= 3 {
        forms.extend(parts.into_iter().filter(|part| part.len() >= SHORTEST_PART).map(str::to_owned));
    }
    forms.retain(|form| form.len() >= SHORTEST);
    forms
}

fn percent_encoded(text: &str, keep: &str) -> String {
    let mut encoded = String::new();
    for char in text.chars() {
        if char.is_ascii_alphanumeric() || keep.contains(char) {
            encoded.push(char);
        } else {
            let mut bytes = [0; 4];
            encoded.extend(char.encode_utf8(&mut bytes).bytes().map(|byte| format!("%{byte:02X}")));
        }
    }
    encoded
}

/// Turns `%2F` into `%2f`.
fn lower_escapes(text: &str) -> String {
    let mut parts = text.split('%');
    let mut lower = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (code, rest) = part.split_at_checked(2).unwrap_or((part, ""));
        lower.extend(["%", &code.to_lowercase(), rest]);
    }
    lower
}

/// What a secret looks like inside something encoded as base64, such as `user:password`, when it starts
/// `shift` bytes after a group of three. Both alphabets, with and without padding.
fn base64_inside(secret: &[u8], shift: usize) -> Vec<String> {
    const ALPHABETS: [&[u8; 64]; 2] = [
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/",
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_",
    ];
    let bytes: Vec<u8> = std::iter::repeat_n(0, shift).chain(secret.iter().copied()).collect();
    let mut forms = Vec::new();
    for alphabet in ALPHABETS {
        let digits: String = bytes
            .chunks(3)
            .flat_map(|group| {
                let bits = (0..3).fold(0u32, |bits, index| bits << 8 | u32::from(*group.get(index).unwrap_or(&0)));
                (0..=group.len()).map(move |index| bits >> (18 - 6 * index) & 63)
            })
            .filter_map(|digit| alphabet.get(digit as usize).map(|&char| char::from(char)))
            .collect();
        // Digits at both ends also hold bits of what is next to the secret.
        let inside = (shift * 8).div_ceil(6)..bytes.len() * 8 / 6;
        forms.extend(digits.get(inside).map(str::to_owned));
        if shift == 0 {
            let padding = "=".repeat((3 - bytes.len() % 3) % 3);
            forms.push(format!("{digits}{padding}"));
            forms.push(digits);
        }
    }
    forms
}

/// Whether the name of a variable sounds like its value is a secret.
fn is_secret_name(name: &str) -> bool {
    const WORDS: [&str; 12] = [
        "TOKEN",
        "SECRET",
        "PASS",
        "API_KEY",
        "APIKEY",
        "PRIVATE",
        "CREDENTIAL",
        "AUTH",
        "DSN",
        "DATABASE_URL",
        "REDIS_URL",
        "WEBHOOK",
    ];
    let name = name.to_uppercase();
    WORDS.iter().any(|word| name.contains(word))
}

/// Values from the environment that are probably secrets.
pub(crate) fn from_env() -> Vec<String> {
    let text = |(name, value): (std::ffi::OsString, std::ffi::OsString)| {
        Some((name.into_string().ok()?, value.into_string().ok()?))
    };
    std::env::vars_os().filter_map(text).filter(|(name, _)| is_secret_name(name)).map(|(_, value)| value).collect()
}

/// Values in a file with lines such as `DISCORD_TOKEN=…` or `password: "…"` that are probably secrets.
pub(crate) fn from_settings(file: &str) -> Vec<String> {
    let value = |line: &str| {
        let (name, value) = line.split_once(['=', ':'])?;
        let value = value.trim().trim_end_matches(',').trim_matches(['"', '\'']);
        is_secret_name(name).then(|| value.to_owned())
    };
    file.lines().filter_map(value).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = concat!("MTExMTExMTExMTExMTExMTEx", ".GaBcDe.", "abcdefghijklmnopqrstuvwxyz0123456789ab");

    fn redactor(secrets: &[&str]) -> Redactor {
        Redactor::new(secrets.iter().map(|&secret| secret.to_owned()))
    }

    #[test]
    fn hides_secrets_in_every_form() {
        let secret = "p/ss wörd+\"1\\2\"&=x";
        let hide = redactor(&[secret]);
        for form in [
            secret,
            "p%2Fss%20w%C3%B6rd%2B%221%5C2%22%26%3Dx",
            "p%2fss%20w%c3%b6rd%2b%221%5c2%22%26%3dx",
            "p/ss%20w%C3%B6rd+%221%5C2%22&=x",
            "cC9zcyB3w7ZyZCsiMVwyIiY9eA==",
            "cC9zcyB3w7ZyZCsiMVwyIiY9eA",
            "702f73732077c3b672642b22315c3222263d78",
            "702F73732077C3B672642B22315C3222263D78",
            r#"p/ss wörd+\"1\\2\"&=x"#,
        ] {
            assert_eq!(hide.redact(&format!("a {form} b")), "a [redacted] b", "{form}");
        }
        assert_eq!(redactor(&["??>>??>>~~"]).redact("a Pz8-Pj8_Pj5-fg b"), "a [redacted] b");
    }

    #[test]
    fn hides_secrets_inside_other_base64() {
        let hide = redactor(&["correct-horse-battery"]);
        // "a:correct-horse-battery", "ab:…:x" and "abc:…"
        for encoded in [
            "YTpjb3JyZWN0LWhvcnNlLWJhdHRlcnk=",
            "YWI6Y29ycmVjdC1ob3JzZS1iYXR0ZXJ5Ong=",
            "YWJjOmNvcnJlY3QtaG9yc2UtYmF0dGVyeQ==",
        ] {
            let shown = hide.redact(encoded);
            assert!(shown.contains(REDACTED) && shown.len() < REDACTED.len() + 12, "{shown}");
        }
    }

    #[test]
    fn hides_each_part_of_a_token() {
        let hide = redactor(&[TOKEN]);
        assert_eq!(hide.redact(TOKEN), REDACTED);
        assert_eq!(hide.redact("id MTExMTExMTExMTExMTExMTEx."), "id [redacted].");
        assert_eq!(hide.redact("abcdefghijklmnopqrstuvwxyz0123456789ab"), REDACTED);
        assert_eq!(hide.redact("GaBcDe"), "GaBcDe", "too short to mean anything");
    }

    #[test]
    fn hides_all_that_overlapping_secrets_cover() {
        let hide = redactor(&["abcdefgh", "efghijklmn"]);
        assert_eq!(hide.redact("abcdefghijklmn!"), "[redacted]!");
        assert_eq!(redactor(&["aaaaaa"]).redact("xaaaaaaaaay"), "x[redacted]y");
    }

    #[test]
    fn ignores_what_is_too_short() {
        let hide = redactor(&["", "short", "     "]);
        assert_eq!(hide.redact("a short text"), "a short text");
        assert!(matches!(hide.redact("text"), Cow::Borrowed(_)));
    }

    #[test]
    fn hides_half_a_secret_where_a_text_was_cut() {
        let hide = redactor(&["supersecretvalue"]);
        let cut = |text: &str, start, end| hide.redact_cut(text, Cut { start, end }).into_owned();
        assert_eq!(cut("log: supersecr", false, true), "log: [redacted]");
        assert_eq!(cut("secretvalue done", true, false), "[redacted] done");
        assert_eq!(cut("log: supersecr", true, false), "log: supersecr");
        assert_eq!(cut("supersecretvalue", true, true), REDACTED);
        let unicode = redactor(&["ßßßßßß"]);
        assert_eq!(unicode.redact_cut("aßßßß", Cut { start: false, end: true }), "a[redacted]");
    }

    #[test]
    fn finds_secrets_by_the_name_of_their_variable() {
        for name in ["DISCORD_TOKEN", "db_password", "X_API_KEY", "DATABASE_URL", "SENTRY_DSN", "AWS_SECRET"] {
            assert!(is_secret_name(name), "{name}");
        }
        assert!(!is_secret_name("PATH") && !is_secret_name("HOME"));
        let file = "PORT=80\nTOKEN=abc123\n  \"password\": \"hunter22\",\nsecret: 'x y z'\nnothing";
        assert_eq!(from_settings(file), ["abc123", "hunter22", "x y z"]);
    }
}

//! Patterns such as `ticket:{id}:close` and the custom IDs made from them.

use std::fmt;
use std::str::{FromStr, Split};

/// Separates the parts of a custom ID.
const SEPARATOR: char = ':';

/// Writes a value so that it stays one part of a custom ID.
#[derive(Debug)]
pub struct Escaped<T>(pub T);

impl<T: fmt::Display> fmt::Display for Escaped<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Escape<'a, 'b>(&'a mut fmt::Formatter<'b>);

        impl fmt::Write for Escape<'_, '_> {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                for char in text.chars() {
                    match char {
                        ':' => self.0.write_str("%3A")?,
                        '%' => self.0.write_str("%25")?,
                        char => self.0.write_char(char)?,
                    }
                }
                Ok(())
            }
        }

        use fmt::Write;
        write!(Escape(f), "{}", self.0)
    }
}

/// The values in a custom ID, read in the order of the pattern.
///
/// Users can send any custom ID, so treat the values like other user input.
#[derive(Debug)]
pub struct Captures<'a> {
    pattern: Split<'static, char>,
    id: Split<'a, char>,
}

impl<'a> Captures<'a> {
    pub(crate) fn new(pattern: &'static str, id: &'a str) -> Self {
        Self { pattern: pattern.split(SEPARATOR), id: id.split(SEPARATOR) }
    }

    /// The next value. `None` if it does not fit the type.
    pub fn read<T: FromStr>(&mut self) -> Option<T> {
        loop {
            let (expected, part) = (self.pattern.next()?, self.id.next()?);
            if !is_capture(expected) {
                continue;
            }
            return if part.contains('%') {
                part.replace("%3A", ":").replace("%25", "%").parse().ok()
            } else {
                part.parse().ok()
            };
        }
    }
}

/// Marks the custom ID of a form that is signed when it opens. Used by `#[derive(Modal)]`.
#[doc(hidden)]
pub fn to_sign(id: &str) -> String {
    crate::signature::marked(id)
}

fn is_capture(part: &str) -> bool {
    part.starts_with('{')
}

/// The fixed first part of a pattern or custom ID, by which handlers are looked up.
pub(crate) fn key(text: &str) -> &str {
    text.split(SEPARATOR).next().unwrap_or_default()
}

pub(crate) fn matches(pattern: &str, id: &str) -> bool {
    let (mut pattern, mut id) = (pattern.split(SEPARATOR), id.split(SEPARATOR));
    loop {
        match (pattern.next(), id.next()) {
            (None, None) => return true,
            (Some(expected), Some(part)) if is_capture(expected) || expected == part => {}
            _ => return false,
        }
    }
}

/// Whether some custom ID would match both patterns.
pub(crate) fn overlap(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.split(SEPARATOR), b.split(SEPARATOR));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if is_capture(a) || is_capture(b) || a == b => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_the_trip() {
        const PATTERN: &str = "note:{text}:by:{user}";
        let mut random = fastrand::Rng::with_seed(7);
        let alphabet = [':', '%', '3', 'A', '2', '5', '{', '}', 'é', '🦀', ' ', '\n'];
        for _ in 0..5_000 {
            let text: String = (0..random.usize(0..12)).map(|_| alphabet[random.usize(..alphabet.len())]).collect();
            let user = random.u64(..);
            let id = format!("note:{}:by:{}", Escaped(&text), Escaped(user));
            assert!(matches(PATTERN, &id), "{id}");
            let mut captures = Captures::new(PATTERN, &id);
            assert_eq!((captures.read(), captures.read()), (Some(text), Some(user)), "{id}");
        }
    }

    #[test]
    fn matches_only_the_same_shape() {
        assert!(matches("ticket:{id}:close", "ticket:5:close"));
        assert!(matches("close", "close"));
        for id in ["ticket:5:open", "ticket:5", "ticket:5:close:now", "tickets:5:close", ""] {
            assert!(!matches("ticket:{id}:close", id), "{id}");
        }
        assert_eq!(Captures::new("t:{id}", "t:five").read::<u64>(), None);
    }

    #[test]
    fn finds_patterns_that_overlap() {
        assert!(overlap("t:{a}:x", "t:{b}:x"));
        assert!(overlap("t:{a}:x", "t:y:{b}"));
        assert!(!overlap("t:{a}:x", "t:{a}:y"));
        assert!(!overlap("t:{a}", "t:{a}:{b}"));
    }
}

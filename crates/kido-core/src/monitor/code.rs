use std::fmt;

/// Letters and digits that nobody mixes up when reading them out.
const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// A short name for one error, such as `ERR-7K2F`. Users see it, and it is in the log next to the error.
///
/// It is random. With a few hundred errors in a log, two hardly ever have the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ErrorCode([u8; 4]);

impl ErrorCode {
    pub(crate) fn random() -> Self {
        Self(std::array::from_fn(|_| fastrand::choice(LETTERS).copied().unwrap_or(b'X')))
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ERR-{}", self.0.escape_ascii())
    }
}

impl fmt::Debug for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_short_and_differ() {
        let codes: std::collections::HashSet<_> = (0..50).map(|_| ErrorCode::random().to_string()).collect();
        assert!(codes.len() > 45);
        assert!(codes.iter().all(|code| code.len() == 8 && code.starts_with("ERR-")));
    }
}

//! The output of something that is still running.

use crate::redact::{Cut, Redactor};

/// Most text kept.
const LONGEST: usize = 1_000_000;

/// Output so far. All of it is redacted on every read, which finds a
/// secret that arrived in two parts.
#[derive(Debug, Default)]
pub(crate) struct Stream {
    text: String,
    /// Bytes at the end of the last chunk that are the start of a character.
    partial: Vec<u8>,
    trimmed: bool,
}

impl Stream {
    pub fn push(&mut self, chunk: &[u8]) {
        self.partial.extend_from_slice(chunk);
        let bytes = std::mem::take(&mut self.partial);
        let mut rest = bytes.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    self.text.push_str(text);
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    self.text.push_str(&String::from_utf8_lossy(valid));
                    let Some(length) = error.error_len() else {
                        self.partial = after.to_vec();
                        break;
                    };
                    self.text.push(char::REPLACEMENT_CHARACTER);
                    rest = after.get(length..).unwrap_or_default();
                }
            }
        }
        if self.text.len() > LONGEST {
            // Cutting off more than needed keeps this from happening for every chunk.
            let start = boundary(&self.text, self.text.len() - LONGEST / 2);
            self.text.drain(..start);
            self.trimmed = true;
        }
    }

    /// All of it. With `open`, more can follow.
    pub fn text(&self, redactor: &Redactor, open: bool) -> String {
        redactor.redact_cut(&self.text, Cut { start: self.trimmed, end: open }).into_owned()
    }

    /// The end of it, at least `length` bytes if there are that many.
    pub fn tail(&self, redactor: &Redactor, length: usize) -> String {
        let start = boundary(&self.text, self.text.len().saturating_sub(length));
        let tail = self.text.get(start..).unwrap_or_default();
        redactor.redact_cut(tail, Cut { start: self.trimmed || start > 0, end: true }).into_owned()
    }
}

/// The next place where a text can be cut.
fn boundary(text: &str, index: usize) -> usize {
    (index..text.len()).find(|&index| text.is_char_boundary(index)).unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_split_over_chunks_is_found() {
        let hide = Redactor::new(["supersecretvalue".to_owned()]);
        let mut stream = Stream::default();
        stream.push(b"a supersec");
        assert_eq!(stream.text(&hide, true), "a [redacted]");
        stream.push(b"retvalue b");
        assert_eq!(stream.text(&hide, false), "a [redacted] b");
        assert_eq!(stream.tail(&hide, 12), "[redacted] b");
    }

    #[test]
    fn a_long_stream_is_trimmed_without_showing_half_a_secret() {
        let hide = Redactor::new(["supersecretvalue".to_owned()]);
        let mut stream = Stream::default();
        while !stream.trimmed {
            stream.push("supersecretvalue".repeat(1000).as_bytes());
        }
        assert!(stream.text.len() <= LONGEST);
        for part in ["super", "secret", "value"] {
            assert!(!stream.text(&hide, false).contains(part));
        }
    }

    #[test]
    fn characters_split_over_chunks_stay_whole() {
        let mut stream = Stream::default();
        let bytes = "é🦀 ok".as_bytes();
        bytes.iter().for_each(|&byte| stream.push(&[byte]));
        stream.push(b"\xff!");
        assert_eq!(stream.text(&Redactor::default(), false), "é🦀 ok\u{fffd}!");
    }
}

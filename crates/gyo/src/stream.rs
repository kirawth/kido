//! The output of something that is still running.

use crate::redact::Cut;

/// Most text kept.
const LONGEST: usize = 1_000_000;

/// Output so far. It is kept whole, so that a secret which arrived in two parts is still found.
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

    /// All of it, once nothing more can follow. Secrets are still in there.
    pub fn text(&self) -> (&str, Cut) {
        (&self.text, Cut { start: self.trimmed, end: false })
    }

    /// The last `length` bytes, or a few less. Secrets are still in there.
    pub fn tail(&self, length: usize) -> (&str, Cut) {
        let start = boundary(&self.text, self.text.len().saturating_sub(length));
        let tail = self.text.get(start..).unwrap_or_default();
        (tail, Cut { start: self.trimmed || start > 0, end: true })
    }
}

/// The next place where a text can be cut.
fn boundary(text: &str, index: usize) -> usize {
    (index..text.len()).find(|&index| text.is_char_boundary(index)).unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::Redactor;

    fn hide((text, cut): (&str, Cut)) -> String {
        Redactor::new(["supersecretvalue".to_owned()]).redact_cut(text, cut).into_owned()
    }

    #[test]
    fn a_secret_split_over_chunks_is_found() {
        let mut stream = Stream::default();
        stream.push(b"a supersec");
        assert_eq!(hide(stream.tail(100)), "a [redacted]");
        stream.push(b"retvalue b");
        assert_eq!(hide(stream.text()), "a [redacted] b");
        assert_eq!(hide(stream.tail(12)), "[redacted] b");
    }

    #[test]
    fn a_long_stream_is_trimmed_without_showing_half_a_secret() {
        let mut stream = Stream::default();
        while !stream.trimmed {
            stream.push("supersecretvalue".repeat(1000).as_bytes());
        }
        assert!(stream.text.len() <= LONGEST);
        for part in ["super", "secret", "value"] {
            assert!(!hide(stream.text()).contains(part));
        }
    }

    #[test]
    fn characters_split_over_chunks_stay_whole() {
        let mut stream = Stream::default();
        let bytes = "é🦀 ok".as_bytes();
        bytes.iter().for_each(|&byte| stream.push(&[byte]));
        stream.push(b"\xff!");
        assert_eq!(stream.text().0, "é🦀 ok\u{fffd}!");
    }
}

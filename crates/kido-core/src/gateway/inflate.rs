//! Transport compression. One context lives as long as its connection, and its buffers are reused.

/// Larger payloads than Discord sends for its largest guilds. It bounds what a broken stream can use.
#[cfg(any(feature = "zlib", feature = "zstd"))]
const MAX_PAYLOAD: usize = 256 * 1024 * 1024;
/// Buffers that grew beyond this for one payload shrink again.
#[cfg(any(feature = "zlib", feature = "zstd"))]
const KEEP_CAPACITY: usize = 512 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum InflateError {
    #[cfg_attr(not(any(feature = "zlib", feature = "zstd")), allow(dead_code, reason = "needs a compression feature"))]
    #[error("the compressed stream is broken")]
    Broken,
    #[error("the payload is not text")]
    NotText,
}

#[cfg(feature = "zstd")]
pub(super) use zstd_stream::Inflater;

#[cfg(all(feature = "zlib", not(feature = "zstd")))]
pub(super) use zlib_stream::Inflater;

#[cfg(not(any(feature = "zlib", feature = "zstd")))]
pub(super) use plain::Inflater;

/// Makes room for more output and fails if the payload grows without end.
#[cfg(any(feature = "zlib", feature = "zstd"))]
fn grow(output: &mut Vec<u8>) -> Result<(), InflateError> {
    if output.len() >= MAX_PAYLOAD {
        return Err(InflateError::Broken);
    }
    output.reserve(output.len().max(16 * 1024));
    Ok(())
}

#[cfg(all(feature = "zlib", not(feature = "zstd")))]
mod zlib_stream {
    use flate2::{Decompress, FlushDecompress, Status};

    use super::{InflateError, KEEP_CAPACITY, grow};

    pub struct Inflater {
        stream: Decompress,
        /// Start of a payload that was split over several messages.
        partial: Vec<u8>,
        pub(super) output: Vec<u8>,
    }

    impl Inflater {
        pub const QUERY: &'static str = "&compress=zlib-stream";

        pub fn new() -> Self {
            Self { stream: Decompress::new(true), partial: Vec::new(), output: Vec::new() }
        }

        /// Returns the text once a message completes a payload.
        pub fn push(&mut self, message: &[u8]) -> Result<Option<&str>, InflateError> {
            let complete = message.ends_with(&[0, 0, 0xff, 0xff]);
            if !complete || !self.partial.is_empty() {
                self.partial.extend_from_slice(message);
            }
            if !complete {
                return Ok(None);
            }
            self.output.clear();
            self.output.shrink_to(KEEP_CAPACITY);
            let mut input = if self.partial.is_empty() { message } else { &self.partial };
            loop {
                let before = (self.stream.total_in(), self.output.len());
                let status = self
                    .stream
                    .decompress_vec(input, &mut self.output, FlushDecompress::Sync)
                    .map_err(|_| InflateError::Broken)?;
                let read = (self.stream.total_in() - before.0) as usize;
                input = input.get(read..).ok_or(InflateError::Broken)?;
                let full = self.output.len() == self.output.capacity();
                if input.is_empty() && !full {
                    break;
                }
                if status == Status::StreamEnd || (read == 0 && self.output.len() == before.1 && !full) {
                    return Err(InflateError::Broken);
                }
                grow(&mut self.output)?;
            }
            self.partial = Vec::new();
            std::str::from_utf8(&self.output).map(Some).map_err(|_| InflateError::NotText)
        }
    }
}

#[cfg(feature = "zstd")]
mod zstd_stream {
    use zstd::stream::raw::{Decoder, InBuffer, Operation, OutBuffer};

    use super::{InflateError, KEEP_CAPACITY, grow};

    pub struct Inflater {
        stream: Option<Decoder<'static>>,
        output: Vec<u8>,
    }

    impl Inflater {
        pub const QUERY: &'static str = "&compress=zstd-stream";

        pub fn new() -> Self {
            // Only fails when memory runs out. The first payload reports that.
            Self { stream: Decoder::new().ok(), output: Vec::new() }
        }

        /// Returns the text of a message, which is always a whole payload.
        pub fn push(&mut self, message: &[u8]) -> Result<Option<&str>, InflateError> {
            let stream = self.stream.as_mut().ok_or(InflateError::Broken)?;
            self.output.clear();
            self.output.shrink_to(KEEP_CAPACITY);
            let mut input = InBuffer::around(message);
            loop {
                if self.output.len() == self.output.capacity() {
                    grow(&mut self.output)?;
                }
                let written = self.output.len();
                let mut output = OutBuffer::around_pos(&mut self.output, written);
                stream.run(&mut input, &mut output).map_err(|_| InflateError::Broken)?;
                if input.pos() == message.len() && self.output.len() < self.output.capacity() {
                    break;
                }
            }
            std::str::from_utf8(&self.output).map(Some).map_err(|_| InflateError::NotText)
        }
    }
}

#[cfg(not(any(feature = "zlib", feature = "zstd")))]
mod plain {
    use super::InflateError;

    pub struct Inflater;

    impl Inflater {
        pub const QUERY: &'static str = "";

        pub fn new() -> Self {
            Self
        }

        pub fn push<'a>(&mut self, message: &'a [u8]) -> Result<Option<&'a str>, InflateError> {
            std::str::from_utf8(message).map(Some).map_err(|_| InflateError::NotText)
        }
    }
}

#[cfg(test)]
#[cfg(all(feature = "zlib", not(feature = "zstd")))]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;

    struct Stream(ZlibEncoder<Vec<u8>>);

    impl Stream {
        fn new() -> Self {
            Self(ZlibEncoder::new(Vec::new(), Compression::fast()))
        }

        fn write(&mut self, text: &str) -> Vec<u8> {
            self.0.write_all(text.as_bytes()).unwrap();
            self.0.flush().unwrap();
            std::mem::take(self.0.get_mut())
        }
    }

    #[test]
    fn reads_payloads_of_any_size_from_one_stream() {
        let (mut stream, mut inflater) = (Stream::new(), Inflater::new());
        let mut random = fastrand::Rng::with_seed(1);
        for size in [0, 1, 100, 16 * 1024, 16 * 1024 + 1, 3_000_000, 5] {
            let text: String = (0..size).map(|_| random.alphanumeric()).collect();
            assert_eq!(inflater.push(&stream.write(&text)).unwrap(), Some(text.as_str()));
        }
        assert!(inflater.output.capacity() <= KEEP_CAPACITY);
    }

    #[test]
    fn joins_payloads_that_were_split() {
        let (mut stream, mut inflater) = (Stream::new(), Inflater::new());
        let bytes = stream.write("hello world");
        let (start, end) = bytes.split_at(5);
        assert_eq!(inflater.push(start).unwrap(), None);
        assert_eq!(inflater.push(end).unwrap(), Some("hello world"));
        assert_eq!(inflater.push(&stream.write("again")).unwrap(), Some("again"));
    }

    #[test]
    fn broken_streams_are_errors() {
        assert!(Inflater::new().push(&[1, 2, 3, 4, 0, 0, 0xff, 0xff]).is_err());
    }
}

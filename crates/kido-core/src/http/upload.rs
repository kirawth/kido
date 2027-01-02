//! Bodies of requests, also those that are read piece by piece while they are sent.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use hyper::body::{Body, Frame, SizeHint};
use tokio::io::ReadBuf;

use crate::BoxFuture;
use crate::model::body::{Open, Reader, Source};

/// How much of a file is in memory at a time.
const PIECE: usize = 64 * 1024;
/// The slowest connection that large uploads should still work with, in bytes per second.
const SLOWEST: u64 = 128 * 1024;
/// How large an upload may be if nobody knows its size. Discord accepts up to this for the best-paid servers.
const LARGEST: u64 = 500 * 1024 * 1024;

/// What a request carries. It can be sent several times.
#[derive(Clone, Default)]
pub(crate) struct Payload(Vec<Source>);

impl<T: Into<Bytes>> From<T> for Payload {
    fn from(bytes: T) -> Self {
        Self(vec![Source::Bytes(bytes.into())])
    }
}

impl Payload {
    pub fn push(&mut self, source: Source) {
        self.0.push(source);
    }

    /// The number of bytes, if all of them are known.
    fn size(&self) -> Option<u64> {
        self.0.iter().map(Source::size).sum()
    }

    /// How much longer than other requests this one may take.
    pub fn extra_time(&self) -> Duration {
        Duration::from_secs(self.size().unwrap_or(LARGEST) / SLOWEST)
    }

    pub fn to_body(&self) -> Outgoing {
        Outgoing { size: self.size(), waiting: self.0.iter().cloned().collect(), now: Now::Next }
    }
}

/// A [`Payload`] on its way.
pub(crate) struct Outgoing {
    /// Bytes that are still to come, if known.
    size: Option<u64>,
    waiting: VecDeque<Source>,
    now: Now,
}

enum Now {
    Next,
    Opening(BoxFuture<'static, io::Result<Reader>>),
    Reading(Reader),
}

impl Body for Outgoing {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let piece = loop {
            match &mut self.now {
                Now::Next => match self.waiting.pop_front() {
                    None => return Poll::Ready(None),
                    Some(Source::Bytes(bytes)) if bytes.is_empty() => {}
                    Some(Source::Bytes(bytes)) => break bytes,
                    Some(Source::Open(Open { open, .. })) => self.now = Now::Opening(open()),
                },
                Now::Opening(opening) => self.now = Now::Reading(ready!(opening.as_mut().poll(context))?),
                Now::Reading(reader) => {
                    let mut space = BytesMut::zeroed(PIECE);
                    let mut buffer = ReadBuf::new(&mut space);
                    ready!(reader.as_mut().poll_read(context, &mut buffer))?;
                    let filled = buffer.filled().len();
                    if filled > 0 {
                        space.truncate(filled);
                        break space.freeze();
                    }
                    self.now = Now::Next;
                }
            }
        };
        if let Some(left) = &mut self.size {
            // Discord would otherwise wait for the rest, or take it for the next request.
            let Some(rest) = left.checked_sub(piece.len() as u64) else {
                return Poll::Ready(Some(Err(io::Error::other("a file has grown while it was sent"))));
            };
            *left = rest;
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        matches!(self.now, Now::Next) && self.waiting.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        self.size.map_or_else(SizeHint::default, SizeHint::with_exact)
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt;
    use tokio::io::AsyncRead;

    use super::*;
    use crate::model::File;

    /// Gives the letter `a` and counts.
    struct Letters {
        left: usize,
        read: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl AsyncRead for Letters {
        fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            let count = self.left.min(buffer.remaining());
            buffer.put_slice(&vec![b'a'; count]);
            self.left -= count;
            self.read.fetch_add(count, std::sync::atomic::Ordering::Relaxed);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn reads_only_what_is_sent_next() {
        let read = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = read.clone();
        let file = File::stream("a.txt", Some(1_000_000), move || {
            let letters = Letters { left: 1_000_000, read: counter.clone() };
            async { Ok(letters) }
        });
        let mut payload = Payload::from("head ");
        payload.push(file.source.clone());
        payload.push(Source::Bytes(Bytes::from_static(b" tail")));
        assert!(payload.extra_time() > Duration::from_secs(5));

        // Twice, because a request may have to be repeated.
        for _ in 0..2 {
            read.store(0, std::sync::atomic::Ordering::Relaxed);
            let mut body = payload.to_body();
            assert_eq!(body.size_hint().exact(), Some(1_000_010));
            let mut sent = Vec::new();
            while let Some(frame) = body.frame().await {
                let piece = frame.unwrap().into_data().unwrap();
                assert!(piece.len() <= PIECE);
                sent.extend_from_slice(&piece);
                let ahead = read.load(std::sync::atomic::Ordering::Relaxed) + 10 - sent.len();
                assert!(ahead <= PIECE, "{ahead} bytes were read too early");
            }
            assert_eq!(
                (sent.len(), sent.starts_with(b"head aaa"), sent.ends_with(b"aaa tail")),
                (1_000_010, true, true)
            );
        }
    }

    #[tokio::test]
    async fn a_file_that_grows_is_an_error() {
        let file = File::stream("a.txt", Some(3), || async { Ok(&b"four"[..]) });
        let mut payload = Payload::default();
        payload.push(file.source);
        assert!(payload.to_body().collect().await.is_err());
    }
}

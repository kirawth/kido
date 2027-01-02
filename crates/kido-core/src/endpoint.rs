//! Receives interactions and webhook events over HTTP.
//!
//! Discord can send both to a web server of yours. [`Running::interactions`] and
//! [`Running::webhook_events`] return an [`Endpoint`], a [`tower`](https://docs.rs/tower) service that
//! fits into `axum` and everything else built on `tower` or `hyper`. The bot's commands, components,
//! modals and event handlers stay the same.
//!
//! ```ignore
//! let running = Client::builder(token).command::<Ban>().gateway(false).start().await?;
//! let app = axum::Router::new()
//!     .route_service("/interactions", running.interactions()?)
//!     .route_service("/events", running.webhook_events()?);
//! ```
//!
//! Anybody can send requests to such a URL. An endpoint checks Discord's signature over the raw body
//! before it reads anything, and refuses requests that are older than five minutes and interactions that came before.
//!
//! [`Running::interactions`]: crate::client::Running::interactions
//! [`Running::webhook_events`]: crate::client::Running::webhook_events

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Body;
use hyper::header::{ALLOW, CONTENT_TYPE, HeaderValue};
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use ring::signature::{ED25519, UnparsedPublicKey};
use tower_service::Service;

use crate::BoxFuture;
use crate::model::Timestamp;

/// Discord's requests are far smaller.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Discord gives up after 3 seconds, so there is no point in reading longer.
const MAX_READ: Duration = Duration::from_secs(3);
/// How far the clocks of Discord and this computer may be apart. It also limits how long a request that
/// somebody recorded could be sent again.
pub(crate) const MAX_AGE: Duration = Duration::from_secs(300);

/// The public key of an application, which proves that a request comes from Discord.
///
/// Endpoints use it on their own. It is public for servers that do not fit [`Endpoint`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PublicKey([u8; 32]);

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PublicKey(")?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))?;
        f.write_str(")")
    }
}

/// The text is not a public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a public key has 64 hexadecimal digits")]
pub struct ParsePublicKeyError;

impl FromStr for PublicKey {
    type Err = ParsePublicKeyError;

    fn from_str(text: &str) -> Result<Self, ParsePublicKeyError> {
        unhex(text).map(Self).ok_or(ParsePublicKeyError)
    }
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let mut bytes = [0; N];
    if text.len() != 2 * N {
        return None;
    }
    for (byte, &[high, low]) in bytes.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
        *byte = (digit(high)? << 4 | digit(low)?) as u8;
    }
    Some(bytes)
}

impl PublicKey {
    /// Whether Discord signed this body within the last five minutes. `body` has to be exactly what
    /// arrived, so check it before anything parses it.
    pub fn verify(&self, headers: &HeaderMap, body: &[u8]) -> bool {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let (Some(signature), Some(timestamp)) = (text("x-signature-ed25519"), text("x-signature-timestamp")) else {
            return false;
        };
        let (Some(signature), Ok(sent)) = (unhex::<64>(signature), timestamp.parse::<i64>()) else { return false };
        if Timestamp::now().as_secs().abs_diff(sent) > MAX_AGE.as_secs() {
            tracing::debug!("refused an old request, or the clock of this computer is wrong");
            return false;
        }
        let message = [timestamp.as_bytes(), body].concat();
        UnparsedPublicKey::new(&ED25519, self.0).verify(&message, &signature).is_ok()
    }
}

type Handle = dyn Fn(&str) -> Response<Full<Bytes>> + Send + Sync;

/// An HTTP service for requests from Discord. Clones feed the same bot.
///
/// It answers at once and hands the work to the bot. After the bot has stopped, it answers with 503.
#[derive(Clone)]
pub struct Endpoint(Arc<Inner>);

struct Inner {
    key: PublicKey,
    handle: Box<Handle>,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint").field("key", &self.0.key).finish_non_exhaustive()
    }
}

pub(crate) fn status(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    response
}

pub(crate) fn json(body: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::from(body));
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

impl Endpoint {
    /// `handle` gets bodies that Discord signed.
    pub(crate) fn new(key: PublicKey, handle: impl Fn(&str) -> Response<Full<Bytes>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner { key, handle: Box::new(handle) }))
    }

    /// Answers a request, for servers that are not built on `tower`. `body` has to be exactly what
    /// arrived.
    pub fn answer(&self, headers: &HeaderMap, body: &[u8]) -> Response<Full<Bytes>> {
        if !self.0.key.verify(headers, body) {
            return status(StatusCode::UNAUTHORIZED);
        }
        std::str::from_utf8(body).map_or_else(|_| status(StatusCode::BAD_REQUEST), |body| (self.0.handle)(body))
    }
}

impl<B> Service<Request<B>> for Endpoint
where
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type Response = Response<Full<Bytes>>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        let endpoint = self.clone();
        Box::pin(async move {
            if request.method() != Method::POST {
                let mut response = status(StatusCode::METHOD_NOT_ALLOWED);
                response.headers_mut().insert(ALLOW, HeaderValue::from_static("POST"));
                return Ok(response);
            }
            let (head, body) = request.into_parts();
            Ok(match tokio::time::timeout(MAX_READ, Limited::new(body, MAX_BODY).collect()).await {
                Ok(Ok(body)) => endpoint.answer(&head.headers, &body.to_bytes()),
                Ok(Err(error)) if error.is::<http_body_util::LengthLimitError>() => {
                    status(StatusCode::PAYLOAD_TOO_LARGE)
                }
                Ok(Err(_)) => status(StatusCode::BAD_REQUEST),
                Err(_) => status(StatusCode::REQUEST_TIMEOUT),
            })
        })
    }
}

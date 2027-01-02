//! One rate limit for all programs that send requests to Discord with the same bot.
//!
//! The program `kido-proxy` does nothing but [`Proxy::serve`]. The crate lets you put it into a program of your own:
//!
//! ```no_run
//! # async fn example() -> std::io::Result<()> {
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
//! kido_proxy::Proxy::new().serve(listener).await
//! # }
//! ```

#![forbid(unsafe_code)]

mod route;

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{
    AUTHORIZATION, CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, HeaderName, SET_COOKIE, TRANSFER_ENCODING,
};
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use kido_core::http::{Answer, Http, HttpError};
use kido_core::model::Secret;
use percent_encoding::percent_decode_str;
use tokio::net::TcpListener;
use tokio::task::JoinSet;

use route::Route;

/// Discord takes no larger files from a bot.
const LARGEST: usize = 128 * 1024 * 1024;
/// Most programs give up after 15 seconds or more, and then nobody knows whether the request was sent.
const LONGEST_WAIT: Duration = Duration::from_secs(10);
/// How many tokens are remembered. Someone who sends others all the time must not fill the memory.
const MOST_TOKENS: usize = 1_000;
/// These belong to one connection, or not to the program.
const NOT_PASSED_ON: [HeaderName; 4] = [CONNECTION, CONTENT_LENGTH, SET_COOKIE, TRANSFER_ENCODING];

/// Sends requests on to Discord, as fast as its limits allow.
///
/// Programs send their own token. The proxy keeps it in memory only, to tell apart whose limits count.
#[derive(Clone)]
#[must_use]
pub struct Proxy(Arc<Inner>);

struct Inner {
    http: Http,
    /// One client for each token, because Discord limits each on its own.
    clients: Mutex<HashMap<Box<str>, Http>>,
}

// The tokens stay out of this.
impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}

impl Default for Proxy {
    fn default() -> Self {
        Self::new()
    }
}

impl Proxy {
    /// A proxy for Discord.
    pub fn new() -> Self {
        Self::with(Http::builder("").build())
    }

    /// A proxy for another server, such as the one of a test.
    pub fn for_url(url: &str) -> Self {
        Self::with(Http::builder("").base_url(url).build())
    }

    fn with(http: Http) -> Self {
        Self(Arc::new(Inner { http, clients: Mutex::default() }))
    }

    /// Answers requests until the future is dropped. An error means that the listener does not work anymore.
    pub async fn serve(&self, listener: TcpListener) -> io::Result<()> {
        // Dropped with this future, which ends every connection.
        let mut open = JoinSet::new();
        loop {
            while open.try_join_next().is_some() {}
            let stream = match listener.accept().await {
                Ok((stream, _)) => stream,
                // Whoever asked is gone again, or there are too many open files for now.
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let proxy = self.clone();
            open.spawn(async move {
                let answer = service_fn(move |request| {
                    let proxy = proxy.clone();
                    async move { Ok::<_, Infallible>(proxy.answer(request).await) }
                });
                // A connection that breaks is the concern of the other side.
                let _ = auto::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), answer).await;
            });
        }
    }

    async fn answer(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let (head, body) = request.into_parts();
        let path = head.uri.path();
        if path == "/live" {
            return say(StatusCode::OK, "live", None);
        }
        let Some(route) = path.strip_prefix("/api/v10").and_then(Route::read) else {
            return say(StatusCode::NOT_FOUND, "kido-proxy only knows paths that start with /api/v10/", None);
        };
        let Ok(body) = Limited::new(body, LARGEST).collect().await else {
            return say(StatusCode::PAYLOAD_TOO_LARGE, "kido-proxy could not read the body", None);
        };
        let text = |name: HeaderName| head.headers.get(name).and_then(|value| value.to_str().ok());
        let client = self.client(text(AUTHORIZATION).unwrap_or_default());
        let mut passed_on = client.raw().request(head.method.clone(), route.template).longest_wait(LONGEST_WAIT);
        for (number, value) in (1..).zip(route.values) {
            passed_on = passed_on.param(number.to_string(), value);
        }
        if let Some(query) = head.uri.query() {
            passed_on = passed_on.query_text(query);
        }
        let body = body.to_bytes();
        if let Some(content_type) = text(CONTENT_TYPE) {
            passed_on = passed_on.body(content_type, body);
        }
        if let Some(reason) = text(HeaderName::from_static("x-audit-log-reason")) {
            passed_on = passed_on.reason(&percent_decode_str(reason).decode_utf8_lossy());
        }
        match passed_on.answer().await {
            Ok(Answer { status, mut headers, body, .. }) => {
                for name in NOT_PASSED_ON {
                    headers.remove(name);
                }
                let mut answer = Response::new(Full::new(body));
                (*answer.status_mut(), *answer.headers_mut()) = (status, headers);
                answer
            }
            Err(error) => failed(&error),
        }
    }

    /// The client for an `Authorization` header, such as `Bot abc` or `Bearer abc`.
    fn client(&self, authorization: &str) -> Http {
        if authorization.is_empty() {
            return self.0.http.clone();
        }
        let mut clients = self.0.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = clients.get(authorization) {
            return client.clone();
        }
        if clients.len() >= MOST_TOKENS {
            clients.clear();
        }
        let client = self.0.http.with_authorization(&Secret::from(authorization));
        clients.insert(authorization.into(), client.clone());
        client
    }
}

/// An answer that does not come from Discord.
fn failed(error: &HttpError) -> Response<Full<Bytes>> {
    let message = error.to_string();
    match error {
        // Libraries wait and try again when they get this.
        HttpError::WaitedTooLong(_) | HttpError::QueueFull | HttpError::TooManyInvalidRequests => {
            say(StatusCode::TOO_MANY_REQUESTS, &message, Some(5))
        }
        HttpError::InvalidToken => say(StatusCode::UNAUTHORIZED, &message, None),
        HttpError::InvalidRoute(_) => say(StatusCode::BAD_REQUEST, &message, None),
        HttpError::Timeout => say(StatusCode::GATEWAY_TIMEOUT, &message, None),
        _ => say(StatusCode::BAD_GATEWAY, &message, None),
    }
}

/// JSON like that of Discord.
fn say(status: StatusCode, message: &str, retry_after: Option<u32>) -> Response<Full<Bytes>> {
    let message = message.replace(['"', '\\'], "'");
    let (wait, headers) = match retry_after {
        Some(seconds) => {
            let scope = ("x-ratelimit-scope", "shared".to_owned());
            (format!(r#","retry_after":{seconds}.0,"global":false"#), vec![("retry-after", seconds.to_string()), scope])
        }
        None => Default::default(),
    };
    let mut answer = Response::new(Full::new(format!(r#"{{"message":"{message}","code":0{wait}}}"#).into()));
    *answer.status_mut() = status;
    let map: &mut HeaderMap = answer.headers_mut();
    for (name, value) in headers.into_iter().chain([("content-type", "application/json".to_owned())]) {
        if let Ok(value) = value.parse() {
            map.insert(name, value);
        }
    }
    answer
}

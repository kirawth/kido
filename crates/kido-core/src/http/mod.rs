//! The REST client.
//!
//! [`Http`] has a typed method for every operation a bot can use. Each one returns a [`Request`]
//! that is sent when awaited. [`Http::raw`] reaches routes that are newer than this version of Kido.
//! Rate limits, retries and errors work the same for both.
//!
//! [`UserHttp`] does the same with the token of a user.

mod api;
mod error;
mod objects;
mod paged;
mod ratelimit;
mod raw;
mod request;
mod route;
mod together;
mod upload;
mod user;

use std::fmt::Display;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::HeaderMap;
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, USER_AGENT};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioTimer};

use tracing::{Instrument, Span};

pub use hyper::{Method, StatusCode};

pub use error::{DiscordError, FieldError, HttpError};
pub use paged::Paged;
pub use raw::{Answer, Raw, RawRequest};
pub use request::{Request, Search};
pub use user::UserHttp;

use crate::cluster::AnyHub;
use crate::model::Secret;
use crate::model::body::AllowedMentions;
use crate::monitor;
use ratelimit::{Permit, RateLimiter};
use request::Parts;
pub(crate) use request::{Builder, encode};
use route::Route;
use together::Together;
use upload::{Outgoing, Payload};

const BASE_URL: &str = "https://discord.com/api/v10";
const AGENT: &str = concat!("DiscordBot (https://github.com/kirawth/kido, ", env!("CARGO_PKG_VERSION"), ")");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// No answer of Discord comes near this. It stops a broken proxy from filling the memory.
const MAX_ANSWER: usize = 64 * 1024 * 1024;

/// A REST client. Clones share connections and rate limits.
#[derive(Clone)]
pub struct Http(Arc<Inner>);

struct Inner {
    client: Client<HttpsConnector<HttpConnector>, Outgoing>,
    limiter: RateLimiter,
    token: Option<HeaderValue>,
    base_url: Box<str>,
    timeout: Duration,
    mentions: AllowedMentions,
    observer: Option<Observer>,
    retries: Retries,
    together: Together,
}

/// How to repeat what failed.
#[derive(Clone, Copy)]
struct Retries {
    /// How often, not counting the first time.
    most: u32,
    /// How long to wait the first time. It doubles each time.
    wait: Duration,
}

type Observer = Arc<dyn Fn(&RequestInfo<'_>) + Send + Sync>;

/// What a request observer sees. Holds no tokens and no content.
#[derive(Debug)]
#[non_exhaustive]
pub struct RequestInfo<'a> {
    /// The HTTP method.
    pub method: &'a Method,
    /// The route without its parameters, such as `/channels/{channel_id}/messages`.
    pub route: &'a str,
    /// Discord's answer. `None` if there was none.
    pub status: Option<StatusCode>,
    /// Time from sending to the end of the answer.
    pub duration: Duration,
}

/// Settings for an [`Http`] client.
#[must_use]
pub struct HttpBuilder {
    token: Option<HeaderValue>,
    base_url: Box<str>,
    timeout: Duration,
    mentions: AllowedMentions,
    observer: Option<Observer>,
    hub: Option<Arc<dyn AnyHub>>,
    retries: Retries,
    most_waiting: u32,
}

// The token stays out of this.
impl std::fmt::Debug for HttpBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpBuilder")
            .field("base_url", &self.base_url)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl HttpBuilder {
    /// Sends requests to another server, such as a proxy. Defaults to `https://discord.com/api/v10`.
    pub fn base_url(mut self, url: &str) -> Self {
        self.base_url = url.trim_end_matches('/').into();
        self
    }

    /// Longest time one attempt may take. 30 seconds by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Who is notified by messages that do not say. [`AllowedMentions::direct`] by default.
    pub fn allowed_mentions(mut self, mentions: AllowedMentions) -> Self {
        self.mentions = mentions;
        self
    }

    /// How often a request is sent again if Discord is down or limits it. 3 times by default, 0 for never.
    ///
    /// This is only done where it is safe: Discord must not have got a request that would do something twice.
    /// New messages are safe, because Kido gives each a [nonce](crate::model::body::CreateMessage::nonce).
    pub fn retries(mut self, retries: u32) -> Self {
        self.retries.most = retries;
        self
    }

    /// How long to wait before a request is sent again. Half a second by default. It doubles each time, and a part of
    /// it is random, so that not all requests come back at once. Rate limits have their own time.
    pub fn retry_wait(mut self, wait: Duration) -> Self {
        self.retries.wait = wait;
        self
    }

    /// How many requests may wait for the same rate limit. 2,000 by default. More fail at once with
    /// [`HttpError::QueueFull`].
    pub fn most_waiting(mut self, requests: u32) -> Self {
        self.most_waiting = requests;
        self
    }

    /// Calls a function after every attempt to send a request.
    pub fn observer(mut self, observer: impl Fn(&RequestInfo<'_>) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    /// Counts requests together with the other processes of a cluster.
    pub(crate) fn hub(mut self, hub: Arc<dyn AnyHub>) -> Self {
        self.hub = Some(hub);
        self
    }

    /// Creates the client.
    pub fn build(self) -> Http {
        let mut connector = HttpConnector::new();
        connector.enforce_http(false);
        connector.set_nodelay(true);
        connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls())
            .https_or_http()
            .enable_all_versions()
            .wrap_connector(connector);
        let client = Client::builder(TokioExecutor::new())
            .timer(TokioTimer::new())
            .pool_timer(TokioTimer::new())
            .http2_adaptive_window(true)
            .http2_keep_alive_interval(Duration::from_secs(30))
            .build(connector);
        Http(Arc::new(Inner {
            client,
            limiter: RateLimiter::new(self.hub, self.most_waiting),
            token: self.token,
            base_url: self.base_url,
            timeout: self.timeout,
            mentions: self.mentions,
            observer: self.observer,
            retries: self.retries,
            together: Together::default(),
        }))
    }
}

/// How connections are encrypted.
pub(crate) fn tls() -> rustls::ClientConfig {
    #[allow(
        deprecated,
        reason = "deprecated only for lacking post-quantum keys; the alternative builds four times as long"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect::<rustls::RootCertStore>())
        .with_no_client_auth()
}

impl std::fmt::Debug for Http {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Http").field("base_url", &self.0.base_url).finish_non_exhaustive()
    }
}

/// A header with credentials. `None` if there are none, or if they hold characters no token has.
fn authorization(scheme: &str, credentials: &str) -> Option<HeaderValue> {
    if credentials.is_empty() {
        return None;
    }
    let mut value = HeaderValue::from_str(&format!("{scheme} {credentials}")).ok()?;
    value.set_sensitive(true);
    Some(value)
}

impl Http {
    /// A client with default settings.
    pub fn new(token: &str) -> Self {
        Self::builder(token).build()
    }

    /// Starts from a bot token. An empty one is fine for routes with their own token, such as webhooks.
    pub fn builder(token: &str) -> HttpBuilder {
        let token = authorization("Bot", token.trim().trim_start_matches("Bot "));
        HttpBuilder {
            token,
            base_url: BASE_URL.into(),
            timeout: Duration::from_secs(30),
            mentions: AllowedMentions::direct(),
            observer: None,
            hub: None,
            retries: Retries { most: 3, wait: Duration::from_millis(500) },
            most_waiting: ratelimit::MOST_WAITING,
        }
    }

    /// Requests to any route, for what Discord added after this version of Kido.
    pub fn raw(&self) -> Raw<'_> {
        Raw(self)
    }

    /// A client for the account of a user, with an access token from [`oauth2`](crate::oauth2).
    ///
    /// It shares the connections of this one. Keep it for as long as you use the token, because it
    /// remembers the user's rate limits.
    pub fn user(&self, access_token: &Secret) -> UserHttp {
        UserHttp(self.authorized_with("Bearer", access_token.expose()))
    }

    /// A client that sends this as `Authorization`, such as `Bot <token>`. Nothing is sent if it is empty.
    ///
    /// It shares the connections of this one. Keep it for as long as you use the token, because it remembers its rate
    /// limits.
    pub fn with_authorization(&self, authorization: &Secret) -> Self {
        let (scheme, credentials) = authorization.expose().split_once(' ').unwrap_or_default();
        self.authorized_with(scheme, credentials)
    }

    /// The same settings and connections with other credentials and their own rate limits.
    pub(crate) fn authorized_with(&self, scheme: &str, credentials: &str) -> Self {
        let inner = &self.0;
        Self(Arc::new(Inner {
            client: inner.client.clone(),
            limiter: inner.limiter.for_another_token(),
            token: authorization(scheme, credentials),
            base_url: inner.base_url.clone(),
            timeout: inner.timeout,
            mentions: inner.mentions.clone(),
            observer: inner.observer.clone(),
            retries: inner.retries,
            together: Together::default(),
        }))
    }

    pub(crate) fn request(&self, method: Method, template: &'static str, params: &[&dyn Display]) -> Builder {
        let parts = Route::new(template.into(), params).map(|route| Parts::new(method, route));
        Builder { http: self.clone(), parts }
    }

    /// Sends a request, or shares the answer if the same question is already on its way.
    async fn send(&self, parts: &Parts) -> Result<(StatusCode, Bytes), HttpError> {
        let span = tracing::debug_span!(
            "request",
            method = %parts.method,
            route = %parts.route.template,
            status = tracing::field::Empty,
        );
        if parts.method == Method::GET {
            let question = format!("{}{}", parts.route.path, parts.content.query);
            return self.0.together.ask(question, self.send_this(parts, &span)).instrument(span.clone()).await;
        }
        let result = self.send_this(parts, &span).instrument(span.clone()).await;
        self.0.together.changed();
        result
    }

    /// Sends a request, repeating it where that is safe.
    async fn send_this(&self, parts: &Parts, span: &Span) -> Result<(StatusCode, Bytes), HttpError> {
        let repeatable = parts.content.once || parts.method != Method::POST && parts.method != Method::PATCH;
        let Retries { most, wait } = self.0.retries;
        let mut retry = 0;
        loop {
            let asked = Instant::now();
            let permit = self.permit(parts).await?;
            monitor::limited(asked.elapsed());
            let sent = Instant::now();
            let result = self.attempt(parts).await;
            monitor::requested(&parts.method, &parts.route.template, sent.elapsed());
            if let Ok((status, ..)) = &result {
                span.record("status", status.as_u16());
            }
            self.observe(parts, &result, sent);
            let error = match result {
                Ok((status, headers, body)) => {
                    let limited = permit.finish(status, &headers, &body).err();
                    self.0.limiter.share(&parts.route, status, &headers, limited.as_ref()).await;
                    if status.is_success() {
                        return Ok((status, body));
                    }
                    if let Some(limited) = limited {
                        if limited.too_long || retry == most {
                            return Err(HttpError::RateLimited(limited.retry_after));
                        }
                        // The limiter holds the next attempt back for as long as needed.
                        retry += 1;
                        continue;
                    }
                    let error =
                        DiscordError::parse(format!("{} {}", parts.method, parts.route.template), status, &body);
                    if !status.is_server_error() || !repeatable {
                        return Err(Box::new(error).into());
                    }
                    Box::new(error).into()
                }
                // It would be just as invalid the next time.
                Err(Failure { error: error @ HttpError::InvalidRoute(_), .. }) => return Err(error),
                Err(Failure { error, sent }) if repeatable || !sent => error,
                Err(Failure { error, .. }) => return Err(error),
            };
            if retry == most {
                return Err(error);
            }
            let wait = wait.saturating_mul(1 << retry.min(16)).mul_f64(0.5 + fastrand::f64() / 2.0);
            tracing::debug!(route = %parts.route.template, %error, ?wait, "request failed, trying again");
            tokio::time::sleep(wait).await;
            retry += 1;
        }
    }

    /// Waits for room in the rate limits.
    async fn permit<'a>(&'a self, parts: &'a Parts) -> Result<Permit<'a>, HttpError> {
        let permit = self.0.limiter.acquire(&parts.method, &parts.route, parts.low_priority);
        match parts.longest_wait {
            Some(longest) => {
                tokio::time::timeout(longest, permit).await.map_err(|_| HttpError::WaitedTooLong(longest))?
            }
            None => permit.await,
        }
    }

    fn observe(&self, parts: &Parts, result: &Result<(StatusCode, HeaderMap, Bytes), Failure>, sent: Instant) {
        if let Some(observer) = &self.0.observer {
            observer(&RequestInfo {
                method: &parts.method,
                route: &parts.route.template,
                status: result.as_ref().ok().map(|answer| answer.0),
                duration: sent.elapsed(),
            });
        }
    }

    /// Sends a request and returns what Discord says to it, also if that is an error. Only repeats it after a rate
    /// limit, because Discord has done nothing then.
    async fn answer(&self, parts: &Parts) -> Result<Answer, HttpError> {
        let mut retry = 0;
        loop {
            let permit = self.permit(parts).await?;
            let sent = Instant::now();
            let result = self.attempt(parts).await;
            self.observe(parts, &result, sent);
            let (status, headers, body) = result.map_err(|failure| failure.error)?;
            let limited = permit.finish(status, &headers, &body).err();
            self.0.limiter.share(&parts.route, status, &headers, limited.as_ref()).await;
            if limited.is_some_and(|limited| !limited.too_long) && retry < self.0.retries.most {
                retry += 1;
                continue;
            }
            return Ok(Answer { status, headers, body });
        }
    }

    /// Sends a request to another service over the same connections, without the token of the bot.
    pub(crate) async fn send_elsewhere(&self, request: hyper::Request<Bytes>) -> Result<StatusCode, HttpError> {
        let request = request.map(|body| Payload::from(body).to_body());
        let answer = tokio::time::timeout(self.0.timeout, self.0.client.request(request)).await;
        let answer = answer.map_err(|_| HttpError::Timeout)?;
        Ok(answer.map_err(|error| HttpError::Connection(error.into()))?.status())
    }

    async fn attempt(&self, parts: &Parts) -> Result<(StatusCode, HeaderMap, Bytes), Failure> {
        let before_sending =
            |error: hyper::http::Error| Failure { error: HttpError::InvalidRoute(error.to_string()), sent: true };
        let mut request = hyper::Request::builder()
            .method(parts.method.clone())
            .uri(format!("{}{}{}", self.0.base_url, parts.route.path, parts.content.query))
            .header(USER_AGENT, AGENT);
        if let Some(token) = self.0.token.as_ref().filter(|_| !parts.route.own_token) {
            request = request.header(AUTHORIZATION, token);
        }
        if let Some(content_type) = &parts.content.content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        if let Some(reason) = &parts.content.reason {
            request = request.header("x-audit-log-reason", reason);
        }
        let request = request.body(parts.content.body.to_body()).map_err(before_sending)?;

        let exchange = async {
            let answer =
                self.0.client.request(request).await.map_err(|error| Failure {
                    sent: !error.is_connect(),
                    error: HttpError::Connection(error.into()),
                })?;
            let (head, body) = answer.into_parts();
            let body = Limited::new(body, MAX_ANSWER)
                .collect()
                .await
                .map_err(|error| Failure { error: HttpError::Connection(error), sent: true })?;
            Ok((head.status, head.headers, body.to_bytes()))
        };
        tokio::time::timeout(self.0.timeout + parts.content.body.extra_time(), exchange)
            .await
            .unwrap_or(Err(Failure { error: HttpError::Timeout, sent: true }))
    }
}

/// An attempt without an answer.
struct Failure {
    error: HttpError,
    /// Whether Discord may have received the request.
    sent: bool,
}

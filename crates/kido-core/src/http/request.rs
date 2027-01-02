use std::fmt::{self, Display};
use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use hyper::header::HeaderValue;
use hyper::{Method, StatusCode};
use percent_encoding::utf8_percent_encode;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::route::{ESCAPED, Route};
use super::upload::Payload;
use super::{Http, HttpError};
use crate::model::body::{AllowedMentions, MessageBody, Source};
use crate::model::{File, parse};

type Decode<T> = fn(StatusCode, &Bytes) -> Result<T, serde_json::Error>;

/// A request that is sent when awaited.
///
/// ```no_run
/// # async fn example(http: kido_core::http::Http) -> Result<(), kido_core::http::HttpError> {
/// # let (channel, message) = (1.into(), 2.into());
/// http.delete_message(channel, message).reason("spam").await?;
/// # Ok(())
/// # }
/// ```
#[must_use = "a request is only sent when awaited"]
pub struct Request<T, Q = ()> {
    http: Http,
    parts: Result<Parts, HttpError>,
    decode: Decode<T>,
    query: PhantomData<fn(Q)>,
}

impl<T, Q> fmt::Debug for Request<T, Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request").finish_non_exhaustive()
    }
}

pub(super) struct Parts {
    pub method: Method,
    pub route: Route,
    pub content: Content,
    pub low_priority: bool,
    pub longest_wait: Option<Duration>,
}

impl Parts {
    pub fn new(method: Method, route: Route) -> Self {
        Self { method, route, content: Content::default(), low_priority: false, longest_wait: None }
    }
}

/// Everything a request carries besides its route.
#[derive(Default)]
pub(super) struct Content {
    /// Empty, or starts with `?`.
    pub query: String,
    pub reason: Option<HeaderValue>,
    pub content_type: Option<HeaderValue>,
    pub body: Payload,
    /// Whether Discord does it only once, even if it gets the request twice.
    pub once: bool,
}

impl<T, Q> Request<T, Q> {
    /// Fails without being sent.
    pub(super) fn failed(self, reason: &str) -> Self {
        Self { parts: Err(HttpError::InvalidRoute(reason.to_owned())), ..self }
    }

    /// Shown in the guild's audit log, up to 512 characters.
    pub fn reason(mut self, reason: &str) -> Self {
        if let Ok(parts) = &mut self.parts {
            parts.content.reason(reason);
        }
        self
    }
}

impl<T, Q> Request<T, Q> {
    /// Lets other requests go first when there is not enough room in a rate limit. For work that nobody waits for,
    /// such as a job that writes to every server.
    pub fn low_priority(mut self) -> Self {
        if let Ok(parts) = &mut self.parts {
            parts.low_priority = true;
        }
        self
    }

    /// Fails with [`HttpError::WaitedTooLong`] instead of waiting longer than this for a rate limit. The request is
    /// then not sent.
    ///
    /// To stop a request for another reason, drop its future, for example with `tokio::select!`. One that still
    /// waits is never sent.
    pub fn longest_wait(mut self, time: Duration) -> Self {
        if let Ok(parts) = &mut self.parts {
            parts.longest_wait = Some(time);
        }
        self
    }
}

impl<T, Q: Serialize> Request<T, Q> {
    /// Sets the optional parameters.
    pub fn query(mut self, query: Q) -> Self {
        self.parts = self.parts.and_then(|mut parts| {
            parts.content.query(&query)?;
            Ok(parts)
        });
        self
    }
}

impl<T: Send + 'static, Q> IntoFuture for Request<T, Q> {
    type Output = Result<T, HttpError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self { http, parts, decode, .. } = self;
        Box::pin(async move {
            let parts = parts?;
            let (status, body) = http.send(&parts).await?;
            decode(status, &body).map_err(|source| HttpError::Deserialize {
                route: format!("{} {}", parts.method, parts.route.template),
                source,
            })
        })
    }
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, serde_json::Error> {
    parse(std::str::from_utf8(body).map_err(serde::de::Error::custom)?)
}

/// A request whose answer type is not chosen yet.
pub(crate) struct Builder {
    pub(super) http: Http,
    pub(super) parts: Result<Parts, HttpError>,
}

impl Builder {
    fn change(mut self, change: impl FnOnce(&mut Content) -> Result<(), HttpError>) -> Self {
        self.parts = self.parts.and_then(|mut parts| {
            change(&mut parts.content)?;
            Ok(parts)
        });
        self
    }

    pub fn query(self, query: impl Serialize) -> Self {
        self.change(|content| content.query(&query))
    }

    pub fn body(self, body: &(impl Serialize + ?Sized)) -> Self {
        self.change(|content| content.json(body))
    }

    pub fn message(self, mut body: impl MessageBody) -> Self {
        let http = self.http.clone();
        self.change(|content| {
            content.once = body.only_once();
            content.message(body, &http.0.mentions)
        })
    }

    /// An `application/x-www-form-urlencoded` body.
    pub fn urlencoded(self, body: &impl Serialize) -> Self {
        self.change(|content| {
            content.body = encode(body)?.into();
            content.content_type = Some(HeaderValue::from_static("application/x-www-form-urlencoded"));
            Ok(())
        })
    }

    pub(super) fn form(self, form: Form) -> Self {
        self.change(|content| {
            content.form(form);
            Ok(())
        })
    }

    fn decode<T, Q>(self, decode: Decode<T>) -> Request<T, Q> {
        Request { http: self.http, parts: self.parts, decode, query: PhantomData }
    }

    pub fn json<T: DeserializeOwned, Q>(self) -> Request<T, Q> {
        self.decode(|_, body| read(body))
    }

    /// Reads an empty answer as `null`, so it fits `()`, `Option` and `Value`.
    pub fn json_or_empty<T: DeserializeOwned + 'static, Q>(self) -> Request<T, Q> {
        self.decode(|_, body| if body.is_empty() || is_unit::<T>() { serde_json::from_str("null") } else { read(body) })
    }

    /// For routes that answer 204 when there is nothing to return.
    pub fn optional<T: DeserializeOwned, Q>(self) -> Request<Option<T>, Q> {
        self.decode(|_, body| if body.is_empty() { Ok(None) } else { read(body).map(Some) })
    }

    pub fn empty<Q>(self) -> Request<(), Q> {
        self.decode(|_, _| Ok(()))
    }

    pub fn bytes<Q>(self) -> Request<Bytes, Q> {
        self.decode(|_, body| Ok(body.clone()))
    }

    pub fn search<T: DeserializeOwned, Q>(self) -> Request<Search<T>, Q> {
        self.decode(|status, body| {
            if status != StatusCode::ACCEPTED {
                return read(body).map(Search::Found);
            }
            #[derive(serde::Deserialize)]
            struct Pending {
                #[serde(default)]
                retry_after: f64,
            }
            let pending: Pending = read(body)?;
            Ok(Search::Indexing { retry_after: Duration::try_from_secs_f64(pending.retry_after).unwrap_or_default() })
        })
    }
}

/// Answer to a search.
#[derive(Clone, Debug, PartialEq)]
pub enum Search<T> {
    /// The results.
    Found(T),
    /// Discord is still building the search index. Try again later.
    Indexing {
        /// How long Discord suggests waiting. Zero means "a short while".
        retry_after: Duration,
    },
}

impl Content {
    pub fn reason(&mut self, reason: &str) {
        // Escaped text is ASCII, which is always a valid header.
        self.reason = HeaderValue::from_str(&utf8_percent_encode(reason, ESCAPED).to_string()).ok();
    }

    pub fn json(&mut self, body: &(impl Serialize + ?Sized)) -> Result<(), HttpError> {
        self.body = serde_json::to_vec(body).map_err(HttpError::Serialize)?.into();
        self.content_type = Some(HeaderValue::from_static("application/json"));
        Ok(())
    }

    /// A body that is checked first and may carry files.
    pub fn message(&mut self, mut body: impl MessageBody, mentions: &AllowedMentions) -> Result<(), HttpError> {
        body.default_mentions(mentions);
        body.prepare()?;
        let files = body.take_files();
        if files.is_empty() {
            return self.json(&body);
        }
        let mut form = Form::new();
        form.json("payload_json", serde_json::to_vec(&body).map_err(HttpError::Serialize)?);
        for (index, file) in files.iter().enumerate() {
            form.file(&format!("files[{index}]"), file);
        }
        self.form(form);
        Ok(())
    }

    fn form(&mut self, form: Form) {
        self.content_type = HeaderValue::from_str(&format!("multipart/form-data; boundary={}", form.boundary)).ok();
        self.body = form.finish();
    }

    pub fn query(&mut self, query: &impl Serialize) -> Result<(), HttpError> {
        let pairs = encode(query)?;
        if !pairs.is_empty() {
            self.query.push(if self.query.is_empty() { '?' } else { '&' });
            self.query.push_str(&pairs);
        }
        Ok(())
    }
}

/// Writes an object as `key=value` pairs. Lists repeat their key, and null is left out.
pub(crate) fn encode(object: &impl Serialize) -> Result<String, HttpError> {
    let mut text = String::new();
    let Value::Object(entries) = crate::model::to_value(object).map_err(HttpError::Serialize)? else { return Ok(text) };
    for (key, value) in entries {
        let values = if let Value::Array(values) = value { values } else { vec![value] };
        for value in values.iter().filter(|value| !value.is_null()) {
            let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            if !text.is_empty() {
                text.push('&');
            }
            text.extend(utf8_percent_encode(&key, ESCAPED));
            text.push('=');
            text.extend(utf8_percent_encode(&value, ESCAPED));
        }
    }
    Ok(text)
}

/// A `multipart/form-data` body.
pub(super) struct Form {
    boundary: String,
    /// What is done, and then what is not in there yet.
    parts: Payload,
    text: Vec<u8>,
}

impl Form {
    pub fn new() -> Self {
        // 128 random bits cannot turn up inside a file by accident.
        let boundary = format!("kido-{:032x}", fastrand::u128(..));
        Self { boundary, parts: Payload::default(), text: Vec::new() }
    }

    fn part(&mut self, name: &str, extra: impl Display, content: Source) {
        let head = format!("--{}\r\nContent-Disposition: form-data; name=\"{name}\"{extra}\r\n\r\n", self.boundary);
        self.text.extend_from_slice(head.as_bytes());
        match content {
            // Not worth a piece of its own.
            Source::Bytes(bytes) if bytes.len() < 4096 => self.text.extend_from_slice(&bytes),
            content => {
                self.parts.push(Source::Bytes(std::mem::take(&mut self.text).into()));
                self.parts.push(content);
            }
        }
        self.text.extend_from_slice(b"\r\n");
    }

    pub fn text(&mut self, name: &str, text: &str) {
        self.part(name, "", Source::Bytes(text.to_owned().into()));
    }

    fn json(&mut self, name: &str, json: Vec<u8>) {
        self.part(name, "\r\nContent-Type: application/json", Source::Bytes(json.into()));
    }

    pub fn file(&mut self, name: &str, file: &File) {
        // Quotes and line breaks would end the header early.
        let filename = file.name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
        self.part(
            name,
            format_args!("; filename=\"{filename}\"\r\nContent-Type: application/octet-stream"),
            file.source.clone(),
        );
    }

    fn finish(mut self) -> Payload {
        self.text.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        self.parts.push(Source::Bytes(self.text.into()));
        self.parts
    }
}

fn is_unit<T: 'static>() -> bool {
    std::any::TypeId::of::<T>() == std::any::TypeId::of::<()>()
}

use std::borrow::Cow;
use std::fmt::{self, Display};

use hyper::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::request::{Builder, Content, Parts};
use super::route::Route;
use super::{Http, HttpError, Request};
use crate::model::body::MessageBody;

/// Requests to any route. Made by [`Http::raw`].
///
/// ```no_run
/// # async fn example(http: kido_core::http::Http, channel: kido_core::model::ChannelId) -> Result<(), kido_core::http::HttpError> {
/// let pins: serde_json::Value = http.raw().get("/channels/{id}/pins").param("id", channel).send().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Raw<'a>(pub(super) &'a Http);

macro_rules! methods {
    ($($name:ident = $method:ident,)*) => {$(
        #[doc = concat!("A `", stringify!($method), "` request.")]
        ///
        /// The route is fixed text with `{name}` placeholders, which [`RawRequest::param`] fills in.
        /// User input belongs in a parameter, where it is escaped.
        pub fn $name(self, route: &'static str) -> RawRequest {
            self.request(Method::$method, route)
        }
    )*};
}

impl Raw<'_> {
    methods! {
        get = GET,
        post = POST,
        put = PUT,
        patch = PATCH,
        delete = DELETE,
    }

    /// A request with a route that is only known at run time.
    ///
    /// Never build the route from user input. Pass that through [`RawRequest::param`].
    pub fn request(self, method: Method, route: impl Into<Cow<'static, str>>) -> RawRequest {
        RawRequest {
            http: self.0.clone(),
            method,
            route: route.into(),
            params: Vec::new(),
            content: Ok(Content::default()),
        }
    }
}

/// A request to any route.
#[must_use = "a request is only sent by `send`"]
pub struct RawRequest {
    http: Http,
    method: Method,
    route: Cow<'static, str>,
    params: Vec<(Cow<'static, str>, String)>,
    content: Result<Content, HttpError>,
}

impl fmt::Debug for RawRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawRequest").field("method", &self.method).field("route", &self.route).finish_non_exhaustive()
    }
}

impl RawRequest {
    /// Fills in `{name}` in the route. The value is escaped.
    pub fn param(mut self, name: impl Into<Cow<'static, str>>, value: impl Display) -> Self {
        self.params.push((name.into(), value.to_string()));
        self
    }

    fn change(mut self, change: impl FnOnce(&mut Content) -> Result<(), HttpError>) -> Self {
        self.content = self.content.and_then(|mut content| {
            change(&mut content)?;
            Ok(content)
        });
        self
    }

    /// Adds query parameters from an object, such as `json!({"limit": 5})` or a `Serialize` struct.
    pub fn query(self, query: impl Serialize) -> Self {
        self.change(|content| content.query(&query))
    }

    /// Sets a JSON body.
    pub fn json(self, body: &(impl Serialize + ?Sized)) -> Self {
        self.change(|content| content.json(body))
    }

    /// Sets a message as the body, with its files.
    pub fn message(self, body: impl MessageBody) -> Self {
        let http = self.http.clone();
        self.change(|content| content.message(body, &http.0.mentions))
    }

    /// Shown in the guild's audit log, up to 512 characters.
    pub fn reason(self, reason: &str) -> Self {
        self.change(|content| {
            content.reason(reason);
            Ok(())
        })
    }

    /// Sends the request. `T` can be a model, `serde_json::Value`, or `()` to ignore the answer.
    pub async fn send<T: DeserializeOwned + Send + 'static>(self) -> Result<T, HttpError> {
        let names = self.route.split('/').filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'));
        let mut values: Vec<&dyn Display> = Vec::with_capacity(self.params.len());
        for name in names {
            let value = self.params.iter().find(|(known, _)| known == name);
            values.push(
                &value
                    .ok_or_else(|| HttpError::InvalidRoute(format!("`{}` needs a value for `{{{name}}}`", self.route)))?
                    .1,
            );
        }
        if let Some((name, _)) = self.params.iter().find(|(name, _)| !self.route.contains(&format!("{{{name}}}"))) {
            return Err(HttpError::InvalidRoute(format!("`{}` has no `{{{name}}}`", self.route)));
        }
        let parts =
            Parts { route: Route::new(self.route.clone(), &values)?, method: self.method, content: self.content? };
        let request: Request<T> = Builder { http: self.http, parts: Ok(parts) }.json_or_empty();
        request.await
    }
}

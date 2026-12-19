use std::borrow::Cow;
use std::fmt::{Display, Write};
use std::hash::{DefaultHasher, Hash, Hasher};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use super::HttpError;

/// Everything outside the characters RFC 3986 calls unreserved.
pub(super) const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// A route with its parameters filled in.
#[derive(Clone, Debug)]
pub(super) struct Route {
    /// The path with `{name}` placeholders. It identifies the route in rate limits, logs and errors.
    pub template: Cow<'static, str>,
    /// The path that is requested.
    pub path: String,
    /// The channel, guild or webhook. Discord counts rate limits separately for each.
    pub major: u64,
    /// Whether a token in the path authorizes the request instead of the bot token.
    pub own_token: bool,
}

impl Route {
    /// Fills in the parameters in order. They are escaped, so they can never add a path segment.
    pub fn new(template: Cow<'static, str>, params: &[&dyn Display]) -> Result<Self, HttpError> {
        if !template.starts_with('/') || template.contains(['?', '#', '%', ' ']) {
            return Err(HttpError::InvalidRoute(format!(
                "`{template}` is not a path such as `/channels/{{channel_id}}`"
            )));
        }
        let mut params = params.iter();
        let mut path = String::with_capacity(template.len() + 48);
        let mut major = DefaultHasher::new();
        let mut scope = "";
        let mut own_token = false;
        for (index, segment) in template.split('/').skip(1).enumerate() {
            let start = path.len() + 1;
            if segment.starts_with('{') && segment.ends_with('}') {
                let value = params
                    .next()
                    .ok_or_else(|| HttpError::InvalidRoute(format!("`{template}` needs a value for `{segment}`")))?;
                let _ = write!(path, "/{}", utf8_percent_encode(&value.to_string(), ESCAPED));
            } else {
                let _ = write!(path, "/{segment}");
            }
            let value = path.get(start..).unwrap_or_default();
            if matches!(value, "" | "." | "..") {
                return Err(HttpError::InvalidRoute(format!("`{segment}` in `{template}` is empty or a dot")));
            }
            match index {
                0 => scope = segment,
                1 if matches!(scope, "channels" | "guilds" | "webhooks") => value.hash(&mut major),
                2 if scope == "webhooks" || scope == "interactions" => {
                    own_token = true;
                    value.hash(&mut major);
                }
                _ => {}
            }
        }
        if params.next().is_some() {
            return Err(HttpError::InvalidRoute(format!("`{template}` has fewer placeholders than values")));
        }
        Ok(Self { path, major: major.finish(), own_token, template })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(template: &'static str, params: &[&dyn Display]) -> Result<Route, HttpError> {
        Route::new(template.into(), params)
    }

    #[test]
    fn parameters_cannot_change_the_route() {
        for hostile in ["../../users/@me", "1/messages", "1?limit=1", "1#x", "%2e%2e", "a b", "\r\nHost: x"] {
            let path = route("/channels/{id}/pins", &[&hostile]).unwrap().path;
            assert_eq!(path.matches('/').count(), 3, "{path}");
            assert!(!path.contains(['?', '#', ' ', '\r', '\n']), "{path}");
        }
        for hostile in ["", ".", ".."] {
            assert!(route("/channels/{id}/pins", &[&hostile]).is_err());
        }
    }

    #[test]
    fn the_number_of_values_must_match() {
        assert!(route("/channels/{id}", &[]).is_err());
        assert!(route("/channels/{id}", &[&1, &2]).is_err());
        assert!(route("/channels/{id}?x=1", &[&1]).is_err());
        assert!(route("channels", &[]).is_err());
    }

    #[test]
    fn major_parameters_separate_rate_limits() {
        let major = |template, params: &[&dyn Display]| route(template, params).unwrap().major;
        assert_ne!(major("/channels/{a}/pins", &[&1]), major("/channels/{a}/pins", &[&2]));
        assert_eq!(major("/channels/{a}/messages/{b}", &[&1, &5]), major("/channels/{a}/messages/{b}", &[&1, &6]));
        assert_ne!(major("/webhooks/{a}/{b}", &[&1, &"x"]), major("/webhooks/{a}/{b}", &[&1, &"y"]));
        assert_eq!(major("/users/{a}", &[&1]), major("/users/{a}", &[&2]));
    }

    #[test]
    fn tokens_in_the_path_replace_the_bot_token() {
        assert!(route("/webhooks/{a}/{b}/messages/{c}", &[&1, &"t", &2]).unwrap().own_token);
        assert!(route("/interactions/{a}/{b}/callback", &[&1, &"t"]).unwrap().own_token);
        assert!(!route("/webhooks/{a}", &[&1]).unwrap().own_token);
        assert!(!route("/channels/{a}/messages", &[&1]).unwrap().own_token);
    }
}

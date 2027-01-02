use std::fmt;
use std::time::Duration;

use serde_json::Value;

use crate::model::ValidationError;

/// Why a REST request failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError {
    /// Discord answered with an error.
    #[error(transparent)]
    Discord(#[from] Box<DiscordError>),
    /// The body breaks a limit. Nothing was sent.
    #[error("the request was not sent: {0}")]
    Invalid(#[from] ValidationError),
    /// A path parameter or the route itself is not usable. Nothing was sent.
    #[error("the request was not sent: {0}")]
    InvalidRoute(String),
    /// The body could not be written as JSON. Nothing was sent.
    #[error("the request body could not be serialized: {0}")]
    Serialize(#[source] serde_json::Error),
    /// Discord's answer was not what the method expects.
    #[error("the answer to {route} could not be read: {source}")]
    Deserialize {
        /// The route, without its parameters.
        route: String,
        /// What was wrong.
        source: serde_json::Error,
    },
    /// Discord asked to wait longer than Kido is willing to hold a request.
    #[error("rate limited for another {} seconds", .0.as_secs())]
    RateLimited(Duration),
    /// The request would have waited for a rate limit for longer than it was allowed to. Nothing was sent.
    #[error("the request was not sent, because it waited for a rate limit for {} ms", .0.as_millis())]
    WaitedTooLong(Duration),
    /// Too many requests are waiting for the same rate limit.
    #[error("too many requests are waiting for this rate limit")]
    QueueFull,
    /// Discord refused the token several times, so nothing more is sent with it.
    #[error("Discord rejects the token. Check it, reset a bot token in the Developer Portal, or refresh a user's")]
    InvalidToken,
    /// So many requests were refused that Discord is close to blocking this IP address.
    #[error("paused after too many refused requests, because Discord blocks IP addresses that keep sending them")]
    TooManyInvalidRequests,
    /// Discord did not answer in time.
    #[error("Discord did not answer in time")]
    Timeout,
    /// The connection failed.
    #[error("the connection to Discord failed: {0}")]
    Connection(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl HttpError {
    /// Discord's error, if Discord answered with one.
    pub fn discord(&self) -> Option<&DiscordError> {
        match self {
            Self::Discord(error) => Some(error),
            _ => None,
        }
    }
}

/// An error answer from Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiscordError {
    /// HTTP status.
    pub status: u16,
    /// Discord's own error code, 0 if it sent none.
    pub code: u32,
    /// Discord's message.
    pub message: String,
    /// What is wrong with each field of the body.
    pub fields: Vec<FieldError>,
    /// The request, such as `POST /channels/{channel_id}/messages`.
    pub route: String,
}

/// What is wrong with one field of a request body.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldError {
    /// Where the field is, such as `embeds.0.title`.
    pub path: String,
    /// Discord's name for the problem, such as `BASE_TYPE_REQUIRED`.
    pub code: String,
    /// Discord's message.
    pub message: String,
}

impl std::error::Error for DiscordError {}

impl fmt::Display for DiscordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed with {}: {}", self.route, self.status, self.message)?;
        if self.code != 0 {
            write!(f, " (code {})", self.code)?;
        }
        for field in &self.fields {
            write!(f, "; {}: {}", field.path, field.message)?;
        }
        Ok(())
    }
}

impl DiscordError {
    pub(super) fn parse(route: String, status: hyper::StatusCode, body: &[u8]) -> Self {
        let body: Value = serde_json::from_slice(body).unwrap_or_default();
        let mut fields = Vec::new();
        if let Some(errors) = body.get("errors") {
            collect(errors, &mut String::new(), &mut fields);
        }
        Self {
            status: status.as_u16(),
            code: body.get("code").and_then(Value::as_u64).and_then(|code| code.try_into().ok()).unwrap_or(0),
            message: match (body.get("message").and_then(Value::as_str), oauth2_error(&body)) {
                (Some(message), _) => message.to_owned(),
                (None, Some(message)) => message,
                (None, None) => status.canonical_reason().unwrap_or("no message").to_owned(),
            },
            fields,
            route,
        }
    }
}

/// OAuth2 has an error format of its own.
fn oauth2_error(body: &Value) -> Option<String> {
    let error = body.get("error")?.as_str()?;
    let description = body.get("error_description").and_then(Value::as_str);
    Some(description.map_or_else(|| error.to_owned(), |description| format!("{error}: {description}")))
}

/// Discord nests field errors like the body and puts the messages in `_errors`.
fn collect(errors: &Value, path: &mut String, fields: &mut Vec<FieldError>) {
    let text = |entry: &Value, key| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    for (key, value) in errors.as_object().into_iter().flatten() {
        if key == "_errors" {
            fields.extend(value.as_array().into_iter().flatten().map(|entry| FieldError {
                path: path.clone(),
                code: text(entry, "code"),
                message: text(entry, "message"),
            }));
            continue;
        }
        let length = path.len();
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(key);
        collect(value, path, fields);
        path.truncate(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_field_error() {
        let body = br#"{"code":50035,"message":"Invalid Form Body","errors":{
            "content":{"_errors":[{"code":"BASE_TYPE_REQUIRED","message":"This field is required"}]},
            "embeds":{"0":{"title":{"_errors":[{"code":"BASE_TYPE_MAX_LENGTH","message":"Too long"}]}}}}}"#;
        let error = DiscordError::parse("POST /x".into(), hyper::StatusCode::BAD_REQUEST, body);
        assert_eq!(
            error.to_string(),
            "POST /x failed with 400: Invalid Form Body (code 50035); content: This field is required; embeds.0.title: Too long"
        );
        assert_eq!(error.fields[1].code, "BASE_TYPE_MAX_LENGTH");
    }

    #[test]
    fn reads_the_errors_of_oauth2() {
        let body = br#"{"error":"invalid_grant","error_description":"Invalid \"code\" in request."}"#;
        let error = DiscordError::parse("POST /oauth2/token".into(), hyper::StatusCode::BAD_REQUEST, body);
        assert_eq!(error.message, r#"invalid_grant: Invalid "code" in request."#);
    }

    #[test]
    fn survives_answers_that_are_not_json() {
        let error = DiscordError::parse("GET /x".into(), hyper::StatusCode::BAD_GATEWAY, b"<html>");
        assert_eq!(error.to_string(), "GET /x failed with 502: Bad Gateway");
    }
}

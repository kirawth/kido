//! Errors as messages in a channel or in Sentry.

use std::collections::HashMap;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::Method;
use hyper::header::CONTENT_TYPE;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{ErrorCode, with_causes};
use crate::Result;
use crate::client::{Client, ClientBuilder};
use crate::handler::State;
use crate::model::body::{AllowedMentions, CreateMessage};
use crate::model::{ChannelId, GuildId, Timestamp};
use crate::plugin::Plugin;

/// More than this at once are dropped, and only in the log.
const QUEUE: usize = 100;
/// How many different errors are remembered.
const MOST_KNOWN: usize = 1000;
/// Characters of an error in a message.
const LONGEST: usize = 1500;

/// Reports errors of handlers, in addition to the log and to [`on_error`](ClientBuilder::on_error).
///
/// The same error of the same handler is reported once in 10 minutes, and the next report says how often it came. A
/// report has the code of the error, the name of the handler, the server, the shard and the text of the error. It has
/// no user and no message. The text is what your code wrote, so do not put private data into errors.
///
/// ```
/// use kido_core::client::Client;
/// use kido_core::model::ChannelId;
/// use kido_core::monitor::ErrorReports;
///
/// let bot = Client::builder("token").plugin(ErrorReports::to_channel(ChannelId::new(123)));
/// ```
#[derive(Clone)]
#[must_use]
pub struct ErrorReports {
    target: Target,
    every: Duration,
    environment: Option<String>,
    release: Option<String>,
}

#[derive(Clone)]
enum Target {
    Channel(ChannelId),
    Sentry(Option<Sentry>),
}

/// Where Sentry takes errors.
#[derive(Clone, Debug, PartialEq)]
struct Sentry {
    url: String,
    key: String,
}

// The key stays out of this.
impl std::fmt::Debug for ErrorReports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ErrorReports").field("every", &self.every).finish_non_exhaustive()
    }
}

impl ErrorReports {
    fn to(target: Target) -> Self {
        Self { target, every: Duration::from_secs(600), environment: None, release: None }
    }

    /// Writes errors to a channel. Pick one that only your team sees.
    pub fn to_channel(channel: impl Into<ChannelId>) -> Self {
        Self::to(Target::Channel(channel.into()))
    }

    /// Sends errors to Sentry or something that speaks its language, such as GlitchTip. The DSN is in the settings of
    /// the project there, and looks like `https://key@host/5`.
    pub fn to_sentry(dsn: &str) -> Self {
        Self::to(Target::Sentry(Sentry::parse(dsn.trim())))
    }

    /// How long the same error is not reported again. 10 minutes by default.
    pub fn every(mut self, time: Duration) -> Self {
        self.every = time;
        self
    }

    /// What Sentry shows as the environment, such as `production`.
    pub fn environment(mut self, name: impl Into<String>) -> Self {
        self.environment = Some(name.into());
        self
    }

    /// What Sentry shows as the release, such as `concat!("my-bot@", env!("CARGO_PKG_VERSION"))`.
    pub fn release(mut self, version: impl Into<String>) -> Self {
        self.release = Some(version.into());
        self
    }
}

/// One error on its way.
struct Report {
    code: ErrorCode,
    name: String,
    text: String,
    guild: Option<GuildId>,
    shard: Option<u32>,
    at: Timestamp,
}

impl<S: State> Plugin<S> for ErrorReports {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        if matches!(self.target, Target::Sentry(None)) {
            return bot.problem("the DSN for Sentry is not valid. It looks like `https://key@host/5`");
        }
        let (sender, mut reports) = mpsc::channel(QUEUE);
        bot.observe_errors(move |context, error| {
            let guild = context.context.as_ref().and_then(|ctx| ctx.guild_id());
            let report = Report {
                code: context.code,
                name: context.name.clone(),
                text: with_causes(error),
                guild,
                shard: guild
                    .filter(|_| !context.client.shards().is_empty())
                    .map(|guild| context.client.shards().of_guild(guild)),
                at: Timestamp::now(),
            };
            if sender.try_send(report).is_err() {
                tracing::warn!("too many errors at once, one is not reported");
            }
        })
        .on_start(async move |client| {
            let (reporter, mut known) = (client.clone(), Known::default());
            client.spawn("error reports", async move {
                while let Some(report) = reports.recv().await {
                    self.send(&reporter, &mut known, report).await;
                }
                Ok(())
            });
            Ok(())
        })
    }
}

/// Errors that were reported, by handler and text, with the time and how often they came since.
#[derive(Default)]
struct Known(HashMap<(String, String), (Instant, u32)>);

impl Known {
    /// How often the error came without a report. `None` if it should not be reported now either.
    fn is_new(&mut self, name: &str, text: &str, every: Duration) -> Option<u32> {
        let now = Instant::now();
        let key = (name.to_owned(), text.to_owned());
        if let Some((at, hidden)) = self.0.get_mut(&key) {
            if now.duration_since(*at) < every {
                *hidden += 1;
                return None;
            }
            *at = now;
            return Some(std::mem::take(hidden));
        }
        if self.0.len() >= MOST_KNOWN {
            self.0.retain(|_, (at, _)| now.duration_since(*at) < every);
        }
        // Still too many. Each has another text, so there is nothing to put together.
        if self.0.len() < MOST_KNOWN {
            self.0.insert(key, (now, 0));
        }
        Some(0)
    }
}

impl ErrorReports {
    async fn send<S: State>(&self, client: &Client<S>, known: &mut Known, report: Report) {
        let Some(hidden) = known.is_new(&report.name, &report.text, self.every) else { return };
        let result = match &self.target {
            Target::Channel(channel) => {
                let message =
                    CreateMessage::new().content(report.message(hidden)).allowed_mentions(AllowedMentions::none());
                client.http().create_message(*channel, message).await.map(drop).map_err(crate::Error::from)
            }
            Target::Sentry(Some(sentry)) => sentry.send(client, self.event(client, &report, hidden)).await,
            Target::Sentry(None) => Ok(()),
        };
        // As an error, this would be reported again.
        if let Err(error) = result {
            tracing::warn!(%error, code = %report.code, "could not report an error");
        }
    }

    fn event<S: State>(&self, client: &Client<S>, report: &Report, hidden: u32) -> serde_json::Value {
        json!({
            "event_id": format!("{:032x}", fastrand::u128(..)),
            "timestamp": report.at.as_secs(),
            "platform": "other",
            "level": "error",
            "logger": "kido",
            "transaction": report.name,
            "environment": self.environment,
            "release": self.release,
            "exception": { "values": [{ "type": report.name, "value": report.text }] },
            "tags": {
                "code": report.code.to_string(),
                "handler": report.name,
                "guild": report.guild,
                "shard": report.shard,
                "application": client.application_id(),
            },
            "extra": { "more_since_the_last_report": hidden },
        })
    }
}

impl Report {
    fn message(&self, hidden: u32) -> String {
        // The text must not end the block that it is in.
        let text: String = self.text.replace("```", "'''").chars().take(LONGEST).collect();
        let mut details = Vec::new();
        details.extend(self.guild.map(|guild| format!("server {guild}")));
        details.extend(self.shard.map(|shard| format!("shard {shard}")));
        details.push(format!("<t:{}:T>", self.at.as_secs()));
        if hidden > 0 {
            details.push(format!("{hidden} more since the last report"));
        }
        let name = self.name.replace('`', "'");
        format!("**{}** in `{name}`\n```\n{text}\n```\n-# {}", self.code, details.join(", "))
    }
}

impl Sentry {
    fn parse(dsn: &str) -> Option<Self> {
        let (scheme, rest) = dsn.split_once("://").filter(|(scheme, _)| matches!(*scheme, "https" | "http"))?;
        let (key, place) = rest.split_once('@')?;
        let (base, project) = place.rsplit_once('/')?;
        // Old ones have a secret behind the key, which is not needed anymore.
        let key = key.split_once(':').map_or(key, |(key, _)| key);
        let is_fine = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if !is_fine(key) || !is_fine(project) || base.is_empty() {
            return None;
        }
        Some(Self { url: format!("{scheme}://{base}/api/{project}/envelope/"), key: key.to_owned() })
    }

    async fn send<S: State>(&self, client: &Client<S>, event: serde_json::Value) -> Result {
        let item = event.to_string();
        let head = json!({ "event_id": event.get("event_id") });
        let body = format!("{head}\n{}\n{item}\n", json!({ "type": "event", "length": item.len() }));
        let version = env!("CARGO_PKG_VERSION");
        let request = hyper::Request::builder()
            .method(Method::POST)
            .uri(&self.url)
            .header(CONTENT_TYPE, "application/x-sentry-envelope")
            .header(
                "x-sentry-auth",
                format!("Sentry sentry_version=7, sentry_client=kido/{version}, sentry_key={}", self.key),
            )
            .body(Full::new(Bytes::from(body)))?;
        let status = client.http().send_elsewhere(request).await?;
        if status.is_success() { Ok(()) } else { Err(format!("Sentry answered with {status}").into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_sentry_is_read() {
        let sentry = |url: &str| Some(Sentry { url: url.to_owned(), key: "abc".to_owned() });
        assert_eq!(
            Sentry::parse("https://abc@o1.ingest.sentry.io/5"),
            sentry("https://o1.ingest.sentry.io/api/5/envelope/")
        );
        assert_eq!(Sentry::parse("http://abc:old@host:9000/in/5"), sentry("http://host:9000/in/api/5/envelope/"));
        for wrong in [
            "",
            "abc@host/5",
            "ftp://abc@host/5",
            "https://host/5",
            "https://abc@host",
            "https://abc@host/",
            "https://a b@host/5",
        ] {
            assert_eq!(Sentry::parse(wrong), None, "{wrong}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_error_is_not_reported_all_the_time() {
        let (mut known, every) = (Known::default(), Duration::from_secs(600));
        assert_eq!(known.is_new("ban", "no", every), Some(0));
        assert_eq!(known.is_new("ban", "no", every), None);
        assert_eq!(known.is_new("ban", "no", every), None);
        assert_eq!(known.is_new("kick", "no", every), Some(0));
        tokio::time::advance(every).await;
        assert_eq!(known.is_new("ban", "no", every), Some(2));
        (0..MOST_KNOWN * 2).for_each(|index| assert_eq!(known.is_new("x", &index.to_string(), every), Some(0)));
        assert!(known.0.len() <= MOST_KNOWN);
    }

    #[test]
    fn a_report_cannot_break_out_of_its_block() {
        let report = Report {
            code: ErrorCode::random(),
            name: "ban`".to_owned(),
            text: "a```b".to_owned() + &"x".repeat(5000),
            guild: Some(GuildId::new(5)),
            shard: Some(2),
            at: Timestamp::from_secs(7),
        };
        let message = report.message(3);
        assert_eq!(message.matches("```").count(), 2);
        assert!(message.len() < 2000);
        assert!(message.ends_with("-# server 5, shard 2, <t:7:T>, 3 more since the last report"), "{message}");
    }
}

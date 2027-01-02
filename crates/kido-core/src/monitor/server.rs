//! The pages of a bot for health checks, Prometheus and people.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use super::metrics::Metrics;
use crate::client::{Client, ClientBuilder};
use crate::gateway::ShardStatus;
use crate::handler::State;
use crate::plugin::Plugin;

const PAGE: &str = include_str!("page.html");
/// A key shorter than this could be guessed.
const SHORTEST_KEY: usize = 16;
/// Nobody who belongs here opens more connections at once, sends more, or takes longer.
const MOST_CONNECTIONS: usize = 64;
const MOST_BYTES: usize = 8 * 1024;
const LONGEST: Duration = Duration::from_secs(5);

/// Shows how the bot is doing, over HTTP.
///
/// - `/live` answers 200 as long as the bot runs at all.
/// - `/ready` answers 200 once every shard of this process is connected, and 503 until then.
/// - `/metrics` has numbers for Prometheus: events, commands, requests, shards, servers, memory and the cache.
/// - `/` is a page for people with shards, processes, commands, requests and the last errors, if you set a
///   [`key`](Self::key).
///
/// The first three are open to everyone who reaches the address, and nothing is encrypted. So only listen on an
/// address that the internet cannot reach, such as `127.0.0.1:9000`, or on `0.0.0.0` inside a container whose port
/// you do not publish.
///
/// ```
/// use kido_core::client::Client;
/// use kido_core::monitor::Monitor;
///
/// let bot = Client::builder("token").plugin(Monitor::new("127.0.0.1:9000"));
/// ```
#[derive(Clone)]
#[must_use]
pub struct Monitor {
    address: String,
    key: Option<Box<str>>,
}

// The key stays out of this.
impl std::fmt::Debug for Monitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Monitor").field("address", &self.address).finish_non_exhaustive()
    }
}

impl Monitor {
    /// Listens on this address, such as `127.0.0.1:9000`. The bot does not start if something else does already.
    pub fn new(address: impl Into<String>) -> Self {
        Self { address: address.into(), key: None }
    }

    /// Adds the page for people, who have to enter this key. It needs 16 characters or more. The page shows the text
    /// of errors, so keep the key as safe as the token of the bot.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into().into());
        self
    }
}

impl<S: State> Plugin<S> for Monitor {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        if self.key.as_ref().is_some_and(|key| key.len() < SHORTEST_KEY) {
            return bot.problem(format!("the key of `Monitor` needs at least {SHORTEST_KEY} characters"));
        }
        let metrics = Arc::new(Metrics::new());
        let (events, requests, finished, errors) = (metrics.clone(), metrics.clone(), metrics.clone(), metrics.clone());
        bot.observe_events(move |event| events.event(event))
            .observe_requests(move |request| requests.request(request))
            .observe_errors(move |context, error| errors.error(&context.name, context.code, error))
            .on_finish(move |ctx, ended| {
                finished.finished(ctx.name(), ended);
                async {}
            })
            .on_start(async move |client| {
                let listener = TcpListener::bind(&self.address)
                    .await
                    .map_err(|error| format!("the monitor cannot listen on `{}`: {error}", self.address))?;
                let served = Arc::new(Served { client: client.clone(), metrics, key: self.key });
                client.spawn("monitor", async move { listen(listener, served).await });
                Ok(())
            })
    }
}

struct Served<S> {
    client: Client<S>,
    metrics: Arc<Metrics>,
    key: Option<Box<str>>,
}

async fn listen<S: State>(listener: TcpListener, served: Arc<Served<S>>) -> crate::Result {
    let places = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    // Dropped with the bot, which ends every connection.
    let mut open = tokio::task::JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        let place = places.clone().acquire_owned().await?;
        match listener.accept().await {
            Ok((stream, _)) => {
                let served = served.clone();
                open.spawn(async move {
                    let _place = place;
                    // Whoever asked is gone or too slow, and can ask again.
                    let _ = timeout(LONGEST, served.answer(stream)).await;
                });
            }
            // Such as too many open files. Another try at once would fail as well.
            Err(error) => {
                tracing::warn!(%error, "the monitor could not take a connection");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// What to send back.
struct Answer {
    status: &'static str,
    kind: &'static str,
    body: String,
}

impl Answer {
    fn text(status: &'static str, body: &str) -> Self {
        Self { status, kind: "text/plain; charset=utf-8", body: format!("{body}\n") }
    }
}

impl<S: State> Served<S> {
    async fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        let mut request = Vec::new();
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            if request.len() > MOST_BYTES || stream.read_buf(&mut request).await? == 0 {
                return Ok(());
            }
        }
        let Answer { status, kind, body } = self.page(&String::from_utf8_lossy(&request)).await;
        // The page may load nothing from elsewhere and cannot be put into another one.
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; \
             connect-src 'self'; frame-ancestors 'none'; base-uri 'none'\r\nX-Content-Type-Options: nosniff\r\n\
             Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            body.len(),
        );
        stream.write_all(head.as_bytes()).await?;
        if !request.starts_with(b"HEAD ") {
            stream.write_all(body.as_bytes()).await?;
        }
        stream.shutdown().await
    }

    async fn page(&self, request: &str) -> Answer {
        let mut lines = request.lines();
        let mut first = lines.next().unwrap_or_default().split(' ');
        let (method, path) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
        if !matches!(method, "GET" | "HEAD") {
            return Answer::text("405 Method Not Allowed", "only GET");
        }
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        match path {
            "/live" => Answer::text("200 OK", "live"),
            "/ready" => match self.waiting_for() {
                0 => Answer::text("200 OK", "ready"),
                shards => Answer::text("503 Service Unavailable", &format!("{shards} shards are not connected")),
            },
            "/metrics" => Answer {
                status: "200 OK",
                kind: "text/plain; version=0.0.4; charset=utf-8",
                body: self.metrics.prometheus(&self.client).await,
            },
            "/" if self.key.is_some() => {
                Answer { status: "200 OK", kind: "text/html; charset=utf-8", body: PAGE.to_owned() }
            }
            "/status.json" | "/cache.json" if self.key.is_some() => {
                if !self.knows_key(lines) {
                    return Answer::text("401 Unauthorized", "wrong key");
                }
                let body = if path == "/cache.json" {
                    serde_json::to_string(&self.client.cache().stats().await.iter().map(entry).collect::<Vec<_>>())
                } else {
                    serde_json::to_string(&self.metrics.status(&self.client).await)
                };
                match body {
                    Ok(body) => Answer { status: "200 OK", kind: "application/json", body },
                    Err(error) => Answer::text("500 Internal Server Error", &error.to_string()),
                }
            }
            _ => Answer::text("404 Not Found", "there is nothing here"),
        }
    }

    /// How many shards of this process are not connected.
    fn waiting_for(&self) -> usize {
        let connected = |status| matches!(status, ShardStatus::Connected | ShardStatus::Elsewhere);
        self.client.shards().iter().filter(|shard| !connected(shard.status)).count()
    }

    fn knows_key<'a>(&self, headers: impl Iterator<Item = &'a str>) -> bool {
        let sent = headers
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .and_then(|(_, value)| value.trim().strip_prefix("Bearer "));
        // Hashes, so that the time this takes tells nothing about the key.
        let hash = |key: &str| ring::digest::digest(&ring::digest::SHA256, key.as_bytes());
        match (&self.key, sent) {
            (Some(key), Some(sent)) => hash(key).as_ref() == hash(sent).as_ref(),
            _ => false,
        }
    }
}

fn entry(stats: &crate::cache::CacheStats) -> serde_json::Value {
    serde_json::json!({
        "projection": stats.projection, "resource": stats.resource, "entries": stats.entries,
        "hits": stats.hits, "misses": stats.misses,
    })
}

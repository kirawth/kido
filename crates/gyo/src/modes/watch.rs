//! `rest`, `events` and `middlewares`, which show what the bot does while it does it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido::Result;
use kido::gateway::RawEvent;
use kido::handler::State;
use kido::http::RequestInfo;
use kido::middleware::{MiddlewareInfo, Outcome};
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, broadcast};
use tokio::time::Instant;

use crate::lock;
use crate::mode::{Mode, ModeContext, Output};
use crate::text::{counted, duration, table, table_of};

/// Requests that are remembered.
const REQUESTS: usize = 200;
/// Requests and events that are shown.
const SHOWN: usize = 20;
/// Events that may wait for a slow console before the oldest are dropped.
const EVENTS: usize = 256;

/// What the observers saw.
pub(crate) struct Watch {
    requests: Mutex<VecDeque<Seen>>,
    requested: Notify,
    events: broadcast::Sender<Arc<Event>>,
    middleware: Mutex<BTreeMap<&'static str, Count>>,
}

struct Seen {
    at: Instant,
    method: String,
    route: String,
    status: Option<u16>,
    duration: Duration,
}

struct Event {
    shard: Option<u32>,
    name: String,
    data: String,
}

#[derive(Default)]
struct Count {
    continued: u64,
    stopped: u64,
    failed: u64,
    total: Duration,
    longest: Duration,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            requests: Mutex::default(),
            requested: Notify::new(),
            events: broadcast::Sender::new(EVENTS),
            middleware: Mutex::default(),
        }
    }
}

impl Watch {
    pub fn request(&self, request: &RequestInfo<'_>) {
        let seen = Seen {
            at: Instant::now(),
            method: request.method.to_string(),
            route: request.route.to_owned(),
            status: request.status.map(|status| status.as_u16()),
            duration: request.duration,
        };
        {
            let mut requests = lock(&self.requests);
            if requests.len() == REQUESTS {
                requests.pop_front();
            }
            requests.push_back(seen);
        }
        self.requested.notify_waiters();
    }

    pub fn event(&self, event: &RawEvent<'_>) {
        // Nearly always nobody looks, and then nothing is copied.
        if self.events.receiver_count() > 0 {
            let event = Event { shard: event.shard, name: event.name.to_owned(), data: event.data.to_owned() };
            // An error only means that the last receiver just left.
            let _ = self.events.send(Arc::new(event));
        }
    }

    pub fn middleware(&self, info: &MiddlewareInfo<'_>) {
        let mut middleware = lock(&self.middleware);
        let count = middleware.entry(info.middleware).or_default();
        match info.outcome {
            Outcome::Continued => count.continued += 1,
            Outcome::Stopped => count.stopped += 1,
            _ => count.failed += 1,
        }
        count.total += info.duration;
        count.longest = count.longest.max(info.duration);
    }

    /// The newest requests as a table.
    fn requests(&self, only_failed: bool) -> String {
        let requests = lock(&self.requests);
        let failed = |seen: &&Seen| seen.status.is_none_or(|status| status >= 400);
        let mut newest: Vec<_> =
            requests.iter().rev().filter(|seen| !only_failed || failed(seen)).take(SHOWN).collect();
        newest.reverse();
        if newest.is_empty() {
            return "No requests yet.".to_owned();
        }
        let rows = newest.into_iter().map(|seen| {
            let status = seen.status.map_or("no answer".to_owned(), |status| status.to_string());
            let ago = format!("{} s", seen.at.elapsed().as_secs());
            [ago, seen.method.clone(), seen.route.clone(), status, duration(seen.duration)]
        });
        let table = table(["ago", "method", "route", "status", "time"], rows.collect());
        let count = requests.iter().filter(failed).count();
        format!("{table}\n\n{} of the last {} failed", count, counted(requests.len(), "request"))
    }

    fn middlewares(&self) -> Option<String> {
        let middleware = lock(&self.middleware);
        let rows = middleware.iter().map(|(name, count)| {
            let calls = count.continued + count.stopped + count.failed;
            let average = count.total / u32::try_from(calls).unwrap_or(u32::MAX).max(1);
            [
                short_name(name),
                calls.to_string(),
                count.stopped.to_string(),
                count.failed.to_string(),
                duration(average),
                duration(count.longest),
            ]
        });
        let head = ["middleware", "calls", "stopped", "failed", "average", "longest"];
        (!middleware.is_empty()).then(|| table(head, rows.collect()))
    }
}

/// `bot::checks::Limit<bot::User>` as `Limit<User>`.
fn short_name(name: &str) -> String {
    let mut short = String::new();
    for part in name.split_inclusive(['<', '>', ',', ' ']) {
        short.push_str(part.rsplit("::").next().unwrap_or(part));
    }
    short
}

pub(crate) fn modes<S: State>(watch: &Arc<Watch>) -> Vec<Mode<S>> {
    let (requests, events, middleware) = (watch.clone(), watch.clone(), watch.clone());
    vec![
        Mode::new("rest", "Show the newest requests to Discord", move |ctx| {
            let watch = requests.clone();
            async move { Ok(rest(&ctx, watch).await) }
        })
        .usage("rest [--errors] [live]")
        .example("rest live"),
        Mode::new("events", "Show events while they arrive", move |ctx| {
            let watch = events.clone();
            async move { Ok(follow_events(&ctx, watch).await) }
        })
        .alias("tail")
        .usage("events [--guild=ID] [names]")
        .example("events MESSAGE_CREATE MESSAGE_DELETE"),
        Mode::new("middlewares", "Show how often middleware ran and what it decided", move |ctx| {
            let watch = middleware.clone();
            async move {
                if ctx.input() == "reset" {
                    lock(&watch.middleware).clear();
                    return Result::Ok(Output::code("The numbers start again from zero."));
                }
                Ok(Output::code(watch.middlewares().unwrap_or("No middleware ran yet.".to_owned())))
            }
        })
        .alias("mw")
        .usage("middlewares [reset]"),
    ]
}

async fn rest<S: State>(ctx: &ModeContext<S>, watch: Arc<Watch>) -> Output {
    let only_failed = ctx.flag("errors");
    if ctx.input() == "live" {
        let shown = watch.clone();
        let live = ctx.live(move || shown.requests(only_failed)).await;
        loop {
            tokio::select! {
                () = live.stopped() => break,
                () = watch.requested.notified() => live.update(),
            }
        }
    }
    Output::code(watch.requests(only_failed))
}

/// The newest events that fit, and how many there were of each kind.
#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    counts: BTreeMap<String, u64>,
}

async fn follow_events<S: State>(ctx: &ModeContext<S>, watch: Arc<Watch>) -> Output {
    let names: Vec<_> = ctx
        .input()
        .split(|char: char| char.is_whitespace() || char == ',')
        .filter(|name| !name.is_empty())
        .map(str::to_uppercase)
        .collect();
    let guild = ctx.flag_value("guild").map(str::to_owned);
    let mut events = watch.events.subscribe();
    let log = Arc::new(Mutex::new(Log::default()));
    let (shown, wanted) = (log.clone(), if names.is_empty() { "every event".to_owned() } else { names.join(", ") });
    let live = ctx
        .live(move || {
            let lines: Vec<_> = lock(&shown).lines.iter().cloned().collect();
            format!("Waiting for {wanted}\n\n{}", lines.join("\n"))
        })
        .await;
    loop {
        let event = tokio::select! {
            () = live.stopped() => break,
            event = events.recv() => event,
        };
        let event = match event {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => break,
        };
        if live.is_paused() || !names.is_empty() && !names.contains(&event.name) {
            continue;
        }
        let data = serde_json::from_str(&event.data).unwrap_or(Value::Null);
        if guild.as_deref().is_some_and(|guild| id_at(&data, "/guild_id") != Some(guild)) {
            continue;
        }
        {
            let mut log = lock(&log);
            if log.lines.len() == SHOWN {
                log.lines.pop_front();
            }
            log.lines.push_back(match event.shard {
                Some(shard) => format!("#{shard} {}{}", event.name, about(&data)),
                None => format!("HTTP {}{}", event.name, about(&data)),
            });
            *log.counts.entry(event.name.clone()).or_default() += 1;
        }
        live.update();
    }
    let mut counts: Vec<_> = std::mem::take(&mut lock(&log).counts).into_iter().collect();
    if counts.is_empty() {
        return Output::code("No such event arrived.");
    }
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let rows = counts.into_iter().map(|(name, count)| vec![name, count.to_string()]).collect();
    Output::code(table_of(vec!["event".into(), "count".into()], rows))
}

/// The IDs that say what an event is about.
fn about(data: &Value) -> String {
    let ids = [
        ("guild", "/guild_id"),
        ("channel", "/channel_id"),
        ("user", "/user_id"),
        ("user", "/user/id"),
        ("author", "/author/id"),
        ("id", "/id"),
    ];
    ids.into_iter().filter_map(|(name, place)| Some(format!(" · {name} {}", id_at(data, place)?))).collect()
}

fn id_at<'a>(data: &'a Value, place: &str) -> Option<&'a str> {
    data.pointer(place)?.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_names_are_short() {
        assert_eq!(short_name("bot::Check"), "Check");
        assert_eq!(short_name("kido_core::middleware::Cooldown<5, bot::a::User>"), "Cooldown<5, User>");
    }

    #[test]
    fn events_are_described_by_their_ids() {
        let data = serde_json::json!({ "guild_id": "1", "id": "2", "author": { "id": "3" }, "channel_id": null });
        assert_eq!(about(&data), " · guild 1 · author 3 · id 2");
        assert_eq!(about(&Value::Null), "");
    }
}

//! What is counted for the pages of [`Monitor`](super::Monitor).

use std::collections::{HashMap, VecDeque};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use super::{ErrorCode, with_causes};
use crate::Error;
use crate::client::{Client, Ending, Finished};
use crate::gateway::{RawEvent, ShardStatus};
use crate::handler::State;
use crate::http::RequestInfo;
use crate::model::Timestamp;
use crate::model::event::EventKind;

/// The largest time of each column, in seconds.
const COLUMNS: [f64; 8] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];
/// More names than this are counted together, so that no mistake can fill the memory.
const MOST_NAMES: usize = 1000;
const OTHER: &str = "other";
/// How many errors the page shows.
const ERRORS: usize = 50;
const ENDINGS: [(Ending, &str); 4] =
    [(Ending::Ran, "ran"), (Ending::Stopped, "stopped"), (Ending::Failed, "failed"), (Ending::TimedOut, "timed_out")];

pub(super) struct Metrics {
    started: Timestamp,
    /// By [`EventKind`].
    events: Box<[AtomicU64]>,
    unknown_events: AtomicU64,
    handlers: Mutex<HashMap<String, Handler>>,
    requests: Mutex<HashMap<String, Route>>,
    errors: Mutex<VecDeque<Value>>,
}

#[derive(Default)]
struct Handler {
    /// By [`Ending`].
    endings: [u64; 4],
    columns: [u64; COLUMNS.len()],
    time: Duration,
}

#[derive(Default)]
struct Route {
    /// By status. 0 if there was no answer.
    statuses: Vec<(u16, u64)>,
    time: Duration,
}

impl Route {
    fn count(&self) -> u64 {
        self.statuses.iter().map(|(_, count)| count).sum()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The entry with this name, or the one for all that are too many.
fn named<'a, T: Default>(all: &'a mut HashMap<String, T>, name: &str) -> &'a mut T {
    let name = if all.len() < MOST_NAMES || all.contains_key(name) { name } else { OTHER };
    all.entry(name.to_owned()).or_default()
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            started: Timestamp::now(),
            events: EventKind::ALL.iter().map(|_| AtomicU64::new(0)).collect(),
            unknown_events: AtomicU64::new(0),
            handlers: Mutex::default(),
            requests: Mutex::default(),
            errors: Mutex::default(),
        }
    }

    pub fn event(&self, event: &RawEvent<'_>) {
        let known = EventKind::from_name(event.name).and_then(|kind| self.events.get(kind as usize));
        known.unwrap_or(&self.unknown_events).fetch_add(1, Ordering::Relaxed);
    }

    pub fn request(&self, request: &RequestInfo<'_>) {
        let mut requests = lock(&self.requests);
        let route = named(&mut requests, &format!("{} {}", request.method, request.route));
        let status = request.status.map_or(0, |status| status.as_u16());
        match route.statuses.iter_mut().find(|(known, _)| *known == status) {
            Some((_, count)) => *count += 1,
            None => route.statuses.push((status, 1)),
        }
        route.time += request.duration;
    }

    pub fn finished(&self, name: &str, finished: Finished) {
        let mut handlers = lock(&self.handlers);
        let handler = named(&mut handlers, name);
        if let Some(count) = handler.endings.get_mut(finished.ending as usize) {
            *count += 1;
        }
        let took = finished.duration.saturating_sub(finished.waited);
        for (column, _) in handler.columns.iter_mut().zip(COLUMNS).filter(|(_, most)| took.as_secs_f64() <= *most) {
            *column += 1;
        }
        handler.time += took;
    }

    pub fn error(&self, name: &str, code: ErrorCode, error: &Error) {
        let mut errors = lock(&self.errors);
        errors.truncate(ERRORS - 1);
        errors.push_front(json!({
            "at": Timestamp::now().as_secs(), "code": code.to_string(), "name": name, "error": with_causes(error),
        }));
    }

    /// Everything in the text format of Prometheus.
    pub async fn prometheus<S: State>(&self, client: &Client<S>) -> String {
        let mut page = Page::default();
        page.family("kido_start_time_seconds", "gauge", "When the bot started.");
        page.line("kido_start_time_seconds", &[], self.started.as_secs());

        page.family("kido_events_total", "counter", "Events from Discord.");
        for (kind, count) in EventKind::ALL.iter().zip(&self.events) {
            match count.load(Ordering::Relaxed) {
                0 => {}
                count => page.line("kido_events_total", &[("event", kind.name())], count),
            }
        }
        page.line("kido_events_total", &[("event", OTHER)], self.unknown_events.load(Ordering::Relaxed));
        self.handlers_into(&mut page);
        self.requests_into(&mut page);
        shards_into(client, &mut page);

        let uses = client.cache().uses();
        page.family("kido_cache_hits_total", "counter", "How often the cache had what was asked for.");
        for (name, hits, _) in &uses {
            page.line("kido_cache_hits_total", &[("projection", name)], hits);
        }
        page.family("kido_cache_misses_total", "counter", "How often it did not.");
        for (name, _, misses) in &uses {
            page.line("kido_cache_misses_total", &[("projection", name)], misses);
        }
        page.0
    }

    fn handlers_into(&self, page: &mut Page) {
        let handlers = lock(&self.handlers);
        page.family("kido_handlers_total", "counter", "Commands, components and modals by how they ended.");
        for (name, handler) in &*handlers {
            for (ending, label) in ENDINGS {
                let count = handler.endings.get(ending as usize).copied().unwrap_or_default();
                page.line("kido_handlers_total", &[("name", name), ("ending", label)], count);
            }
        }
        const TIME: &str = "kido_handler_duration_seconds";
        page.family(TIME, "histogram", "How long they took, without waiting for users.");
        for (name, handler) in &*handlers {
            let count: u64 = handler.endings.iter().sum();
            for (most, within) in COLUMNS.iter().zip(handler.columns) {
                page.line(&format!("{TIME}_bucket"), &[("name", name), ("le", &most.to_string())], within);
            }
            page.line(&format!("{TIME}_bucket"), &[("name", name), ("le", "+Inf")], count);
            page.line(&format!("{TIME}_sum"), &[("name", name)], handler.time.as_secs_f64());
            page.line(&format!("{TIME}_count"), &[("name", name)], count);
        }
    }

    fn requests_into(&self, page: &mut Page) {
        let requests = lock(&self.requests);
        page.family("kido_requests_total", "counter", "Requests to Discord. The status is 0 if there was no answer.");
        for (route, sent) in &*requests {
            for (status, count) in &sent.statuses {
                let labels = [("route", route.as_str()), ("status", &status.to_string())];
                page.line("kido_requests_total", &labels, count);
            }
        }
        const TIME: &str = "kido_request_duration_seconds";
        page.family(TIME, "summary", "How long Discord took to answer.");
        for (route, sent) in &*requests {
            page.line(&format!("{TIME}_sum"), &[("route", route)], sent.time.as_secs_f64());
            page.line(&format!("{TIME}_count"), &[("route", route)], sent.count());
        }
    }

    /// Everything for the page that people look at.
    pub async fn status<S: State>(&self, client: &Client<S>) -> Value {
        let about = client.shards().about(u32::MAX);
        let processes = tokio::time::timeout(Duration::from_secs(2), client.processes()).await;
        let (processes, problem) = match processes {
            Ok(Ok(processes)) => (processes, None),
            Ok(Err(error)) => (Vec::new(), Some(error.to_string())),
            Err(_) => (Vec::new(), Some("the hub of the cluster does not answer".to_owned())),
        };
        let mut handlers: Vec<Value> = lock(&self.handlers)
            .iter()
            .map(|(name, handler)| {
                let count: u64 = handler.endings.iter().sum();
                let ended = ENDINGS.map(|(ending, label)| (label, handler.endings.get(ending as usize).copied()));
                json!({
                    "name": name, "count": count, "endings": HashMap::from(ended),
                    "average_ms": average(handler.time, count),
                })
            })
            .collect();
        let mut requests: Vec<Value> = lock(&self.requests)
            .iter()
            .map(|(route, sent)| {
                let of = |wanted: &dyn Fn(u16) -> bool| -> u64 {
                    sent.statuses.iter().filter(|(status, _)| wanted(*status)).map(|(_, count)| count).sum()
                };
                json!({
                    "route": route, "count": sent.count(), "average_ms": average(sent.time, sent.count()),
                    "limited": of(&|status| status == 429),
                    "failed": of(&|status| status == 0 || status >= 400 && status != 429),
                })
            })
            .collect();
        for list in [&mut handlers, &mut requests] {
            list.sort_by_key(|entry| std::cmp::Reverse(entry.get("count").and_then(Value::as_u64)));
            list.truncate(100);
        }
        let events: u64 = self.events.iter().map(|count| count.load(Ordering::Relaxed)).sum();
        json!({
            "application_id": client.application_id().to_string(),
            "version": env!("CARGO_PKG_VERSION"),
            "started_at": self.started.as_secs(),
            "now": Timestamp::now().as_secs(),
            "total_shards": about.total_shards,
            "shards": about.shards,
            "memory": about.memory,
            "events": events,
            "processes": processes,
            "cluster": client.peers().is_some(),
            "problem": problem,
            "handlers": handlers,
            "requests": requests,
            "errors": *lock(&self.errors),
        })
    }
}

fn average(time: Duration, count: u64) -> u64 {
    (time.as_millis() as u64).checked_div(count).unwrap_or_default()
}

fn shards_into<S: State>(client: &Client<S>, page: &mut Page) {
    let about = client.shards().about(u32::MAX);
    let shards: Vec<_> = about.shards.iter().map(|shard| (shard.id.to_string(), shard)).collect();
    page.family("kido_shard_connected", "gauge", "Whether a shard of this process receives events.");
    for (id, shard) in &shards {
        page.line("kido_shard_connected", &[("shard", id)], u8::from(shard.status == ShardStatus::Connected));
    }
    page.family("kido_shard_latency_seconds", "gauge", "Time between a heartbeat and its answer.");
    for (id, shard) in &shards {
        if let Some(latency) = shard.latency {
            page.line("kido_shard_latency_seconds", &[("shard", id)], latency.as_secs_f64());
        }
    }
    page.family("kido_shard_sessions_total", "counter", "Sessions that were started, and that went on after a break.");
    for (id, shard) in &shards {
        page.line("kido_shard_sessions_total", &[("shard", id), ("how", "started")], shard.identifies);
        page.line("kido_shard_sessions_total", &[("shard", id), ("how", "resumed")], shard.resumes);
    }
    page.family("kido_guilds", "gauge", "Servers of this process.");
    page.line("kido_guilds", &[], shards.iter().map(|(_, shard)| u64::from(shard.guilds)).sum::<u64>());
    page.family("kido_members", "gauge", "Members of those servers.");
    page.line("kido_members", &[], shards.iter().map(|(_, shard)| shard.members).sum::<u64>());
    if let Some(memory) = about.memory {
        page.family("kido_memory_bytes", "gauge", "Memory that this process uses.");
        page.line("kido_memory_bytes", &[], memory);
    }
}

/// Text in the format of Prometheus.
#[derive(Default)]
struct Page(String);

impl Page {
    fn family(&mut self, name: &str, kind: &str, help: &str) {
        // Writing to a string cannot fail.
        let _ = write!(self.0, "# HELP {name} {help}\n# TYPE {name} {kind}\n");
    }

    fn line(&mut self, name: &str, labels: &[(&str, &str)], value: impl std::fmt::Display) {
        self.0.push_str(name);
        for (index, (label, value)) in labels.iter().enumerate() {
            let value = value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
            let _ = write!(self.0, "{}{label}=\"{value}\"", if index == 0 { '{' } else { ',' });
        }
        let _ = writeln!(self.0, "{} {value}", if labels.is_empty() { "" } else { "}" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_escaped_and_names_do_not_pile_up() {
        let mut page = Page::default();
        page.line("a_total", &[("name", "x\"y\\z\n"), ("b", "c")], 1.5);
        page.line("b", &[], 2);
        assert_eq!(page.0, "a_total{name=\"x\\\"y\\\\z\\n\",b=\"c\"} 1.5\nb 2\n");

        let mut all = HashMap::<String, u32>::new();
        (0..MOST_NAMES + 500).for_each(|index| *named(&mut all, &index.to_string()) += 1);
        assert_eq!((all.len(), all.get(OTHER)), (MOST_NAMES + 1, Some(&500)));
    }
}

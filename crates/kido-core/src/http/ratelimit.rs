//! Keeps requests inside Discord's rate limits.
//!
//! Every route starts with its own bucket that lets one request through at a time. The first answer
//! names the real bucket, and routes that share it are pointed at the same one. Requests wait in
//! the order they arrived. All state sits behind small sharded locks that are never held across an
//! `.await`, so a busy route does not slow the others.
//!
//! In a cluster, a request that got through here is counted in the [`Hub`](crate::cluster::Hub) as well.

use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use hyper::{HeaderMap, Method, StatusCode};
use tokio::sync::{Notify, Semaphore};
use tokio::time::{Instant, sleep_until};

use super::HttpError;
use super::route::Route;
use crate::cluster::{AnyHub, HubError, Window};

const SHARDS: usize = 16;
/// Requests that may wait for one bucket. More fail at once, so memory stays bounded.
pub(super) const MOST_WAITING: u32 = 2_000;
/// Requests Discord allows per second across all routes.
const GLOBAL_LIMIT: u64 = 50;
/// How many of them may have a low priority. The rest is free for a user who waits for an answer.
const GLOBAL_LOW: u64 = 40;
/// How long a window of a shared bucket lasts until Discord says so.
const UNKNOWN_WINDOW: Duration = Duration::from_secs(5);
/// How long to do without a hub that failed.
const HUB_PAUSE: Duration = Duration::from_secs(1);
/// Key of the limit across all routes.
const GLOBAL: &str = "rest:global";
/// Discord blocks an IP address after 10,000 refused requests in 10 minutes. Stop well before.
const MAX_INVALID: u32 = 5_000;
const INVALID_WINDOW: Duration = Duration::from_secs(600);
/// Refused tokens in a row after which the bot token counts as invalid.
const MAX_UNAUTHORIZED: u8 = 3;
/// Longest pause for the whole bot that requests wait out. Longer ones fail the request.
const MAX_GLOBAL_WAIT: Duration = Duration::from_secs(60);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks, and the data stays valid if something did.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A route whose bucket is found by its template.
    Route(Method, Cow<'static, str>, u64),
    /// The bucket name Discord sent, with the major parameter.
    Discord(Box<str>, u64),
}

struct Shard {
    buckets: HashMap<Key, Arc<Bucket>>,
    sweep_at: usize,
}

pub(super) struct RateLimiter {
    shards: [Mutex<Shard>; SHARDS],
    hasher: RandomState,
    global: Global,
    refused: Arc<Refused>,
    unauthorized: AtomicU8,
    shared: Option<Shared>,
    most_waiting: u32,
}

/// The limits that all processes of a cluster count together.
struct Shared {
    hub: Arc<dyn AnyHub>,
    /// When to ask the hub again after it failed.
    broken_until: Mutex<Instant>,
}

/// Refused requests. Discord counts them for the whole IP address, so clients with other tokens share this.
struct Refused {
    /// Start of the current window and refused requests in it.
    window: Mutex<(Instant, u32)>,
    /// Whether there were too many. Keeps the lock out of the normal path.
    blocked: AtomicBool,
}

struct Bucket {
    /// Lets requests in one by one, in the order they came.
    turn: Semaphore,
    waiting: AtomicU32,
    /// Requests of low priority wait here first, and only one of them for its turn.
    low: Semaphore,
    /// How many of those that wait do not have a low priority, and a signal when there are none.
    normal: AtomicU32,
    no_normal: Notify,
    state: Mutex<State>,
    /// Signals that an answer arrived.
    answered: Notify,
    /// Discord's name for the bucket, once known.
    name: OnceLock<Box<str>>,
    /// Set when Discord's answer showed that the route shares another bucket.
    moved: OnceLock<Arc<Bucket>>,
}

struct State {
    /// `None` until the first answer.
    limit: Option<Limit>,
    in_flight: u32,
    paused_until: Option<Instant>,
}

#[derive(Clone, Copy)]
enum Limit {
    /// Discord sent no limit for the route.
    None,
    Window {
        limit: u32,
        remaining: u32,
        /// `None` until an answer from the current window arrives.
        reset_at: Option<Instant>,
        /// Counts windows, so late answers from an old window are ignored.
        window: u64,
    },
}

enum Next {
    Go(u64),
    WaitUntil(Instant),
    WaitForAnswer,
}

impl Bucket {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            turn: Semaphore::new(1),
            waiting: AtomicU32::new(0),
            low: Semaphore::new(1),
            normal: AtomicU32::new(0),
            no_normal: Notify::new(),
            state: Mutex::new(State { limit: None, in_flight: 0, paused_until: None }),
            answered: Notify::new(),
            name: OnceLock::new(),
            moved: OnceLock::new(),
        })
    }

    fn idle(&self, now: Instant) -> bool {
        let state = lock(&self.state);
        let expired = |at: Option<Instant>| at.is_none_or(|at| at <= now);
        let window = match state.limit {
            Some(Limit::Window { reset_at, .. }) => reset_at,
            _ => None,
        };
        state.in_flight == 0
            && self.waiting.load(Ordering::Relaxed) == 0
            && expired(state.paused_until)
            && expired(window)
    }
}

impl State {
    /// Takes a slot, or says what to wait for.
    fn next(&mut self, now: Instant) -> Next {
        if let Some(until) = self.paused_until {
            if until > now {
                return Next::WaitUntil(until);
            }
            self.paused_until = None;
        }
        let window = match &mut self.limit {
            None if self.in_flight > 0 => return Next::WaitForAnswer,
            None | Some(Limit::None) => 0,
            Some(Limit::Window { limit, remaining, reset_at, window }) => {
                let over = match *reset_at {
                    Some(at) => at <= now,
                    // Every request of this window failed without an answer.
                    None => self.in_flight == 0,
                };
                if over {
                    *remaining = *limit;
                    *reset_at = None;
                    *window += 1;
                }
                match (*remaining, *reset_at) {
                    (0, Some(at)) => return Next::WaitUntil(at),
                    (0, None) => return Next::WaitForAnswer,
                    _ => *remaining -= 1,
                }
                *window
            }
        };
        self.in_flight += 1;
        Next::Go(window)
    }

    /// `sent_in` is the window the request took its slot from, `None` if it used another bucket.
    fn update(&mut self, headers: &Headers, sent_in: Option<u64>, now: Instant) {
        let Some((limit, remaining, reset_after)) = headers.window else {
            if self.limit.is_none() {
                self.limit = Some(Limit::None);
            }
            return;
        };
        let reset = now + reset_after;
        self.limit = Some(match self.limit {
            Some(Limit::Window { remaining: left, reset_at, window, .. })
                if sent_in.is_none_or(|sent_in| sent_in == window) =>
            {
                Limit::Window {
                    limit,
                    remaining: left.min(remaining),
                    reset_at: Some(reset_at.map_or(reset, |at| at.max(reset))),
                    window,
                }
            }
            Some(newer @ Limit::Window { .. }) => newer,
            _ => Limit::Window { limit, remaining, reset_at: Some(reset), window: sent_in.unwrap_or(0) },
        });
    }
}

/// Reads a number of seconds. `None` if nobody would live to see the end of it, because such a time cannot
/// be added to a clock.
fn wait(seconds: f64) -> Option<Duration> {
    Duration::try_from_secs_f64(seconds).ok().filter(|time| time.as_secs() < 1 << 32)
}

/// Rate limit headers of an answer.
#[derive(Default)]
struct Headers {
    bucket: Option<Box<str>>,
    /// Limit, remaining requests and time until the reset.
    window: Option<(u32, u32, Duration)>,
    global: bool,
    shared: bool,
}

impl Headers {
    fn parse(headers: &HeaderMap) -> Self {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let window = || {
            let reset_after = wait(text("x-ratelimit-reset-after")?.parse().ok()?)?;
            Some((text("x-ratelimit-limit")?.parse().ok()?, text("x-ratelimit-remaining")?.parse().ok()?, reset_after))
        };
        let scope = text("x-ratelimit-scope");
        Self {
            bucket: text("x-ratelimit-bucket").map(Into::into),
            window: window(),
            global: scope == Some("global") || text("x-ratelimit-global") == Some("true"),
            shared: scope == Some("shared"),
        }
    }
}

/// Room for one request. Dropping it without [`Permit::finish`] gives the slot back.
pub(super) struct Permit<'a> {
    limiter: &'a RateLimiter,
    bucket: Arc<Bucket>,
    route: &'a Route,
    method: &'a Method,
    window: u64,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        lock(&self.bucket.state).in_flight -= 1;
        self.bucket.answered.notify_waiters();
    }
}

/// Counts a waiting request for as long as it lives.
struct Waiting<'a> {
    bucket: &'a Bucket,
    low: bool,
}

impl Bucket {
    /// `None` if too many are waiting.
    fn wait(&self, low: bool, most: u32) -> Option<Waiting<'_>> {
        if self.waiting.fetch_add(1, Ordering::Relaxed) >= most {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
            return None;
        }
        if !low {
            self.normal.fetch_add(1, Ordering::Relaxed);
        }
        Some(Waiting { bucket: self, low })
    }

    /// Waits until no request goes first.
    async fn let_others_go(&self) {
        loop {
            let none = self.no_normal.notified();
            if self.normal.load(Ordering::Relaxed) == 0 {
                return;
            }
            none.await;
        }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.bucket.waiting.fetch_sub(1, Ordering::Relaxed);
        if !self.low && self.bucket.normal.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.bucket.no_normal.notify_waiters();
        }
    }
}

impl RateLimiter {
    pub fn new(hub: Option<Arc<dyn AnyHub>>, most_waiting: u32) -> Self {
        let refused = Refused { window: Mutex::new((Instant::now(), 0)), blocked: AtomicBool::new(false) };
        let shared = hub.map(|hub| Shared { hub, broken_until: Mutex::new(Instant::now()) });
        Self { shared, ..Self::with(Arc::new(refused), most_waiting) }
    }

    /// Discord limits each token on its own.
    pub fn for_another_token(&self) -> Self {
        Self::with(self.refused.clone(), self.most_waiting)
    }

    fn with(refused: Arc<Refused>, most_waiting: u32) -> Self {
        Self {
            shards: std::array::from_fn(|_| Mutex::new(Shard { buckets: HashMap::new(), sweep_at: 64 })),
            hasher: RandomState::new(),
            global: Global::new(),
            refused,
            unauthorized: AtomicU8::new(0),
            shared: None,
            most_waiting,
        }
    }

    /// Finds a bucket or stores the one `create` returns. Unused buckets are dropped as the map grows.
    fn bucket(&self, key: Key, create: impl FnOnce() -> Arc<Bucket>) -> Arc<Bucket> {
        let mut shard = lock(self.shard(&key));
        if let Some(bucket) = shard.buckets.get(&key) {
            return bucket.clone();
        }
        if shard.buckets.len() >= shard.sweep_at {
            let now = Instant::now();
            shard.buckets.retain(|_, bucket| !bucket.idle(now));
            shard.sweep_at = (shard.buckets.len() * 2).max(64);
        }
        shard.buckets.entry(key).or_insert_with(create).clone()
    }

    fn shard(&self, key: &Key) -> &Mutex<Shard> {
        let index = self.hasher.hash_one(key) as usize % SHARDS;
        #[allow(clippy::indexing_slicing, reason = "the index is a remainder of the array's length")]
        &self.shards[index]
    }

    /// Waits until a request may be sent. Those of low priority let others go first.
    pub async fn acquire<'a>(
        &'a self,
        method: &'a Method,
        route: &'a Route,
        low: bool,
    ) -> Result<Permit<'a>, HttpError> {
        self.check_invalid(route)?;
        let key = Key::Route(method.clone(), route.template.clone(), route.major);
        let mut bucket = self.bucket(key, Bucket::new);
        let window = 'bucket: loop {
            if let Some(shared) = bucket.moved.get() {
                bucket = shared.clone();
            }
            let _waiting = bucket.wait(low, self.most_waiting).ok_or(HttpError::QueueFull)?;
            // The semaphores are never closed, so these only return once it is our turn.
            let _low = if low {
                let first = bucket.low.acquire().await;
                bucket.let_others_go().await;
                Some(first)
            } else {
                None
            };
            let _turn = bucket.turn.acquire().await;
            loop {
                let answered = bucket.answered.notified();
                if bucket.moved.get().is_some() {
                    break;
                }
                let next = lock(&bucket.state).next(Instant::now());
                match next {
                    Next::Go(window) => break 'bucket window,
                    Next::WaitUntil(until) => {
                        tracing::debug!(route = %route.template, wait = ?until.saturating_duration_since(Instant::now()), "waiting for a rate limit");
                        sleep_until(until).await;
                    }
                    Next::WaitForAnswer => answered.await,
                }
            }
        };
        let permit = Permit { limiter: self, bucket, route, method, window };
        if !route.own_token {
            self.global.acquire(if low { GLOBAL_LOW } else { GLOBAL_LIMIT }).await?;
            if let Some(shared) = &self.shared {
                shared.acquire(&permit).await?;
            }
        }
        self.check_invalid(route)?;
        Ok(permit)
    }

    /// Tells the other processes what an answer said about the limits.
    pub async fn share(&self, route: &Route, status: StatusCode, headers: &HeaderMap, limited: Option<&Limited>) {
        let Some(shared) = &self.shared else { return };
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS) {
            let refused = Window::new("rest:refused", MAX_INVALID, INVALID_WINDOW);
            if shared.ask(shared.hub.take(vec![refused])).await.is_some_and(|wait| !wait.is_zero()) {
                self.refused.block();
            }
        }
        if route.own_token {
            return;
        }
        let seen = Headers::parse(headers);
        let bucket = seen.bucket.as_deref().map(|name| shared_key(name, route.major));
        let (key, remaining, ends_in) = match (limited, bucket, seen.window) {
            (Some(limited), ..) if limited.global => (GLOBAL.to_owned(), 0, limited.retry_after),
            (Some(limited), Some(bucket), _) => (bucket, 0, limited.retry_after),
            (None, Some(bucket), Some((_, remaining, reset_after))) => (bucket, remaining, reset_after),
            _ => return,
        };
        shared.ask(shared.hub.correct(key, remaining, ends_in)).await;
    }

    fn check_invalid(&self, route: &Route) -> Result<(), HttpError> {
        if !route.own_token && self.unauthorized.load(Ordering::Relaxed) >= MAX_UNAUTHORIZED {
            return Err(HttpError::InvalidToken);
        }
        self.refused.check()
    }
}

fn shared_key(bucket: &str, major: u64) -> String {
    format!("rest:{bucket}:{major:x}")
}

impl Shared {
    /// Waits until the processes together have room for this request. Without the hub, each process keeps
    /// to its own limits, and Discord's answers do the rest.
    async fn acquire(&self, permit: &Permit<'_>) -> Result<(), HttpError> {
        let mut windows = vec![Window::new(GLOBAL, GLOBAL_LIMIT as u32, Duration::from_secs(1))];
        if let Some(name) = permit.bucket.name.get()
            && let Some(Limit::Window { limit, .. }) = lock(&permit.bucket.state).limit
        {
            windows.push(Window::new(shared_key(name, permit.route.major), limit, UNKNOWN_WINDOW));
        }
        while let Some(wait) = self.ask(self.hub.take(windows.clone())).await
            && !wait.is_zero()
        {
            tracing::debug!(route = %permit.route.template, ?wait, "waiting for a rate limit of the cluster");
            tokio::time::sleep(wait).await;
        }
        Ok(())
    }

    /// `None` if the hub failed now or a moment ago.
    async fn ask<T>(&self, answer: impl Future<Output = Result<T, HubError>>) -> Option<T> {
        if *lock(&self.broken_until) > Instant::now() {
            return None;
        }
        match answer.await {
            Ok(answer) => Some(answer),
            Err(error) => {
                tracing::warn!(%error, "rate limits are not shared at the moment");
                *lock(&self.broken_until) = Instant::now() + HUB_PAUSE;
                None
            }
        }
    }
}

impl Refused {
    /// The processes together had too many.
    fn block(&self) {
        lock(&self.window).0 = Instant::now();
        self.blocked.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> Result<(), HttpError> {
        if self.blocked.load(Ordering::Relaxed) {
            if lock(&self.window).0.elapsed() < INVALID_WINDOW {
                return Err(HttpError::TooManyInvalidRequests);
            }
            self.blocked.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    fn count(&self) {
        let mut window = lock(&self.window);
        if window.0.elapsed() >= INVALID_WINDOW {
            *window = (Instant::now(), 0);
        }
        window.1 += 1;
        if window.1 == MAX_INVALID {
            self.blocked.store(true, Ordering::Relaxed);
            tracing::error!(
                "{MAX_INVALID} requests were refused within 10 minutes, pausing REST requests before Discord blocks this IP address"
            );
        }
    }
}

impl Permit<'_> {
    /// Learns from an answer. Returns how long to wait if the request has to be repeated.
    pub fn finish(self, status: StatusCode, headers: &HeaderMap, body: &[u8]) -> Result<(), Limited> {
        let headers_seen = Headers::parse(headers);
        let now = Instant::now();
        let bucket = self.real_bucket(&headers_seen);
        let same = Arc::ptr_eq(&bucket, &self.bucket);
        lock(&bucket.state).update(&headers_seen, same.then_some(self.window), now);

        match status {
            StatusCode::UNAUTHORIZED => {
                self.limiter.refused.count();
                if !self.route.own_token {
                    self.limiter.unauthorized.fetch_add(1, Ordering::Relaxed);
                }
            }
            StatusCode::FORBIDDEN => self.limiter.refused.count(),
            StatusCode::TOO_MANY_REQUESTS => return Err(self.limited(&headers_seen, headers, body, &bucket, now)),
            _ if !self.route.own_token && self.limiter.unauthorized.load(Ordering::Relaxed) != 0 => {
                self.limiter.unauthorized.store(0, Ordering::Relaxed);
            }
            _ => {}
        }
        Ok(())
    }

    /// The bucket Discord named. Points the route at it for later requests.
    fn real_bucket(&self, headers: &Headers) -> Arc<Bucket> {
        let Some(name) = &headers.bucket else { return self.bucket.clone() };
        let discovering = self.bucket.name.get().is_none();
        let key = Key::Discord(name.clone(), self.route.major);
        let real = self.limiter.bucket(key, || {
            let bucket = if self.bucket.name.get().is_none_or(|known| known == name) {
                self.bucket.clone()
            } else {
                Bucket::new()
            };
            let _ = bucket.name.set(name.clone());
            bucket
        });
        if !Arc::ptr_eq(&real, &self.bucket) {
            let key = Key::Route(self.method.clone(), self.route.template.clone(), self.route.major);
            lock(self.limiter.shard(&key)).buckets.insert(key, real.clone());
            if discovering {
                // Only ever set on a bucket Discord has not named, so buckets cannot point in circles.
                let _ = self.bucket.moved.set(real.clone());
            }
        }
        real
    }

    fn limited(&self, seen: &Headers, headers: &HeaderMap, body: &[u8], bucket: &Bucket, now: Instant) -> Limited {
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Body {
            retry_after: f64,
            global: bool,
        }
        let parsed: Option<Body> = serde_json::from_slice(body).ok();
        let header = || headers.get("retry-after")?.to_str().ok()?.parse::<f64>().ok();
        let seconds = parsed.as_ref().map(|body| body.retry_after).filter(|&after| after > 0.0).or_else(header);
        let retry_after = seconds.and_then(wait).unwrap_or(Duration::from_secs(1));

        // An answer that is not JSON comes from Cloudflare and applies to the whole IP address.
        let global = seen.global || parsed.is_none_or(|body| body.global);
        if !seen.shared {
            self.limiter.refused.count();
        }
        if global {
            self.limiter.global.pause(now + retry_after);
        } else {
            lock(&bucket.state).paused_until = Some(now + retry_after);
        }
        tracing::warn!(method = %self.method, route = %self.route.template, ?retry_after, global, shared = seen.shared, "rate limited");
        Limited { retry_after, too_long: global && retry_after > MAX_GLOBAL_WAIT, global }
    }
}

/// Discord refused a request because of a rate limit. The limiter already knows about it.
pub(super) struct Limited {
    pub retry_after: Duration,
    /// Whether to give up instead of trying again.
    pub too_long: bool,
    /// Whether it is for all routes.
    global: bool,
}

/// The limit across all routes, in two atomics.
struct Global {
    epoch: Instant,
    /// Start of the current second in milliseconds since `epoch`, and requests sent in it.
    window: AtomicU64,
    paused_until: AtomicU64,
}

const COUNT_BITS: u32 = 8;

impl Global {
    fn new() -> Self {
        Self { epoch: Instant::now(), window: AtomicU64::new(0), paused_until: AtomicU64::new(0) }
    }

    fn millis(&self, at: Instant) -> u64 {
        at.saturating_duration_since(self.epoch).as_millis() as u64
    }

    fn pause(&self, until: Instant) {
        self.paused_until.fetch_max(self.millis(until), Ordering::Relaxed);
    }

    async fn acquire(&self, limit: u64) -> Result<(), HttpError> {
        loop {
            let now = self.millis(Instant::now());
            let paused = self.paused_until.load(Ordering::Relaxed);
            if paused > now {
                let wait = Duration::from_millis(paused - now);
                if wait > MAX_GLOBAL_WAIT {
                    return Err(HttpError::RateLimited(wait));
                }
                sleep_until(self.epoch + Duration::from_millis(paused)).await;
                continue;
            }
            let window = self.window.load(Ordering::Relaxed);
            let (start, count) = (window >> COUNT_BITS, window & ((1 << COUNT_BITS) - 1));
            let next = if now >= start + 1000 {
                (now << COUNT_BITS) | 1
            } else if count < limit {
                window + 1
            } else {
                sleep_until(self.epoch + Duration::from_millis(start + 1000)).await;
                continue;
            };
            if self.window.compare_exchange_weak(window, next, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use hyper::header::HeaderValue;
    use tokio::time::sleep;

    use super::*;

    fn limiter() -> RateLimiter {
        RateLimiter::new(None, MOST_WAITING)
    }

    impl RateLimiter {
        async fn normal<'a>(&'a self, method: &'a Method, route: &'a Route) -> Result<Permit<'a>, HttpError> {
            self.acquire(method, route, false).await
        }
    }

    const MESSAGES: &str = "/channels/{channel}/messages";

    fn route(template: &'static str, id: u64) -> Route {
        Route::new(template.into(), &[&id]).unwrap()
    }

    fn answer(bucket: &str, limit: u32, remaining: u32, reset_after: f64) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-ratelimit-bucket", bucket.to_owned()),
            ("x-ratelimit-limit", limit.to_string()),
            ("x-ratelimit-remaining", remaining.to_string()),
            ("x-ratelimit-reset-after", reset_after.to_string()),
        ] {
            headers.insert(name, HeaderValue::from_str(&value).unwrap());
        }
        headers
    }

    fn refused(scope: &'static str, retry_after: f64) -> (HeaderMap, Vec<u8>) {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-scope", HeaderValue::from_static(scope));
        (headers, format!(r#"{{"retry_after":{retry_after},"global":{}}}"#, scope == "global").into_bytes())
    }

    /// Discord's side of one bucket: a fixed window that starts with the first request.
    struct Server {
        limit: u32,
        window: Duration,
        state: Mutex<(Option<Instant>, u32)>,
        order: Mutex<Vec<u32>>,
    }

    impl Server {
        fn new(limit: u32, window: Duration) -> Self {
            Self { limit, window, state: Mutex::default(), order: Mutex::default() }
        }

        async fn handle(&self, id: u32) -> (StatusCode, HeaderMap) {
            sleep(Duration::from_millis(20)).await;
            let answer = {
                let now = Instant::now();
                let mut state = lock(&self.state);
                if state.0.is_none_or(|reset| reset <= now) {
                    *state = (Some(now + self.window), 0);
                }
                let reset_after = (state.0.unwrap() - now).as_secs_f64();
                if state.1 == self.limit {
                    (StatusCode::TOO_MANY_REQUESTS, answer("m", self.limit, 0, reset_after))
                } else {
                    state.1 += 1;
                    lock(&self.order).push(id);
                    (StatusCode::OK, answer("m", self.limit, self.limit - state.1, reset_after))
                }
            };
            sleep(Duration::from_millis(20)).await;
            answer
        }
    }

    async fn send(limiter: &RateLimiter, route: &Route, server: &Server, id: u32) -> StatusCode {
        let permit = limiter.normal(&Method::POST, route).await.unwrap();
        let (status, headers) = server.handle(id).await;
        let _ = permit.finish(status, &headers, b"");
        status
    }

    #[tokio::test(start_paused = true)]
    async fn many_requests_to_one_bucket_stay_in_order_and_in_the_limit() {
        let limiter = limiter();
        let server = Server::new(5, Duration::from_secs(2));
        let route = route(MESSAGES, 1);
        let started = Instant::now();
        let results = futures_util::future::join_all((0..200).map(|id| send(&limiter, &route, &server, id))).await;
        assert!(results.iter().all(|status| *status == StatusCode::OK));
        let order = lock(&server.order).clone();
        assert!(order.is_sorted(), "{order:?}");
        // 200 requests at 5 per 2 seconds need 39 resets. The limiter may lose the round trips, not more.
        let elapsed = started.elapsed().as_secs_f64();
        assert!((78.0..83.0).contains(&elapsed), "{elapsed}");
    }

    #[tokio::test(start_paused = true)]
    async fn bulk_work_lets_others_go_first() {
        let limiter = limiter();
        let server = Server::new(5, Duration::from_secs(2));
        let route = route(MESSAGES, 1);
        let bulk = futures_util::future::join_all((0..50).map(|id| {
            let (limiter, route, server) = (&limiter, &route, &server);
            async move {
                let permit = limiter.acquire(&Method::POST, route, true).await.unwrap();
                let (status, headers) = server.handle(id).await;
                let _ = permit.finish(status, &headers, b"");
            }
        }));
        let urgent = async {
            sleep(Duration::from_secs(5)).await;
            let started = Instant::now();
            futures_util::future::join_all((100..103).map(|id| send(&limiter, &route, &server, id))).await;
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        };
        tokio::join!(bulk, urgent);
        let order = lock(&server.order).clone();
        assert_eq!(order.len(), 53);
        let first = order.iter().position(|&id| id == 100).unwrap();
        assert_eq!(order.get(first..first + 3), Some(&[100, 101, 102][..]), "{order:?}");
        assert!(first < 20);
    }

    #[tokio::test(start_paused = true)]
    async fn bulk_work_leaves_room_in_the_global_limit() {
        let limiter = limiter();
        let bulk: Vec<_> = (0..45).map(|id| route(MESSAGES, id)).collect();
        let urgent = route(MESSAGES, 100);
        let started = Instant::now();
        let bulk = futures_util::future::join_all(bulk.iter().map(|route| limiter.acquire(&Method::POST, route, true)));
        let bulk = async {
            bulk.await;
            started.elapsed()
        };
        let urgent = async {
            sleep(Duration::from_millis(10)).await;
            let _permit = limiter.normal(&Method::POST, &urgent).await.unwrap();
            started.elapsed()
        };
        let (bulk, urgent) = tokio::join!(bulk, urgent);
        assert!(bulk >= Duration::from_secs(1) && urgent < Duration::from_millis(20), "{bulk:?} {urgent:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn one_request_at_a_time_until_the_bucket_is_known() {
        let limiter = limiter();
        let route = route(MESSAGES, 1);
        let first = limiter.normal(&Method::GET, &route).await.unwrap();
        let second = limiter.normal(&Method::GET, &route);
        tokio::pin!(second);
        assert!(tokio::time::timeout(Duration::from_secs(5), &mut second).await.is_err());
        first.finish(StatusCode::OK, &answer("a", 5, 4, 1.0), b"").ok().unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(1), second).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn absurd_times_are_ignored() {
        let limiter = limiter();
        let route = route(MESSAGES, 1);
        for time in [1e18, f64::INFINITY, f64::NAN, -1.0] {
            let permit = limiter.normal(&Method::GET, &route).await.unwrap();
            permit.finish(StatusCode::OK, &answer("a", 5, 0, time), b"").ok().unwrap();
        }
        let permit = limiter.normal(&Method::GET, &route).await.unwrap();
        let limited =
            permit.finish(StatusCode::TOO_MANY_REQUESTS, &answer("a", 5, 0, 1.0), br#"{ "retry_after": 1e18 }"#);
        assert_eq!(limited.err().unwrap().retry_after, Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_request_gives_its_slot_back() {
        let limiter = limiter();
        let route = route(MESSAGES, 1);
        drop(limiter.normal(&Method::GET, &route).await.unwrap());
        assert!(tokio::time::timeout(Duration::from_millis(1), limiter.normal(&Method::GET, &route)).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn routes_with_the_same_bucket_share_it() {
        let limiter = limiter();
        let (send, edit) = (route(MESSAGES, 1), route("/channels/{channel}/typing", 1));
        let other_channel = route("/channels/{channel}/typing", 2);
        for (route, remaining) in [(&send, 1), (&edit, 0)] {
            let permit = limiter.normal(&Method::POST, route).await.unwrap();
            permit.finish(StatusCode::OK, &answer("shared", 2, remaining, 3.0), b"").ok().unwrap();
        }
        let started = Instant::now();
        drop(limiter.normal(&Method::POST, &other_channel).await.unwrap());
        assert_eq!(started.elapsed(), Duration::ZERO);
        drop(limiter.normal(&Method::POST, &send).await.unwrap());
        assert!(started.elapsed() >= Duration::from_secs(3));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_holds_back_only_its_own_route() {
        let limiter = limiter();
        let (busy, free) = (route(MESSAGES, 1), route(MESSAGES, 2));
        for scope in ["user", "shared"] {
            let permit = limiter.normal(&Method::POST, &busy).await.unwrap();
            let (headers, body) = refused(scope, 4.0);
            let limited = permit.finish(StatusCode::TOO_MANY_REQUESTS, &headers, &body).unwrap_err();
            assert_eq!((limited.retry_after, limited.too_long), (Duration::from_secs(4), false));
            let started = Instant::now();
            drop(limiter.normal(&Method::POST, &free).await.unwrap());
            assert_eq!(started.elapsed(), Duration::ZERO);
            drop(limiter.normal(&Method::POST, &busy).await.unwrap());
            assert!(started.elapsed() >= Duration::from_secs(4));
        }
        // Shared limits are not the bot's fault and do not count towards the block.
        assert_eq!(lock(&limiter.refused.window).1, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_global_refusal_holds_back_everything_but_interactions() {
        let limiter = limiter();
        let any = route(MESSAGES, 1);
        let permit = limiter.normal(&Method::POST, &any).await.unwrap();
        let (headers, body) = refused("global", 2.0);
        assert!(permit.finish(StatusCode::TOO_MANY_REQUESTS, &headers, &body).is_err());

        let started = Instant::now();
        let callback = Route::new("/interactions/{id}/{token}/callback".into(), &[&1, &"t"]).unwrap();
        drop(limiter.normal(&Method::POST, &callback).await.unwrap());
        assert_eq!(started.elapsed(), Duration::ZERO);
        drop(limiter.normal(&Method::POST, &route(MESSAGES, 2)).await.unwrap());
        assert!(started.elapsed() >= Duration::from_secs(2));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cloudflare_block_fails_requests_instead_of_holding_them() {
        let limiter = limiter();
        let any = route(MESSAGES, 1);
        let permit = limiter.normal(&Method::POST, &any).await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("3000"));
        assert!(permit.finish(StatusCode::TOO_MANY_REQUESTS, &headers, b"error code: 1015").unwrap_err().too_long);
        assert!(matches!(limiter.normal(&Method::POST, &any).await, Err(HttpError::RateLimited(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_fifty_requests_start_per_second() {
        let limiter = limiter();
        let started = Instant::now();
        for id in 0..120 {
            drop(limiter.normal(&Method::GET, &route(MESSAGES, id)).await.unwrap());
        }
        assert_eq!(started.elapsed().as_secs(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_the_token_is_refused() {
        let limiter = limiter();
        let any = route(MESSAGES, 1);
        for _ in 0..MAX_UNAUTHORIZED {
            let permit = limiter.normal(&Method::GET, &any).await.unwrap();
            let _ = permit.finish(StatusCode::UNAUTHORIZED, &HeaderMap::new(), b"");
        }
        assert!(matches!(limiter.normal(&Method::GET, &any).await, Err(HttpError::InvalidToken)));
        let webhook = Route::new("/webhooks/{id}/{token}".into(), &[&1, &"t"]).unwrap();
        assert!(limiter.normal(&Method::GET, &webhook).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn pauses_before_discord_blocks_the_address() {
        let limiter = limiter();
        for _ in 0..MAX_INVALID {
            limiter.refused.count();
        }
        let any = route(MESSAGES, 1);
        assert!(matches!(limiter.normal(&Method::GET, &any).await, Err(HttpError::TooManyInvalidRequests)));
        tokio::time::advance(INVALID_WINDOW).await;
        assert!(limiter.normal(&Method::GET, &any).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn the_queue_of_a_bucket_is_bounded() {
        let limiter = limiter();
        let route = route(MESSAGES, 1);
        let _first = limiter.normal(&Method::GET, &route).await.unwrap();
        let waiting = futures_util::future::join_all((0..MOST_WAITING).map(|_| limiter.normal(&Method::GET, &route)));
        let one_more = async {
            sleep(Duration::from_millis(1)).await;
            limiter.normal(&Method::GET, &route).await
        };
        tokio::select! {
            _ = waiting => unreachable!("the first request never finishes"),
            result = one_more => assert!(matches!(result, Err(HttpError::QueueFull))),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn idle_buckets_are_dropped() {
        let limiter = limiter();
        for id in 0..20_000 {
            let route = route(MESSAGES, id);
            let permit = limiter.normal(&Method::GET, &route).await.unwrap();
            let _ = permit.finish(StatusCode::OK, &answer("m", 5, 4, 1.0), b"");
        }
        let kept: usize = limiter.shards.iter().map(|shard| lock(shard).buckets.len()).sum();
        assert!(kept < 3_000, "{kept}");
    }
}

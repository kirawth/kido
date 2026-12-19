//! Keeps requests inside Discord's rate limits.
//!
//! Every route starts with its own bucket that lets one request through at a time. The first answer
//! names the real bucket, and routes that share it are pointed at the same one. Requests wait in
//! the order they arrived. All state sits behind small sharded locks that are never held across an
//! `.await`, so a busy route does not slow the others.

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

const SHARDS: usize = 16;
/// Requests that may wait for one bucket. More fail at once, so memory stays bounded.
const MAX_WAITING: u32 = 2_000;
/// Requests Discord allows per second across all routes.
const GLOBAL_LIMIT: u64 = 50;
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
    /// Start of the current window and refused requests in it.
    invalid: Mutex<(Instant, u32)>,
    /// Whether there were too many. Keeps the lock out of the normal path.
    blocked: AtomicBool,
    unauthorized: AtomicU8,
}

struct Bucket {
    /// Lets requests in one by one, in the order they came.
    turn: Semaphore,
    waiting: AtomicU32,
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
            let reset_after = Duration::try_from_secs_f64(text("x-ratelimit-reset-after")?.parse().ok()?).ok()?;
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
struct Waiting<'a>(&'a AtomicU32);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            shards: std::array::from_fn(|_| Mutex::new(Shard { buckets: HashMap::new(), sweep_at: 64 })),
            hasher: RandomState::new(),
            global: Global::new(),
            invalid: Mutex::new((Instant::now(), 0)),
            blocked: AtomicBool::new(false),
            unauthorized: AtomicU8::new(0),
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

    /// Waits until a request may be sent.
    pub async fn acquire<'a>(&'a self, method: &'a Method, route: &'a Route) -> Result<Permit<'a>, HttpError> {
        self.check_invalid(route)?;
        let key = Key::Route(method.clone(), route.template.clone(), route.major);
        let mut bucket = self.bucket(key, Bucket::new);
        let window = 'bucket: loop {
            if let Some(shared) = bucket.moved.get() {
                bucket = shared.clone();
            }
            if bucket.waiting.fetch_add(1, Ordering::Relaxed) >= MAX_WAITING {
                bucket.waiting.fetch_sub(1, Ordering::Relaxed);
                return Err(HttpError::QueueFull);
            }
            let _waiting = Waiting(&bucket.waiting);
            // The semaphore is never closed, so this only returns once it is our turn.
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
            self.global.acquire().await?;
        }
        self.check_invalid(route)?;
        Ok(permit)
    }

    fn check_invalid(&self, route: &Route) -> Result<(), HttpError> {
        if !route.own_token && self.unauthorized.load(Ordering::Relaxed) >= MAX_UNAUTHORIZED {
            return Err(HttpError::InvalidToken);
        }
        if self.blocked.load(Ordering::Relaxed) {
            if lock(&self.invalid).0.elapsed() < INVALID_WINDOW {
                return Err(HttpError::TooManyInvalidRequests);
            }
            self.blocked.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    fn count_invalid(&self) {
        let mut invalid = lock(&self.invalid);
        if invalid.0.elapsed() >= INVALID_WINDOW {
            *invalid = (Instant::now(), 0);
        }
        invalid.1 += 1;
        if invalid.1 == MAX_INVALID {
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
                self.limiter.count_invalid();
                if !self.route.own_token {
                    self.limiter.unauthorized.fetch_add(1, Ordering::Relaxed);
                }
            }
            StatusCode::FORBIDDEN => self.limiter.count_invalid(),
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
        let retry_after = Duration::try_from_secs_f64(seconds.unwrap_or(1.0)).unwrap_or(Duration::from_secs(1));

        // An answer that is not JSON comes from Cloudflare and applies to the whole IP address.
        let global = seen.global || parsed.is_none_or(|body| body.global);
        if !seen.shared {
            self.limiter.count_invalid();
        }
        if global {
            self.limiter.global.pause(now + retry_after);
        } else {
            lock(&bucket.state).paused_until = Some(now + retry_after);
        }
        tracing::warn!(method = %self.method, route = %self.route.template, ?retry_after, global, shared = seen.shared, "rate limited");
        Limited { retry_after, too_long: global && retry_after > MAX_GLOBAL_WAIT }
    }
}

/// Discord refused a request because of a rate limit. The limiter already knows about it.
pub(super) struct Limited {
    pub retry_after: Duration,
    /// Whether to give up instead of trying again.
    pub too_long: bool,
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

    async fn acquire(&self) -> Result<(), HttpError> {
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
            } else if count < GLOBAL_LIMIT {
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

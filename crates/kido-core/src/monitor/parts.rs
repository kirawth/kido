//! What a handler spends its time on.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;
use tracing::Instrument;

tokio::task_local! {
    /// Of the handler that runs in this task.
    static MEASURED: Arc<Mutex<Measured>>;
}

/// The time of one handler. Things that run at the same time both count, so the parts can add up to more than it took.
#[derive(Clone, Debug)]
pub(crate) struct Measured {
    started: Instant,
    /// Time in collectors, which is not the bot's fault.
    pub waited: Duration,
    /// Middleware and the other checks.
    checks: Option<Duration>,
    requests: u32,
    requesting: Duration,
    /// Time in which requests were held back because of a rate limit.
    limited: Duration,
    slowest: Option<(String, Duration)>,
    /// What [`timed`] measured.
    own: Vec<(&'static str, Duration)>,
}

impl std::fmt::Display for Measured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "checks {}", short(self.checks.unwrap_or_default()))?;
        write!(f, ", {} requests {}", self.requests, short(self.requesting))?;
        if let Some((route, time)) = self.slowest.as_ref().filter(|_| self.requests > 1) {
            write!(f, " (slowest {route} {})", short(*time))?;
        } else if let Some((route, _)) = &self.slowest {
            write!(f, " ({route})")?;
        }
        if self.limited >= Duration::from_millis(1) {
            write!(f, ", rate limits {}", short(self.limited))?;
        }
        for (name, time) in &self.own {
            write!(f, ", {name} {}", short(*time))?;
        }
        if !self.waited.is_zero() {
            write!(f, ", waiting for users {} (not counted)", short(self.waited))?;
        }
        Ok(())
    }
}

fn short(time: Duration) -> String {
    if time < Duration::from_secs(1) {
        format!("{} ms", time.as_millis())
    } else {
        format!("{:.1} s", time.as_secs_f64())
    }
}

/// Runs a handler and measures its parts.
pub(crate) async fn measure<T>(handler: impl Future<Output = T>) -> (T, Measured) {
    let measured = Measured {
        started: Instant::now(),
        waited: Duration::ZERO,
        checks: None,
        requests: 0,
        requesting: Duration::ZERO,
        limited: Duration::ZERO,
        slowest: None,
        own: Vec::new(),
    };
    let measured = Arc::new(Mutex::new(measured));
    let result = MEASURED.scope(measured.clone(), handler).await;
    let measured = measured.lock().unwrap_or_else(PoisonError::into_inner).clone();
    (result, measured)
}

/// Changes the numbers of the handler in this task, if there is one.
fn note(change: impl FnOnce(&mut Measured)) {
    // Outside of a handler, nobody wants to know.
    let _ = MEASURED.try_with(|measured| change(&mut measured.lock().unwrap_or_else(PoisonError::into_inner)));
}

/// The checks let the handler run.
pub(crate) fn began() {
    note(|measured| measured.checks = Some(measured.started.elapsed()));
}

/// A request was sent.
pub(crate) fn requested(method: &hyper::Method, route: &str, took: Duration) {
    note(|measured| {
        measured.requests += 1;
        measured.requesting += took;
        if measured.slowest.as_ref().is_none_or(|(_, slowest)| took > *slowest) {
            measured.slowest = Some((format!("{method} {route}"), took));
        }
    });
}

/// A request had to wait for a rate limit.
pub(crate) fn limited(waited: Duration) {
    note(|measured| measured.limited += waited);
}

/// A collector waited for somebody to do something.
pub(crate) fn waited_for_users(waited: Duration) {
    note(|measured| measured.waited += waited);
}

/// Measures a part of a handler, such as a query, so that the warning about a slow command can name it. It is a span
/// of [`tracing`] too, with the name `part`.
///
/// Kido measures its own parts itself: checks, requests and rate limits.
///
/// ```
/// # async fn query() -> u32 { 5 }
/// # async fn example() {
/// let tickets = kido_core::monitor::timed("database", query()).await;
/// # }
/// ```
pub async fn timed<T>(name: &'static str, part: impl Future<Output = T>) -> T {
    let started = Instant::now();
    let result = part.instrument(tracing::info_span!("part", name)).await;
    let took = started.elapsed();
    note(|measured| match measured.own.iter_mut().find(|(known, _)| *known == name) {
        Some((_, time)) => *time += took,
        None => measured.own.push((name, took)),
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn parts_of_a_handler_are_added_up() {
        let wait = |time| tokio::time::sleep(Duration::from_millis(time));
        let ((), measured) = measure(async {
            wait(5).await;
            began();
            timed("database", wait(1200)).await;
            timed("pictures", wait(30)).await;
            timed("database", wait(300)).await;
            requested(&hyper::Method::GET, "/users/{user_id}", Duration::from_millis(80));
            requested(&hyper::Method::POST, "/a", Duration::from_millis(20));
            limited(Duration::from_secs(2));
            waited_for_users(Duration::from_secs(9));
        })
        .await;
        assert_eq!(
            measured.to_string(),
            "checks 5 ms, 2 requests 100 ms (slowest GET /users/{user_id} 80 ms), rate limits 2.0 s, database 1.5 s, \
             pictures 30 ms, waiting for users 9.0 s (not counted)"
        );
        // Outside of a handler it only runs.
        assert_eq!(timed("nothing", async { 3 }).await, 3);
    }
}

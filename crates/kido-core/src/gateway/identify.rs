use std::sync::Mutex as SyncMutex;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Instant, sleep, sleep_until};

use crate::cluster::{AnyHub, Window};
use crate::model::SessionStartLimit;

/// Time between two identifies with the same key, with some room for the network.
const SPACING: Duration = Duration::from_millis(5_250);
/// How long Discord counts session starts.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Keeps identifies inside Discord's limits. All shards of a bot share one.
///
/// Going over the daily limit makes Discord reset the bot token, so shards wait instead.
pub(super) struct IdentifyQueue {
    /// Where the processes of a cluster count together.
    hub: Option<Arc<dyn AnyHub>>,
    /// When each `shard % max_concurrency` key may identify next.
    keys: Vec<Mutex<Instant>>,
    daily: SyncMutex<Daily>,
}

struct Daily {
    total: u32,
    remaining: u32,
    resets_at: Instant,
}

impl IdentifyQueue {
    pub fn new(limit: &SessionStartLimit, hub: Option<Arc<dyn AnyHub>>) -> Self {
        let now = Instant::now();
        Self {
            hub,
            keys: (0..limit.max_concurrency.max(1)).map(|_| Mutex::new(now)).collect(),
            daily: SyncMutex::new(Daily {
                total: limit.total.max(1),
                remaining: limit.remaining,
                resets_at: now + Duration::from_millis(limit.reset_after.into()),
            }),
        }
    }

    /// How many shards may identify at the same time.
    pub fn at_once(&self) -> u32 {
        self.keys.len() as u32
    }

    /// Waits until a shard may identify. The payload has to be sent right after.
    pub async fn wait(&self, shard: u32) {
        let Some(key) = self.keys.get(shard as usize % self.keys.len()) else { return };
        let mut next = key.lock().await;
        while let Some(resets_at) = self.take_session() {
            tracing::warn!(shard, wait = ?resets_at - Instant::now(), "no session starts left today, waiting for the reset");
            sleep_until(resets_at).await;
        }
        sleep_until(*next).await;
        if let Some(hub) = &self.hub {
            self.wait_for_others(&**hub, shard).await;
        }
        *next = Instant::now() + SPACING;
    }

    /// Without the hub nobody knows how many sessions the others start, so this waits until it is back.
    async fn wait_for_others(&self, hub: &dyn AnyHub, shard: u32) {
        loop {
            let (starts, resets_in) = {
                let daily = self.daily.lock().unwrap_or_else(PoisonError::into_inner);
                // This process has already taken its own.
                (daily.remaining + 1, daily.resets_at.saturating_duration_since(Instant::now()))
            };
            let key = shard as usize % self.keys.len();
            let windows = vec![
                Window::new(format!("identify:{key}"), 1, SPACING),
                Window::new("identify:day", starts, resets_in),
            ];
            match hub.take(windows).await {
                Ok(Duration::ZERO) => return,
                Ok(wait) => sleep(wait).await,
                Err(error) => {
                    tracing::warn!(shard, %error, "cannot start a session now");
                    sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    /// Uses one session start. Returns when to try again if there is none left.
    fn take_session(&self) -> Option<Instant> {
        let mut daily = self.daily.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if daily.resets_at <= now {
            daily.remaining = daily.total;
            daily.resets_at = now + DAY;
        }
        if daily.remaining == 0 {
            return Some(daily.resets_at);
        }
        daily.remaining -= 1;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(max_concurrency: u32, remaining: u32) -> IdentifyQueue {
        let mut limit = SessionStartLimit::default();
        (limit.max_concurrency, limit.total, limit.remaining, limit.reset_after) =
            (max_concurrency, 1000, remaining, 60_000);
        IdentifyQueue::new(&limit, None)
    }

    #[tokio::test(start_paused = true)]
    async fn shards_with_the_same_key_take_turns() {
        let queue = queue(2, 100);
        let started = Instant::now();
        let at = |shard| {
            let queue = &queue;
            async move {
                queue.wait(shard).await;
                started.elapsed().as_secs()
            }
        };
        assert_eq!(tokio::join!(at(0), at(1), at(2), at(3), at(4)), (0, 0, 5, 5, 10));
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_the_daily_reset() {
        let queue = queue(1, 1);
        let started = Instant::now();
        queue.wait(0).await;
        queue.wait(0).await;
        assert_eq!(started.elapsed().as_secs(), 60);
    }
}

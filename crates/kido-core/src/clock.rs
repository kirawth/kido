//! The time that a bot goes by, which a test can turn forward.
//!
//! [`schedule`](crate::schedule), [`jobs`](crate::jobs) and [`Client::clock`](crate::client::Client::clock) use it.
//!
//! ```
//! use std::time::Duration;
//!
//! use kido_core::client::Client;
//! use kido_core::clock::Clock;
//! use kido_core::model::Timestamp;
//!
//! let clock = Clock::manual(Timestamp::from_secs(1_800_000_000));
//! let bot = Client::builder("token").clock(clock.clone());
//! // A month later:
//! clock.advance(Duration::from_secs(30 * 24 * 60 * 60));
//! ```

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::sleep;

use crate::model::Timestamp;

/// Tells the time. Clones of a manual clock all show the same.
#[derive(Clone, Debug, Default)]
pub struct Clock(Option<Arc<watch::Sender<Timestamp>>>);

impl Clock {
    /// The clock of the computer, which every bot has unless you give it another one.
    pub fn system() -> Self {
        Self(None)
    }

    /// A clock for tests, which stands still until [`advance`](Self::advance) moves it.
    pub fn manual(start: Timestamp) -> Self {
        Self(Some(Arc::new(watch::Sender::new(start))))
    }

    /// The time now.
    pub fn now(&self) -> Timestamp {
        match &self.0 {
            Some(manual) => *manual.borrow(),
            None => Timestamp::now(),
        }
    }

    /// Turns a manual clock forward. Nobody can do that with the clock of the computer, so it stays as it is.
    pub fn advance(&self, time: Duration) {
        if let Some(manual) = &self.0 {
            manual.send_modify(|now| *now = *now + time);
        }
    }

    /// Waits until this time has come.
    pub async fn sleep_until(&self, until: Timestamp) {
        /// Somebody may set the clock of the computer.
        const LONGEST: Duration = Duration::from_secs(60);

        if let Some(manual) = &self.0 {
            // The sender is right here, so there is always an answer.
            let _ = manual.subscribe().wait_for(|now| *now >= until).await;
            return;
        }
        while let left @ 1.. = until.as_millis() - Timestamp::now().as_millis() {
            sleep(Duration::from_millis(left.unsigned_abs()).min(LONGEST)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_manual_clock_only_goes_when_told() {
        let clock = Clock::manual(Timestamp::from_secs(100));
        let day = Duration::from_secs(24 * 60 * 60);
        let waiting = tokio::spawn({
            let clock = clock.clone();
            async move { clock.sleep_until(Timestamp::from_secs(100) + day).await }
        });
        clock.advance(day / 2);
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        clock.advance(day / 2);
        waiting.await.unwrap();
        assert_eq!(clock.now(), Timestamp::from_secs(100) + day);
    }
}

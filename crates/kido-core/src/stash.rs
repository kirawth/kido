//! Values that are too large for a custom ID.
//!
//! A custom ID has 100 characters. [`Client::stash`] stores a value and returns a short key for it, which fits
//! in a button. The key is random, so nobody can guess the one of somebody else.
//!
//! ```
//! use std::time::Duration;
//!
//! use kido_core::Result;
//! use kido_core::context::BaseContext;
//! use kido_core::stash::Stashed;
//! # use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct Search {
//!     words: Vec<String>,
//! }
//!
//! async fn example(ctx: &BaseContext<()>, search: Search) -> Result {
//!     let key: Stashed<Search> = ctx.client().stash(&search, Duration::from_secs(3600)).await?;
//!     // Use it as a field of a component, and read it after the click:
//!     let search = key.load(ctx.client()).await?;
//!     # let _ = search;
//!     Ok(())
//! }
//! ```
//!
//! Values are kept in memory, and are gone after a restart. [`ClientBuilder::stash`] keeps them somewhere
//! else, such as in Redis.
//!
//! [`ClientBuilder::stash`]: crate::client::ClientBuilder::stash

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::client::Client;
use crate::{BoxFuture, Result};

/// Where values are kept, such as in Redis through `kido-redis` or in your own database.
pub trait StashStore: Send + Sync + 'static {
    /// Keeps a text for some time.
    fn put(&self, key: &str, text: String, time: Duration) -> impl Future<Output = Result> + Send;
    /// Finds it again. `None` if its time is over.
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<String>>> + Send;
    /// Forgets it. Unknown keys are no error.
    fn remove(&self, key: &str) -> impl Future<Output = Result> + Send;
}

/// A [`StashStore`] behind a pointer.
pub(crate) trait AnyStash: Send + Sync {
    fn put<'a>(&'a self, key: &'a str, text: String, time: Duration) -> BoxFuture<'a, Result>;
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<String>>>;
    fn remove<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result>;
}

impl<T: StashStore> AnyStash for T {
    fn put<'a>(&'a self, key: &'a str, text: String, time: Duration) -> BoxFuture<'a, Result> {
        Box::pin(StashStore::put(self, key, text, time))
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(StashStore::get(self, key))
    }

    fn remove<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result> {
        Box::pin(StashStore::remove(self, key))
    }
}

/// Characters of a key: 15 random bytes.
const KEY: usize = 20;

/// The key of a value from [`Client::stash`]. It can be a field of a component or modal.
pub struct Stashed<T> {
    key: Box<str>,
    value: PhantomData<fn() -> T>,
}

impl<T> Clone for Stashed<T> {
    fn clone(&self) -> Self {
        Self { key: self.key.clone(), value: PhantomData }
    }
}

impl<T> fmt::Debug for Stashed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Stashed(..)")
    }
}

impl<T> fmt::Display for Stashed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key)
    }
}

/// The text is not a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("this is not the key of a stashed value")]
pub struct NotAKey;

impl<T> FromStr for Stashed<T> {
    type Err = NotAKey;

    fn from_str(text: &str) -> Result<Self, NotAKey> {
        let allowed = |char: char| char.is_ascii_alphanumeric() || "-_".contains(char);
        if text.len() != KEY || !text.chars().all(allowed) {
            return Err(NotAKey);
        }
        Ok(Self { key: text.into(), value: PhantomData })
    }
}

impl<T: DeserializeOwned> Stashed<T> {
    /// Reads the value. `None` if its time is over, or if it has another shape since an update of the bot.
    pub async fn load<S>(&self, client: &Client<S>) -> Result<Option<T>> {
        let text = client.stashed().get(&self.key).await?;
        Ok(text.and_then(|text| {
            serde_json::from_str(&text)
                .inspect_err(|error| tracing::debug!(%error, "a stashed value does not fit its type anymore"))
                .ok()
        }))
    }

    /// Forgets the value.
    pub async fn remove<S>(&self, client: &Client<S>) -> Result {
        client.stashed().remove(&self.key).await
    }
}

impl<S> Client<S> {
    /// Stores a value for some time and returns a short key, which fits in a custom ID. See [`stash`](crate::stash).
    pub async fn stash<T: Serialize + Sync>(&self, value: &T, time: Duration) -> Result<Stashed<T>> {
        let mut random = [0; KEY / 4 * 3];
        SystemRandom::new().fill(&mut random).map_err(|_| "the system has no random numbers")?;
        let key = URL_SAFE_NO_PAD.encode(random);
        self.stashed().put(&key, serde_json::to_string(value)?, time).await?;
        Ok(Stashed { key: key.into(), value: PhantomData })
    }
}

/// Keeps values in memory, which is the default.
#[derive(Debug, Default)]
pub struct InMemoryStash(Mutex<Entries>);

#[derive(Debug, Default)]
struct Entries {
    values: HashMap<String, (Instant, String)>,
    sweep_at: usize,
}

impl StashStore for InMemoryStash {
    async fn put(&self, key: &str, text: String, time: Duration) -> Result {
        let now = Instant::now();
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.values.len() >= entries.sweep_at {
            entries.values.retain(|_, (until, _)| *until > now);
            entries.sweep_at = (entries.values.len() * 2).max(256);
        }
        entries.values.insert(key.to_owned(), (now + time, text));
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<String>> {
        let entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(entries.values.get(key).filter(|(until, _)| *until > Instant::now()).map(|(_, text)| text.clone()))
    }

    async fn remove(&self, key: &str) -> Result {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).values.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn forgets_in_time() {
        let stash = InMemoryStash::default();
        for key in 0..2_000 {
            StashStore::put(&stash, &key.to_string(), "x".into(), Duration::from_secs(10)).await.unwrap();
            tokio::time::advance(Duration::from_millis(100)).await;
        }
        assert_eq!(StashStore::get(&stash, "1999").await.unwrap().as_deref(), Some("x"));
        assert_eq!(StashStore::get(&stash, "1800").await.unwrap(), None);
        assert!(stash.0.lock().unwrap().values.len() < 400);
        StashStore::remove(&stash, "1999").await.unwrap();
        assert_eq!(StashStore::get(&stash, "1999").await.unwrap(), None);
    }

    #[test]
    fn keys_are_checked() {
        assert!("abcdefghij0123456-_9".parse::<Stashed<u8>>().is_ok());
        for text in ["", "short", "abcdefghij0123456:*9", "abcdefghij0123456-_99"] {
            assert_eq!(text.parse::<Stashed<u8>>().unwrap_err(), NotAKey);
        }
    }
}

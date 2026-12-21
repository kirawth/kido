//! Keeps the cache of a [kido](https://docs.rs/kido) bot in Redis, so that it survives restarts and
//! several processes can read it.
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use kido_core::cache::{Caching, Policy};
//! use kido_core::model::{Channel, Guild};
//! use kido_redis::RedisCache;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let redis = RedisCache::connect("redis://127.0.0.1").await?.prefix("mybot");
//! let day = Policy::new().ttl(Duration::from_secs(24 * 60 * 60));
//! let caching = Caching::new(redis).keep::<Guild>(day).keep::<Channel>(day);
//! # Ok(()) }
//! ```
//!
//! # When Redis is gone
//!
//! The bot goes on. Nothing is found in the cache until Redis is back, and a warning says so in the
//! log. Changes that could not be written would leave old entries behind, so the guilds and channels
//! they belong to are cleared once Redis answers again.
//!
//! # What it needs
//!
//! Redis 6 or later, or Valkey. Redis Cluster is not supported. Entries are stored as JSON under
//! `<prefix>:<type>:`. The type is the full path of the projection, so renaming or moving it leaves the
//! old entries behind, and so does adding or removing both the limit and the time of its policy.
//! Entries without a time stay until something deletes them.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod link;
mod store;

use std::sync::Arc;

use kido_core::cache::{Cache, Policy, Projection};
use link::Link;
pub use redis::RedisError;
pub use store::RedisStore;

/// A connection to Redis that stores can be opened on.
#[derive(Clone, Debug)]
pub struct RedisCache {
    link: Link,
    prefix: Arc<str>,
}

impl RedisCache {
    /// Connects to an address like `redis://user:password@host:6379/0`. With the feature `tls`,
    /// `rediss://` encrypts the connection.
    ///
    /// Only an address that makes no sense is an error. If Redis cannot be reached, the cache is empty
    /// until it can.
    pub async fn connect(address: &str) -> Result<Self, RedisError> {
        Ok(Self { link: Link::connect(address).await?, prefix: "kido".into() })
    }

    /// Starts all keys with this instead of `kido`. Bots that share a Redis need different prefixes.
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<Arc<str>>) -> Self {
        self.prefix = prefix.into();
        self
    }
}

impl Cache for RedisCache {
    type Store<P: Projection> = RedisStore<P>;

    fn open<P: Projection>(&self, policy: Policy) -> RedisStore<P> {
        RedisStore::new(self.link.clone(), &self.prefix, policy)
    }
}

//! Keeps the cache of a [kido](https://docs.rs/kido) bot in Redis, so that it survives restarts, and lets
//! several processes run one bot together.
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use kido_core::cache::{Caching, Policy};
//! use kido_core::model::{Channel, Guild};
//! use kido_redis::Redis;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let redis = Redis::connect("redis://127.0.0.1").await?.prefix("mybot");
//! let day = Policy::new().ttl(Duration::from_secs(24 * 60 * 60));
//! let caching = Caching::new(redis).keep::<Guild>(day).keep::<Channel>(day);
//! # Ok(()) }
//! ```
//!
//! [`Redis`] is also a [`Hub`](kido_core::cluster::Hub), the place where the processes of a bot meet. See
//! [`kido_core::cluster`] for what they do together:
//!
//! ```no_run
//! use kido_core::client::Client;
//! use kido_core::cluster::Cluster;
//! use kido_redis::Redis;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
//! let redis = Redis::connect("redis://127.0.0.1").await?.prefix("mybot");
//! Client::builder("token").cluster(Cluster::new(redis)).run().await
//! # }
//! ```
//!
//! It can also count [cooldowns](kido_core::cooldown), with
//! [`ClientBuilder::cooldowns`](kido_core::client::ClientBuilder::cooldowns), and remember which commands are
//! [switched off](kido_core::switches), [stashed values](kido_core::stash), and the tasks, jobs and settings of the
//! [storage](kido_core::storage).
//!
//! # When Redis is gone
//!
//! The bot goes on, without cooldowns. Nothing is found in the cache until Redis is back, and a warning says so in the
//! log. Changes that could not be written would leave old entries behind, so the guilds and channels
//! they belong to are cleared once Redis answers again.
//!
//! # What it needs
//!
//! Redis 6 or later, or Valkey. Redis Cluster is not supported, and [`Redis::connect`] says so. Entries are stored in a compact format of their own under
//! `<prefix>:<type>:`. The type is the full path of the projection, so renaming or moving it leaves the
//! old entries behind, and so does adding or removing both the limit and the time of its policy.
//! Entries without a time stay until something deletes them.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod compact;
mod cooldown;
mod hub;
mod link;
mod names;
mod near;
mod stash;
mod storage;
mod store;
mod switches;

use std::sync::Arc;
use std::time::Duration;

use kido_core::cache::{Cache, Policy, Projection};
use link::Link;
use near::Held;
pub use redis::RedisError;
pub use store::RedisStore;

/// A connection to Redis, for [`Caching`](kido_core::cache::Caching) and
/// [`Cluster`](kido_core::cluster::Cluster). Clones share it.
#[derive(Clone, Debug)]
pub struct Redis {
    link: Link,
    prefix: Arc<str>,
    held: Option<Held>,
}

impl Redis {
    /// Connects to an address like `redis://user:password@host:6379/0`. With the feature `tls`,
    /// `rediss://` encrypts the connection.
    ///
    /// An address that makes no sense is an error, and so is one of a Redis Cluster or a Redis Sentinel. If Redis
    /// cannot be reached, the cache is empty until it can.
    pub async fn connect(address: &str) -> Result<Self, RedisError> {
        Ok(Self { link: Link::connect(address).await?, prefix: "kido".into(), held: None })
    }

    /// Starts all keys with this instead of `kido`. Bots that share a Redis need different prefixes.
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<Arc<str>>) -> Self {
        self.prefix = prefix.into();
        self.held = self.held.map(|held| held.with_prefix(&self.prefix));
        self
    }

    /// Holds what the bot reads from the cache in its memory for some time, so that reading it again takes well under
    /// a microsecond instead of a way to Redis and back. A few seconds are enough for most of it.
    ///
    /// If another process changes an entry, it tells this one. Should that message get lost, what you read is at most
    /// this much older than what is in Redis. Entries with a limit are not held, nor those with a ttl of less than ten
    /// times as long.
    ///
    /// Call it inside of a Tokio runtime, like [`connect`](Self::connect).
    #[must_use]
    pub fn near(mut self, time: Duration) -> Self {
        self.held = Some(Held::new(time, &self.prefix));
        self
    }
}

/// The name of [`Redis`] before version 2.
#[deprecated(since = "2.0.0", note = "it is called `Redis` now")]
pub type RedisCache = Redis;

impl Cache for Redis {
    type Store<P: Projection> = RedisStore<P>;

    fn open<P: Projection>(&self, policy: Policy) -> RedisStore<P> {
        RedisStore::new(self.link.clone(), &self.prefix, policy, self.held.as_ref())
    }
}

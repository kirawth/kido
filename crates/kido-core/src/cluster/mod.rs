//! Several processes that run one bot together.
//!
//! The processes meet in a [`Hub`], which is Redis with the `kido-redis` crate. Every process gets the
//! same settings and can start and stop at any time:
//!
//! ```ignore
//! let redis = Redis::connect("redis://127.0.0.1").await?.prefix("mybot");
//! Client::builder(token).cluster(Cluster::new(redis)).command::<Ban>().run().await
//! ```
//!
//! - **Shards** are spread evenly over the processes. When one stops, the others take its shards over and
//!   continue their sessions, so no event is lost. When one is killed, that happens after the
//!   [lease](Cluster::lease). Events from the last two seconds before that can come twice. Handlers
//!   that had run or waited for longer are cut off.
//! - **Identifies** and **REST requests** of all processes together stay inside Discord's limits. Answers
//!   to interactions and webhooks have limits of their own and are counted in each process.
//! - **The cache** should be in Redis too. A process that takes over a session does not get its guilds
//!   again, so an [`InMemory`](crate::cache::InMemory) cache starts out empty there.
//! - [`Peers`] shows the other processes and sends them messages.
//!
//! A collector waits in its own process. That works for clicks in guilds, whose events always come to the
//! process with the guild's shard, but not for a [`webhook endpoint`](crate::endpoint) behind a load
//! balancer.
//!
//! If the hub cannot be reached, the processes go on with the shards they have. Only new sessions wait for
//! it, because starting too many makes Discord reset the bot token.
//!
//! What the processes tell each other is signed with the bot token, so access to the hub is not enough to
//! give the bot orders.

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod hub;
mod peers;
mod seal;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

pub(crate) use hub::AnyHub;
pub use hub::{Entry, Hub, HubError, Lease, Window};
pub(crate) use peers::{About, Listener, Task, read};
pub use peers::{AskError, Peers, Process, Question};
pub(crate) use seal::Seal;

/// How this process works together with others. Pass it to
/// [`ClientBuilder::cluster`](crate::client::ClientBuilder::cluster).
#[derive(Clone)]
#[must_use = "pass it to `ClientBuilder::cluster`"]
pub struct Cluster {
    pub(crate) hub: Arc<dyn AnyHub>,
    pub(crate) most: u32,
    pub(crate) lease: Duration,
}

impl fmt::Debug for Cluster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cluster").field("max_shards", &self.most).field("lease", &self.lease).finish_non_exhaustive()
    }
}

impl Cluster {
    /// Joins the processes that use the same hub.
    pub fn new(hub: impl Hub) -> Self {
        Self { hub: Arc::new(hub), most: u32::MAX, lease: Duration::from_secs(10) }
    }

    /// The most shards this process runs, for example because of its memory. If all processes together
    /// cannot run every shard, some of the bot's guilds get no events, and a warning says so.
    pub fn max_shards(mut self, shards: u32) -> Self {
        self.most = shards;
        self
    }

    /// How long a process may be silent before the others take over its shards, 10 seconds by default. At
    /// least one second.
    pub fn lease(mut self, lease: Duration) -> Self {
        self.lease = lease.max(Duration::from_secs(1));
        self
    }
}

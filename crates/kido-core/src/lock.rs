//! Something that only one may do at a time, in all processes of the bot.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::handler::State;
//!
//! async fn import<S: State>(client: &Client<S>) -> Result {
//!     let Some(lock) = client.try_lock("import").await? else {
//!         return Err("an import is running already".into());
//!     };
//!     // Read and write without anybody else doing the same.
//!     lock.release().await;
//!     Ok(())
//! }
//! ```
//!
//! For a command that should run once at a time, there is the middleware [`Alone`](crate::middleware::Alone).

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::client::Client;
use crate::cluster::{AnyHub, Entry, HubError, Lease};
use crate::schedule::new_id;

/// How long a lock stays if its process dies.
const LEASE: Duration = Duration::from_secs(15);

/// The locks of this process.
#[derive(Clone, Default)]
pub(crate) struct Locks(Arc<Mutex<HashSet<String>>>);

impl Locks {
    fn take(&self, name: &str) -> Option<Local> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.insert(name.to_owned()).then(|| Local { locks: self.clone(), name: name.to_owned() })
    }
}

/// Frees the name when it is dropped.
struct Local {
    locks: Locks,
    name: String,
}

impl Drop for Local {
    fn drop(&mut self) {
        self.locks.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.name);
    }
}

/// A name that nobody else has now, from [`Client::lock`]. Dropping it gives the name back.
#[must_use = "the lock ends when this is dropped"]
pub struct Lock {
    local: Local,
    shared: Option<SharedLock>,
}

struct SharedLock {
    hub: Arc<dyn AnyHub>,
    lease: Lease,
    key: String,
    lost: watch::Receiver<bool>,
    keeper: JoinHandle<()>,
}

impl fmt::Debug for Lock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lock").field("name", &self.local.name).finish_non_exhaustive()
    }
}

impl SharedLock {
    fn give_up(self) -> impl Future<Output = ()> + Send + 'static {
        self.keeper.abort();
        async move {
            // If this fails, the lease ends by itself.
            let _ = self.hub.release(self.lease, vec![Entry::new(self.key, None)]).await;
        }
    }
}

impl Lock {
    /// Gives the name back, and waits until others can have it.
    pub async fn release(mut self) {
        if let Some(shared) = self.shared.take() {
            shared.give_up().await;
        }
    }

    /// Ends if another process may have the name now, because this one could not reach the hub of the cluster for
    /// too long. Use it with `tokio::select!` for work that must not go on then.
    pub async fn lost(&self) {
        match &self.shared {
            Some(shared) => drop(shared.lost.clone().wait_for(|&lost| lost).await),
            None => std::future::pending().await,
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Dropping is not async, so a task of its own says it.
        if let (Some(shared), Ok(runtime)) = (self.shared.take(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(shared.give_up());
        }
    }
}

/// Extends the lease until it is lost.
async fn keep(hub: Arc<dyn AnyHub>, lease: Lease, key: String, lost: watch::Sender<bool>) {
    let mut sure_until = Instant::now() + LEASE;
    while Instant::now() < sure_until {
        sleep(LEASE / 5).await;
        let now = Instant::now();
        match hub.renew(lease.clone(), vec![Entry::new(key.clone(), None)]).await {
            Ok(taken) if taken.is_empty() => sure_until = now + LEASE,
            Ok(_) => break,
            Err(error) => tracing::warn!(%error, "could not extend a lock"),
        }
    }
    lost.send_replace(true);
}

impl<S> Client<S> {
    /// Takes a name for this process. `None` if somebody has it, here or in another process of the
    /// [`cluster`](crate::cluster).
    pub async fn try_lock(&self, name: &str) -> Result<Option<Lock>, HubError> {
        let Some(local) = self.shared().locks.take(name) else { return Ok(None) };
        let Some(peers) = self.peers() else { return Ok(Some(Lock { local, shared: None })) };
        let (hub, key) = (peers.hub(), format!("lock:{name}"));
        // A new owner each time. Otherwise, a late release could free a lock that was taken again.
        let lease = Lease::new(new_id(), LEASE, Duration::ZERO);
        if hub.claim(lease.clone(), vec![key.clone()], 1).await?.is_empty() {
            return Ok(None);
        }
        let (sender, lost) = watch::channel(false);
        let keeper = tokio::spawn(keep(hub.clone(), lease.clone(), key.clone(), sender));
        Ok(Some(Lock { local, shared: Some(SharedLock { hub, lease, key, lost, keeper }) }))
    }

    /// Like [`try_lock`](Self::try_lock), and waits until the name is free.
    pub async fn lock(&self, name: &str) -> Result<Lock, HubError> {
        loop {
            if let Some(lock) = self.try_lock(name).await? {
                return Ok(lock);
            }
            sleep(Duration::from_millis(fastrand::u64(100..300))).await;
        }
    }
}

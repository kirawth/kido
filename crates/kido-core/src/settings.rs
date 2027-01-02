//! Settings that each server has for itself.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::model::{ChannelId, GuildId};
//! use kido_core::settings::Settings;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Clone, Default, Serialize, Deserialize)]
//! #[serde(default)]
//! struct Config {
//!     log: Option<ChannelId>,
//!     greet: bool,
//! }
//!
//! impl Settings for Config {
//!     const NAME: &'static str = "config";
//! }
//!
//! async fn example(client: &Client, guild: GuildId, channel: ChannelId) -> Result {
//!     let config = client.settings::<Config>(guild).await?;
//!     if config.log.is_none() {
//!         client.change_settings::<Config>(guild, |config| config.log = Some(channel)).await?;
//!     }
//!     Ok(())
//! }
//! ```
//!
//! They are in the [`storage`](crate::storage) as JSON. What was read stays in memory for some minutes, and a change
//! reaches all processes of a [`cluster`](crate::cluster) at once. A dashboard can be one of them, with
//! [`ClientBuilder::gateway(false)`](crate::client::ClientBuilder::gateway).
//!
//! With `#[serde(default)]`, as above, you can add fields later.

use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::Result;
use crate::client::Client;
use crate::model::GuildId;
use crate::storage::Record;

/// Topic of changes in other processes.
pub(crate) const CHANGED: &str = "kido.settings";
/// How long to trust what was read. Messages between processes can get lost.
const FRESH: Duration = Duration::from_secs(5 * 60);

/// What can be set for each server.
pub trait Settings: Clone + Default + Serialize + DeserializeOwned + Send + Sync + 'static {
    /// A name that no other settings have.
    const NAME: &'static str;
}

type Key = (String, GuildId);

/// What was read lately.
#[derive(Default)]
pub(crate) struct SettingsCache(Mutex<Known>);

#[derive(Default)]
struct Known {
    entries: HashMap<Key, (Instant, Arc<dyn Any + Send + Sync>)>,
    /// Goes up with each change, so that nobody puts back what they read before.
    changes: u64,
    sweep_at: usize,
}

impl SettingsCache {
    fn lock(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get<T: Settings>(&self, key: &Key) -> (u64, Option<Arc<T>>) {
        let known = self.lock();
        let fresh = known.entries.get(key).filter(|(read, _)| read.elapsed() < FRESH);
        (known.changes, fresh.and_then(|(_, value)| value.clone().downcast().ok()))
    }

    fn insert<T: Settings>(&self, key: Key, changes: u64, value: Arc<T>) {
        let mut known = self.lock();
        if known.changes != changes {
            return;
        }
        if known.entries.len() >= known.sweep_at {
            known.entries.retain(|_, (read, _)| read.elapsed() < FRESH);
            known.sweep_at = (known.entries.len() * 2).max(256);
        }
        known.entries.insert(key, (Instant::now(), value));
    }

    pub fn forget(&self, key: &Key) {
        let mut known = self.lock();
        known.changes += 1;
        known.entries.remove(key);
    }
}

fn table(name: &str) -> String {
    format!("settings:{name}")
}

fn read<T: Settings>(record: Option<&Record>) -> Result<T> {
    let Some(record) = record else { return Ok(T::default()) };
    // The default would overwrite everything with the next change.
    serde_json::from_str(&record.text)
        .map_err(|error| format!("the settings `{}` of a server do not fit anymore: {error}", T::NAME).into())
}

impl<S> Client<S> {
    /// The settings of a server, or the default if nobody has changed them. See [`settings`](crate::settings).
    pub async fn settings<T: Settings>(&self, guild: impl Into<GuildId>) -> Result<Arc<T>> {
        let key = (T::NAME.to_owned(), guild.into());
        let cache = &self.shared().settings;
        let (changes, known) = cache.get::<T>(&key);
        if let Some(known) = known {
            return Ok(known);
        }
        let record = self.storage().get(&table(T::NAME), &key.1.to_string()).await?;
        let value = Arc::new(read::<T>(record.as_ref())?);
        cache.insert(key, changes, value.clone());
        Ok(value)
    }

    /// Changes the settings of a server and returns them. If somebody else changes them in the same moment,
    /// `change` runs again with what they wrote, so no change is lost.
    pub async fn change_settings<T: Settings>(
        &self,
        guild: impl Into<GuildId>,
        mut change: impl FnMut(&mut T) + Send,
    ) -> Result<Arc<T>> {
        let guild = guild.into();
        let (table, id) = (table(T::NAME), guild.to_string());
        let value = loop {
            let old = self.storage().get(&table, &id).await?;
            let mut value = read::<T>(old.as_ref())?;
            change(&mut value);
            let new = Record::new(serde_json::to_string(&value)?);
            if self.storage().swap(&table, &id, old.as_ref(), Some(&new)).await? {
                break Arc::new(value);
            }
        };
        self.shared().settings.forget(&(T::NAME.to_owned(), guild));
        if let Some(peers) = self.peers() {
            let changed = crate::model::to_value(&(T::NAME, guild))?;
            if let Err(error) = peers.tell(CHANGED, changed).await {
                tracing::warn!(%error, "other processes notice changed settings only after some minutes");
            }
        }
        Ok(value)
    }
}

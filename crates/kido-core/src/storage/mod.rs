//! Where a bot remembers things over a restart: [tasks](crate::schedule), [jobs](crate::jobs) and
//! [settings](crate::settings).
//!
//! It is in memory until you choose something else with
//! [`ClientBuilder::storage`](crate::client::ClientBuilder::storage):
//!
//! - [`FileStorage`] is a single file, for a bot that runs as one process.
//! - `Redis` from `kido-redis` works for several processes.
//! - Implement [`Storage`] to use your own database. One table is enough for it, and the tests in
//!   `kido_core::storage::conformance` check it, with the feature `conformance`.
//!
//! ```
//! use kido_core::client::Client;
//! use kido_core::storage::FileStorage;
//!
//! # fn example() -> kido_core::Result {
//! let bot = Client::builder("token").storage(FileStorage::open("bot.data")?);
//! # Ok(()) }
//! ```

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod file;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use crate::model::Timestamp;
use crate::{BoxFuture, Result};
pub use file::FileStorage;

/// What is stored under a key.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::exhaustive_structs, reason = "a storage has to keep all of it")]
pub struct Record {
    /// Any text, mostly JSON.
    pub text: String,
    /// When something is due, in whole milliseconds. [`Storage::due`] finds it by this.
    pub at: Option<Timestamp>,
}

impl Record {
    /// A record without a time.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), at: None }
    }

    /// The same with a time.
    #[must_use]
    pub fn at(mut self, at: Timestamp) -> Self {
        self.at = Some(Timestamp::from_millis(at.as_millis()));
        self
    }
}

/// A place that outlives the bot. It has tables, and each table has records under keys.
pub trait Storage: Send + Sync + 'static {
    /// Reads a record.
    fn get(&self, table: &str, key: &str) -> impl Future<Output = Result<Option<Record>>> + Send;

    /// Writes `new` if the record still is `old`, where `None` means that there is none. Returns whether it did.
    ///
    /// This has to be one step. If two processes do it at the same time, only one may succeed.
    fn swap(
        &self,
        table: &str,
        key: &str,
        old: Option<&Record>,
        new: Option<&Record>,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// The records that are due first, with their keys, in the order of their times. Those without a time do not
    /// count.
    fn due(&self, table: &str, most: usize) -> impl Future<Output = Result<Vec<(String, Record)>>> + Send;

    /// Every record of a table, in no particular order.
    fn list(&self, table: &str) -> impl Future<Output = Result<Vec<(String, Record)>>> + Send;
}

/// So that a test can give the same storage to two bots, or look into it.
impl<T: Storage> Storage for Arc<T> {
    async fn get(&self, table: &str, key: &str) -> Result<Option<Record>> {
        Storage::get(&**self, table, key).await
    }

    async fn swap(&self, table: &str, key: &str, old: Option<&Record>, new: Option<&Record>) -> Result<bool> {
        Storage::swap(&**self, table, key, old, new).await
    }

    async fn due(&self, table: &str, most: usize) -> Result<Vec<(String, Record)>> {
        Storage::due(&**self, table, most).await
    }

    async fn list(&self, table: &str) -> Result<Vec<(String, Record)>> {
        Storage::list(&**self, table).await
    }
}

/// A [`Storage`] behind a pointer.
pub(crate) trait AnyStorage: Send + Sync {
    fn get<'a>(&'a self, table: &'a str, key: &'a str) -> BoxFuture<'a, Result<Option<Record>>>;
    fn swap<'a>(
        &'a self,
        table: &'a str,
        key: &'a str,
        old: Option<&'a Record>,
        new: Option<&'a Record>,
    ) -> BoxFuture<'a, Result<bool>>;
    fn due<'a>(&'a self, table: &'a str, most: usize) -> BoxFuture<'a, Result<Vec<(String, Record)>>>;
    fn list<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<(String, Record)>>>;
}

impl<T: Storage> AnyStorage for T {
    fn get<'a>(&'a self, table: &'a str, key: &'a str) -> BoxFuture<'a, Result<Option<Record>>> {
        Box::pin(Storage::get(self, table, key))
    }

    fn swap<'a>(
        &'a self,
        table: &'a str,
        key: &'a str,
        old: Option<&'a Record>,
        new: Option<&'a Record>,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(Storage::swap(self, table, key, old, new))
    }

    fn due<'a>(&'a self, table: &'a str, most: usize) -> BoxFuture<'a, Result<Vec<(String, Record)>>> {
        Box::pin(Storage::due(self, table, most))
    }

    fn list<'a>(&'a self, table: &'a str) -> BoxFuture<'a, Result<Vec<(String, Record)>>> {
        Box::pin(Storage::list(self, table))
    }
}

/// Forgets everything when the bot stops, which is the default.
#[derive(Debug, Default)]
pub struct InMemoryStorage(Mutex<Tables>);

#[derive(Debug, Default)]
struct Tables(BTreeMap<String, Table>);

#[derive(Debug, Default)]
struct Table {
    records: BTreeMap<String, Record>,
    due: BTreeSet<(Timestamp, String)>,
}

impl Tables {
    fn get(&self, table: &str, key: &str) -> Option<&Record> {
        self.0.get(table)?.records.get(key)
    }

    fn put(&mut self, table: &str, key: &str, new: Option<Record>) {
        if !self.0.contains_key(table) {
            self.0.insert(table.to_owned(), Table::default());
        }
        let Some(table) = self.0.get_mut(table) else { return };
        let at = new.as_ref().and_then(|new| new.at);
        let old = match new {
            Some(new) => table.records.insert(key.to_owned(), new),
            None => table.records.remove(key),
        };
        if let Some(at) = old.and_then(|old| old.at) {
            table.due.remove(&(at, key.to_owned()));
        }
        table.due.extend(at.map(|at| (at, key.to_owned())));
    }

    fn due(&self, table: &str, most: usize) -> Vec<(String, Record)> {
        let Some(table) = self.0.get(table) else { return Vec::new() };
        let keys = table.due.iter().take(most);
        keys.filter_map(|(_, key)| Some((key.clone(), table.records.get(key)?.clone()))).collect()
    }

    fn list(&self, table: &str) -> Vec<(String, Record)> {
        let records = self.0.get(table).into_iter().flat_map(|table| &table.records);
        records.map(|(key, record)| (key.clone(), record.clone())).collect()
    }
}

impl InMemoryStorage {
    fn with<T>(&self, work: impl FnOnce(&mut Tables) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Storage for InMemoryStorage {
    async fn get(&self, table: &str, key: &str) -> Result<Option<Record>> {
        Ok(self.with(|tables| tables.get(table, key).cloned()))
    }

    async fn swap(&self, table: &str, key: &str, old: Option<&Record>, new: Option<&Record>) -> Result<bool> {
        Ok(self.with(|tables| {
            let same = tables.get(table, key) == old;
            if same {
                tables.put(table, key, new.cloned());
            }
            same
        }))
    }

    async fn due(&self, table: &str, most: usize) -> Result<Vec<(String, Record)>> {
        Ok(self.with(|tables| tables.due(table, most)))
    }

    async fn list(&self, table: &str) -> Result<Vec<(String, Record)>> {
        Ok(self.with(|tables| tables.list(table)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn passes_the_shared_tests() {
        conformance::check(&InMemoryStorage::default()).await;
    }
}

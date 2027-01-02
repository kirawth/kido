//! Tests that every [`Cache`] has to pass.
//!
//! ```ignore
//! #[tokio::test]
//! async fn passes_the_shared_tests() {
//!     kido_core::cache::conformance::check(&MyCache::new()).await;
//! }
//! ```

#![allow(clippy::missing_panics_doc, reason = "a panic is a failed test")]

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Cache, Key, Policy, Projection, Store};
use crate::model::Message;

/// A small projection for tests.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Note {
    text: String,
    number: u64,
    missing: Option<String>,
}

impl Note {
    /// A note that differs from those with other numbers.
    pub fn new(number: u64) -> Self {
        Self { text: format!("“{number}”\n\0:{{}}"), number, missing: None }
    }
}

impl Projection for Note {
    type Of = Message;

    fn project(message: &Message) -> Self {
        Self { text: message.content.clone(), number: message.id.get(), missing: None }
    }
}

const fn key(scope: u64, id: u64) -> Key {
    Key { scope, id }
}

async fn list(store: &impl Store<Note>, scope: u64) -> Vec<(u64, Note)> {
    let mut entries = store.list(scope).await;
    entries.sort();
    entries
}

fn notes(ids: impl IntoIterator<Item = u64>) -> Vec<(u64, Note)> {
    ids.into_iter().map(|id| (id, Note::new(id))).collect()
}

/// Runs all tests. Each opens a store of its own, which has to be empty.
pub async fn check(cache: &impl Cache) {
    reads_what_was_written(&cache.open(Policy::new())).await;
    scopes_are_separate(&cache.open(Policy::new())).await;
    large_scopes(&cache.open(Policy::new())).await;
    limit(&cache.open(Policy::new().limit(10))).await;
    ttl(&cache.open(Policy::new().ttl(Duration::from_millis(300)))).await;
    many_at_once(&cache.open(Policy::new())).await;
    everything_goes(&cache.open(Policy::new())).await;
    everything_goes(&cache.open(Policy::new().limit(5_000).ttl(Duration::from_secs(60)))).await;
}

async fn reads_what_was_written(store: &impl Store<Note>) {
    assert_eq!(store.get(key(1, 2)).await, None, "a new store is empty");
    assert_eq!((store.count().await, store.list(1).await), (0, vec![]));
    store
        .set(vec![(key(1, 2), Note::new(2)), (key(0, 3), Note::new(3)), (key(u64::MAX, u64::MAX), Note::new(4))])
        .await;
    assert_eq!(store.get(key(1, 2)).await, Some(Note::new(2)));
    assert_eq!(store.get(key(0, 3)).await, Some(Note::new(3)));
    assert_eq!(store.get(key(u64::MAX, u64::MAX)).await, Some(Note::new(4)));
    assert_eq!(store.get(key(2, 1)).await, None, "scope and ID are not mixed up");
    store.set(vec![(key(1, 2), Note::new(9))]).await;
    assert_eq!(store.get(key(1, 2)).await, Some(Note::new(9)), "writing again replaces");
    assert_eq!(store.count().await, 3);
    store.remove(vec![key(1, 2), key(5, 5)]).await;
    assert_eq!((store.get(key(1, 2)).await, store.count().await), (None, 2));
    store.set(vec![]).await;
    store.remove(vec![]).await;
}

async fn scopes_are_separate(store: &impl Store<Note>) {
    for scope in [0, 1, 11] {
        store.set((1..=3).map(|id| (key(scope, id), Note::new(id))).collect()).await;
    }
    assert_eq!(list(store, 1).await, notes(1..=3));
    store.clear(1).await;
    store.clear(77).await;
    assert_eq!((list(store, 1).await, store.get(key(1, 1)).await), (vec![], None));
    assert_eq!((list(store, 0).await, list(store, 11).await), (notes(1..=3), notes(1..=3)));
    store.remove(vec![key(11, 2)]).await;
    assert_eq!(list(store, 11).await, [(1, Note::new(1)), (3, Note::new(3))]);
    store.clear(0).await;
    assert_eq!((list(store, 0).await, store.count().await), (vec![], 2));
}

async fn everything_goes(store: &impl Store<Note>) {
    store.clear_all().await;
    store.set((0..2_500).map(|id| (key(id % 700, id), Note::new(id))).collect()).await;
    assert_eq!(store.count().await, 2_500);
    store.clear_all().await;
    assert_eq!((store.count().await, store.get(key(3, 3)).await, list(store, 0).await), (0, None, vec![]));
    store.set(vec![(key(3, 3), Note::new(4))]).await;
    assert_eq!((store.count().await, list(store, 3).await), (1, vec![(3, Note::new(4))]));
    store.clear_all().await;
}

async fn large_scopes(store: &impl Store<Note>) {
    store.set((0..5_000).map(|id| (key(7, id), Note::new(id))).collect()).await;
    assert_eq!(store.count().await, 5_000);
    assert_eq!(list(store, 7).await, notes(0..5_000));
    let mut ids = store.ids(7).await;
    ids.sort_unstable();
    assert_eq!((ids, store.ids(8).await), ((0..5_000).collect(), vec![]));
    let mut some = store.get_many(7, vec![3, 9_999, 4_000]).await;
    some.sort();
    assert_eq!((some, store.get_many(7, vec![]).await), (notes([3, 4_000]), vec![]));
    store.clear(7).await;
    assert_eq!(store.count().await, 0);
}

async fn limit(store: &impl Store<Note>) {
    for id in 1..=10 {
        store.set(vec![(key(id % 3, id), Note::new(id))]).await;
    }
    // Written again, so 2 is now the oldest.
    store.set(vec![(key(1, 1), Note::new(1))]).await;
    store.set(vec![(key(5, 11), Note::new(11)), (key(5, 12), Note::new(12))]).await;
    assert_eq!(store.count().await, 10);
    assert_eq!((store.get(key(2, 2)).await, store.get(key(0, 3)).await), (None, None));
    assert_eq!(store.get(key(1, 1)).await, Some(Note::new(1)));
    assert_eq!(list(store, 0).await, notes([6, 9]));
    // Removing makes room.
    store.remove(vec![key(1, 4)]).await;
    store.set(vec![(key(5, 13), Note::new(13))]).await;
    assert_eq!((store.get(key(2, 5)).await, store.count().await), (Some(Note::new(5)), 10));
    store.clear(5).await;
    assert_eq!(store.count().await, 7);
}

async fn ttl(store: &impl Store<Note>) {
    store.set(vec![(key(1, 1), Note::new(1)), (key(1, 2), Note::new(2))]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    store.set(vec![(key(1, 2), Note::new(2))]).await;
    assert_eq!(list(store, 1).await, notes(1..=2));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!((store.get(key(1, 1)).await, list(store, 1).await), (None, notes([2])), "the first one is too old");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!((store.get(key(1, 2)).await, list(store, 1).await, store.count().await), (None, vec![], 0));
}

async fn many_at_once(store: &impl Store<Note>) {
    let write = |scope: u64| async move {
        for id in 0..50 {
            store.set(vec![(key(scope, id), Note::new(id))]).await;
            assert_eq!(store.get(key(scope, id)).await, Some(Note::new(id)), "a write is visible right after");
        }
    };
    futures_util::future::join_all((1..=20).map(write)).await;
    assert_eq!(store.count().await, 1_000);
}

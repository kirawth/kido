//! Tests that every [`CooldownStore`] has to pass.

#![allow(clippy::missing_panics_doc, clippy::unwrap_used, reason = "a panic is a failed test")]

use std::time::Duration;

use super::{Bucket, CooldownStore};

const fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

fn bucket(key: &str, uses: u32, refill: bool) -> Bucket {
    Bucket { key: key.to_owned(), uses, per: ms(900), refill }
}

/// Runs all tests. They take about two seconds, and the store has to be empty.
pub async fn check(store: &impl CooldownStore) {
    window(store).await;
    refill(store).await;
    together(store).await;
}

async fn window(store: &impl CooldownStore) {
    let bucket = bucket("window", 2, false);
    assert_eq!(store.take(&bucket).await.unwrap(), None);
    tokio::time::sleep(ms(300)).await;
    assert_eq!(store.take(&bucket).await.unwrap(), None);
    let wait = store.take(&bucket).await.unwrap().unwrap();
    assert!(wait > ms(200) && wait <= ms(600), "counts from the first use, not the last: {wait:?}");
    assert!(store.take(&bucket).await.unwrap().is_some(), "refused uses count nothing");

    store.give_back(&bucket).await.unwrap();
    assert_eq!(store.take(&bucket).await.unwrap(), None, "one was given back");
    assert!(store.take(&bucket).await.unwrap().is_some());
    tokio::time::sleep(wait + ms(20)).await;
    assert_eq!(store.take(&bucket).await.unwrap(), None, "everything is back at the end");
    assert_eq!(store.take(&bucket).await.unwrap(), None);
}

async fn refill(store: &impl CooldownStore) {
    let bucket = bucket("refill", 3, true);
    for _ in 0..3 {
        assert_eq!(store.take(&bucket).await.unwrap(), None);
    }
    let wait = store.take(&bucket).await.unwrap().unwrap();
    assert!(wait > ms(100) && wait <= ms(300), "the first use comes back alone: {wait:?}");
    tokio::time::sleep(wait + ms(20)).await;
    assert_eq!(store.take(&bucket).await.unwrap(), None);
    assert!(store.take(&bucket).await.unwrap().is_some(), "only one came back");
    store.give_back(&bucket).await.unwrap();
    assert_eq!(store.take(&bucket).await.unwrap(), None);
}

async fn together(store: &impl CooldownStore) {
    let bucket = bucket("together", 5, false);
    let takes = futures_util::future::join_all((0..20).map(|_| store.take(&bucket))).await;
    let through = takes.into_iter().filter(|wait| wait.as_ref().unwrap().is_none()).count();
    assert_eq!(through, 5, "uses at the same time count one after the other");
    store.give_back(&self::bucket("unknown", 1, false)).await.unwrap();
    store.give_back(&self::bucket("unknown", 1, true)).await.unwrap();
    assert_eq!(store.take(&self::bucket("unknown", 1, false)).await.unwrap(), None);
    assert!(store.take(&self::bucket("unknown", 1, false)).await.unwrap().is_some(), "nothing was saved up");
}

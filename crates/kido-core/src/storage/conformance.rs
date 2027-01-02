//! Tests that every [`Storage`] has to pass.

#![allow(clippy::missing_panics_doc, clippy::unwrap_used, reason = "a panic is a failed test")]

use super::{Record, Storage};
use crate::model::Timestamp;

fn at(text: &str, seconds: i64) -> Record {
    Record::new(text).at(Timestamp::from_secs(seconds))
}

/// Runs all tests. The storage has to be empty.
pub async fn check(storage: &impl Storage) {
    swaps(storage).await;
    due(storage).await;
    only_one_wins(storage).await;
}

async fn swaps(storage: &impl Storage) {
    let (one, two) = (Record::new("“1”\n|\0{}"), at("", 5));
    assert_eq!(storage.get("a", "x").await.unwrap(), None);
    assert!(!storage.swap("a", "x", Some(&one), Some(&two)).await.unwrap(), "there is nothing yet");
    assert!(storage.swap("a", "x", None, Some(&one)).await.unwrap());
    assert!(!storage.swap("a", "x", None, Some(&two)).await.unwrap(), "there is something now");
    assert_eq!(storage.get("a", "x").await.unwrap().as_ref(), Some(&one));
    assert_eq!(storage.get("b", "x").await.unwrap(), None, "tables are separate");
    assert!(storage.swap("b", "x", None, Some(&two)).await.unwrap());
    let other_time = Record { at: Some(Timestamp::from_secs(6)), ..one.clone() };
    assert!(!storage.swap("a", "x", Some(&other_time), None).await.unwrap(), "the time counts too");
    assert!(storage.swap("a", "x", Some(&one), Some(&two)).await.unwrap());
    assert!(storage.swap("a", "y", None, Some(&one)).await.unwrap());
    let mut all = storage.list("a").await.unwrap();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(all, [("x".to_owned(), two.clone()), ("y".to_owned(), one.clone())]);
    assert!(storage.swap("a", "x", Some(&two), None).await.unwrap());
    assert!(storage.swap("a", "y", Some(&one), None).await.unwrap());
    assert_eq!((storage.get("a", "x").await.unwrap(), storage.list("a").await.unwrap()), (None, vec![]));
    assert_eq!(storage.get("b", "x").await.unwrap(), Some(two));
}

async fn due(storage: &impl Storage) {
    for (key, record) in [("c", at("", 30)), ("a", at("", 20)), ("b", at("", -10)), ("never", Record::new(""))] {
        assert!(storage.swap("due", key, None, Some(&record)).await.unwrap());
    }
    let keys = async |most| -> Vec<String> {
        storage.due("due", most).await.unwrap().into_iter().map(|(key, _)| key).collect()
    };
    assert_eq!(keys(10).await, ["b", "a", "c"]);
    assert_eq!(keys(2).await, ["b", "a"]);
    assert!(storage.swap("due", "b", Some(&at("", -10)), Some(&at("later", 25))).await.unwrap());
    assert!(storage.swap("due", "a", Some(&at("", 20)), Some(&Record::new(""))).await.unwrap());
    assert!(storage.swap("due", "c", Some(&at("", 30)), None).await.unwrap());
    assert_eq!(storage.due("due", 10).await.unwrap(), [("b".to_owned(), at("later", 25))]);
    assert_eq!(storage.due("empty", 10).await.unwrap(), []);
}

async fn only_one_wins(storage: &impl Storage) {
    let take = |number: u32| async move { storage.swap("race", "x", None, Some(&at(&number.to_string(), 1))).await };
    let won = futures_util::future::join_all((0..20).map(take)).await;
    assert_eq!(won.into_iter().filter(|won| *won.as_ref().unwrap()).count(), 1);
}

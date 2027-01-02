//! Tests against a real Redis at `REDIS_URL`, for example from `docker run -p 6379:6379 redis`. Without
//! it they do nothing.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use kido_core::cache::conformance::{self, Note, note};
use kido_core::cache::{Cache, Key, Policy, Projection, Store};
use kido_core::model::{ChannelId, GuildId};
use kido_core::stash::StashStore;
use kido_core::switches::{Place, SwitchStore};
use kido_core::{cluster, cooldown};
use kido_redis::{Redis, RedisStore};
use redis::AsyncCommands;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

fn address() -> Option<String> {
    std::env::var("REDIS_URL").ok()
}

/// A prefix that no other test uses.
fn prefix() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
    format!("kido-test:{now}:{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

async fn keys(address: &str, prefix: &str) -> Vec<String> {
    let mut redis = redis::Client::open(address).unwrap().get_multiplexed_async_connection().await.unwrap();
    redis.keys(format!("{prefix}*")).await.unwrap()
}

const fn key(scope: u64, id: u64) -> Key {
    Key { scope, id }
}

/// Opens every store with a prefix of its own.
struct Fresh(Redis);

impl Cache for Fresh {
    type Store<P: Projection> = RedisStore<P>;

    fn open<P: Projection>(&self, policy: Policy) -> RedisStore<P> {
        self.0.clone().prefix(prefix()).open(policy)
    }
}

#[tokio::test]
async fn passes_the_shared_tests() {
    let Some(address) = address() else { return };
    conformance::check(&Fresh(Redis::connect(&address).await.unwrap())).await;
}

#[tokio::test]
async fn holds_what_was_read() {
    let Some(address) = address() else { return };
    let near = async || Redis::connect(&address).await.unwrap().near(Duration::from_secs(30));
    conformance::check(&Fresh(near().await)).await;

    let prefix = prefix();
    let connect = async || near().await.prefix(prefix.as_str()).open::<Note>(Policy::new());
    let (here, there) = (connect().await, connect().await);
    here.set(vec![(key(1, 1), note(1)), (key(1, 2), note(2))]).await;
    // Until both listen, and have the entry.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let read = there.get(key(1, 1)).await.unwrap();
    assert!(std::sync::Arc::ptr_eq(&read, &there.get(key(1, 1)).await.unwrap()), "it comes from the memory");
    here.set(vec![(key(1, 1), note(3))]).await;
    here.flush().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(there.get(key(1, 1)).await, Some(note(3)), "the other process said that it changed");
    here.clear(1).await;
    here.flush().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((here.get(key(1, 1)).await, there.get(key(1, 1)).await), (None, None));
}

#[tokio::test]
async fn reads_entries_of_older_versions() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let store = Redis::connect(&address).await.unwrap().prefix(prefix.as_str()).open::<Note>(Policy::new());
    let mut redis = redis::Client::open(address).unwrap().get_multiplexed_async_connection().await.unwrap();
    let hash = format!("{prefix}:{}:1", std::any::type_name::<Note>());
    let json = serde_json::to_string(&*note(5)).unwrap();
    let _: () = redis.hset(hash, 5, json).await.unwrap();
    assert_eq!(store.get(key(1, 5)).await, Some(note(5)));
}

#[tokio::test]
async fn counts_cooldowns() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let redis = Redis::connect(&address).await.unwrap().prefix(prefix.as_str());
    cooldown::conformance::check(&redis).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(keys(&address, &prefix).await, [""; 0], "everything runs out");
}

#[tokio::test]
async fn remembers_what_is_switched_off() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let connect = async || Redis::connect(&address).await.unwrap().prefix(prefix.as_str());
    let (guild, channel) = (Place::Guild(GuildId::new(1)), Place::Channel(ChannelId::new(1)));
    let here = [Place::Everywhere, guild, channel];
    let redis = connect().await;
    assert!(!redis.any_off(&here, &["ticket", "ticket close"]).await.unwrap());
    redis.set(guild, "ticket", true).await.unwrap();
    redis.set(guild, "ticket", true).await.unwrap();
    // Another process, or the same one after a restart.
    let redis = connect().await;
    assert!(redis.any_off(&here, &["ticket", "ticket close"]).await.unwrap());
    assert!(!redis.any_off(&[Place::Everywhere, channel], &["ticket"]).await.unwrap());
    assert_eq!(redis.off_in(guild).await.unwrap(), ["ticket"]);
    redis.set(guild, "ticket", false).await.unwrap();
    assert!(!redis.any_off(&here, &["ticket"]).await.unwrap());
    assert_eq!(keys(&address, &prefix).await, [""; 0]);
}

#[tokio::test]
async fn stashes_values() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let redis = Redis::connect(&address).await.unwrap().prefix(prefix.as_str());
    redis.put("a", "one".into(), Duration::from_millis(300)).await.unwrap();
    redis.put("b", "two".into(), Duration::from_secs(60)).await.unwrap();
    assert_eq!(redis.get("a").await.unwrap().as_deref(), Some("one"));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(redis.get("a").await.unwrap(), None);
    assert_eq!(redis.get("b").await.unwrap().as_deref(), Some("two"));
    redis.remove("b").await.unwrap();
    redis.remove("b").await.unwrap();
    assert_eq!(keys(&address, &prefix).await, [""; 0]);
}

#[tokio::test]
async fn is_a_storage() {
    let Some(address) = address() else { return };
    let redis = Redis::connect(&address).await.unwrap().prefix(prefix());
    kido_core::storage::conformance::check(&redis).await;
}

#[tokio::test]
async fn is_a_hub() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    cluster::conformance::check(&Redis::connect(&address).await.unwrap().prefix(prefix.as_str())).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(keys(&address, &prefix).await, [""; 0], "everything runs out");
}

#[tokio::test]
async fn entries_outlive_the_bot() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let store = Redis::connect(&address).await.unwrap().prefix(prefix.as_str()).open(Policy::new());
    store.set((0..2_000).map(|id| (key(id % 3, id), note(id))).collect()).await;
    store.flush().await;
    drop(store);
    let cache = Redis::connect(&address).await.unwrap().prefix(prefix.as_str());
    let store = cache.open::<Note>(Policy::new());
    assert_eq!((store.count().await, store.get(key(1, 1999)).await), (2_000, Some(note(1999))));
    for scope in 0..3 {
        store.clear(scope).await;
    }
    store.flush().await;
    assert_eq!(keys(&address, &prefix).await, [""; 0], "nothing is left behind");
}

#[tokio::test]
async fn a_time_cleans_up_without_the_bot() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let cache = Redis::connect(&address).await.unwrap().prefix(prefix.as_str());
    let store = cache.open::<Note>(Policy::new().ttl(Duration::from_secs(3)).limit(50));
    store.set((0..100).map(|id| (key(id % 3, id), note(id))).collect()).await;
    assert_eq!(store.count().await, 50);
    drop((store, cache));
    assert!(!keys(&address, &prefix).await.is_empty());
    tokio::time::sleep(Duration::from_millis(3_200)).await;
    assert_eq!(keys(&address, &prefix).await, [""; 0]);
}

/// Passes connections on to Redis while it is switched on.
async fn proxy(target: String) -> (String, watch::Sender<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("redis://{}", listener.local_addr().unwrap());
    let (switch, on) = watch::channel(true);
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let (target, mut on) = (target.clone(), on.clone());
            tokio::spawn(async move {
                if !*on.borrow_and_update() {
                    return;
                }
                let mut redis = TcpStream::connect(target).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client, &mut redis) => {}
                    _ = on.wait_for(|on| !on) => {}
                }
            });
        }
    });
    (address, switch)
}

#[tokio::test]
async fn an_outage_is_a_miss_and_leaves_nothing_old() {
    let Some(address) = address() else { return };
    let host = address.trim_start_matches("redis://").split('/').next().unwrap().to_owned();
    let (address, switch) = proxy(host).await;
    let cache = Redis::connect(&address).await.unwrap().prefix(prefix());
    for policy in [Policy::new(), Policy::new().limit(1000)] {
        let store = cache.open::<Note>(policy);
        store.set(vec![(key(1, 1), note(1)), (key(1, 2), note(2)), (key(2, 1), note(3))]).await;
        assert_eq!(store.get(key(1, 1)).await, Some(note(1)));

        switch.send_replace(false);
        let start = Instant::now();
        store.remove(vec![key(1, 1)]).await;
        assert_eq!((store.get(key(1, 1)).await, store.get(key(2, 1)).await), (None, None));
        assert_eq!((store.list(1).await, store.count().await), (vec![], 0));
        assert!(start.elapsed() < Duration::from_millis(500), "{:?}", start.elapsed());

        switch.send_replace(true);
        while store.get(key(2, 1)).await != Some(note(3)) {
            assert!(start.elapsed() < Duration::from_secs(15), "Redis is back, but not used");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(store.get(key(1, 1)).await, None, "the deletion was missed, so the guild is cleared");
        assert_eq!(store.get(key(1, 2)).await, None);
        store.set(vec![(key(1, 1), note(5))]).await;
        assert_eq!((store.get(key(1, 1)).await, store.count().await), (Some(note(5)), 2));
    }
}

#[tokio::test]
async fn starts_without_redis() {
    let cache = Redis::connect("redis://127.0.0.1:1").await.unwrap();
    let store = cache.open::<Note>(Policy::new());
    store.set(vec![(key(1, 1), note(1))]).await;
    assert_eq!(store.get(key(1, 1)).await, None);
    assert!(Redis::connect("not an address").await.is_err());
}

/// A server that answers every command, and `INFO` with this mode.
async fn in_mode(mode: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("redis://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut received = [0; 4096];
                while let Ok(length @ 1..) = client.read(&mut received).await {
                    let text = String::from_utf8_lossy(&received[..length]).into_owned();
                    for command in text.split('*').skip(1) {
                        let info = format!("# Server\r\nredis_version:8.0.0\r\nredis_mode:{mode}\r\n");
                        let answer = if command.contains("INFO\r\n") {
                            format!("${}\r\n{info}\r\n", info.len())
                        } else {
                            "+OK\r\n".to_owned()
                        };
                        client.write_all(answer.as_bytes()).await.unwrap();
                    }
                }
            });
        }
    });
    address
}

#[tokio::test]
async fn says_which_servers_do_not_work() {
    for (mode, words) in [("cluster", "Redis Cluster"), ("sentinel", "Redis Sentinel")] {
        let error = Redis::connect(&in_mode(mode).await).await.unwrap_err().to_string();
        assert!(error.contains(words), "{error}");
    }
    Redis::connect(&in_mode("standalone").await).await.unwrap();
}

#[tokio::test]
async fn errors_from_redis_are_misses() {
    let Some(address) = address() else { return };
    let prefix = prefix();
    let store = Redis::connect(&address).await.unwrap().prefix(prefix.as_str()).open::<Note>(Policy::new());
    store.set(vec![(key(1, 1), note(1)), (key(2, 1), note(1))]).await;
    store.flush().await;
    // Something else overwrites the guild with a value of another type.
    let guild = keys(&address, &prefix).await.into_iter().find(|key| key.ends_with(":1")).unwrap();
    let mut redis = redis::Client::open(address).unwrap().get_multiplexed_async_connection().await.unwrap();
    let () = redis.set(&guild, "text").await.unwrap();
    assert_eq!((store.get(key(1, 1)).await, store.list(1).await), (None, vec![]));
    assert_eq!(store.get(key(2, 1)).await, Some(note(1)), "the rest still works");
    // Writing fails once, then the guild is cleared and works again.
    store.set(vec![(key(1, 1), note(1))]).await;
    store.flush().await;
    store.set(vec![(key(1, 1), note(2))]).await;
    assert_eq!(store.get(key(1, 1)).await, Some(note(2)));
}

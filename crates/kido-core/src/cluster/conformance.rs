//! Tests for your own [`Hub`], and a hub inside one process to run them against.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, sleep, timeout};

use super::{Entry, Hub, HubError, Lease, Window};

/// A hub in the memory of one process, for tests. Clones are the same hub.
#[derive(Clone, Debug)]
pub struct TestHub(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    state: Mutex<State>,
    messages: broadcast::Sender<String>,
    broken: AtomicBool,
    delay: AtomicU64,
}

#[derive(Debug, Default)]
struct State {
    /// Uses left and the end.
    windows: HashMap<String, (u32, Instant)>,
    owners: HashMap<String, (String, Instant)>,
    values: HashMap<String, (String, Instant)>,
    members: BTreeMap<String, (String, Instant)>,
    settled: HashMap<String, (String, Instant)>,
}

impl Default for TestHub {
    fn default() -> Self {
        Self::new()
    }
}

impl TestHub {
    /// An empty hub.
    pub fn new() -> Self {
        let (messages, _) = broadcast::channel(1024);
        Self(Arc::new(Inner {
            state: Mutex::default(),
            messages,
            broken: AtomicBool::new(false),
            delay: AtomicU64::new(0),
        }))
    }

    /// Lets everything fail until it is set back, as if the hub could not be reached.
    pub fn set_broken(&self, broken: bool) {
        self.0.broken.store(broken, Ordering::Relaxed);
    }

    /// Lets everything take at least this long, as if the hub were far away.
    pub fn set_delay(&self, delay: Duration) {
        self.0.delay.store(delay.as_millis() as u64, Ordering::Relaxed);
    }

    async fn state(&self) -> Result<MutexGuard<'_, State>, HubError> {
        let delay = self.0.delay.load(Ordering::Relaxed);
        if delay > 0 {
            sleep(Duration::from_millis(delay)).await;
        }
        if self.0.broken.load(Ordering::Relaxed) {
            return Err(HubError("switched off by a test".into()));
        }
        Ok(self.0.state.lock().unwrap())
    }
}

impl State {
    fn own(&mut self, lease: &Lease, key: &str) -> bool {
        let now = Instant::now();
        let free = self.owners.get(key).is_none_or(|(owner, until)| *owner == lease.owner || *until <= now);
        if free {
            self.owners.insert(key.to_owned(), (lease.owner.clone(), now + lease.time));
        }
        free
    }

    fn store(&mut self, lease: &Lease, entry: Entry) {
        match entry.value {
            Some(value) => self.values.insert(entry.key, (value, Instant::now() + lease.time + lease.keep)),
            None => self.values.remove(&entry.key),
        };
    }
}

impl Hub for TestHub {
    async fn take(&self, windows: Vec<Window>) -> Result<Duration, HubError> {
        let mut state = self.state().await?;
        let now = Instant::now();
        state.windows.retain(|_, (_, end)| *end > now);
        let full = windows.iter().filter_map(|window| state.windows.get(&window.key)).filter(|(left, _)| *left == 0);
        if let Some(end) = full.map(|(_, end)| *end).max() {
            return Ok(end - now);
        }
        for window in windows {
            state.windows.entry(window.key).or_insert((window.limit, now + window.length)).0 -= 1;
        }
        Ok(Duration::ZERO)
    }

    async fn correct(&self, key: String, remaining: u32, ends_in: Duration) -> Result<(), HubError> {
        let mut state = self.state().await?;
        let now = Instant::now();
        let window = state.windows.entry(key).or_insert((remaining, now));
        if window.1 <= now {
            window.0 = remaining;
        }
        *window = (window.0.min(remaining), now + ends_in);
        Ok(())
    }

    async fn claim(&self, lease: Lease, keys: Vec<String>, most: usize) -> Result<Vec<Entry>, HubError> {
        let mut state = self.state().await?;
        let now = Instant::now();
        state.owners.retain(|_, (_, until)| *until > now);
        state.values.retain(|_, (_, until)| *until > now);
        let free: Vec<_> = keys.into_iter().filter(|key| !state.owners.contains_key(key)).take(most).collect();
        Ok(free
            .into_iter()
            .map(|key| {
                state.own(&lease, &key);
                let value = state.values.get(&key).map(|(value, _)| value.clone());
                Entry { key, value }
            })
            .collect())
    }

    async fn renew(&self, lease: Lease, entries: Vec<Entry>) -> Result<Vec<String>, HubError> {
        let mut state = self.state().await?;
        let mut lost = Vec::new();
        for entry in entries {
            if state.own(&lease, &entry.key) {
                state.store(&lease, entry);
            } else {
                lost.push(entry.key);
            }
        }
        Ok(lost)
    }

    async fn release(&self, lease: Lease, entries: Vec<Entry>) -> Result<(), HubError> {
        let mut state = self.state().await?;
        for entry in entries {
            if state.own(&lease, &entry.key) {
                state.owners.remove(&entry.key);
                state.store(&lease, entry);
            }
        }
        Ok(())
    }

    async fn announce(&self, id: String, about: String, lives: Duration) -> Result<Vec<(String, String)>, HubError> {
        let mut state = self.state().await?;
        let now = Instant::now();
        state.members.insert(id, (about, now + lives));
        state.members.retain(|_, (_, until)| *until > now);
        Ok(state.members.iter().map(|(id, (about, _))| (id.clone(), about.clone())).collect())
    }

    async fn agree(&self, key: String, value: String, lasts: Duration) -> Result<String, HubError> {
        let mut state = self.state().await?;
        let now = Instant::now();
        let settled = state.settled.entry(key).or_insert((value.clone(), now + lasts));
        if settled.1 <= now {
            settled.0 = value;
        }
        settled.1 = now + lasts;
        Ok(settled.0.clone())
    }

    async fn publish(&self, message: String) -> Result<(), HubError> {
        drop(self.state().await?);
        // Nobody may be listening.
        let _ = self.0.messages.send(message);
        Ok(())
    }

    async fn listen(&self, messages: mpsc::Sender<String>) {
        let mut incoming = self.0.messages.subscribe();
        while let Ok(message) = incoming.recv().await {
            if messages.send(message).await.is_err() {
                return;
            }
        }
    }
}

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// Checks a hub. It has to be empty. Panics with what is wrong.
pub async fn check(hub: &impl Hub) {
    windows(hub).await;
    entries(hub).await;
    processes(hub).await;
    messages(hub).await;
}

async fn windows(hub: &impl Hub) {
    let two = || Window::new("two", 2, ms(400));
    let one = || Window::new("one", 1, ms(1_000));
    assert_eq!(hub.take(vec![two()]).await.unwrap(), Duration::ZERO);
    assert_eq!(hub.take(vec![two(), one()]).await.unwrap(), Duration::ZERO);
    let wait = hub.take(vec![two()]).await.unwrap();
    assert!(wait > Duration::ZERO && wait <= ms(400), "a full window says how long it lasts, not {wait:?}");
    let wait = hub.take(vec![two(), one()]).await.unwrap();
    assert!(wait > ms(400) && wait <= ms(1_000), "the longest wait counts, not {wait:?}");
    sleep(ms(450)).await;
    assert!(hub.take(vec![two(), one()]).await.unwrap() > Duration::ZERO);
    for _ in 0..2 {
        assert_eq!(hub.take(vec![two()]).await.unwrap(), Duration::ZERO, "a refused take must not use anything");
    }

    let ten = || Window::new("ten", 10, ms(10_000));
    assert_eq!(hub.take(vec![ten()]).await.unwrap(), Duration::ZERO);
    hub.correct("ten".into(), 1, ms(300)).await.unwrap();
    hub.correct("ten".into(), 5, ms(300)).await.unwrap();
    assert_eq!(hub.take(vec![ten()]).await.unwrap(), Duration::ZERO);
    let wait = hub.take(vec![ten()]).await.unwrap();
    assert!(wait > Duration::ZERO && wait <= ms(300), "a correction only lowers what is left, {wait:?}");
    hub.correct("new".into(), 0, ms(300)).await.unwrap();
    assert!(hub.take(vec![Window::new("new", 5, ms(100))]).await.unwrap() > Duration::ZERO);

    let shared = async || hub.take(vec![Window::new("race", 1, ms(5_000))]).await.unwrap() == Duration::ZERO;
    let (a, b, c) = tokio::join!(shared(), shared(), shared());
    assert_eq!([a, b, c].iter().filter(|&&taken| taken).count(), 1, "only one may get the last use");
}

async fn entries(hub: &impl Hub) {
    let lease = |owner: &str| Lease::new(owner, ms(400), ms(1_000));
    let keys = || ["s0", "s1", "s2"].map(str::to_owned).to_vec();
    let names = |entries: &[Entry]| entries.iter().map(|entry| entry.key.clone()).collect::<Vec<_>>();
    let claimed = hub.claim(lease("a"), keys(), 2).await.unwrap();
    assert_eq!(claimed, [Entry::new("s0", None), Entry::new("s1", None)]);
    assert_eq!(names(&hub.claim(lease("b"), keys(), 3).await.unwrap()), ["s2"], "the others are taken");
    let mine = || vec![Entry::new("s0", Some("zero".into())), Entry::new("s2", Some("stolen".into()))];
    assert_eq!(hub.renew(lease("a"), mine()).await.unwrap(), ["s2"], "it belongs to b");
    hub.release(lease("a"), mine()).await.unwrap();
    assert_eq!(hub.claim(lease("b"), keys(), 3).await.unwrap(), [Entry::new("s0", Some("zero".into()))]);

    // Now a dies and b goes on.
    for _ in 0..3 {
        sleep(ms(200)).await;
        let mine = ["s0", "s2"].map(|key| Entry::new(key, Some("b".into()))).to_vec();
        assert_eq!(hub.renew(lease("b"), mine).await.unwrap(), [""; 0]);
    }
    assert_eq!(names(&hub.claim(lease("c"), keys(), 3).await.unwrap()), ["s1"], "its lease ran out");
    sleep(ms(500)).await;
    assert_eq!(hub.renew(lease("b"), vec![Entry::new("s0", None)]).await.unwrap(), [""; 0], "nobody took it");
    let left = hub.claim(lease("c"), keys(), 3).await.unwrap();
    assert_eq!(left, [Entry::new("s1", None), Entry::new("s2", Some("b".into()))], "values outlive the lease");
    sleep(ms(1_600)).await;
    let left = hub.claim(lease("d"), keys(), 3).await.unwrap();
    assert_eq!(left, keys().into_iter().map(|key| Entry::new(key, None)).collect::<Vec<_>>(), "but not forever");
}

async fn processes(hub: &impl Hub) {
    let pair = |id: &str, about: &str| (id.to_owned(), about.to_owned());
    let long = ms(5_000);
    assert_eq!(hub.announce("a".into(), "1".into(), ms(300)).await.unwrap(), [pair("a", "1")]);
    assert_eq!(hub.announce("b".into(), "1".into(), long).await.unwrap(), [pair("a", "1"), pair("b", "1")]);
    sleep(ms(400)).await;
    assert_eq!(hub.announce("b".into(), "2".into(), long).await.unwrap(), [pair("b", "2")], "a is gone");
    assert_eq!(hub.announce("b".into(), String::new(), Duration::ZERO).await.unwrap(), [], "b left");

    let agree = async |value: &str| hub.agree("total".into(), value.into(), ms(300)).await.unwrap();
    assert_eq!(agree("4").await, "4");
    sleep(ms(200)).await;
    assert_eq!(agree("5").await, "4");
    sleep(ms(200)).await;
    assert_eq!(agree("5").await, "4", "asking keeps the answer");
    sleep(ms(400)).await;
    assert_eq!(agree("5").await, "5");
}

async fn messages(hub: &impl Hub) {
    let (sender, mut received) = mpsc::channel(8);
    let talk = async {
        // Listening may take a moment to start.
        while received.try_recv().is_err() {
            hub.publish("start".into()).await.unwrap();
            sleep(ms(20)).await;
        }
        hub.publish("hällo\n".into()).await.unwrap();
        let other = loop {
            let message = received.recv().await.unwrap();
            if message != "start" {
                break message;
            }
        };
        assert_eq!(other, "hällo\n");
    };
    tokio::select! {
        () = hub.listen(sender) => panic!("it stopped listening"),
        done = timeout(ms(10_000), talk) => done.expect("a message was lost"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_test_hub_passes() {
        check(&TestHub::new()).await;
    }
}

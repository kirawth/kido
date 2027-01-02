//! What was read a moment ago, in the memory of this process.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use kido_core::cache::{Cache, InMemory, Key, MemoryStore, Policy, Projection, Store};
use redis::{Cmd, cmd};
use tokio::sync::{mpsc, oneshot};

use crate::link::Link;

/// Entries of one type that are held at most.
const LIMIT: usize = 20_000;
/// The times of Redis are kept to a tenth, so something that should be gone by then is not held.
const SHORTEST: u32 = 10;
/// Scopes share this many numbers that say whether something changed.
const PARTS: usize = 256;
/// With more entries than this at once, others forget the whole scope.
const MANY: usize = 50;
/// Messages from other processes that may wait.
const QUEUE: usize = 1024;

/// Everything that one [`Redis`](crate::Redis) holds, by the keys it has in Redis.
#[derive(Clone)]
pub(crate) struct Held {
    time: Duration,
    /// Tells others apart from this process.
    process: u64,
    channel: Arc<str>,
    stores: Arc<Stores>,
}

#[derive(Default)]
struct Stores {
    by_base: Mutex<HashMap<Arc<str>, Weak<dyn Forget>>>,
    /// Ends the task that listens when nobody uses this anymore.
    listening: Mutex<Option<oneshot::Sender<()>>>,
}

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Held").field("time", &self.time).finish_non_exhaustive()
    }
}

impl Held {
    pub fn new(time: Duration, prefix: &str) -> Self {
        let channel = format!("{prefix}:changed").into();
        Self { time, process: fastrand::u64(..), channel, stores: Arc::default() }
    }

    pub fn with_prefix(&self, prefix: &str) -> Self {
        Self::new(self.time, prefix)
    }

    /// `None` if holding entries of this type would keep what should be gone.
    pub fn open<P: Projection>(&self, link: &Link, base: &Arc<str>, policy: Policy) -> Option<Arc<Near<P>>> {
        if policy.limit.is_some() || policy.ttl.is_some_and(|ttl| ttl < self.time * SHORTEST) {
            return None;
        }
        let near = Arc::new(Near {
            memory: InMemory.open(Policy::new().limit(LIMIT).ttl(self.time)),
            changes: std::array::from_fn(|_| Mutex::new(0)),
            base: base.clone(),
            held: self.clone(),
        });
        let store: Weak<dyn Forget> = Arc::<Near<P>>::downgrade(&near);
        lock(&self.stores.by_base).insert(base.clone(), store);
        let mut listening = lock(&self.stores.listening);
        if listening.is_none() {
            let (end, ended) = oneshot::channel();
            *listening = Some(end);
            tokio::spawn(listen(link.clone(), self.channel.clone(), self.process, Arc::downgrade(&self.stores), ended));
        }
        Some(near)
    }
}

/// Forgets what other processes changed.
async fn listen(link: Link, channel: Arc<str>, process: u64, stores: Weak<Stores>, mut ended: oneshot::Receiver<()>) {
    let (sender, mut messages) = mpsc::channel::<String>(QUEUE);
    let forget = async {
        while let Some(message) = messages.recv().await {
            let Some(change) = Change::read(&message).filter(|change| change.process != process) else { continue };
            let Some(stores) = stores.upgrade() else { return };
            let store = lock(&stores.by_base).get(change.base).and_then(Weak::upgrade);
            if let Some(store) = store {
                store.forget(change.scope, &change.ids);
            }
        }
    };
    tokio::select! {
        () = link.listen(&channel, sender) => {}
        () = forget => {}
        _ = &mut ended => {}
    }
}

/// `process base scope id id …`. No scope means everything, and no IDs the whole scope.
struct Change<'a> {
    process: u64,
    base: &'a str,
    scope: Option<u64>,
    ids: Vec<u64>,
}

impl<'a> Change<'a> {
    fn read(message: &'a str) -> Option<Self> {
        // The base is the name of a type, which may have spaces.
        let (process, rest) = message.split_once(' ')?;
        let (base, keys) = rest.rsplit_once('|')?;
        let mut keys = keys.split_whitespace().map(|id| id.parse().ok());
        let scope = keys.next().map_or(Some(None), |scope| scope.map(Some))?;
        Some(Self { process: process.parse().ok()?, base, scope, ids: keys.collect::<Option<_>>()? })
    }
}

trait Forget: Send + Sync {
    fn forget(&self, scope: Option<u64>, ids: &[u64]);
}

/// The entries of one type that were read a moment ago.
pub(crate) struct Near<P> {
    memory: MemoryStore<P>,
    /// How often something changed, by scope. An answer from Redis may be older than such a change.
    changes: [Mutex<u64>; PARTS],
    base: Arc<str>,
    held: Held,
}

impl<P: Projection> Near<P> {
    fn changes(&self, scope: u64) -> MutexGuard<'_, u64> {
        // Guilds have their time in the upper bits, so the lower ones are often alike.
        let part = (scope ^ scope >> 22) as usize % PARTS;
        lock(self.changes.get(part).expect("the remainder is less than the number of parts"))
    }

    pub fn get(&self, key: Key) -> Option<Arc<P>> {
        now(self.memory.get(key)).flatten()
    }

    /// Call this before asking Redis.
    pub fn before(&self, key: Key) -> u64 {
        *self.changes(key.scope)
    }

    /// Holds an answer, unless something changed since `before`.
    pub fn hold(&self, key: Key, entry: &Arc<P>, before: u64) {
        let changes = self.changes(key.scope);
        if *changes == before {
            now(self.memory.set(vec![(key, entry.clone())]));
        }
    }

    /// Changes what is held, and returns the command that tells the other processes.
    pub fn set(&self, entries: &[(Key, Arc<P>)]) -> Vec<Cmd> {
        for (key, entry) in entries {
            let mut changes = self.changes(key.scope);
            *changes += 1;
            // What nobody read lately is not worth the memory, and a start brings very much at once.
            if self.get(*key).is_some() {
                now(self.memory.set(vec![(*key, entry.clone())]));
            }
        }
        self.tell(entries.iter().map(|(key, _)| *key))
    }

    pub fn remove(&self, keys: &[Key]) -> Vec<Cmd> {
        keys.iter().for_each(|key| self.forget(Some(key.scope), &[key.id]));
        self.tell(keys.iter().copied())
    }

    /// Forgets a scope, or everything.
    pub fn clear(&self, scope: Option<u64>) -> Cmd {
        self.forget(scope, &[]);
        self.publish(scope, &[])
    }

    fn tell(&self, keys: impl Iterator<Item = Key>) -> Vec<Cmd> {
        let mut scopes = HashMap::<u64, Vec<u64>>::new();
        keys.for_each(|key| scopes.entry(key.scope).or_default().push(key.id));
        scopes.iter().map(|(&scope, ids)| self.publish(Some(scope), if ids.len() > MANY { &[] } else { ids })).collect()
    }

    fn publish(&self, scope: Option<u64>, ids: &[u64]) -> Cmd {
        let mut message = format!("{} {}|", self.held.process, self.base);
        for id in scope.iter().chain(ids) {
            message.push_str(&format!("{id} "));
        }
        let mut publish = cmd("PUBLISH");
        publish.arg(&*self.held.channel).arg(message);
        publish
    }
}

impl<P: Projection> Forget for Near<P> {
    fn forget(&self, scope: Option<u64>, ids: &[u64]) {
        let Some(scope) = scope else {
            self.changes.iter().for_each(|changes| *lock(changes) += 1);
            now(self.memory.clear_all());
            return;
        };
        let mut changes = self.changes(scope);
        *changes += 1;
        if ids.is_empty() {
            now(self.memory.clear(scope));
        } else {
            now(self.memory.remove(ids.iter().map(|&id| Key { scope, id }).collect()));
        }
    }
}

/// The memory never waits, so this can run while a lock is held.
fn now<T>(work: impl Future<Output = T>) -> Option<T> {
    work.now_or_never()
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kido_core::cache::conformance::{Note, note};

    fn near() -> Near<Note> {
        Near {
            memory: InMemory.open(Policy::new().limit(LIMIT).ttl(Duration::from_secs(5))),
            changes: std::array::from_fn(|_| Mutex::new(0)),
            base: "kido:a<b, c>:".into(),
            held: Held::new(Duration::from_secs(5), "kido"),
        }
    }

    #[test]
    fn an_answer_that_is_too_old_is_not_held() {
        let (near, key) = (near(), Key { scope: 1, id: 2 });
        let before = near.before(key);
        near.hold(key, &note(1), before);
        assert_eq!(near.get(key), Some(note(1)));
        near.set(&[(key, note(2))]);
        assert_eq!(near.get(key), Some(note(2)));
        near.hold(key, &note(1), before);
        assert_eq!(near.get(key), Some(note(2)), "Redis answered before the change");
        near.remove(&[key]);
        assert_eq!(near.get(key), None);
        near.hold(key, &note(2), before);
        assert_eq!(near.get(key), None);
        near.set(&[(key, note(3))]);
        assert_eq!(near.get(key), None, "only what was read is held");
    }

    #[test]
    fn others_learn_what_changed() {
        let (near, process) = (near(), near().held.process);
        let message = |command: Cmd| {
            let arguments = command.args_iter().filter_map(|argument| match argument {
                redis::Arg::Simple(text) => Some(String::from_utf8(text.to_vec()).unwrap()),
                _ => None,
            });
            arguments.last().unwrap()
        };
        let key = |id| Key { scope: 7, id };
        let one = message(near.remove(&[key(1), key(2)]).remove(0));
        let change = Change::read(&one).unwrap();
        assert_eq!((change.base, change.scope, change.ids), ("kido:a<b, c>:", Some(7), vec![1, 2]));
        assert_eq!(change.process, near.held.process);
        assert_ne!(change.process, process);
        let many: Vec<_> = (0..60).map(key).collect();
        let many = message(near.remove(&many).remove(0));
        assert_eq!(Change::read(&many).map(|change| (change.scope, change.ids)), Some((Some(7), vec![])));
        let all = message(near.clear(None));
        assert_eq!(Change::read(&all).map(|change| (change.scope, change.ids)), Some((None, vec![])));
        assert!(Change::read("5 base|x").is_none());
    }
}

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

use tokio::time::Instant;

use super::{Cache, Key, Policy, Projection, Store};

/// Parts with a lock each, so that a busy guild does not slow down the others.
const SHARDS: usize = 64;

/// Keeps entries in the memory of the bot. They are gone when it stops.
#[derive(Clone, Copy, Debug, Default)]
pub struct InMemory;

impl Cache for InMemory {
    type Store<P: Projection> = MemoryStore<P>;

    fn open<P: Projection>(&self, policy: Policy) -> MemoryStore<P> {
        MemoryStore::new(policy)
    }
}

/// The entries of one projection in memory.
pub struct MemoryStore<P> {
    shards: Box<[RwLock<Shard<P>>]>,
    /// Spreads a scope over all shards. Otherwise, a limit would be reached in one shard much earlier
    /// than in the others.
    spread: bool,
}

impl<P> fmt::Debug for MemoryStore<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore").finish_non_exhaustive()
    }
}

impl<P> MemoryStore<P> {
    pub(super) fn new(policy: Policy) -> Self {
        // Each shard gets its share of the limit, so small limits need few shards to be exact.
        let shards = policy.limit.map_or(SHARDS, |limit| (limit / 256).clamp(1, SHARDS));
        let shard = |index: usize| {
            let limit = policy.limit.map(|limit| limit / shards + usize::from(index < limit % shards));
            let age =
                (limit.is_some() || policy.ttl.is_some()).then(|| Age { limit, ttl: policy.ttl, ..Age::default() });
            RwLock::new(Shard { scopes: IdMap::default(), age })
        };
        Self { shards: (0..shards).map(shard).collect(), spread: policy.limit.is_some() }
    }

    fn shard(&self, key: Key) -> &RwLock<Shard<P>> {
        let by_id = self.spread || key.scope == 0;
        let hash = mix(if by_id { key.id ^ key.scope.rotate_left(32) } else { key.scope });
        // The high bits, because the maps inside use the low ones.
        let index = (hash >> 32) as usize % self.shards.len();
        self.shards.get(index).expect("the remainder is less than the number of shards")
    }

    /// Puts back an entry that was written some time ago.
    pub(super) fn restore(&self, key: Key, value: Arc<P>, age: Duration) {
        // A clock that began later cannot tell the age. Such an entry may be too old.
        let Some(at) = Instant::now().checked_sub(age) else { return };
        write(self.shard(key)).set(key, value, at);
    }

    pub(super) fn parts(&self) -> usize {
        self.shards.len()
    }

    /// Hands out the entries of one part, the oldest first, and how long ago they were written.
    pub(super) fn visit(&self, part: usize, mut visit: impl FnMut(Key, &P, Duration)) {
        let Some(shard) = self.shards.get(part).map(read) else { return };
        let find = |key: Key| shard.scopes.get(&key.scope)?.get(&key.id);
        let Some(age) = &shard.age else {
            for (&scope, entries) in &shard.scopes {
                entries.iter().for_each(|(&id, entry)| visit(Key { scope, id }, entry, Duration::ZERO));
            }
            return;
        };
        for &(key, number) in &age.order {
            if let Some(&(current, at)) = age.written.get(&key)
                && current == number
                && let Some(entry) = find(key)
            {
                visit(key, entry, at.elapsed());
            }
        }
    }

    /// The shards that can have entries of a scope.
    fn shards_of(&self, scope: u64) -> &[RwLock<Shard<P>>] {
        if self.spread || scope == 0 { &self.shards } else { std::slice::from_ref(self.shard(Key { scope, id: 0 })) }
    }
}

// Nothing can panic while a lock is held and leave a shard half changed, so poison means nothing here.
fn read<P>(shard: &RwLock<Shard<P>>) -> RwLockReadGuard<'_, Shard<P>> {
    shard.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<P>(shard: &RwLock<Shard<P>>) -> RwLockWriteGuard<'_, Shard<P>> {
    shard.write().unwrap_or_else(PoisonError::into_inner)
}

struct Shard<P> {
    scopes: IdMap<IdMap<Arc<P>>>,
    /// Only there with a limit or a time, because it needs about 60 bytes per entry.
    age: Option<Age>,
}

/// Remembers when entries were written.
#[derive(Default)]
struct Age {
    limit: Option<usize>,
    ttl: Option<Duration>,
    /// Entries in the order they were written. One that was written again or removed since is still
    /// there, but its number is no longer the one in `written`.
    order: VecDeque<(Key, u64)>,
    written: HashMap<Key, (u64, Instant)>,
    next: u64,
}

impl Age {
    fn expired(&self, key: Key) -> bool {
        let written = self.written.get(&key).map(|&(_, written)| written);
        self.ttl.zip(written).is_some_and(|(ttl, written)| written.elapsed() >= ttl)
    }

    fn write(&mut self, key: Key, at: Instant) {
        self.next += 1;
        self.written.insert(key, (self.next, at));
        self.order.push_back((key, self.next));
        if self.order.len() > 2 * self.written.len() + 64 {
            let written = &self.written;
            self.order.retain(|(key, number)| written.get(key).is_some_and(|(current, _)| current == number));
        }
    }

    /// Takes out the oldest entry if it has to go.
    fn next_to_drop(&mut self) -> Option<Key> {
        while let Some(&(key, number)) = self.order.front() {
            let current = self.written.get(&key).is_some_and(|(current, _)| *current == number);
            if current && self.limit.is_none_or(|limit| self.written.len() <= limit) && !self.expired(key) {
                return None;
            }
            self.order.pop_front();
            if current {
                self.written.remove(&key);
                return Some(key);
            }
        }
        None
    }
}

impl<P> Shard<P> {
    fn set(&mut self, key: Key, value: Arc<P>, at: Instant) {
        self.scopes.entry(key.scope).or_default().insert(key.id, value);
        if let Some(age) = &mut self.age {
            age.write(key, at);
        }
        self.drop_old();
    }

    fn drop_old(&mut self) {
        while let Some(key) = self.age.as_mut().and_then(Age::next_to_drop) {
            self.take(key);
        }
    }

    fn take(&mut self, key: Key) {
        if let Some(scope) = self.scopes.get_mut(&key.scope) {
            scope.remove(&key.id);
            if scope.is_empty() {
                self.scopes.remove(&key.scope);
            }
        }
    }

    fn is_expired(&self, key: Key) -> bool {
        self.age.as_ref().is_some_and(|age| age.expired(key))
    }
}

impl<P: Projection> Store<P> for MemoryStore<P> {
    async fn get(&self, key: Key) -> Option<Arc<P>> {
        let shard = read(self.shard(key));
        let value = shard.scopes.get(&key.scope)?.get(&key.id)?;
        (!shard.is_expired(key)).then(|| value.clone())
    }

    async fn set(&self, entries: Vec<(Key, Arc<P>)>) {
        if !self.spread {
            // The start of a guild brings many entries for one scope. Making room for them at once keeps
            // the map as small as possible.
            if let Some((first, _)) = entries.first().filter(|(first, _)| first.scope != 0 && entries.len() > 1) {
                write(self.shard(*first)).scopes.entry(first.scope).or_default().reserve(entries.len());
            }
        }
        for (key, value) in entries {
            write(self.shard(key)).set(key, value, Instant::now());
        }
    }

    async fn remove(&self, keys: Vec<Key>) {
        for key in keys {
            let mut shard = write(self.shard(key));
            shard.take(key);
            if let Some(age) = &mut shard.age {
                age.written.remove(&key);
            }
        }
    }

    async fn list(&self, scope: u64) -> Vec<(u64, Arc<P>)> {
        let mut entries = Vec::new();
        for shard in self.shards_of(scope) {
            let shard = read(shard);
            let Some(found) = shard.scopes.get(&scope) else { continue };
            let current = found.iter().filter(|&(&id, _)| !shard.is_expired(Key { scope, id }));
            entries.extend(current.map(|(&id, value)| (id, value.clone())));
        }
        entries
    }

    async fn ids(&self, scope: u64) -> Vec<u64> {
        let of = |shard: &RwLock<Shard<P>>| -> Vec<u64> {
            read(shard).scopes.get(&scope).map(|entries| entries.keys().copied().collect()).unwrap_or_default()
        };
        self.shards_of(scope).iter().flat_map(of).collect()
    }

    async fn clear(&self, scope: u64) {
        for shard in self.shards_of(scope) {
            let mut shard = write(shard);
            let removed = shard.scopes.remove(&scope);
            if let (Some(age), Some(removed)) = (&mut shard.age, &removed) {
                for &id in removed.keys() {
                    age.written.remove(&Key { scope, id });
                }
            }
        }
    }

    async fn clear_all(&self) {
        for shard in &self.shards {
            let mut shard = write(shard);
            shard.scopes = IdMap::default();
            if let Some(age) = &mut shard.age {
                *age = Age { limit: age.limit, ttl: age.ttl, ..Age::default() };
            }
        }
    }

    async fn count(&self) -> usize {
        let entries = |shard: &RwLock<Shard<P>>| {
            let mut shard = write(shard);
            shard.drop_old();
            shard.scopes.values().map(HashMap::len).sum::<usize>()
        };
        self.shards.iter().map(entries).sum()
    }
}

pub(super) type IdMap<V> = HashMap<u64, V, BuildHasherDefault<IdHasher>>;

/// Hashes IDs from Discord, which are spread well enough for a much simpler hash than the default.
#[derive(Default)]
pub(super) struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, id: u64) {
        self.0 = mix(self.0 ^ id);
    }
}

fn mix(id: u64) -> u64 {
    let product = id.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    product ^ (product >> 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::conformance;
    use crate::cache::conformance::Note;

    #[tokio::test]
    async fn passes_the_shared_tests() {
        conformance::check(&InMemory).await;
    }

    #[tokio::test(start_paused = true)]
    async fn bookkeeping_stays_small() {
        let store = MemoryStore::new(Policy::new().limit(1000).ttl(Duration::from_secs(60)));
        for round in 0..50_000u64 {
            let key = Key { scope: round % 7 + 1, id: round % 3_000 };
            store.set(vec![(key, Arc::new(Note::new(round)))]).await;
            if round % 3 == 0 {
                store.remove(vec![Key { scope: round % 7 + 1, id: round % 500 }]).await;
            }
        }
        assert!(store.count().await <= 1000);
        for shard in &store.shards {
            let shard = read(shard);
            let age = shard.age.as_ref().unwrap();
            let entries: usize = shard.scopes.values().map(HashMap::len).sum();
            assert_eq!(entries, age.written.len());
            assert!(age.order.len() <= 2 * entries + 65);
        }
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(store.count().await, 0);
        assert!(store.shards.iter().all(|shard| read(shard).scopes.is_empty()));
    }

    #[test]
    fn a_limit_is_shared_out_completely() {
        for limit in [0, 1, 255, 1000, 100_003] {
            let store = MemoryStore::<Note>::new(Policy::new().limit(limit));
            let shares = store.shards.iter().filter_map(|shard| read(shard).age.as_ref()?.limit);
            assert_eq!(shares.sum::<usize>(), limit);
        }
    }
}

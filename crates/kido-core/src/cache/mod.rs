//! Keeping what Discord sends, so that handlers do not have to ask for it.
//!
//! Nothing is kept unless you say so. You choose each resource, its fields, how much of it and for
//! how long:
//!
//! ```
//! use kido_core::cache::{Caching, InMemory, Policy, Projection};
//! use kido_core::model::{Guild, Member};
//! use serde::{Deserialize, Serialize};
//!
//! /// All this bot needs to know about members.
//! #[derive(Clone, Serialize, Deserialize)]
//! struct MemberName {
//!     nick: Option<Box<str>>,
//! }
//!
//! impl Projection for MemberName {
//!     type Of = Member;
//!
//!     fn project(member: &Member) -> Self {
//!         Self { nick: member.nick.as_deref().map(Into::into) }
//!     }
//! }
//!
//! let cache = Caching::new(InMemory).keep::<Guild>(Policy::new()).keep::<MemberName>(Policy::new().limit(100_000));
//! ```
//!
//! Pass this to [`ClientBuilder::cache`](crate::client::ClientBuilder::cache), and read with
//! `ctx.cache().get::<MemberName>((guild_id, user_id)).await`.
//!
//! The cache is up to date with an event before its handlers run. While the bot is offline, it misses
//! what happens, so things that were deleted in that time can stay in a cache that outlives the bot.
//! Give those a [`Policy::ttl`].

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod memory;
mod repair;
mod resource;
mod saved;
mod users;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::join_all;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::BoxFuture;
use crate::access::{ChannelAccess, GuildAccess, MemberAccess, RoleAccess};
use crate::gateway::{Decode, Incoming, Wanted};
use crate::model::event::EventKind;
use crate::model::{Intents, UserId};
pub use memory::{InMemory, MemoryStore};
pub use repair::{Loadable, Repaired};
use resource::Change;
use resource::sealed::{Feed, ToScope};
pub use resource::{InviteKey, Resource};
pub(crate) use saved::create_private;
pub use saved::{SavedInMemory, SavedStore};

/// What is kept of a resource.
///
/// The resources themselves are projections that keep everything, for example `Channel`. A type of your
/// own with only the fields you need saves most of the memory.
pub trait Projection: Clone + Serialize + DeserializeOwned + Send + Sync + 'static {
    /// The resource it is made from.
    type Of: Resource;

    /// Takes the fields to keep.
    fn project(resource: &Self::Of) -> Self;

    /// What to store: the fields, together with what only the key says.
    #[doc(hidden)]
    fn keep(resource: &Self::Of, _: Key) -> Arc<Self> {
        Arc::new(Self::project(resource))
    }
}

/// How much to keep and for how long. Without limits, things stay until Discord says they are gone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[must_use]
pub struct Policy {
    /// Most entries. The ones written longest ago make room for new ones.
    pub limit: Option<usize>,
    /// Time after which an entry is gone, counted from when it was last written.
    pub ttl: Option<Duration>,
    /// Whether entries stay when Discord says that the thing was deleted.
    pub keep_deleted: bool,
}

impl Policy {
    /// Keeps everything until it is deleted.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps at most this many entries over all guilds. New ones replace those written longest ago.
    pub fn limit(mut self, entries: usize) -> Self {
        self.limit = Some(entries);
        self
    }

    /// Forgets entries this long after they were last written.
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// Keeps entries after they are deleted on Discord, for example to log deleted messages.
    /// Use it with a limit or a time.
    pub fn keep_deleted(mut self) -> Self {
        self.keep_deleted = true;
        self
    }
}

/// Where an entry is found: inside a guild, inside a channel for messages, or at the top with scope 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    /// ID of the guild, or of the channel for messages. 0 for guilds and users.
    pub scope: u64,
    /// ID of the thing itself.
    pub id: u64,
}

/// A place to keep things in, such as memory or a database.
///
/// Check your own implementation with the tests in `kido_core::cache::conformance`, which needs the
/// feature `conformance`.
pub trait Cache: Send + Sync + 'static {
    /// Holds the entries of one projection.
    type Store<P: Projection>: Store<P>;

    /// Opens the store for a projection.
    fn open<P: Projection>(&self, policy: Policy) -> Self::Store<P>;
}

/// The entries of one projection.
///
/// None of this can fail: a store that has a problem logs it and acts as if the entry was not there.
pub trait Store<P: Projection>: Send + Sync + 'static {
    /// Reads one entry.
    fn get(&self, key: Key) -> impl Future<Output = Option<Arc<P>>> + Send;
    /// Writes entries, replacing those that exist.
    fn set(&self, entries: Vec<(Key, Arc<P>)>) -> impl Future<Output = ()> + Send;
    /// Deletes entries. Missing ones are no problem.
    fn remove(&self, keys: Vec<Key>) -> impl Future<Output = ()> + Send;
    /// Reads every entry of a scope, in no particular order.
    fn list(&self, scope: u64) -> impl Future<Output = Vec<(u64, Arc<P>)>> + Send;
    /// The ID of every entry of a scope, in no particular order.
    fn ids(&self, scope: u64) -> impl Future<Output = Vec<u64>> + Send {
        async move { self.list(scope).await.into_iter().map(|(id, _)| id).collect() }
    }
    /// Reads several entries of a scope. Missing ones are left out.
    fn get_many(&self, scope: u64, ids: Vec<u64>) -> impl Future<Output = Vec<(u64, Arc<P>)>> + Send {
        async move {
            let mut entries = Vec::with_capacity(ids.len());
            for id in ids {
                entries.extend(self.get(Key { scope, id }).await.map(|entry| (id, entry)));
            }
            entries
        }
    }
    /// Deletes every entry of a scope.
    fn clear(&self, scope: u64) -> impl Future<Output = ()> + Send;
    /// Deletes every entry.
    fn clear_all(&self) -> impl Future<Output = ()> + Send;
    /// The number of entries in all scopes.
    fn count(&self) -> impl Future<Output = usize> + Send;
    /// Waits until everything written before is stored. The bot calls this when it stops, so only
    /// stores that write later than they are told need it.
    fn flush(&self) -> impl Future<Output = ()> + Send {
        async {}
    }
}

/// Keeps nothing. Useful to switch a cache off without changing the code that reads it.
#[derive(Clone, Copy, Debug)]
pub struct NoCache;

impl Cache for NoCache {
    type Store<P: Projection> = NoCache;

    fn open<P: Projection>(&self, _: Policy) -> NoCache {
        NoCache
    }
}

impl<P: Projection> Store<P> for NoCache {
    async fn get(&self, _: Key) -> Option<Arc<P>> {
        None
    }

    async fn set(&self, _: Vec<(Key, Arc<P>)>) {}

    async fn remove(&self, _: Vec<Key>) {}

    async fn list(&self, _: u64) -> Vec<(u64, Arc<P>)> {
        Vec::new()
    }

    async fn clear(&self, _: u64) {}

    async fn clear_all(&self) {}

    async fn count(&self) -> usize {
        0
    }
}

/// What to keep, and where.
#[must_use = "pass it to `ClientBuilder::cache`"]
pub struct Caching<C> {
    cache: C,
    kept: Vec<Kept>,
    bot: Arc<OnceLock<UserId>>,
}

impl<C> fmt::Debug for Caching<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Caching").finish_non_exhaustive()
    }
}

impl<C: Cache> Caching<C> {
    /// Keeps nothing yet.
    pub fn new(cache: C) -> Self {
        Self { cache, kept: Vec::new(), bot: Arc::default() }
    }

    /// Keeps a resource. `P` is either the resource itself, such as `Guild`, or a type of your own that
    /// implements [`Projection`].
    ///
    /// This requests the intents that are needed to stay up to date.
    pub fn keep<P: Projection>(mut self, policy: Policy) -> Self {
        let store: Arc<dyn ErasedStore<P>> = Arc::new(self.cache.open::<P>(policy));
        self.kept.push(Kept {
            projection: TypeId::of::<P>(),
            name: std::any::type_name::<P>(),
            resource: P::Of::NAME,
            store: Box::new(store.clone()),
            keeper: Arc::new(Keeper { store, keep_deleted: policy.keep_deleted, only: None }),
            events: P::Of::events(),
            intents: P::Of::INTENTS,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        });
        self
    }

    /// Keeps what permissions depend on: the owner of each guild, the permissions of its roles, the
    /// overwrites of its channels and the roles of the bot.
    ///
    /// [`BaseContext::permissions`](crate::context::BaseContext::permissions) and the checks of prefix
    /// commands then work without asking Discord. You do not need this if you keep `Guild`, `Role`,
    /// `Channel` and `Member` as a whole.
    pub fn keep_permissions(self) -> Self {
        let mut caching = self
            .keep::<GuildAccess>(Policy::new())
            .keep::<RoleAccess>(Policy::new())
            .keep::<ChannelAccess>(Policy::new());
        let store: Arc<dyn ErasedStore<MemberAccess>> = Arc::new(caching.cache.open(Policy::new()));
        caching.kept.push(Kept {
            projection: TypeId::of::<MemberAccess>(),
            name: std::any::type_name::<MemberAccess>(),
            resource: <MemberAccess as Projection>::Of::NAME,
            store: Box::new(store.clone()),
            keeper: Arc::new(Keeper { store, keep_deleted: false, only: Some(caching.bot.clone()) }),
            events: <MemberAccess as Projection>::Of::events(),
            // Discord sends changes of the bot itself without the intent for members.
            intents: Intents::GUILDS,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        });
        caching
    }
}

/// A store and everything the client needs to feed it.
struct Kept {
    projection: TypeId,
    name: &'static str,
    resource: &'static str,
    /// An `Arc<dyn ErasedStore<P>>`.
    store: Box<dyn Any + Send + Sync>,
    keeper: Arc<dyn Update>,
    events: Vec<(EventKind, Decode)>,
    intents: Intents,
    /// How often somebody asked for an entry that was there, and that was not.
    hits: AtomicU64,
    misses: AtomicU64,
}

/// The bot's cache, from `ctx.cache()` or `client.cache()`.
#[derive(Default)]
pub struct Caches {
    kept: HashMap<TypeId, Kept>,
    bots: Vec<Arc<OnceLock<UserId>>>,
}

impl fmt::Debug for Caches {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.kept.values().map(|kept| kept.name)).finish()
    }
}

type KeyOf<P> = <<P as Projection>::Of as Resource>::Key;

impl Caches {
    pub(crate) fn add<C>(&mut self, caching: Caching<C>) -> Result<(), String> {
        for kept in caching.kept {
            let name = kept.name;
            if self.kept.insert(kept.projection, kept).is_some() {
                return Err(format!("the cache keeps `{name}` twice"));
            }
        }
        self.bots.push(caching.bot);
        Ok(())
    }

    /// Says who the bot is, before the first event.
    pub(crate) fn set_bot(&self, bot: UserId) {
        for cell in &self.bots {
            cell.get_or_init(|| bot);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub(crate) fn want(&self, wanted: &mut Wanted) -> Intents {
        self.kept.values().fold(Intents::empty(), |intents, kept| {
            kept.events.iter().for_each(|&event| wanted.add_decoder(event));
            intents | kept.intents
        })
    }

    /// Brings every store up to date with an event.
    pub(crate) async fn update(&self, incoming: &Incoming) {
        // Projections and stores are user code, and a panic would end the task that hands out events.
        let updates = self.kept.values().filter_map(|kept| {
            let update = catch_unwind(AssertUnwindSafe(|| kept.keeper.update(incoming))).unwrap_or_else(panicked)?;
            Some(AssertUnwindSafe(update).catch_unwind())
        });
        let updates: Vec<_> = updates.collect();
        // With a store that takes time, they would otherwise wait for each other.
        for result in join_all(updates).await {
            result.unwrap_or_else(|panic| panicked(panic).unwrap_or_default());
        }
    }

    /// Whether a type is kept and changes with an event. Otherwise, says what is wrong.
    pub(crate) fn check_old<P: Projection>(&self, event: EventKind) -> Result<(), String> {
        let (name, event_name) = (std::any::type_name::<P>(), event.name());
        match self.kept.get(&TypeId::of::<P>()) {
            None => Err(format!("a handler wants the old `{name}` of {event_name}, but the cache does not keep it")),
            Some(kept) if !kept.events.iter().any(|(kind, _)| *kind == event) => {
                Err(format!("a handler wants the old `{name}` of {event_name}, which does not change any"))
            }
            Some(_) => Ok(()),
        }
    }

    /// Reads what an event is about to change.
    pub(crate) async fn old<P: Projection>(&self, incoming: &Incoming) -> Old<P> {
        let change = P::Of::change(incoming.kind, &*incoming.event);
        let (Some(change), Some(store)) = (change, self.store::<P>()) else { return Old(Vec::new()) };
        let keys = match change {
            Change::Set(entries) => entries.into_iter().map(|(key, _)| key).collect(),
            Change::Make(key, _) => vec![key],
            Change::Remove(keys) => keys,
            Change::Clear(scope) | Change::Replace(scope, _) => {
                return Old(store.list(scope).await.into_iter().map(|(_, entry)| entry).collect());
            }
        };
        let mut old = Vec::new();
        for key in keys {
            old.extend(store.get(key).await);
        }
        Old(old)
    }

    /// The same without what stays as it is. `None` if that is everything.
    pub(crate) async fn old_if_changed<P: Projection + PartialEq>(&self, incoming: &Incoming) -> Option<Old<P>> {
        let (Some(Change::Set(entries)), Some(store)) =
            (P::Of::change(incoming.kind, &*incoming.event), self.store::<P>())
        else {
            return Some(self.old(incoming).await);
        };
        let entries: Vec<_> = entries.into_iter().map(|(key, resource)| (key, P::keep(resource, key))).collect();
        let (mut old, mut changed) = (Vec::new(), false);
        for (key, new) in entries {
            let before = store.get(key).await;
            if before.as_ref() != Some(&new) {
                changed = true;
                old.extend(before);
            }
        }
        changed.then_some(Old(old))
    }

    pub(crate) async fn flush(&self) {
        for kept in self.kept.values() {
            kept.keeper.flush().await;
        }
    }

    /// Whether something of this type is kept.
    pub fn keeps<P: Projection>(&self) -> bool {
        self.kept.contains_key(&TypeId::of::<P>())
    }

    /// Like [`get`](Self::get), for what the bot may not keep at all.
    pub(crate) async fn find<P: Projection>(&self, key: impl Into<KeyOf<P>>) -> Option<Arc<P>> {
        if self.keeps::<P>() { self.get(key).await } else { None }
    }

    fn store<P: Projection>(&self) -> Option<&dyn ErasedStore<P>> {
        let store =
            self.kept.get(&TypeId::of::<P>()).and_then(|kept| kept.store.downcast_ref::<Arc<dyn ErasedStore<P>>>());
        if store.is_none() {
            let name = std::any::type_name::<P>();
            tracing::error!("`{name}` is not in the cache, add `.keep::<{name}>(..)` where the bot is put together");
        }
        store.map(|store| &**store)
    }

    /// Reads one entry. `None` if it is not there or this type is not kept.
    ///
    /// Things that belong to a guild need its ID as well: `get::<Role>((guild_id, role_id))`. Messages
    /// need the ID of their channel.
    ///
    /// Nothing is copied: the entry is shared with the cache, and stays as it is when the cache gets a newer one.
    pub async fn get<P: Projection>(&self, key: impl Into<KeyOf<P>>) -> Option<Arc<P>> {
        let entry = self.store::<P>()?.get(key.into().into()).await;
        if let Some(kept) = self.kept.get(&TypeId::of::<P>()) {
            let counter = if entry.is_some() { &kept.hits } else { &kept.misses };
            counter.fetch_add(1, Ordering::Relaxed);
        }
        entry
    }

    /// Goes through the entries of a guild, or of a channel for messages, in parts of a few hundred. This
    /// needs far less memory than [`list`](Self::list) if there are many.
    ///
    /// ```
    /// # use kido_core::cache::Caches;
    /// # use kido_core::model::{GuildId, Member};
    /// async fn boosters(cache: &Caches, guild: GuildId) -> usize {
    ///     let mut parts = cache.scan::<Member>(guild).await;
    ///     let mut boosters = 0;
    ///     while let Some(part) = parts.next().await {
    ///         boosters += part.iter().filter(|(_, member)| member.premium_since.is_some()).count();
    ///     }
    ///     boosters
    /// }
    /// ```
    pub async fn scan<P: Projection>(&self, scope: impl Into<<P::Of as Resource>::Scope>) -> Scan<'_, P> {
        let scope = scope.into().raw();
        let store = self.store::<P>();
        let ids = match store {
            Some(store) => store.ids(scope).await,
            None => Vec::new(),
        };
        Scan { store, scope, ids }
    }

    /// Finds the entries of a guild, or of a channel for messages, that `filter` accepts.
    ///
    /// ```
    /// # use kido_core::cache::Caches;
    /// # use kido_core::model::{GuildId, Member, RoleId};
    /// # async fn example(cache: &Caches, guild: GuildId, role: RoleId) {
    /// let team = cache.search::<Member>(guild, |member| member.roles.contains(&role)).await;
    /// # }
    /// ```
    pub async fn search<P: Projection>(
        &self,
        scope: impl Into<<P::Of as Resource>::Scope>,
        mut filter: impl FnMut(&P) -> bool,
    ) -> Vec<(<P::Of as Resource>::Id, Arc<P>)> {
        let mut parts = self.scan::<P>(scope).await;
        let mut found = Vec::new();
        while let Some(part) = parts.next().await {
            found.extend(part.into_iter().filter(|(_, entry)| filter(entry)));
        }
        found
    }

    /// Reads every entry of a guild, or of a channel for messages, with its ID. Guilds and users are not
    /// part of anything, so for them it is `list::<Guild>(())`.
    pub async fn list<P: Projection>(
        &self,
        scope: impl Into<<P::Of as Resource>::Scope>,
    ) -> Vec<(<P::Of as Resource>::Id, Arc<P>)> {
        match self.store::<P>() {
            Some(store) => {
                let entries = store.list(scope.into().raw()).await;
                entries.into_iter().map(|(id, value)| (id.into(), value)).collect()
            }
            None => Vec::new(),
        }
    }

    /// Writes an entry, for example after asking Discord for something that was not in the cache.
    pub async fn insert<P: Projection>(&self, key: impl Into<KeyOf<P>>, resource: &P::Of) {
        if let Some(store) = self.store::<P>() {
            let key = key.into().into();
            store.set(vec![(key, P::keep(resource, key))]).await;
        }
    }

    /// Forgets an entry.
    pub async fn remove<P: Projection>(&self, key: impl Into<KeyOf<P>>) {
        if let Some(store) = self.store::<P>() {
            store.remove(vec![key.into().into()]).await;
        }
    }

    /// The number of entries kept of a type.
    pub async fn count<P: Projection>(&self) -> usize {
        match self.store::<P>() {
            Some(store) => store.count().await,
            None => 0,
        }
    }

    /// Forgets everything. It fills up again with what Discord sends from then on.
    pub async fn clear(&self) {
        for kept in self.kept.values() {
            kept.keeper.clear().await;
        }
    }

    /// Reads an entry as JSON, for tools that do not know the type. The name is that of a resource, such
    /// as `member`, or of a projection's type, both as in [`CacheStats`].
    pub async fn get_json(&self, name: &str, key: Key) -> Option<Value> {
        self.named(name)?.get_json(key).await
    }

    /// Reads every entry of a guild, of a channel for messages, or with scope 0 of what is in neither.
    /// See [`get_json`](Self::get_json) for the name.
    pub async fn list_json(&self, name: &str, scope: u64) -> Vec<(u64, Value)> {
        match self.named(name) {
            Some(keeper) => keeper.list_json(scope).await,
            None => Vec::new(),
        }
    }

    fn named(&self, name: &str) -> Option<&dyn Update> {
        self.kept.values().find(|kept| kept.resource == name || kept.name == name).map(|kept| &*kept.keeper)
    }

    /// What is kept with its hits and misses. Unlike [`stats`](Self::stats), this asks no store.
    pub(crate) fn uses(&self) -> Vec<(&'static str, u64, u64)> {
        let uses = |kept: &Kept| (kept.name, kept.hits.load(Ordering::Relaxed), kept.misses.load(Ordering::Relaxed));
        self.kept.values().map(uses).collect()
    }

    /// What is kept and how many entries there are.
    pub async fn stats(&self) -> Vec<CacheStats> {
        let mut stats = Vec::new();
        for kept in self.kept.values() {
            stats.push(CacheStats {
                projection: kept.name,
                resource: kept.resource,
                entries: kept.keeper.count().await,
                hits: kept.hits.load(Ordering::Relaxed),
                misses: kept.misses.load(Ordering::Relaxed),
            });
        }
        stats.sort_by_key(|stats| (stats.resource, stats.projection));
        stats
    }
}

/// What the cache knew before an event, for
/// [`ClientBuilder::event_with_old`](crate::client::ClientBuilder::event_with_old).
///
/// Empty if the cache did not know it. Most events change one thing, which [`get`](Self::get) returns. Some
/// change several, such as [`MessageDeleteBulk`](crate::model::event::MessageDeleteBulk).
#[derive(Clone, Debug)]
pub struct Old<P>(Vec<Arc<P>>);

impl<P> Old<P> {
    /// The old value, or the first one if there are several.
    pub fn get(&self) -> Option<&P> {
        self.0.first().map(|old| &**old)
    }

    /// Every old value.
    pub fn iter(&self) -> impl Iterator<Item = &P> {
        self.0.iter().map(|old| &**old)
    }
}

impl<P> IntoIterator for Old<P> {
    type Item = Arc<P>;
    type IntoIter = std::vec::IntoIter<Arc<P>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// How much is kept of one type, from [`Caches::stats`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CacheStats {
    /// Name of the projection's type.
    pub projection: &'static str,
    /// The resource it is made from, such as `member`.
    pub resource: &'static str,
    /// Number of entries.
    pub entries: usize,
    /// How often [`Caches::get`] found what it looked for since the start of the bot.
    pub hits: u64,
    /// How often it did not.
    pub misses: u64,
}

/// Entries in parts, from [`Caches::scan`].
#[must_use]
pub struct Scan<'a, P> {
    store: Option<&'a dyn ErasedStore<P>>,
    scope: u64,
    /// What is still to come.
    ids: Vec<u64>,
}

impl<P> fmt::Debug for Scan<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scan").field("left", &self.ids.len()).finish_non_exhaustive()
    }
}

impl<P: Projection> Scan<'_, P> {
    /// The next entries with their IDs. What was deleted in the meantime is left out, so a part can even be
    /// empty. `None` at the end.
    pub async fn next(&mut self) -> Option<Vec<(<P::Of as Resource>::Id, Arc<P>)>> {
        if self.ids.is_empty() {
            return None;
        }
        let part = self.ids.split_off(self.ids.len().saturating_sub(500));
        let entries = self.store?.get_many(self.scope, part).await;
        Some(entries.into_iter().map(|(id, entry)| (id.into(), entry)).collect())
    }
}

/// [`Store`] with boxed futures, so that stores of different types fit together.
trait ErasedStore<P>: Send + Sync {
    fn get(&self, key: Key) -> BoxFuture<'_, Option<Arc<P>>>;
    fn set(&self, entries: Vec<(Key, Arc<P>)>) -> BoxFuture<'_, ()>;
    fn remove(&self, keys: Vec<Key>) -> BoxFuture<'_, ()>;
    fn list(&self, scope: u64) -> BoxFuture<'_, Vec<(u64, Arc<P>)>>;
    fn ids(&self, scope: u64) -> BoxFuture<'_, Vec<u64>>;
    fn get_many(&self, scope: u64, ids: Vec<u64>) -> BoxFuture<'_, Vec<(u64, Arc<P>)>>;
    fn clear(&self, scope: u64) -> BoxFuture<'_, ()>;
    fn clear_all(&self) -> BoxFuture<'_, ()>;
    fn count(&self) -> BoxFuture<'_, usize>;
    fn flush(&self) -> BoxFuture<'_, ()>;
}

impl<P: Projection, T: Store<P>> ErasedStore<P> for T {
    fn get(&self, key: Key) -> BoxFuture<'_, Option<Arc<P>>> {
        Box::pin(Store::get(self, key))
    }

    fn set(&self, entries: Vec<(Key, Arc<P>)>) -> BoxFuture<'_, ()> {
        Box::pin(Store::set(self, entries))
    }

    fn remove(&self, keys: Vec<Key>) -> BoxFuture<'_, ()> {
        Box::pin(Store::remove(self, keys))
    }

    fn list(&self, scope: u64) -> BoxFuture<'_, Vec<(u64, Arc<P>)>> {
        Box::pin(Store::list(self, scope))
    }

    fn ids(&self, scope: u64) -> BoxFuture<'_, Vec<u64>> {
        Box::pin(Store::ids(self, scope))
    }

    fn get_many(&self, scope: u64, ids: Vec<u64>) -> BoxFuture<'_, Vec<(u64, Arc<P>)>> {
        Box::pin(Store::get_many(self, scope, ids))
    }

    fn clear(&self, scope: u64) -> BoxFuture<'_, ()> {
        Box::pin(Store::clear(self, scope))
    }

    fn clear_all(&self) -> BoxFuture<'_, ()> {
        Box::pin(Store::clear_all(self))
    }

    fn count(&self) -> BoxFuture<'_, usize> {
        Box::pin(Store::count(self))
    }

    fn flush(&self) -> BoxFuture<'_, ()> {
        Box::pin(Store::flush(self))
    }
}

fn panicked<T>(_: Box<dyn Any + Send>) -> Option<T> {
    tracing::error!("a projection of the cache panicked");
    None
}

/// Works with a store without knowing its type.
trait Update: Send + Sync {
    /// `None` if the event changes nothing.
    fn update(&self, incoming: &Incoming) -> Option<BoxFuture<'_, ()>>;
    fn get_json(&self, key: Key) -> BoxFuture<'_, Option<Value>>;
    fn list_json(&self, scope: u64) -> BoxFuture<'_, Vec<(u64, Value)>>;
    fn clear(&self) -> BoxFuture<'_, ()>;
    fn count(&self) -> BoxFuture<'_, usize>;
    fn flush(&self) -> BoxFuture<'_, ()>;
}

struct Keeper<P> {
    store: Arc<dyn ErasedStore<P>>,
    keep_deleted: bool,
    /// The only user whose entries are kept.
    only: Option<Arc<OnceLock<UserId>>>,
}

impl<P: Projection> Update for Keeper<P> {
    fn update(&self, incoming: &Incoming) -> Option<BoxFuture<'_, ()>> {
        fn project<P: Projection>(entries: Vec<(Key, &P::Of)>) -> Vec<(Key, Arc<P>)> {
            entries.into_iter().map(|(key, resource)| (key, P::keep(resource, key))).collect()
        }

        let mut change = P::Of::change(incoming.kind, &*incoming.event)?;
        if let (Some(only), Change::Set(entries)) = (&self.only, &mut change) {
            entries.retain(|(key, _)| only.get().is_some_and(|user| user.get() == key.id));
        }
        match change {
            Change::Set(entries) if entries.is_empty() => None,
            Change::Set(entries) => Some(self.store.set(project(entries))),
            Change::Make(key, resource) => Some(self.store.set(project(vec![(key, &*resource)]))),
            Change::Remove(_) | Change::Clear(_) if self.keep_deleted => None,
            Change::Remove(keys) => Some(self.store.remove(keys)),
            Change::Clear(scope) => Some(self.store.clear(scope)),
            Change::Replace(_, entries) if self.keep_deleted => Some(self.store.set(project(entries))),
            Change::Replace(scope, entries) => {
                let entries = project(entries);
                Some(Box::pin(async move {
                    self.store.clear(scope).await;
                    self.store.set(entries).await;
                }))
            }
        }
    }

    fn get_json(&self, key: Key) -> BoxFuture<'_, Option<Value>> {
        Box::pin(async move { crate::model::to_value(&*self.store.get(key).await?).ok() })
    }

    fn list_json(&self, scope: u64) -> BoxFuture<'_, Vec<(u64, Value)>> {
        Box::pin(async move {
            let entries = self.store.list(scope).await;
            entries.into_iter().filter_map(|(id, entry)| Some((id, crate::model::to_value(&*entry).ok()?))).collect()
        })
    }

    fn clear(&self) -> BoxFuture<'_, ()> {
        self.store.clear_all()
    }

    fn count(&self) -> BoxFuture<'_, usize> {
        self.store.count()
    }

    fn flush(&self) -> BoxFuture<'_, ()> {
        self.store.flush()
    }
}

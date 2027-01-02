//! Limits on how often something is used.
//!
//! [`Cooldown`] is enough for a fixed number per user. [`CooldownBy`] asks a [`CooldownRule`] each time, which
//! can count for a whole server, give some users more, or let them through.
//!
//! ```
//! use std::time::Duration;
//!
//! use kido_core::Result;
//! use kido_core::context::BaseContext;
//! use kido_core::cooldown::{CooldownRule, Limit, Scope};
//! use kido_core::handler::State;
//!
//! /// `#[command(middleware = CooldownBy<Daily>)]`
//! struct Daily;
//!
//! impl<S: State> CooldownRule<S> for Daily {
//!     async fn limit(ctx: &BaseContext<S>) -> Result<Option<Limit>> {
//!         if ctx.client().owners().contains(&ctx.user().id) {
//!             return Ok(None);
//!         }
//!         Ok(Some(Limit::new(1, Duration::from_secs(24 * 60 * 60)).scope(Scope::Member)))
//!     }
//! }
//! ```
//!
//! Uses are counted in memory. [`ClientBuilder::cooldowns`](crate::client::ClientBuilder::cooldowns) counts them
//! somewhere else, such as in Redis, so that they outlive a restart and several processes count together.

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::{Instant, timeout};

use crate::client::Client;
use crate::context::BaseContext;
use crate::denied::Denied;
use crate::handler::State;
use crate::middleware::{Flow, Middleware};
use crate::model::{GuildId, RoleId};
use crate::{BoxFuture, Result};

/// Lets each user run a handler `USES` times per `SECONDS`.
#[derive(Debug)]
pub struct Cooldown<const SECONDS: u64, const USES: u32 = 1>;

/// Limits how often a handler runs, with a [`CooldownRule`] that decides each time.
#[derive(Debug)]
pub struct CooldownBy<R>(PhantomData<fn() -> R>);

/// Decides how often a handler may run.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a cooldown rule for the state `{S}`",
    note = "implement `CooldownRule<{S}>` for `{Self}`, or implement it for every `S: State`"
)]
pub trait CooldownRule<S>: 'static {
    /// The limit for this use. `None` for no limit.
    fn limit(ctx: &BaseContext<S>) -> impl Future<Output = Result<Option<Limit>>> + Send;
}

/// How often something may be used.
///
/// A use only counts if the handler ran. If its options were wrong, or another check stopped it, the use is
/// given back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct Limit {
    uses: u32,
    per: Duration,
    scope: Scope,
    refill: bool,
    unless_failed: bool,
}

/// Who shares the uses of a [`Limit`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scope {
    /// A user, in all servers together.
    #[default]
    User,
    /// A user, in each server on its own.
    Member,
    /// Everyone in the server. In direct messages, everyone in the channel.
    Guild,
    /// Everyone in the channel.
    Channel,
    /// Everyone for whom the rule returns this role.
    Role(RoleId),
    /// Everyone.
    Global,
}

impl Limit {
    /// This many uses in this time, for each user.
    ///
    /// The time begins with the first use, and when it is over, all uses are back.
    pub fn new(uses: u32, per: Duration) -> Self {
        Self { uses, per, scope: Scope::default(), refill: false, unless_failed: false }
    }

    /// Who shares the uses.
    pub fn scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    /// Brings uses back one by one instead of all at once. With 3 uses in a minute, one comes back every
    /// 20 seconds.
    pub fn refill(mut self) -> Self {
        self.refill = true;
        self
    }

    /// Does not count a use if the handler returns an error.
    pub fn unless_failed(mut self) -> Self {
        self.unless_failed = true;
        self
    }

    fn bucket<S>(&self, ctx: &BaseContext<S>) -> Bucket {
        let (user, channel, guild) = (ctx.user().id, ctx.channel_id(), ctx.guild_id());
        let who = match (self.scope, guild) {
            (Scope::User, _) | (Scope::Member, None) => format!("user:{user}"),
            (Scope::Member, Some(guild)) => format!("member:{guild}:{user}"),
            (Scope::Guild, Some(guild)) => format!("guild:{guild}"),
            (Scope::Guild, None) | (Scope::Channel, _) => format!("channel:{channel}"),
            (Scope::Role(role), guild) => format!("role:{}:{role}", guild.unwrap_or(GuildId::new(0))),
            (Scope::Global, _) => "global".to_owned(),
        };
        self.named(&format!("{}:{who}", ctx.name()))
    }

    fn named(&self, name: &str) -> Bucket {
        let (uses, per, refill) = (self.uses.max(1), self.per.max(Duration::from_millis(1)), self.refill);
        // With another limit, the old count would make no sense.
        let kind = if refill { "refill" } else { "window" };
        Bucket { key: format!("{name}:{kind}:{uses}:{}", per.as_millis()), uses, per, refill }
    }
}

/// What a [`CooldownStore`] counts.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Bucket {
    /// Its name. The other fields are always the same for the same name.
    pub key: String,
    /// How many uses there are. At least 1.
    pub uses: u32,
    /// The time they are for. At least a millisecond.
    pub per: Duration,
    /// Whether uses come back one by one, each after `per / uses`. Otherwise they all come back at once, this
    /// long after the first one.
    pub refill: bool,
}

/// Counts uses, such as in memory or in Redis through `kido-redis`.
///
/// Both operations have to be atomic. Check your own implementation with the tests in
/// `kido_core::cooldown::conformance`, which needs the feature `conformance`.
pub trait CooldownStore: Send + Sync + 'static {
    /// Counts one use. If there is none left, it counts nothing and returns how long to wait for one.
    fn take(&self, bucket: &Bucket) -> impl Future<Output = Result<Option<Duration>>> + Send;
    /// Takes one use back.
    fn give_back(&self, bucket: &Bucket) -> impl Future<Output = Result> + Send;
}

/// A [`CooldownStore`] behind a pointer.
pub(crate) trait AnyCooldowns: Send + Sync {
    fn take<'a>(&'a self, bucket: &'a Bucket) -> BoxFuture<'a, Result<Option<Duration>>>;
    fn give_back<'a>(&'a self, bucket: &'a Bucket) -> BoxFuture<'a, Result>;
}

impl<C: CooldownStore> AnyCooldowns for C {
    fn take<'a>(&'a self, bucket: &'a Bucket) -> BoxFuture<'a, Result<Option<Duration>>> {
        Box::pin(CooldownStore::take(self, bucket))
    }

    fn give_back<'a>(&'a self, bucket: &'a Bucket) -> BoxFuture<'a, Result> {
        Box::pin(CooldownStore::give_back(self, bucket))
    }
}

/// A use that was counted and may have to be given back.
pub(crate) struct Taken {
    bucket: Bucket,
    pub unless_failed: bool,
}

/// A user waits for the answer, so a store that is slower than this is as good as gone.
const PATIENCE: Duration = Duration::from_secs(1);

async fn count<S: State>(ctx: &BaseContext<S>, limit: Limit) -> Result<Flow> {
    if ctx.is_autocomplete() {
        return Ok(Flow::Continue(()));
    }
    let bucket = limit.bucket(ctx);
    let answer = timeout(PATIENCE, ctx.client().cooldowns().take(&bucket)).await;
    match answer.unwrap_or_else(|_| Err("no answer in time".into())) {
        Ok(Some(wait)) => ctx.deny(Denied::Cooldown(wait)).await,
        Ok(None) => {
            ctx.keep_use(Taken { bucket, unless_failed: limit.unless_failed });
            Ok(Flow::Continue(()))
        }
        Err(error) => {
            tracing::warn!(%error, "could not count a cooldown, so there is none");
            Ok(Flow::Continue(()))
        }
    }
}

/// Gives back the uses that did not count after all.
pub(crate) async fn settle<S>(ctx: &BaseContext<S>) {
    for taken in ctx.take_uses(|_| true) {
        let answer = timeout(PATIENCE, ctx.client().cooldowns().give_back(&taken.bucket)).await;
        if let Err(error) = answer.unwrap_or_else(|_| Err("no answer in time".into())) {
            tracing::warn!(%error, "could not give back a use of a cooldown");
        }
    }
}

impl<S: State, const SECONDS: u64, const USES: u32> Middleware<S> for Cooldown<SECONDS, USES> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        count(ctx, Limit::new(USES, Duration::from_secs(SECONDS))).await
    }
}

impl<S: State, R: CooldownRule<S>> Middleware<S> for CooldownBy<R> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        match R::limit(ctx).await? {
            Some(limit) => count(ctx, limit).await,
            None => Ok(Flow::Continue(())),
        }
    }
}

impl<S> Client<S> {
    /// Counts one use of something of your own, such as a request to a website that allows 100 in an hour. If there is
    /// none left, it counts nothing and returns how long to wait.
    ///
    /// The uses are counted in the same place as cooldowns, so with
    /// [`ClientBuilder::cooldowns`](crate::client::ClientBuilder::cooldowns) all processes count together. The name
    /// says what is limited, so [`Limit::scope`] has no meaning here.
    ///
    /// ```
    /// # use std::time::Duration;
    /// # use kido_core::{Result, client::Client, cooldown::Limit};
    /// # async fn example(client: &Client) -> Result {
    /// let limit = Limit::new(100, Duration::from_secs(3600));
    /// if let Some(wait) = client.take_use("weather", limit).await? {
    ///     return Err(format!("no more weather for {} seconds", wait.as_secs()).into());
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn take_use(&self, name: &str, limit: Limit) -> Result<Option<Duration>> {
        self.cooldowns().take(&limit.named(&format!("own:{name}"))).await
    }

    /// Like [`take_use`](Self::take_use), and waits until there is a use left.
    pub async fn wait_for_use(&self, name: &str, limit: Limit) -> Result {
        while let Some(wait) = self.take_use(name, limit).await? {
            // Others wait for the same moment.
            tokio::time::sleep(wait + Duration::from_millis(fastrand::u64(0..20))).await;
        }
        Ok(())
    }
}

/// Counts in memory, which is the default. The counts start over with the bot.
#[derive(Debug, Default)]
pub struct InMemoryCooldowns(Mutex<Counts>);

#[derive(Debug, Default)]
struct Counts {
    entries: HashMap<String, Count>,
    sweep_at: usize,
}

#[derive(Debug)]
struct Count {
    /// When everything is as if nothing was ever used.
    ends: Instant,
    /// Only for uses that come back all at once.
    used: u32,
}

impl CooldownStore for InMemoryCooldowns {
    async fn take(&self, bucket: &Bucket) -> Result<Option<Duration>> {
        let now = Instant::now();
        let mut counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if counts.entries.len() >= counts.sweep_at {
            counts.entries.retain(|_, count| count.ends > now);
            counts.sweep_at = (counts.entries.len() * 2).max(1024);
        }
        if let Some(count) = counts.entries.get_mut(&bucket.key).filter(|count| count.ends > now) {
            if bucket.refill {
                let ends = count.ends + bucket.per / bucket.uses;
                let wait = (ends - now).saturating_sub(bucket.per);
                if !wait.is_zero() {
                    return Ok(Some(wait));
                }
                count.ends = ends;
            } else if count.used >= bucket.uses {
                return Ok(Some(count.ends - now));
            } else {
                count.used += 1;
            }
            return Ok(None);
        }
        let first = if bucket.refill { bucket.per / bucket.uses } else { bucket.per };
        counts.entries.insert(bucket.key.clone(), Count { ends: now + first, used: 1 });
        Ok(None)
    }

    async fn give_back(&self, bucket: &Bucket) -> Result {
        let mut counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = counts.entries.get_mut(&bucket.key) {
            if bucket.refill {
                count.ends -= bucket.per / bucket.uses;
            } else {
                count.used = count.used.saturating_sub(1);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn passes_the_shared_tests() {
        conformance::check(&InMemoryCooldowns::default()).await;
    }

    #[tokio::test(start_paused = true)]
    async fn forgets_what_is_over() {
        let cooldowns = InMemoryCooldowns::default();
        for key in 0..50_000 {
            let bucket = Bucket { key: key.to_string(), uses: 1, per: Duration::from_millis(1), refill: false };
            CooldownStore::take(&cooldowns, &bucket).await.unwrap();
            tokio::time::advance(Duration::from_micros(10)).await;
        }
        assert!(cooldowns.0.lock().unwrap().entries.len() < 3_000);
    }
}

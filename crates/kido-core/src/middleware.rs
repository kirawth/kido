//! Checks that run before a handler and can pass data to it.

use std::any::type_name;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use tokio::time::Instant;

use crate::Result;
use crate::context::BaseContext;
use crate::handler::State;
use crate::model::{CreateMessage, Permissions};

/// Runs before a handler.
///
/// ```
/// use kido_core::Result;
/// use kido_core::context::BaseContext;
/// use kido_core::handler::State;
/// use kido_core::middleware::{Flow, Middleware};
/// use kido_core::model::RoleId;
///
/// struct RequireRole;
///
/// impl<S: State> Middleware<S> for RequireRole {
///     type Output = RoleId;
///
///     async fn call(ctx: &BaseContext<S>) -> Result<Flow<RoleId>> {
///         let role = RoleId::new(123);
///         if ctx.member().is_some_and(|member| member.roles.contains(&role)) {
///             return Ok(Flow::Continue(role));
///         }
///         ctx.reply("You need the helper role.").await?;
///         Ok(Flow::Stop)
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a middleware for the state `{S}`",
    note = "implement `Middleware<{S}>` for `{Self}`, or implement it for every `S: State`"
)]
pub trait Middleware<S>: 'static {
    /// What the handler gets from [`Context::middleware`](crate::context::Context::middleware).
    type Output: Send + Sync + 'static;

    /// Decides whether the handler runs. Whoever stops it should tell the user why.
    fn call(ctx: &BaseContext<S>) -> impl Future<Output = Result<Flow<Self::Output>>> + Send;

    /// Calls it and tells observers about the result.
    #[doc(hidden)]
    fn observed(ctx: &BaseContext<S>) -> impl Future<Output = Result<Flow<Self::Output>>> + Send
    where
        S: State,
    {
        async {
            let started = Instant::now();
            let result = Self::call(ctx).await;
            let outcome = match &result {
                Ok(Flow::Continue(_)) => Outcome::Continued,
                Ok(Flow::Stop) => Outcome::Stopped,
                Err(_) => Outcome::Failed,
            };
            ctx.client().observe_middleware(&MiddlewareInfo {
                middleware: type_name::<Self>(),
                handler: ctx.name(),
                outcome,
                duration: started.elapsed(),
            });
            result
        }
    }
}

/// What happens after a middleware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow<T = ()> {
    /// Go on, with a value for the handler.
    Continue(T),
    /// Do not run the handler.
    Stop,
}

/// What a middleware observer sees.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MiddlewareInfo<'a> {
    /// Type of the middleware.
    pub middleware: &'static str,
    /// Full command name or custom ID pattern it ran for.
    pub handler: &'a str,
    /// What it decided.
    pub outcome: Outcome,
    /// How long it took.
    pub duration: Duration,
}

/// Decision of a middleware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// The handler runs.
    Continued,
    /// The handler does not run.
    Stopped,
    /// It returned an error.
    Failed,
}

impl<S: State> Middleware<S> for () {
    type Output = ();

    async fn call(_: &BaseContext<S>) -> Result<Flow> {
        Ok(Flow::Continue(()))
    }

    async fn observed(_: &BaseContext<S>) -> Result<Flow>
    where
        S: State,
    {
        Ok(Flow::Continue(()))
    }
}

macro_rules! tuples {
    ($(($($name:ident $value:ident),+))*) => {$(
        /// Runs in order and stops at the first one that stops.
        impl<S: State, $($name: Middleware<S>),+> Middleware<S> for ($($name,)+) {
            type Output = ($($name::Output,)+);

            async fn call(ctx: &BaseContext<S>) -> Result<Flow<Self::Output>> {
                $(let Flow::Continue($value) = $name::observed(ctx).await? else { return Ok(Flow::Stop) };)+
                Ok(Flow::Continue(($($value,)+)))
            }

            async fn observed(ctx: &BaseContext<S>) -> Result<Flow<Self::Output>> {
                Self::call(ctx).await
            }
        }
    )*};
}

tuples! {
    (A a)
    (A a, B b)
    (A a, B b, C c)
    (A a, B b, C c, D d)
    (A a, B b, C c, D d, E e)
    (A a, B b, C c, D d, E e, F f)
}

async fn refuse<S, T>(ctx: &BaseContext<S>, reason: impl Into<String>) -> Result<Flow<T>> {
    ctx.reply(CreateMessage::new().content(reason.into()).ephemeral()).await?;
    Ok(Flow::Stop)
}

/// Only runs in guilds.
#[derive(Debug)]
pub struct GuildOnly;

impl<S: State> Middleware<S> for GuildOnly {
    type Output = crate::model::GuildId;

    async fn call(ctx: &BaseContext<S>) -> Result<Flow<Self::Output>> {
        match ctx.guild_id() {
            Some(guild) => Ok(Flow::Continue(guild)),
            None => refuse(ctx, "This only works in a server.").await,
        }
    }
}

/// Only runs for the owner of the application, or for members of the team that owns it.
#[derive(Debug)]
pub struct OwnerOnly;

impl<S: State> Middleware<S> for OwnerOnly {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        if ctx.client().owners().contains(&ctx.user().id) {
            return Ok(Flow::Continue(()));
        }
        refuse(ctx, "Only the owner of this bot can do that.").await
    }
}

/// Only runs for users with all of these permissions in the channel.
///
/// `middleware = RequirePermissions<{ Permissions::BAN_MEMBERS.bits() }>`
#[derive(Debug)]
pub struct RequirePermissions<const BITS: u64>;

impl<S: State, const BITS: u64> Middleware<S> for RequirePermissions<BITS> {
    type Output = Permissions;

    async fn call(ctx: &BaseContext<S>) -> Result<Flow<Permissions>> {
        let has = ctx.permissions().await?;
        let missing = Permissions::from_bits_retain(BITS) - has;
        if missing.is_empty() || has.contains(Permissions::ADMINISTRATOR) {
            return Ok(Flow::Continue(has));
        }
        let names: Vec<_> = missing.iter_names().map(|(name, _)| name.replace('_', " ").to_lowercase()).collect();
        refuse(ctx, format!("You need these permissions: {}.", names.join(", "))).await
    }
}

/// Lets each user run a handler `USES` times per `SECONDS`.
///
/// The count is kept in memory, so it starts over when the bot restarts.
#[derive(Debug)]
pub struct Cooldown<const SECONDS: u64, const USES: u32 = 1>;

impl<S: State, const SECONDS: u64, const USES: u32> Middleware<S> for Cooldown<SECONDS, USES> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        let mut key = DefaultHasher::new();
        (ctx.name(), ctx.user().id, SECONDS, USES).hash(&mut key);
        match ctx.client().cooldowns().take(key.finish(), USES, Duration::from_secs(SECONDS)) {
            None => Ok(Flow::Continue(())),
            Some(wait) => refuse(ctx, format!("Try again in {} seconds.", wait.as_secs_f64().ceil())).await,
        }
    }
}

/// Uses of handlers with a cooldown.
#[derive(Default)]
pub(crate) struct Cooldowns(std::sync::Mutex<CooldownMap>);

#[derive(Default)]
struct CooldownMap {
    entries: std::collections::HashMap<u64, (Instant, u32)>,
    sweep_at: usize,
}

impl Cooldowns {
    /// Counts one use. Returns how long to wait if there were too many.
    fn take(&self, key: u64, uses: u32, window: Duration) -> Option<Duration> {
        let now = Instant::now();
        let mut map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.entries.len() >= map.sweep_at {
            map.entries.retain(|_, (ends, _)| *ends > now);
            map.sweep_at = (map.entries.len() * 2).max(1024);
        }
        let (ends, used) = map.entries.entry(key).or_insert((now + window, 0));
        if *ends <= now {
            (*ends, *used) = (now + window, 0);
        }
        if *used >= uses {
            return Some(*ends - now);
        }
        *used += 1;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn cooldowns_count_per_window_and_forget() {
        let cooldowns = Cooldowns::default();
        let window = Duration::from_secs(5);
        assert_eq!(cooldowns.take(1, 2, window), None);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(cooldowns.take(1, 2, window), None);
        assert_eq!(cooldowns.take(1, 2, window), Some(Duration::from_secs(4)));
        assert_eq!(cooldowns.take(2, 2, window), None);
        tokio::time::advance(window).await;
        assert_eq!(cooldowns.take(1, 2, window), None);
        for key in 10..50_000 {
            cooldowns.take(key, 1, Duration::from_millis(1));
            tokio::time::advance(Duration::from_micros(10)).await;
        }
        assert!(cooldowns.0.lock().unwrap().entries.len() < 3_000);
    }
}

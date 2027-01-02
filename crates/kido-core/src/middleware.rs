//! Checks that run before a handler and can pass data to it.

use std::any::type_name;
use std::collections::HashSet;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::Result;
use crate::context::BaseContext;
pub use crate::cooldown::Cooldown;
use crate::denied::Denied;
use crate::handler::State;
use crate::model::{ChannelId, Permissions, RoleId};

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
///         ctx.deny("You need the helper role.").await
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

    /// Decides whether the handler runs. Whoever stops it should tell the user why, with [`BaseContext::deny`].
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
    (A a, B b, C c, D d, E e, F f, G g)
    (A a, B b, C c, D d, E e, F f, G g, H h)
    (A a, B b, C c, D d, E e, F f, G g, H h, I i)
    (A a, B b, C c, D d, E e, F f, G g, H h, I i, J j)
    (A a, B b, C c, D d, E e, F f, G g, H h, I i, J j, K k)
    (A a, B b, C c, D d, E e, F f, G g, H h, I i, J j, K k, L l)
}

/// Runs the handler if one of several checks lets it through: `Any<(OwnerOnly, HasRole<123>)>`.
///
/// Nobody hears about the ones that did not. If all refuse, the user gets the reason of the first. This works
/// with middleware that refuses with [`BaseContext::deny`].
#[derive(Debug)]
pub struct Any<T>(PhantomData<fn() -> T>);

macro_rules! any {
    ($(($($name:ident),+))*) => {$(
        impl<S: State, $($name: Middleware<S>),+> Middleware<S> for Any<($($name,)+)> {
            type Output = ();

            async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
                let mut first = None;
                $(
                    let (flow, denied) = trial::<S, $name>(ctx).await;
                    if let Flow::Continue(_) = flow? {
                        return Ok(Flow::Continue(()));
                    }
                    first = first.or(denied);
                )+
                ctx.deny(first.unwrap_or(Denied::NotAllowed)).await
            }
        }
    )*};
}

any! {
    (A, B)
    (A, B, C)
    (A, B, C, D)
    (A, B, C, D, E)
    (A, B, C, D, E, F)
    (A, B, C, D, E, F, G)
    (A, B, C, D, E, F, G, H)
}

/// Makes a check without telling the user if it fails.
async fn trial<S: State, M: Middleware<S>>(ctx: &BaseContext<S>) -> (Result<Flow<M::Output>>, Option<Denied>) {
    ctx.begin_trial();
    let flow = M::observed(ctx).await;
    (flow, ctx.end_trial())
}

/// Runs the handler if a check would not: `Not<InChannel<123>>`.
#[derive(Debug)]
pub struct Not<M>(PhantomData<fn() -> M>);

impl<S: State, M: Middleware<S>> Middleware<S> for Not<M> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        match trial::<S, M>(ctx).await.0? {
            Flow::Stop => Ok(Flow::Continue(())),
            Flow::Continue(_) => ctx.deny(Denied::NotAllowed).await,
        }
    }
}

/// Only runs for members with this role.
#[derive(Debug)]
pub struct HasRole<const ID: u64>;

impl<S: State, const ID: u64> Middleware<S> for HasRole<ID> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        let role = RoleId::new(ID);
        if ctx.member().is_some_and(|member| member.roles.contains(&role)) {
            return Ok(Flow::Continue(()));
        }
        ctx.deny(Denied::Role(role)).await
    }
}

/// Only runs in this channel.
#[derive(Debug)]
pub struct InChannel<const ID: u64>;

impl<S: State, const ID: u64> Middleware<S> for InChannel<ID> {
    type Output = ();

    async fn call(ctx: &BaseContext<S>) -> Result<Flow> {
        if ctx.channel_id() == ChannelId::new(ID) {
            return Ok(Flow::Continue(()));
        }
        ctx.deny(format!("This only works in <#{ID}>.")).await
    }
}

/// Runs a handler only once at a time for each user, so that a double click does nothing twice.
///
/// It counts in this process. Interactions of one server always arrive in the same one.
#[derive(Debug)]
pub struct Alone;

/// Like [`Alone`], once at a time for everyone in a server.
#[derive(Debug)]
pub struct AloneInGuild;

/// Nobody else can run the handler until this is dropped, with its context.
#[derive(Debug)]
pub struct Turn(Option<(Arc<Mutex<HashSet<String>>>, String)>);

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some((running, key)) = &self.0 {
            running.lock().unwrap_or_else(PoisonError::into_inner).remove(key);
        }
    }
}

async fn take_turn<S: State>(ctx: &BaseContext<S>, who: String) -> Result<Flow<Turn>> {
    if ctx.is_autocomplete() {
        return Ok(Flow::Continue(Turn(None)));
    }
    let running = ctx.client().shared().running.clone();
    let key = format!("{}:{who}", ctx.name());
    let free = running.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone());
    if free { Ok(Flow::Continue(Turn(Some((running, key))))) } else { ctx.deny(Denied::Running).await }
}

impl<S: State> Middleware<S> for Alone {
    type Output = Turn;

    async fn call(ctx: &BaseContext<S>) -> Result<Flow<Turn>> {
        take_turn(ctx, format!("user:{}", ctx.user().id)).await
    }
}

impl<S: State> Middleware<S> for AloneInGuild {
    type Output = Turn;

    async fn call(ctx: &BaseContext<S>) -> Result<Flow<Turn>> {
        let who = match ctx.guild_id() {
            Some(guild) => format!("guild:{guild}"),
            None => format!("channel:{}", ctx.channel_id()),
        };
        take_turn(ctx, who).await
    }
}

/// Only runs in guilds.
#[derive(Debug)]
pub struct GuildOnly;

impl<S: State> Middleware<S> for GuildOnly {
    type Output = crate::model::GuildId;

    async fn call(ctx: &BaseContext<S>) -> Result<Flow<Self::Output>> {
        match ctx.guild_id() {
            Some(guild) => Ok(Flow::Continue(guild)),
            None => ctx.deny(Denied::GuildOnly).await,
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
        ctx.deny(Denied::OwnerOnly).await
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
        let missing = has.missing(Permissions::from_bits_retain(BITS));
        if missing.is_empty() { Ok(Flow::Continue(has)) } else { ctx.deny(Denied::UserPermissions(missing)).await }
    }
}

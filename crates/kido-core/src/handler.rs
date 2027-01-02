//! What commands, components and modals have in common.

use std::time::Duration;

use crate::Result;
use crate::command::Options;
use crate::context::{BaseContext, Context};
use crate::middleware::{Flow, Middleware};
use crate::model::Permissions;

/// What every bot state can do. Implemented for every type that fits.
pub trait State: Send + Sync + 'static {}

impl<T: Send + Sync + 'static> State for T {}

/// The three things a user can trigger. They mark which methods a [`Context`] has.
pub mod kind {
    /// A slash command, context menu command, prefix command or entry point.
    #[derive(Debug)]
    pub enum Command {}
    /// A button click or a choice in a select menu.
    #[derive(Debug)]
    pub enum Component {}
    /// A submitted form.
    #[derive(Debug)]
    pub enum Modal {}
}

/// What commands, components and modals have in common. Written by their derives.
pub trait Handler: Sized + Send + Sync + 'static {
    /// Middleware that runs first. `()` for none, a tuple for several.
    type Middleware;
    /// What triggers it, from [`kind`].
    type Kind: 'static;
    /// Whether Discord shows "thinking" while it runs.
    const DEFER: Defer = Defer::No;
    /// How long it may run.
    const TIMEOUT: Option<Duration> = None;

    /// What the user has to be allowed to do in the channel. Nobody has this outside of servers.
    fn user_permissions() -> Permissions {
        Permissions::empty()
    }

    /// What the bot itself has to be allowed to do in the channel. Not checked outside of servers.
    fn bot_permissions() -> Permissions {
        Permissions::empty()
    }
}

/// Whether to acknowledge an interaction before its handler runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defer {
    /// The handler usually answers within 3 seconds. If it does not, Kido shows "thinking" after 2, unless
    /// [`ClientBuilder::auto_defer`](crate::client::ClientBuilder::auto_defer) is off.
    No,
    /// The same, but it is never done on its own.
    Never,
    /// Everyone sees the answer. A component or modal updates its message later.
    Yes,
    /// Only the user sees the answer.
    Ephemeral,
}

/// The code behind a command, component or modal.
///
/// `S` is the bot's state. Implement it for your own state type, or for every `S: State` if the
/// handler does not need one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no code to run with the state `{S}`",
    label = "implement `Run<{S}>` for `{Self}`",
    note = "if `{Self}` implements `Run` for another state, call `.state(..)` before registering it"
)]
pub trait Run<S>: Handler
where
    Self::Middleware: Middleware<S>,
{
    /// Decides with the parsed input whether [`run`](Self::run) is called. This is for checks that need
    /// the options, such as whether the user may moderate the one they picked. Middleware runs before the
    /// options are read.
    ///
    /// Whoever stops should tell the user why, with [`BaseContext::deny`].
    fn check(&self, ctx: &Context<S, Self::Middleware, Self::Kind>) -> impl Future<Output = Result<Flow>> + Send {
        let _ = ctx;
        async { Ok(Flow::Continue(())) }
    }

    /// Makes the checks that do not need the options. Commands with subcommands go on with the chosen one.
    #[doc(hidden)]
    fn guard(ctx: &BaseContext<S>, options: Options<'_>) -> impl Future<Output = Result<Flow>> + Send
    where
        S: State,
    {
        let _ = options;
        crate::client::guard::<S, Self>(ctx)
    }

    /// Runs with the parsed input.
    fn run(self, ctx: Context<S, Self::Middleware, Self::Kind>) -> impl Future<Output = Result> + Send;

    /// Runs after [`run`](Self::run), also if that failed or took too long, which is an error here.
    /// [`ClientBuilder::on_finish`](crate::client::ClientBuilder::on_finish) is the same for everything.
    fn after(ctx: &BaseContext<S>, result: &Result) -> impl Future<Output = ()> + Send {
        let _ = (ctx, result);
        async {}
    }
}

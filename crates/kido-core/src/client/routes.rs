use std::any::TypeId;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use tokio::time::timeout;

use super::Ending;
use super::dispatch::catch_panic;
use super::prefix::bad_option;
use crate::command::{Command, CommandInfo, Complete, OptionError};
use crate::component::Component;
use crate::context::{AutocompleteContext, BaseContext, Context};
use crate::custom_id::{self, Captures};
use crate::denied::Denied;
use crate::handler::{Defer, Handler, Run, State, kind};
use crate::middleware::{Flow, Middleware};
use crate::modal::{Inputs, Modal};
use crate::model::*;
use crate::monitor;
use crate::reply::Phase;
use crate::screen::{self, Screen};
use crate::signature::{self, Sign};
use crate::{BoxFuture, Result};

type Guard<S> = for<'a> fn(&'a BaseContext<S>) -> BoxFuture<'a, Result<Flow>>;
/// Runs a handler for a context.
pub(super) type Invoke<S> = fn(BaseContext<S>) -> BoxFuture<'static, Result>;
type Suggest<S> = fn(BaseContext<S>) -> BoxFuture<'static, Result<Vec<CommandChoice>>>;

pub(super) struct CommandRoute<S> {
    pub name: &'static str,
    /// Makes the checks that do not need the options. Has to run before `invoke`.
    pub guard: Guard<S>,
    pub invoke: Invoke<S>,
    pub suggest: Suggest<S>,
    pub definition: ApplicationCommand,
    pub info: CommandInfo,
    pub guild: Option<GuildId>,
    /// Whether a message with a prefix can run it.
    pub prefix: bool,
    /// Whether Discord knows it.
    pub slash: bool,
}

pub(super) struct PatternRoute<S> {
    pub pattern: &'static str,
    pub invoke: Invoke<S>,
    type_name: &'static str,
}

/// Handlers by custom ID. The fixed start of the ID finds the few that can match.
pub(super) struct Patterns<S>(HashMap<&'static str, Vec<PatternRoute<S>>>);

/// What a name after a prefix stands for.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Named {
    pub command: &'static str,
    /// The subcommand, for shortcuts.
    pub path: Vec<String>,
}

/// Finds the handler for what a user did.
pub(crate) struct Routes<S> {
    pub(super) commands: HashMap<(CommandType, &'static str), CommandRoute<S>>,
    /// Names, aliases and shortcuts that work with a prefix.
    pub(super) prefixed: HashMap<String, Named>,
    pub(super) components: Patterns<S>,
    pub(super) modals: Patterns<S>,
}

/// A registered handler.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteInfo {
    /// A command.
    #[non_exhaustive]
    Command {
        /// Its name.
        name: &'static str,
        /// Where users find it.
        kind: CommandType,
        /// The only guild it exists in, if it is not global.
        guild: Option<GuildId>,
        /// Whether it works with a prefix.
        prefix: bool,
        /// Whether Discord shows it. `false` for commands with `prefix_only`.
        slash: bool,
    },
    /// A button or select menu, by the pattern of its custom ID.
    Component(&'static str),
    /// A modal, by the pattern of its custom ID.
    Modal(&'static str),
}

impl<S> Default for Routes<S> {
    fn default() -> Self {
        Self {
            commands: HashMap::new(),
            prefixed: HashMap::new(),
            components: Patterns(HashMap::new()),
            modals: Patterns(HashMap::new()),
        }
    }
}

impl<S> Routes<S> {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.components.0.is_empty() && self.modals.0.is_empty()
    }

    pub fn command<'a>(&'a self, kind: CommandType, name: &'a str) -> Option<&'a CommandInfo> {
        self.commands.get(&(kind, name)).map(|route| &route.info)
    }

    pub fn list(&self) -> Vec<RouteInfo> {
        let commands = self.commands.values().map(|route| RouteInfo::Command {
            name: route.name,
            kind: route.definition.kind,
            guild: route.guild,
            prefix: route.prefix,
            slash: route.slash,
        });
        let patterns =
            |patterns: &Patterns<S>| patterns.0.values().flatten().map(|route| route.pattern).collect::<Vec<_>>();
        commands
            .chain(patterns(&self.components).into_iter().map(RouteInfo::Component))
            .chain(patterns(&self.modals).into_iter().map(RouteInfo::Modal))
            .collect()
    }
}

impl<S> Routes<S> {
    /// Makes prefix commands work with capital letters. Names that are then the same are a problem.
    pub fn ignore_case(&mut self) -> Vec<String> {
        let (mut lower, mut problems) = (HashMap::new(), Vec::new());
        for (name, command) in std::mem::take(&mut self.prefixed) {
            if let Some(other) = lower.insert(name.to_lowercase(), command.clone()).filter(|other| *other != command) {
                let (one, two) = (command.command.min(other.command), command.command.max(other.command));
                problems.push(format!(
                    "with `ignore_case`, `{one}` and `{two}` both use the name `{}`",
                    name.to_lowercase()
                ));
            }
        }
        self.prefixed = lower;
        problems
    }
}

impl<S> Patterns<S> {
    pub fn find(&self, custom_id: &str) -> Option<&PatternRoute<S>> {
        self.0.get(custom_id::key(custom_id))?.iter().find(|route| custom_id::matches(route.pattern, custom_id))
    }

    fn add(&mut self, route: PatternRoute<S>) -> Result<(), String> {
        let same_start = self.0.entry(custom_id::key(route.pattern)).or_default();
        if let Some(other) = same_start.iter().find(|other| custom_id::overlap(other.pattern, route.pattern)) {
            return Err(format!(
                "`{}` with the custom ID `{}` and `{}` with `{}` can match the same custom ID",
                other.type_name, other.pattern, route.type_name, route.pattern
            ));
        }
        same_start.push(route);
        Ok(())
    }
}

impl<S: State> Routes<S> {
    pub fn add_command<C>(&mut self, guild: Option<GuildId>) -> Result<(), String>
    where
        C: Run<S> + Complete<S>,
        C::Middleware: Middleware<S>,
    {
        let definition = C::definition();
        crate::command::check(&definition)?;
        let kind = definition.kind;
        let mut info = C::info();
        info.guild = guild;
        info.hand_down();
        let route = CommandRoute {
            name: C::NAME,
            guard: |ctx| Box::pin(async { C::guard(ctx, ctx.options()?).await }),
            invoke: |ctx| {
                Box::pin(async {
                    let input = match C::parse(ctx.options()?) {
                        Ok(input) => input,
                        Err(OptionError { name, wrong: Some(problem), .. }) => {
                            return ctx.tell(bad_option(&ctx, name, *problem)).await;
                        }
                        Err(error) => return Err(error.into()),
                    };
                    execute(input, ctx, C::DEPTH > 0).await
                })
            },
            suggest: |ctx| Box::pin(C::complete(AutocompleteContext::new(ctx))),
            definition,
            info,
            guild,
            prefix: C::PREFIX,
            slash: C::SLASH,
        };
        let mut names = Vec::new();
        shortcuts(&route.info, &mut names);
        if self.commands.insert((kind, C::NAME), route).is_some() {
            return Err(format!("two commands have the name `{}`", C::NAME));
        }
        if !C::PREFIX {
            if C::ALIASES.is_empty() && names.is_empty() {
                return Ok(());
            }
            return Err(format!("`{}` has other names, which are for the prefix version. Add `prefix` to it", C::NAME));
        }
        names.extend(C::ALIASES.iter().chain([&C::NAME]).map(|name| (*name, Vec::new())));
        for (name, path) in names {
            if let Some(other) = self.prefixed.insert(name.to_owned(), Named { command: C::NAME, path }) {
                let other = other.command;
                return Err(format!("the prefix commands `{other}` and `{}` both use the name `{name}`", C::NAME));
            }
        }
        Ok(())
    }

    pub fn add_component<C>(&mut self) -> Result<(), String>
    where
        C: Component + Run<S>,
        C::Middleware: Middleware<S>,
    {
        let (pattern, type_name) = (C::PATTERN, std::any::type_name::<C>());
        self.components.add(PatternRoute { pattern, invoke: invoke_component::<S, C>, type_name })
    }

    pub fn add_screen<T: Screen<S>>(&mut self) -> Result<(), String> {
        if T::NAME.is_empty() || T::NAME.len() > 60 || T::NAME.contains([':', '{', '}']) {
            return Err(format!(
                "`{}` is no name for a screen. It needs 1 to 60 characters without `:` and braces",
                T::NAME
            ));
        }
        // Patterns live as long as the bot, which is mostly as long as the process.
        let pattern = format!("{}:{{id}}:{{action}}", T::NAME).leak();
        let type_name = std::any::type_name::<T>();
        self.components.add(PatternRoute { pattern, invoke: screen::press::<S, T>, type_name })
    }

    pub fn add_modal<M>(&mut self) -> Result<(), String>
    where
        M: Modal + Run<S>,
        M::Middleware: Middleware<S>,
    {
        let (pattern, type_name) = (M::PATTERN, std::any::type_name::<M>());
        self.modals.add(PatternRoute { pattern, invoke: invoke_modal::<S, M>, type_name })
    }
}

/// Collects the shortcuts of all subcommands, with the way there.
fn shortcuts(info: &CommandInfo, names: &mut Vec<(&'static str, Vec<String>)>) {
    let path: Vec<_> = info.name.split(' ').skip(1).map(str::to_owned).collect();
    names.extend(info.shortcuts.iter().map(|shortcut| (*shortcut, path.clone())));
    info.subcommands.iter().for_each(|child| shortcuts(child, names));
}

/// Makes the checks of one handler. What its middleware returns waits in the context.
#[doc(hidden)]
pub async fn guard<S, H>(ctx: &BaseContext<S>) -> Result<Flow>
where
    S: State,
    H: Run<S>,
    H::Middleware: Middleware<S>,
{
    if ctx.interaction().is_some() && !ctx.is_autocomplete() {
        // Discord waits 3 seconds, and the checks may need some of them.
        defer::<S, H>(ctx).await?;
    }
    let needed = H::user_permissions();
    if !needed.is_empty() {
        let missing = ctx.permissions().await?.missing(needed);
        if !missing.is_empty() {
            return ctx.deny(Denied::UserPermissions(missing)).await;
        }
    }
    let needed = H::bot_permissions();
    if !needed.is_empty() && ctx.guild_id().is_some() {
        let missing = ctx.bot_permissions().await?.missing(needed);
        if !missing.is_empty() {
            return ctx.deny(Denied::BotPermissions(missing)).await;
        }
    }
    let Flow::Continue(output) = <H::Middleware as Middleware<S>>::observed(ctx).await? else {
        return Ok(Flow::Stop);
    };
    ctx.keep_output::<H>(Box::new(output));
    Ok(Flow::Continue(()))
}

async fn defer<S: State, H: Handler>(ctx: &BaseContext<S>) -> Result {
    let updates = TypeId::of::<H::Kind>() != TypeId::of::<kind::Command>();
    match H::DEFER {
        Defer::No => Ok(()),
        Defer::Never => {
            ctx.0.never_defer.store(true, Ordering::Relaxed);
            Ok(())
        }
        Defer::Yes if updates => ctx.defer_as(InteractionResponse::DeferUpdate, Phase::Updated).await,
        Defer::Yes => ctx.defer().await,
        Defer::Ephemeral => ctx.defer_ephemeral().await,
    }
}

/// Runs a handler whose [`guard`] let it through.
///
/// `group` is for commands that only pass on to a subcommand, which is what counts.
async fn execute<S, H>(input: H, ctx: BaseContext<S>, group: bool) -> Result
where
    S: State,
    H: Run<S>,
    H::Middleware: Middleware<S>,
{
    let output = ctx.take_output::<H, <H::Middleware as Middleware<S>>::Output>();
    let output = output.ok_or("the middleware did not run before the handler")?;
    if ctx.command_message().is_some() {
        defer::<S, H>(&ctx).await?;
    }
    let ctx = Context::new(ctx, output);
    if input.check(&ctx).await? == Flow::Stop {
        return Ok(());
    }
    let base = ctx.base().clone();
    if !group {
        base.take_uses(|taken| !taken.unless_failed);
    }
    if group {
        return input.run(ctx).await;
    }
    base.0.progress.store(Ending::Ran as u8, Ordering::Relaxed);
    monitor::began();
    let running = catch_panic(input.run(ctx));
    let result = match H::TIMEOUT {
        Some(limit) => timeout(limit, running).await.ok(),
        None => Some(running.await),
    };
    if let Some(result) = result {
        H::after(&base, &result).await;
        if result.is_ok() {
            base.take_uses(|_| true);
        }
        return result;
    }
    base.0.progress.store(Ending::TimedOut as u8, Ordering::Relaxed);
    tracing::warn!(handler = base.name(), limit = ?H::TIMEOUT, "stopped a handler that took too long");
    H::after(&base, &Err("it took too long".into())).await;
    base.tell(Denied::TimedOut).await
}

/// Runs the chosen subcommand. Used by `#[derive(Command)]` on enums.
#[doc(hidden)]
pub async fn run_subcommand<S, C, M, K>(command: C, ctx: Context<S, M, K>) -> Result
where
    S: State,
    C: Command + Run<S>,
    C::Middleware: Middleware<S>,
    M: Middleware<S>,
{
    execute(command, ctx.base().clone(), C::DEPTH > 0).await
}

fn invoke_component<S, C>(ctx: BaseContext<S>) -> BoxFuture<'static, Result>
where
    S: State,
    C: Component + Run<S>,
    C::Middleware: Middleware<S>,
{
    Box::pin(async move {
        if guard::<S, C>(&ctx).await? == Flow::Stop {
            return Ok(());
        }
        match parse_component::<S, C>(&ctx) {
            Some(input) => execute(input, ctx, false).await,
            None => ctx.tell(Denied::Expired).await,
        }
    })
}

/// The values in a custom ID that fits. Whether a signature is right was checked before.
fn captures<'a>(custom_id: &'a str, pattern: &'static str, sign: Sign) -> Option<Captures<'a>> {
    let id = signature::split(custom_id).0;
    let signed = sign == Sign::No || signature::claims(custom_id) == sign;
    (signed && custom_id::matches(pattern, id)).then(|| Captures::new(pattern, id))
}

pub(crate) fn parse_component<S, C: Component>(ctx: &BaseContext<S>) -> Option<C> {
    match &ctx.interaction()?.data {
        InteractionData::Component(data) => C::parse(captures(&data.custom_id, C::PATTERN, C::SIGN)?),
        _ => None,
    }
}

fn invoke_modal<S, M>(ctx: BaseContext<S>) -> BoxFuture<'static, Result>
where
    S: State,
    M: Modal + Run<S>,
    M::Middleware: Middleware<S>,
{
    Box::pin(async move {
        if guard::<S, M>(&ctx).await? == Flow::Stop {
            return Ok(());
        }
        match parse_modal::<S, M>(&ctx) {
            Some(input) => execute(input?, ctx, false).await,
            None => ctx.tell(Denied::Expired).await,
        }
    })
}

pub(crate) fn parse_modal<S, M: Modal>(ctx: &BaseContext<S>) -> Option<Result<M, OptionError>> {
    match &ctx.interaction()?.data {
        InteractionData::Modal(data) => M::parse(captures(&data.custom_id, M::PATTERN, M::SIGN)?, Inputs(data)),
        _ => None,
    }
}

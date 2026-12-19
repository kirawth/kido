use std::collections::HashMap;

use crate::command::{Command, Complete, OptionError};
use crate::component::Component;
use crate::context::{AutocompleteContext, BaseContext, Context};
use crate::custom_id::{self, Captures};
use crate::handler::{Defer, Run, State};
use crate::middleware::{Flow, Middleware};
use crate::modal::{Inputs, Modal};
use crate::model::*;
use crate::reply::Phase;
use crate::{BoxFuture, Result};

/// Runs a handler for a context.
pub(super) type Invoke<S> = fn(BaseContext<S>) -> BoxFuture<'static, Result>;
type Suggest<S> = fn(BaseContext<S>) -> BoxFuture<'static, Result<Vec<CommandChoice>>>;

pub(super) struct CommandRoute<S> {
    pub name: &'static str,
    pub invoke: Invoke<S>,
    pub suggest: Suggest<S>,
    pub definition: ApplicationCommand,
    pub guild: Option<GuildId>,
    /// Whether a message with a prefix can run it.
    pub prefix: bool,
}

pub(super) struct PatternRoute<S> {
    pub pattern: &'static str,
    pub invoke: Invoke<S>,
    type_name: &'static str,
}

/// Handlers by custom ID. The fixed start of the ID finds the few that can match.
pub(super) struct Patterns<S>(HashMap<&'static str, Vec<PatternRoute<S>>>);

/// Finds the handler for what a user did.
pub(crate) struct Routes<S> {
    pub(super) commands: HashMap<(CommandType, &'static str), CommandRoute<S>>,
    /// Names and aliases that work with a prefix.
    pub(super) prefixed: HashMap<&'static str, &'static str>,
    pub(super) components: Patterns<S>,
    pub(super) modals: Patterns<S>,
}

/// A registered handler.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteInfo {
    /// A command.
    Command {
        /// Its name.
        name: &'static str,
        /// Where users find it.
        kind: CommandType,
        /// The only guild it exists in, if it is not global.
        guild: Option<GuildId>,
        /// Whether it works with a prefix.
        prefix: bool,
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

    pub fn list(&self) -> Vec<RouteInfo> {
        let commands = self.commands.values().map(|route| RouteInfo::Command {
            name: route.name,
            kind: route.definition.kind,
            guild: route.guild,
            prefix: route.prefix,
        });
        let patterns =
            |patterns: &Patterns<S>| patterns.0.values().flatten().map(|route| route.pattern).collect::<Vec<_>>();
        commands
            .chain(patterns(&self.components).into_iter().map(RouteInfo::Component))
            .chain(patterns(&self.modals).into_iter().map(RouteInfo::Modal))
            .collect()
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
        let route = CommandRoute {
            name: C::NAME,
            invoke: invoke_command::<S, C>,
            suggest: |ctx| Box::pin(C::complete(AutocompleteContext::new(ctx))),
            definition,
            guild,
            prefix: C::PREFIX,
        };
        if self.commands.insert((kind, C::NAME), route).is_some() {
            return Err(format!("two commands have the name `{}`", C::NAME));
        }
        if C::PREFIX {
            for &name in C::ALIASES.iter().chain([&C::NAME]) {
                if let Some(other) = self.prefixed.insert(name, C::NAME) {
                    return Err(format!("the prefix commands `{other}` and `{}` both use the name `{name}`", C::NAME));
                }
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

    pub fn add_modal<M>(&mut self) -> Result<(), String>
    where
        M: Modal + Run<S>,
        M::Middleware: Middleware<S>,
    {
        let (pattern, type_name) = (M::PATTERN, std::any::type_name::<M>());
        self.modals.add(PatternRoute { pattern, invoke: invoke_modal::<S, M>, type_name })
    }
}

/// Runs the middleware of a handler, then the handler with its input.
async fn invoke<S, H>(ctx: BaseContext<S>, parse: impl FnOnce(&BaseContext<S>) -> Result<H> + Send) -> Result
where
    S: State,
    H: Run<S>,
    H::Middleware: Middleware<S>,
{
    let updates = std::any::TypeId::of::<H::Kind>() != std::any::TypeId::of::<crate::handler::kind::Command>();
    match H::DEFER {
        Defer::No => {}
        Defer::Yes if updates => ctx.defer_as(InteractionResponse::DeferUpdate, Phase::Updated).await?,
        Defer::Yes => ctx.defer().await?,
        Defer::Ephemeral => ctx.defer_ephemeral().await?,
    }
    let Flow::Continue(output) = <H::Middleware as Middleware<S>>::observed(&ctx).await? else { return Ok(()) };
    let input = parse(&ctx)?;
    input.run(Context::new(ctx, output)).await
}

fn invoke_command<S, C>(ctx: BaseContext<S>) -> BoxFuture<'static, Result>
where
    S: State,
    C: Command + Run<S>,
    C::Middleware: Middleware<S>,
{
    Box::pin(invoke::<S, C>(ctx, |ctx| Ok(C::parse(ctx.options()?)?)))
}

/// Runs the chosen subcommand with its own middleware. Used by `#[derive(Command)]` on enums.
#[doc(hidden)]
pub async fn run_subcommand<S, C, M, K>(command: C, ctx: Context<S, M, K>) -> Result
where
    S: State,
    C: Command + Run<S>,
    C::Middleware: Middleware<S>,
    M: Middleware<S>,
{
    invoke::<S, C>(ctx.base().clone(), |_| Ok(command)).await
}

/// The custom ID was made by hand or by an older version of the bot.
#[derive(Debug, thiserror::Error)]
#[error("a custom ID does not fit its pattern `{0}`")]
struct CustomIdError(&'static str);

fn invoke_component<S, C>(ctx: BaseContext<S>) -> BoxFuture<'static, Result>
where
    S: State,
    C: Component + Run<S>,
    C::Middleware: Middleware<S>,
{
    Box::pin(invoke::<S, C>(ctx, |ctx| Ok(parse_component(ctx).ok_or(CustomIdError(C::PATTERN))?)))
}

pub(crate) fn parse_component<S, C: Component>(ctx: &BaseContext<S>) -> Option<C> {
    match &ctx.interaction()?.data {
        InteractionData::Component(data) if custom_id::matches(C::PATTERN, &data.custom_id) => {
            C::parse(Captures::new(C::PATTERN, &data.custom_id))
        }
        _ => None,
    }
}

fn invoke_modal<S, M>(ctx: BaseContext<S>) -> BoxFuture<'static, Result>
where
    S: State,
    M: Modal + Run<S>,
    M::Middleware: Middleware<S>,
{
    Box::pin(invoke::<S, M>(ctx, |ctx| Ok(parse_modal(ctx).ok_or(CustomIdError(M::PATTERN))??)))
}

pub(crate) fn parse_modal<S, M: Modal>(ctx: &BaseContext<S>) -> Option<Result<M, OptionError>> {
    match &ctx.interaction()?.data {
        InteractionData::Modal(data) if custom_id::matches(M::PATTERN, &data.custom_id) => {
            M::parse(Captures::new(M::PATTERN, &data.custom_id), Inputs(data))
        }
        _ => None,
    }
}

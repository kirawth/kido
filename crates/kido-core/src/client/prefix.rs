//! Slash commands used through a message, such as `!ban @mia spam`.
//!
//! The text is turned into the same data a slash command carries, so both run the same code. Discord
//! checks slash commands before sending them. Here those checks have to be made: permissions, the
//! kind of channel, limits and choices.

use std::sync::Arc;

use super::Client;
use super::answers::remove;
use super::dispatch::{Dispatch, catch_panic, full_name};
use super::prefixes::{Prefixes, UnknownCommand, similar};
use super::reader::{Reader, Words};
use super::routes::CommandRoute;
use crate::access;
use crate::command::{CommandInfo, Rules};
use crate::context::{BaseContext, Origin};
use crate::denied::{Denied, Problem};
use crate::gateway::AnyEvent;
use crate::handler::State;
use crate::middleware::Flow;
use crate::model::event::{EventKind, MessageCreate, MessageDelete, MessageDeleteBulk, MessageUpdate};
use crate::model::*;
use crate::{BoxFuture, Result};

/// Finds the command in a message. `None` if it is an ordinary message.
pub(super) fn command<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    message: Arc<MessageCreate>,
) -> Option<BoxFuture<'static, ()>> {
    let rules = &client.shared().prefixes;
    let is_bot = message.author.bot || message.webhook_id.is_some();
    let allowed = || rules.bots.contains(&message.author.id) && message.author.id != client.user_id();
    if !rules.any() || is_bot && !allowed() {
        return None;
    }
    let (client, dispatch) = (client.clone(), dispatch.clone());
    let Some(own) = rules.known(message.guild_id) else {
        return Some(Box::pin(async move {
            let own = client.shared().prefixes.of(&client, message.guild_id).await;
            if let Some(command) = find(&client, &dispatch, message, &own) {
                command.await;
            }
        }));
    };
    find(&client, &dispatch, message, &own)
}

/// What to do when a message with a command is edited or deleted.
pub(super) fn afterwards<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    kind: EventKind,
    event: &AnyEvent,
) -> Option<BoxFuture<'static, ()>> {
    let habits = client.habits();
    let gone = match kind {
        EventKind::MessageUpdate => {
            let message = event.clone().downcast::<MessageUpdate>().ok()?;
            let new = habits.is_new(&message).then(|| Arc::new(MessageCreate(Message::clone(&message))))?;
            let id = new.id;
            return command(client, dispatch, new).or_else(|| {
                // It is no command anymore.
                let (client, old) = (client.clone(), client.habits().begin(id).answers);
                (!old.is_empty()).then(|| clean(client, old.into()))
            });
        }
        EventKind::MessageDelete if habits.delete_answers => vec![event.clone().downcast::<MessageDelete>().ok()?.id],
        EventKind::MessageDeleteBulk if habits.delete_answers => {
            event.clone().downcast::<MessageDeleteBulk>().ok()?.ids.clone()
        }
        _ => return None,
    };
    let answers: Vec<_> = gone.into_iter().flat_map(|id| habits.forget(id)).collect();
    (!answers.is_empty()).then(|| clean(client.clone(), answers))
}

fn clean<S: State>(client: Client<S>, answers: Vec<(ChannelId, MessageId)>) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        for (channel, answer) in answers {
            remove(client.http(), channel, answer).await;
        }
    })
}

fn find<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    message: Arc<MessageCreate>,
    own: &Prefixes,
) -> Option<BoxFuture<'static, ()>> {
    let rules = &client.shared().prefixes;
    let split = rules.split(&message.content, own, client.user_id());
    if split.is_none() && rules.optional.is_none() {
        return None;
    }
    let (prefix, text) = split.unwrap_or(("", &message.content));
    let mut words = Words(text);
    let word = words.next()?;
    let name = if rules.ignore_case { word.to_lowercase() } else { word.clone() };
    let routes = &client.shared().routes;
    let named = routes.prefixed.get(&name);
    let route = named.and_then(|named| routes.commands.get(&(CommandType::Chat, named.command)));
    let Some(route) = route.filter(|route| route.guild.is_none() || route.guild == message.guild_id) else {
        let prefix = split.map(|_| prefix.to_owned())?;
        return unknown(client, dispatch, message, prefix, word);
    };
    let mut path = named.into_iter().flat_map(|named| &named.path).cloned();
    let mut typed = words;
    let chosen = walk(route, || path.next().or_else(|| typed.next()));
    let data = Box::new(command_data(route, &message, &chosen, Vec::new(), ResolvedData::default()));
    let (rest, name) = (typed.0.to_owned(), full_name(&data).into());
    let without_prefix = split.is_none().then(|| message.clone());
    let id = message.id;
    if message.edited_timestamp.is_none() {
        rules.habits.read(id, &message.content);
    }
    let earlier = rules.habits.begin(id);
    let origin = Origin::Message { prefix: prefix.into(), message, chosen: data };
    let (ctx, command) = (BaseContext::new(client.clone(), origin, name), route.name);
    *ctx.0.earlier() = earlier;
    let checks = dispatch.clone();
    let run = dispatch.call(ctx, async move |ctx| run(&checks, ctx, command, &rest).await);
    let Some(message) = without_prefix else { return Some(run) };
    let client = client.clone();
    Some(Box::pin(async move {
        if let Some(optional) = &client.shared().prefixes.optional
            && optional(client.clone(), message).await
        {
            run.await;
        }
    }))
}

/// Tells the bot about a command that does not exist.
fn unknown<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    message: Arc<MessageCreate>,
    prefix: String,
    word: String,
) -> Option<BoxFuture<'static, ()>> {
    // People also write `?!` and `$5`.
    if dispatch.on_unknown.is_none() || !word.starts_with(char::is_alphabetic) {
        return None;
    }
    let (client, dispatch) = (client.clone(), dispatch.clone());
    Some(Box::pin(async move {
        let Some(hook) = &dispatch.on_unknown else { return };
        let routes = &client.shared().routes;
        let here = |name: &&str| {
            let route = routes.commands.get(&(CommandType::Chat, *name));
            route.is_some_and(|route| route.guild.is_none() || route.guild == message.guild_id)
        };
        let names =
            routes.prefixed.iter().map(|(name, named)| (name, named.command)).filter(|(_, command)| here(command));
        let suggestions = similar(&word, names);
        let unknown = UnknownCommand { message, prefix, word, suggestions };
        let result = catch_panic(async { hook(client.clone(), unknown).await }).await;
        dispatch.report(client.clone(), None, "unknown command", result).await;
    }))
}

/// Makes the checks first, so that nothing is looked up for somebody who may not use the command.
async fn run<S: State>(dispatch: &Dispatch<S>, ctx: BaseContext<S>, command: &'static str, rest: &str) -> Result {
    let client = ctx.client().clone();
    let Some(route) = client.shared().routes.commands.get(&(CommandType::Chat, command)) else { return Ok(()) };
    let Origin::Message { message, .. } = &ctx.0.origin else { return Ok(()) };
    let rules = ctx.command().map(CommandInfo::rules).unwrap_or_default();
    if let Some(denied) = refuse(&ctx, &rules).await? {
        return ctx.tell(denied).await;
    }
    let mut names = ctx.name().split(' ').skip(1);
    let chosen = walk(route, || names.next().map(str::to_owned));
    let options = chosen.last().map_or(&route.definition.options, |subcommand| &subcommand.options);
    if options.first().is_some_and(is_subcommand) {
        let names = options.iter().map(|option| format!("{} {}", ctx.name(), option.name)).collect();
        return ctx.tell(Denied::UnknownSubcommand(names)).await;
    }
    if !dispatch.is_on(&ctx).await? {
        return ctx.tell(Denied::Disabled).await;
    }
    if (route.guard)(&ctx).await? == Flow::Stop {
        return Ok(());
    }
    let mut reader = Reader::new(&ctx);
    let values = match reader.values(options, rest).await? {
        Ok(values) => values,
        Err((option, problem)) => return ctx.tell(bad_option(&ctx, &option.name, problem)).await,
    };
    let filled = command_data(route, message, &chosen, values, reader.resolved);
    ctx.0.filled.get_or_init(|| Box::new(filled));
    (route.invoke)(ctx).await
}

/// Says how to use the command.
pub(super) fn bad_option<S>(ctx: &BaseContext<S>, option: &str, problem: Problem) -> Denied {
    let usage = ctx.command().map(CommandInfo::usage).unwrap_or_default();
    Denied::BadOption { usage, option: option.to_owned(), problem }
}

/// Turns the lists of a slash command into values. Nothing happens without lists.
pub(super) async fn read_lists<S: State>(ctx: &BaseContext<S>) -> Result<Flow> {
    fn has_list(options: &[CommandOption]) -> bool {
        options.iter().any(|option| option.item.is_some() || has_list(&option.options))
    }
    let Some(InteractionData::Command(data)) = ctx.interaction().map(|interaction| &interaction.data) else {
        return Ok(Flow::Continue(()));
    };
    let route = ctx.client().shared().routes.commands.get(&(data.kind, data.name.as_str()));
    let Some(route) = route.filter(|route| has_list(&route.definition.options)) else {
        return Ok(Flow::Continue(()));
    };
    let (mut data, mut reader) = (data.clone(), Reader::new(ctx));
    let (mut known, mut filled) = (&route.definition.options, &mut data.options);
    while let Some(chosen) = filled.first()
        && let Some(subcommand) = known.iter().find(|option| option.name == chosen.name && is_subcommand(option))
    {
        known = &subcommand.options;
        let Some(chosen) = filled.first_mut() else { return Ok(Flow::Continue(())) };
        filled = &mut chosen.options;
    }
    if let Err((option, problem)) = reader.lists(known, filled).await? {
        return ctx.deny(bad_option(ctx, &option.name, problem)).await;
    }
    data.resolved.users.extend(reader.resolved.users);
    data.resolved.members.extend(reader.resolved.members);
    data.resolved.roles.extend(reader.resolved.roles);
    data.resolved.channels.extend(reader.resolved.channels);
    ctx.0.filled.get_or_init(|| data);
    Ok(Flow::Continue(()))
}

/// The subcommands that the names lead to.
fn walk<S>(route: &CommandRoute<S>, mut next: impl FnMut() -> Option<String>) -> Vec<&CommandOption> {
    let (mut options, mut chosen) = (&route.definition.options, Vec::new());
    let mut infos = &route.info.subcommands;
    while options.first().is_some_and(is_subcommand)
        && let Some(name) = next().map(|name| name.to_lowercase())
        && let Some(info) = infos.iter().find(|info| info.own_name() == name || info.aliases.contains(&&*name))
        && let Some(subcommand) = options.iter().find(|option| option.name == info.own_name())
    {
        chosen.push(subcommand);
        infos = &info.subcommands;
        options = &subcommand.options;
    }
    chosen
}

/// What Discord would send for the slash command.
fn command_data<S>(
    route: &CommandRoute<S>,
    message: &Message,
    chosen: &[&CommandOption],
    mut options: Vec<CommandDataOption>,
    resolved: ResolvedData,
) -> CommandData {
    for subcommand in chosen.iter().rev() {
        let (name, kind) = (subcommand.name.clone(), subcommand.kind);
        options = vec![CommandDataOption { name, kind, options, ..Default::default() }];
    }
    CommandData {
        name: route.name.to_owned(),
        kind: CommandType::Chat,
        options,
        resolved,
        guild_id: message.guild_id,
        ..Default::default()
    }
}

fn is_subcommand(option: &CommandOption) -> bool {
    matches!(option.kind, CommandOptionType::SubCommand | CommandOptionType::SubCommandGroup)
}

/// Makes the checks Discord makes before it offers a slash command. For subcommands, it makes none.
pub(super) async fn refuse<S>(ctx: &BaseContext<S>, rules: &Rules) -> Result<Option<Denied>> {
    let place = match ctx.interaction() {
        Some(interaction) => interaction.context,
        None if ctx.guild_id().is_some() => Some(InteractionContext::Guild),
        None => Some(InteractionContext::BotDm),
    };
    if let (Some(contexts), Some(place)) = (&rules.contexts, place)
        && !contexts.contains(&place)
    {
        return Ok(Some(Denied::WrongPlace));
    }
    let Some(guild) = ctx.guild_id() else { return Ok(None) };
    if let Some(needed) = rules.permissions {
        // No permissions listed means only administrators, as with slash commands.
        let needed = if needed.is_empty() { Permissions::ADMINISTRATOR } else { needed };
        let missing = ctx.permissions().await?.missing(needed);
        if !missing.is_empty() {
            return Ok(Some(Denied::UserPermissions(missing)));
        }
    }
    let refused = rules.nsfw && !access::nsfw(ctx.client(), guild, ctx.channel_id()).await?;
    Ok(refused.then_some(Denied::AgeRestricted))
}

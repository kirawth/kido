//! Slash commands used through a message, such as `!ban @mia spam`.
//!
//! The text is turned into the same data a slash command carries, so both run the same code. Discord
//! checks slash commands before sending them. Here those checks have to be made: permissions, the
//! kind of channel, limits and choices.

use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::Client;
use super::dispatch::{Dispatch, catch_panic, full_name};
use super::prefixes::{Prefixes, UnknownCommand, similar};
use super::routes::CommandRoute;
use crate::access;
use crate::context::{BaseContext, Origin};
use crate::denied::{Denied, Problem};
use crate::handler::State;
use crate::http::HttpError;
use crate::middleware::Flow;
use crate::model::event::MessageCreate;
use crate::model::*;
use crate::{BoxFuture, Result};

/// Finds the command in a message. `None` if it is an ordinary message.
pub(super) fn command<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    message: Arc<MessageCreate>,
) -> Option<BoxFuture<'static, ()>> {
    let rules = &client.shared().prefixes;
    if message.author.bot || message.webhook_id.is_some() || !rules.any() {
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
    let route = routes.prefixed.get(&name).and_then(|name| routes.commands.get(&(CommandType::Chat, name)));
    let Some(route) = route.filter(|route| route.guild.is_none() || route.guild == message.guild_id) else {
        let prefix = split.map(|_| prefix.to_owned())?;
        return unknown(client, dispatch, message, prefix, word);
    };
    let chosen = walk(&route.definition, || words.next());
    let data = Box::new(command_data(route, &message, &chosen, Vec::new(), ResolvedData::default()));
    let (rest, name) = (words.0.to_owned(), full_name(&data).into());
    let without_prefix = split.is_none().then(|| message.clone());
    let origin = Origin::Message { prefix: prefix.into(), message, chosen: data, data: OnceLock::new() };
    let (ctx, command) = (BaseContext::new(client.clone(), origin, name), route.name);
    let run = dispatch.call(ctx, async move |ctx| run(ctx, command, &rest).await);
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
        let names = routes.prefixed.iter().map(|(name, command)| (name, *command)).filter(|(_, command)| here(command));
        let suggestions = similar(&word, names);
        let unknown = UnknownCommand { message, prefix, word, suggestions };
        let result = catch_panic(async { hook(client.clone(), unknown).await }).await;
        dispatch.report(client.clone(), None, "unknown command", result).await;
    }))
}

/// Makes the checks first, so that nothing is looked up for somebody who may not use the command.
async fn run<S: State>(ctx: BaseContext<S>, command: &'static str, rest: &str) -> Result {
    let client = ctx.client().clone();
    let Some(route) = client.shared().routes.commands.get(&(CommandType::Chat, command)) else { return Ok(()) };
    let Origin::Message { message, data, .. } = &ctx.0.origin else { return Ok(()) };
    if let Some(denied) = refuse(&client, &route.definition, message).await? {
        return ctx.tell(denied).await;
    }
    let mut names = ctx.name().split(' ').skip(1);
    let chosen = walk(&route.definition, || names.next().map(str::to_owned));
    let options = chosen.last().map_or(&route.definition.options, |subcommand| &subcommand.options);
    if options.first().is_some_and(is_subcommand) {
        let names = options.iter().map(|option| format!("{} {}", ctx.name(), option.name)).collect();
        return ctx.tell(Denied::UnknownSubcommand(names)).await;
    }
    if (route.guard)(&ctx).await? == Flow::Stop {
        return Ok(());
    }
    let mut reader =
        Reader { client: &client, message, resolved: ResolvedData::default(), attachments: message.attachments.iter() };
    let values = match reader.values(options, rest).await? {
        Ok(values) => values,
        Err((option, problem)) => {
            let (usage, option) = (usage(ctx.name(), options), option.name.clone());
            return ctx.tell(Denied::BadOption { usage, option, problem }).await;
        }
    };
    let filled = command_data(route, message, &chosen, values, reader.resolved);
    data.get_or_init(|| Box::new(filled));
    (route.invoke)(ctx).await
}

/// The subcommands that the names lead to.
fn walk(definition: &ApplicationCommand, mut next: impl FnMut() -> Option<String>) -> Vec<&CommandOption> {
    let (mut options, mut chosen) = (&definition.options, Vec::new());
    while options.first().is_some_and(is_subcommand)
        && let Some(name) = next().map(|name| name.to_lowercase())
        && let Some(subcommand) = options.iter().find(|option| option.name == name)
    {
        chosen.push(subcommand);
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

/// How to use a command, such as `ban <user> [reason]`.
fn usage(name: &str, options: &[CommandOption]) -> String {
    let mut usage = name.to_owned();
    for option in options {
        let (open, close) = if option.required { ('<', '>') } else { ('[', ']') };
        usage.extend([" ", open.encode_utf8(&mut [0; 4]), &option.name, close.encode_utf8(&mut [0; 4])]);
    }
    usage
}

fn is_subcommand(option: &CommandOption) -> bool {
    matches!(option.kind, CommandOptionType::SubCommand | CommandOptionType::SubCommandGroup)
}

/// Makes the checks Discord makes before it offers a slash command.
async fn refuse<S>(
    client: &Client<S>,
    command: &ApplicationCommand,
    message: &Message,
) -> Result<Option<Denied>, HttpError> {
    let place = if message.guild_id.is_some() { InteractionContext::Guild } else { InteractionContext::BotDm };
    if command.contexts.as_ref().is_some_and(|contexts| !contexts.contains(&place)) {
        return Ok(Some(Denied::WrongPlace));
    }
    let Some(guild) = message.guild_id else { return Ok(None) };
    if let Some(needed) = command.default_member_permissions {
        // No permissions listed means only administrators, as with slash commands.
        let needed = if needed.is_empty() { Permissions::ADMINISTRATOR } else { needed };
        let (user, member) = (message.author.id, message.member.as_ref());
        let missing = access::permissions(client, guild, message.channel_id, user, member).await?.missing(needed);
        if !missing.is_empty() {
            return Ok(Some(Denied::UserPermissions(missing)));
        }
    }
    let refused = command.nsfw && !access::nsfw(client, guild, message.channel_id).await?;
    Ok(refused.then_some(Denied::AgeRestricted))
}

/// Looks up what the words mean: first in the message, then in the cache, then at Discord.
struct Reader<'a, S> {
    client: &'a Client<S>,
    message: &'a Message,
    resolved: ResolvedData,
    attachments: std::slice::Iter<'a, Attachment>,
}

impl<S> Reader<'_, S> {
    /// Reads the options. The inner error says which one is wrong.
    async fn values<'o>(
        &mut self,
        options: &'o [CommandOption],
        text: &str,
    ) -> Result<Result<Vec<CommandDataOption>, (&'o CommandOption, Problem)>, HttpError> {
        let (mut words, mut values) = (Words(text), Vec::new());
        for (index, option) in options.iter().enumerate() {
            // The last text takes everything that is left, so it needs no quotes.
            let word = match option.kind {
                CommandOptionType::Attachment => None,
                CommandOptionType::String if index + 1 == options.len() => words.rest(),
                _ => words.next(),
            };
            let (name, kind) = (option.name.clone(), option.kind);
            match self.value(option, word).await? {
                Ok(None) if option.required => return Ok(Err((option, Problem::Missing))),
                Ok(None) => {}
                Ok(value) => values.push(CommandDataOption { name, kind, value, ..Default::default() }),
                Err(problem) => return Ok(Err((option, problem))),
            }
        }
        Ok(Ok(values))
    }

    /// Reads one option. The inner error says what is wrong with it.
    async fn value(
        &mut self,
        option: &CommandOption,
        word: Option<String>,
    ) -> Result<Result<Option<Value>, Problem>, HttpError> {
        if option.kind == CommandOptionType::Attachment {
            return Ok(Ok(self.attachments.next().map(|attachment| {
                self.resolved.attachments.insert(attachment.id, attachment.clone());
                Value::from(attachment.id.to_string())
            })));
        }
        let Some(word) = word else { return Ok(Ok(None)) };
        let id = |prefixes: &[&str]| mentioned(&word, prefixes);
        let found = match option.kind {
            CommandOptionType::User => match id(&["@!", "@"]) {
                Some(id) => self.user(id).await?,
                None => return Ok(Err(Problem::NotAUser)),
            },
            CommandOptionType::Role => match id(&["@&"]) {
                Some(id) => self.role(id).await?,
                None => return Ok(Err(Problem::NotARole)),
            },
            CommandOptionType::Channel => match id(&["#"]) {
                Some(id) => self.channel(id, &option.channel_types).await?,
                None => return Ok(Err(Problem::NotAChannel)),
            },
            CommandOptionType::Mentionable => match (id(&["@&"]), id(&["@!", "@"])) {
                (Some(id), _) if self.role(id).await?.is_some() => Some(id.to_string()),
                (_, Some(id)) => self.user(id).await?,
                _ => return Ok(Err(Problem::NotMentionable)),
            },
            _ => return Ok(plain(option, &word).map(Some)),
        };
        Ok(found.map(|id| Some(Value::from(id))).ok_or(Problem::NotFound))
    }

    async fn user(&mut self, id: u64) -> Result<Option<String>, HttpError> {
        let id = UserId::new(id);
        let found = match (self.known_user(id).await, self.message.guild_id) {
            (Some(known), _) => Some(known),
            (None, Some(guild)) => missing_is_none(self.client.http().get_guild_member(guild, id).await)?
                .and_then(|mut member| Some((member.user.take()?, Some(member)))),
            (None, None) => None,
        };
        let (user, member) = match found {
            Some(found) => found,
            None => match missing_is_none(self.client.http().get_user(id).await)? {
                Some(user) => (user, None),
                None => return Ok(None),
            },
        };
        self.resolved.members.extend(member.map(|member| (id, member)));
        self.resolved.users.insert(id, user);
        Ok(Some(id.to_string()))
    }

    /// The user and their member data, if neither has to be asked for.
    async fn known_user(&self, id: UserId) -> Option<(User, Option<Member>)> {
        let Some(guild) = self.message.guild_id else {
            let here = self.message.mentions.iter().map(|mentioned| &mentioned.user).chain([&self.message.author]);
            let user = match here.into_iter().find(|user| user.id == id) {
                Some(user) => user.clone(),
                None => self.client.cache().find(id).await?,
            };
            return Some((user, None));
        };
        if let Some(mentioned) = self.message.mentions.iter().find(|mentioned| mentioned.id == id)
            && let Some(member) = &mentioned.member
        {
            return Some((mentioned.user.clone(), Some((**member).clone())));
        }
        if let Some(member) = self.message.member.as_ref().filter(|_| self.message.author.id == id) {
            return Some((self.message.author.clone(), Some(member.clone())));
        }
        let mut member = self.client.cache().find::<Member>((guild, id)).await?;
        Some((member.user.take()?, Some(member)))
    }

    async fn role(&mut self, id: u64) -> Result<Option<String>, HttpError> {
        let Some(guild) = self.message.guild_id else { return Ok(None) };
        let role = match self.client.cache().find::<Role>((guild, RoleId::new(id))).await {
            Some(role) => Some(role),
            None => missing_is_none(self.client.http().get_guild_role(guild, RoleId::new(id)).await)?,
        };
        Ok(role.map(|role| {
            self.resolved.roles.insert(role.id, role);
            id.to_string()
        }))
    }

    async fn channel(&mut self, id: u64, kinds: &[ChannelType]) -> Result<Option<String>, HttpError> {
        let Some(guild) = self.message.guild_id else { return Ok(None) };
        let channel = match self.client.cache().find::<Channel>((guild, ChannelId::new(id))).await {
            // Discord leaves the guild out where a channel arrives as a part of it.
            Some(channel) => Some(Channel { guild_id: Some(guild), ..channel }),
            None => missing_is_none(self.client.http().get_channel(ChannelId::new(id)).await)?,
        };
        // The bot may know channels of other guilds, which the user must not reach from here.
        let fits =
            |channel: &Channel| channel.guild_id == Some(guild) && (kinds.is_empty() || kinds.contains(&channel.kind));
        let Some(channel) = channel.filter(fits) else { return Ok(None) };
        // Discord only offers what the user can see. Private threads are also hidden from those who can see
        // the channel they are in.
        let needed = match channel.kind {
            ChannelType::PrivateThread => Permissions::VIEW_CHANNEL | Permissions::MANAGE_THREADS,
            _ => Permissions::VIEW_CHANNEL,
        };
        let visible = channel.id == self.message.channel_id || {
            let (user, member) = (self.message.author.id, self.message.member.as_ref());
            let has = missing_is_none(access::permissions(self.client, guild, channel.id, user, member).await)?;
            let has = has.unwrap_or_default();
            has.contains(needed) || has.contains(Permissions::ADMINISTRATOR)
        };
        Ok(visible.then(|| {
            self.resolved.channels.insert(channel.id, channel);
            id.to_string()
        }))
    }
}

/// Reads 403 and 404 as "there is no such thing".
fn missing_is_none<T>(result: Result<T, HttpError>) -> Result<Option<T>, HttpError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.discord().is_some_and(|error| matches!(error.status, 403 | 404)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads `<@123>` with one of the prefixes, or a plain ID.
fn mentioned(word: &str, prefixes: &[&str]) -> Option<u64> {
    let inner = word.strip_prefix('<').and_then(|word| word.strip_suffix('>'));
    match inner {
        Some(inner) => prefixes.iter().find_map(|prefix| inner.strip_prefix(prefix)?.parse().ok()),
        None => word.parse().ok(),
    }
}

/// Reads text, numbers and booleans, with their limits and choices.
fn plain(option: &CommandOption, word: &str) -> Result<Value, Problem> {
    if !option.choices.is_empty() {
        let chosen = option.choices.iter().find(|choice| {
            let value = match &choice.value {
                ChoiceValue::String(value) => value.clone(),
                ChoiceValue::Integer(value) => value.to_string(),
                ChoiceValue::Float(value) => value.to_string(),
            };
            choice.name.to_lowercase() == word.to_lowercase() || value == word
        });
        let names = || option.choices.iter().map(|choice| choice.name.clone()).collect();
        return chosen
            .and_then(|choice| serde_json::to_value(&choice.value).ok())
            .ok_or_else(|| Problem::NotAChoice(names()));
    }
    let limits = |value: f64| {
        let beyond = |limit: Option<Number>, wrong: fn(&f64, &f64) -> bool| {
            limit.filter(|limit| match *limit {
                Number::Integer(limit) => wrong(&value, &(limit as f64)),
                Number::Float(limit) => wrong(&value, &limit),
            })
        };
        match (beyond(option.min_value, f64::lt), beyond(option.max_value, f64::gt)) {
            (Some(min), _) => Err(Problem::TooSmall(min)),
            (_, Some(max)) => Err(Problem::TooLarge(max)),
            _ => Ok(()),
        }
    };
    match option.kind {
        CommandOptionType::Integer => {
            let value: i64 = word.parse().map_err(|_| Problem::NotAnInteger)?;
            limits(value as f64)?;
            Ok(value.into())
        }
        CommandOptionType::Number => {
            let value = word.parse().ok().filter(|value: &f64| value.is_finite()).ok_or(Problem::NotANumber)?;
            limits(value)?;
            Ok(value.into())
        }
        CommandOptionType::Boolean => match word.to_lowercase().as_str() {
            "true" | "yes" | "on" => Ok(true.into()),
            "false" | "no" | "off" => Ok(false.into()),
            _ => Err(Problem::NotABool),
        },
        _ => {
            let length = word.chars().count() as u32;
            match (option.min_length, option.max_length) {
                (Some(min), _) if length < min => Err(Problem::TooShort(min)),
                (_, Some(max)) if length > max => Err(Problem::TooLong(max)),
                _ => Ok(word.into()),
            }
        }
    }
}

/// Splits text at spaces. Quotes keep a part together.
struct Words<'a>(&'a str);

impl Words<'_> {
    fn next(&mut self) -> Option<String> {
        let text = self.0.trim_start();
        if text.is_empty() {
            return None;
        }
        if let Some((quoted, rest)) = text.strip_prefix('"').and_then(|text| text.split_once('"')) {
            self.0 = rest;
            return Some(quoted.to_owned());
        }
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        self.0 = rest;
        Some(word.to_owned())
    }

    /// Everything that is left, without quotes around all of it.
    fn rest(&mut self) -> Option<String> {
        let text = std::mem::take(&mut self.0).trim();
        let inner = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).filter(|inner| !inner.contains('"'));
        Some(inner.unwrap_or(text)).filter(|text| !text.is_empty()).map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_words_and_quotes() {
        let mut words = Words("  one \"two words\"  three\n\"open quote and more");
        assert_eq!(words.next().unwrap(), "one");
        assert_eq!(words.next().unwrap(), "two words");
        assert_eq!(words.next().unwrap(), "three");
        assert_eq!(words.rest().unwrap(), "\"open quote and more");
        assert_eq!((words.next(), words.rest()), (None, None));
        assert_eq!(Words(" \"all of it\" ").rest().unwrap(), "all of it");
        assert_eq!(Words("\"a\" and \"b\"").rest().unwrap(), "\"a\" and \"b\"");
    }

    #[test]
    fn reads_mentions_and_ids() {
        assert_eq!(mentioned("<@!5>", &["@!", "@"]), Some(5));
        assert_eq!(mentioned("<@5>", &["@!", "@"]), Some(5));
        assert_eq!(mentioned("5", &["@"]), Some(5));
        for word in ["<@&5>", "<#5>", "<@5", "mia", "-5"] {
            assert_eq!(mentioned(word, &["@!", "@"]), None, "{word}");
        }
    }

    #[test]
    fn checks_what_discord_would_check() {
        let option = |kind| CommandOption { kind, ..Default::default() };
        let number = CommandOption {
            min_value: Some(1.into()),
            max_value: Some(5.into()),
            ..option(CommandOptionType::Integer)
        };
        assert_eq!(plain(&number, "3"), Ok(3.into()));
        assert_eq!(plain(&number, "6").unwrap_err().to_string(), "has to be at most 5");
        assert_eq!(plain(&number, "3.5"), Err(Problem::NotAnInteger));
        assert!(plain(&option(CommandOptionType::Number), "NaN").is_err());
        let text = CommandOption { max_length: Some(2), ..option(CommandOptionType::String) };
        assert!(plain(&text, "éé").is_ok());
        assert!(plain(&text, "abc").is_err());
        let choice =
            CommandOption { choices: vec![CommandChoice::new("Dark Red", 1)], ..option(CommandOptionType::Integer) };
        assert_eq!(plain(&choice, "dark red"), Ok(1.into()));
        assert_eq!(plain(&choice, "blue").unwrap_err().to_string(), "has to be one of: Dark Red");
        assert_eq!(plain(&option(CommandOptionType::Boolean), "Yes"), Ok(true.into()));
    }
}

//! Slash commands used through a message, such as `!ban @mia spam`.
//!
//! The text is turned into the same data a slash command carries, so both run the same code. Discord
//! checks slash commands before sending them. Here those checks have to be made: permissions, the
//! kind of channel, limits and choices.

use std::sync::Arc;

use serde_json::Value;

use super::Client;
use super::dispatch::{Dispatch, full_name};
use super::routes::CommandRoute;
use crate::access;
use crate::context::{BaseContext, Origin};
use crate::handler::State;
use crate::http::HttpError;
use crate::model::body::{AllowedMentions, CreateMessage};
use crate::model::event::MessageCreate;
use crate::model::*;
use crate::{BoxFuture, Result};

/// Finds the command in a message. `None` if it is an ordinary message.
pub(super) fn command<S: State>(
    client: &Client<S>,
    dispatch: &Arc<Dispatch<S>>,
    message: Arc<MessageCreate>,
) -> Option<BoxFuture<'static, ()>> {
    if message.author.bot || message.webhook_id.is_some() {
        return None;
    }
    let prefix = client.prefixes().iter().find(|prefix| message.content.starts_with(prefix.as_str()))?;
    let mut words = Words(message.content.get(prefix.len()..)?);
    let name = client.shared().routes.prefixed.get(words.next()?.as_str())?;
    let route = client.shared().routes.commands.get(&(CommandType::Chat, name))?;
    if route.guild.is_some() && route.guild != message.guild_id {
        return None;
    }
    let rest = words.0.to_owned();
    let (client, dispatch, name) = (client.clone(), dispatch.clone(), *name);
    Some(Box::pin(async move {
        let Some(route) = client.shared().routes.commands.get(&(CommandType::Chat, name)) else { return };
        let read = read(&client, route, &message, &rest).await;
        let data = match read {
            Ok(data) => data,
            Err(Refusal::Tell(text)) => {
                let answer =
                    CreateMessage::new().content(text).allowed_mentions(AllowedMentions::none()).reply_to(message.id);
                if let Err(error) = client.http().create_message(message.channel_id, answer).await {
                    tracing::warn!(%error, "could not explain a mistake in a prefix command");
                }
                return;
            }
            Err(Refusal::Failed(error)) => {
                tracing::warn!(command = name, %error, "could not look up the arguments of a prefix command");
                return;
            }
        };
        let name = full_name(&data).into();
        let ctx = BaseContext::new(client.clone(), Origin::Message { message, data: Box::new(data) }, name);
        dispatch.call(ctx, route.invoke).await;
    }))
}

enum Refusal {
    /// A mistake to tell the user about.
    Tell(String),
    Failed(HttpError),
}

impl From<HttpError> for Refusal {
    fn from(error: HttpError) -> Self {
        Self::Failed(error)
    }
}

async fn read<S>(
    client: &Client<S>,
    route: &CommandRoute<S>,
    message: &Message,
    text: &str,
) -> Result<CommandData, Refusal> {
    allowed(client, &route.definition, message).await?;
    let mut words = Words(text);
    let mut path = route.definition.name.clone();
    let mut chosen = Vec::new();
    let mut options = &route.definition.options;
    while options.first().is_some_and(is_subcommand) {
        let word = words.next().unwrap_or_default().to_lowercase();
        let Some(subcommand) = options.iter().find(|option| option.name == word) else {
            let names: Vec<_> = options.iter().map(|option| format!("`{path} {}`", option.name)).collect();
            return Err(Refusal::Tell(format!("Use one of these: {}.", names.join(", "))));
        };
        path = format!("{path} {word}");
        chosen.push(subcommand);
        options = &subcommand.options;
    }

    let mut reader =
        Reader { client, message, resolved: ResolvedData::default(), attachments: message.attachments.iter() };
    let mut values = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let problem = |problem: &str| {
            let list: Vec<_> = options
                .iter()
                .map(|option| if option.required { format!("<{}>", option.name) } else { format!("[{}]", option.name) })
                .collect();
            Refusal::Tell(format!("`{}` {problem}.\nUsage: `{path} {}`", option.name, list.join(" ")))
        };
        // The last text takes everything that is left, so it needs no quotes.
        let word = match option.kind {
            CommandOptionType::Attachment => None,
            CommandOptionType::String if index + 1 == options.len() => words.rest(),
            _ => words.next(),
        };
        match reader.value(option, word).await? {
            Ok(Some(value)) => values.push(CommandDataOption {
                name: option.name.clone(),
                kind: option.kind,
                value: Some(value),
                ..Default::default()
            }),
            Ok(None) if option.required => return Err(problem("is missing")),
            Ok(None) => {}
            Err(text) => return Err(problem(&text)),
        }
    }
    for subcommand in chosen.into_iter().rev() {
        let (name, kind) = (subcommand.name.clone(), subcommand.kind);
        values = vec![CommandDataOption { name, kind, options: values, ..Default::default() }];
    }
    Ok(CommandData {
        name: route.definition.name.clone(),
        kind: CommandType::Chat,
        options: values,
        resolved: reader.resolved,
        guild_id: message.guild_id,
        ..Default::default()
    })
}

fn is_subcommand(option: &CommandOption) -> bool {
    matches!(option.kind, CommandOptionType::SubCommand | CommandOptionType::SubCommandGroup)
}

/// Makes the checks Discord makes before it offers a slash command.
async fn allowed<S>(client: &Client<S>, command: &ApplicationCommand, message: &Message) -> Result<(), Refusal> {
    let refuse = |text: &str| Err(Refusal::Tell(text.to_owned()));
    let place = if message.guild_id.is_some() { InteractionContext::Guild } else { InteractionContext::BotDm };
    if command.contexts.as_ref().is_some_and(|contexts| !contexts.contains(&place)) {
        return refuse("This command cannot be used here.");
    }
    if let (Some(needed), Some(guild)) = (command.default_member_permissions, message.guild_id) {
        let (user, member) = (message.author.id, message.member.as_ref());
        let has = access::permissions(client, guild, message.channel_id, user, member).await?;
        // No permissions listed means only administrators, as with slash commands.
        let enough = !needed.is_empty() && has.contains(needed);
        if !enough && !has.contains(Permissions::ADMINISTRATOR) {
            return refuse("You do not have the permissions for this command.");
        }
    }
    if let Some(guild) = message.guild_id.filter(|_| command.nsfw)
        && !access::nsfw(client, guild, message.channel_id).await?
    {
        return refuse("This command only works in age-restricted channels.");
    }
    Ok(())
}

/// Looks up what the words mean: first in the message, then in the cache, then at Discord.
struct Reader<'a, S> {
    client: &'a Client<S>,
    message: &'a Message,
    resolved: ResolvedData,
    attachments: std::slice::Iter<'a, Attachment>,
}

impl<S> Reader<'_, S> {
    /// Reads one option. The inner error says what is wrong with it.
    async fn value(
        &mut self,
        option: &CommandOption,
        word: Option<String>,
    ) -> Result<Result<Option<Value>, String>, HttpError> {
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
                None => return Ok(Err("has to be a user".into())),
            },
            CommandOptionType::Role => match id(&["@&"]) {
                Some(id) => self.role(id).await?,
                None => return Ok(Err("has to be a role".into())),
            },
            CommandOptionType::Channel => match id(&["#"]) {
                Some(id) => self.channel(id, &option.channel_types).await?,
                None => return Ok(Err("has to be a channel".into())),
            },
            CommandOptionType::Mentionable => match (id(&["@&"]), id(&["@!", "@"])) {
                (Some(id), _) if self.role(id).await?.is_some() => Some(id.to_string()),
                (_, Some(id)) => self.user(id).await?,
                _ => return Ok(Err("has to be a user or role".into())),
            },
            _ => return Ok(plain(option, &word).map(Some)),
        };
        Ok(found.map(|id| Some(Value::from(id))).ok_or_else(|| "was not found".to_owned()))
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
fn plain(option: &CommandOption, word: &str) -> Result<Value, String> {
    if !option.choices.is_empty() {
        let chosen = option.choices.iter().find(|choice| {
            let value = match &choice.value {
                ChoiceValue::String(value) => value.clone(),
                ChoiceValue::Integer(value) => value.to_string(),
                ChoiceValue::Float(value) => value.to_string(),
            };
            choice.name.to_lowercase() == word.to_lowercase() || value == word
        });
        let names = || option.choices.iter().map(|choice| choice.name.as_str()).collect::<Vec<_>>().join(", ");
        return chosen
            .and_then(|choice| serde_json::to_value(&choice.value).ok())
            .ok_or_else(|| format!("has to be one of: {}", names()));
    }
    let limits = |value: f64| {
        let limit = |number: Number| match number {
            Number::Integer(number) => number as f64,
            Number::Float(number) => number,
        };
        match (option.min_value.map(limit), option.max_value.map(limit)) {
            (Some(min), _) if value < min => Err(format!("has to be at least {min}")),
            (_, Some(max)) if value > max => Err(format!("has to be at most {max}")),
            _ => Ok(()),
        }
    };
    match option.kind {
        CommandOptionType::Integer => {
            let value: i64 = word.parse().map_err(|_| "has to be a whole number")?;
            limits(value as f64)?;
            Ok(value.into())
        }
        CommandOptionType::Number => {
            let value: f64 = word.parse().ok().filter(|value: &f64| value.is_finite()).ok_or("has to be a number")?;
            limits(value)?;
            Ok(value.into())
        }
        CommandOptionType::Boolean => match word.to_lowercase().as_str() {
            "true" | "yes" | "on" => Ok(true.into()),
            "false" | "no" | "off" => Ok(false.into()),
            _ => Err("has to be yes or no".into()),
        },
        _ => {
            let length = word.chars().count() as u32;
            match (option.min_length, option.max_length) {
                (Some(min), _) if length < min => Err(format!("needs at least {min} characters")),
                (_, Some(max)) if length > max => Err(format!("can have at most {max} characters")),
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
        assert_eq!(plain(&number, "6").unwrap_err(), "has to be at most 5");
        assert_eq!(plain(&number, "3.5").unwrap_err(), "has to be a whole number");
        assert!(plain(&option(CommandOptionType::Number), "NaN").is_err());
        let text = CommandOption { max_length: Some(2), ..option(CommandOptionType::String) };
        assert!(plain(&text, "éé").is_ok());
        assert!(plain(&text, "abc").is_err());
        let choice =
            CommandOption { choices: vec![CommandChoice::new("Dark Red", 1)], ..option(CommandOptionType::Integer) };
        assert_eq!(plain(&choice, "dark red"), Ok(1.into()));
        assert_eq!(plain(&choice, "blue").unwrap_err(), "has to be one of: Dark Red");
        assert_eq!(plain(&option(CommandOptionType::Boolean), "Yes"), Ok(true.into()));
    }
}

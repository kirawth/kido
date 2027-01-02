//! Reads the options of a prefix command, and lists in the text options of slash commands.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use super::Client;
use crate::Result;
use crate::access;
use crate::context::BaseContext;
use crate::denied::Problem;
use crate::dialog::{self, Ask};
use crate::handler::State;
use crate::http::HttpError;
use crate::model::component::SelectOption;
use crate::model::query::SearchGuildMembersQuery;
use crate::model::*;

/// The options, or the one that is wrong.
type Read<'o> = Result<Vec<CommandDataOption>, (&'o CommandOption, Problem)>;

/// Looks up what the words mean: first in the message, then in the cache, then at Discord.
pub(super) struct Reader<'a, S> {
    ctx: &'a BaseContext<S>,
    client: &'a Client<S>,
    guild: Option<GuildId>,
    channel: ChannelId,
    author: &'a User,
    member: Option<&'a Member>,
    /// The message of a prefix command.
    message: Option<&'a Message>,
    attachments: std::vec::IntoIter<Attachment>,
    pub resolved: ResolvedData,
}

impl<'a, S: State> Reader<'a, S> {
    pub fn new(ctx: &'a BaseContext<S>) -> Self {
        let message = ctx.command_message();
        // A reply can be about the files of the other message.
        let files = message.map(|message| match &message.referenced_message {
            Some(other) if message.attachments.is_empty() => other.attachments.clone(),
            _ => message.attachments.clone(),
        });
        Self {
            ctx,
            client: ctx.client(),
            guild: ctx.guild_id(),
            channel: ctx.channel_id(),
            author: ctx.user(),
            member: ctx.member(),
            message,
            attachments: files.unwrap_or_default().into_iter(),
            resolved: ResolvedData::default(),
        }
    }

    /// Reads the options of a prefix command. The inner error says which one is wrong.
    pub async fn values<'o>(&mut self, options: &'o [CommandOption], text: &str) -> Result<Read<'o>> {
        let (mut flags, text) = flags(options, text);
        let (mut words, mut values) = (Words(&text), Vec::new());
        let mut replied = self.message.and_then(|message| message.referenced_message.as_deref());
        for (index, option) in options.iter().enumerate() {
            let last = index + 1 == options.len();
            let given = flags.remove(&index);
            let before = Words(words.0);
            let read = if let Some(item) = &option.item {
                match &given {
                    Some(given) => self.list(item, &mut Words(given)).await?,
                    None => self.list(item, &mut words).await?,
                }
            } else if option.kind == CommandOptionType::Attachment {
                self.attachment()
            } else if let Some(word) = given {
                self.value(option, &word).await?.map(Some)
            } else if option.kind == CommandOptionType::User
                && let Some(message) = replied.take()
                && words.peek().is_none_or(|word| mentioned(&word, USER).is_none())
            {
                // `!ban` in reply to a message is about its author.
                self.value(option, &message.author.id.to_string()).await?.map(Some)
            } else {
                // The last text takes everything that is left, so it needs no quotes.
                let word = if last && option.kind == CommandOptionType::String { words.rest() } else { words.next() };
                match word {
                    Some(word) => self.value(option, &word).await?.map(Some),
                    None => Ok(None),
                }
            };
            let value = match read {
                Ok(Some(value)) => value,
                // Maybe the word is for one of the next options.
                Err(problem) if !option.required && !last && problem.is_other_kind() => {
                    words = before;
                    continue;
                }
                Err(problem) => return Ok(Err((option, problem))),
                Ok(None) if !option.required => continue,
                Ok(None) => match self.ask(option).await? {
                    Some(Ok(value)) => value,
                    Some(Err(problem)) => return Ok(Err((option, problem))),
                    None => return Ok(Err((option, Problem::Missing))),
                },
            };
            values.push(CommandDataOption {
                name: option.name.clone(),
                kind: option.kind,
                value: Some(value),
                ..Default::default()
            });
        }
        Ok(Ok(values))
    }

    /// Reads the lists of a slash command, which Discord sends as text.
    pub async fn lists<'o>(
        &mut self,
        options: &'o [CommandOption],
        data: &mut [CommandDataOption],
    ) -> Result<Result<(), (&'o CommandOption, Problem)>> {
        for filled in data {
            let Some(option) = options.iter().find(|option| option.name == filled.name) else { continue };
            let (Some(item), Some(Value::String(text))) = (&option.item, &filled.value) else { continue };
            let mut words = Words(text);
            let read = match self.list(item, &mut words).await? {
                // With a slash, nothing else can be meant.
                Ok(Some(value)) => match words.next() {
                    Some(word) => self.value(item, &word).await?.and(Ok(value)),
                    None => Ok(value),
                },
                Ok(None) => Err(Problem::Missing),
                Err(problem) => Err(problem),
            };
            match read {
                Ok(value) => filled.value = Some(value),
                Err(problem) => return Ok(Err((option, problem))),
            }
        }
        Ok(Ok(()))
    }

    /// Takes words as long as they fit. Here, names would be a guess, so only mentions and IDs count.
    async fn list(&mut self, item: &CommandOption, words: &mut Words<'_>) -> Result<Result<Option<Value>, Problem>> {
        let mut values = Vec::new();
        loop {
            let before = Words(words.0);
            let Some(word) = words.next() else { break };
            let value = match mentionable(item.kind) {
                Some((prefixes, problem)) if mentioned(&word, prefixes).is_none() => Err(problem),
                _ => self.value(item, word.trim_end_matches(',')).await?,
            };
            match value {
                Ok(value) => values.push(value),
                Err(problem) => {
                    *words = before;
                    if values.is_empty() {
                        return Ok(Err(problem));
                    }
                    break;
                }
            }
        }
        Ok(Ok((!values.is_empty()).then(|| values.into())))
    }

    fn attachment(&mut self) -> Result<Option<Value>, Problem> {
        Ok(self.attachments.next().map(|attachment| {
            let id = attachment.id;
            self.resolved.attachments.insert(id, attachment);
            Value::from(id.to_string())
        }))
    }

    /// Reads one option. The inner error says what is wrong with it.
    async fn value(&mut self, option: &CommandOption, word: &str) -> Result<Result<Value, Problem>> {
        let Some((prefixes, problem)) = mentionable(option.kind) else { return Ok(plain(option, word)) };
        let found = match mentioned(word, prefixes) {
            Some(id) => self.entity(option, id, word.starts_with("<@&")).await?,
            None if word.starts_with('<') => return Ok(Err(problem)),
            None => match self.by_name(option, word).await? {
                Ok(Some(id)) => {
                    self.entity(option, id.get(), self.resolved.roles.contains_key(&RoleId::new(id.get()))).await?
                }
                Ok(None) => return Ok(Err(problem)),
                Err(problem) => return Ok(Err(problem)),
            },
        };
        Ok(found.map(Value::from).ok_or(Problem::NotFound))
    }

    async fn entity(&mut self, option: &CommandOption, id: u64, is_role: bool) -> Result<Option<String>, HttpError> {
        match option.kind {
            CommandOptionType::User => self.user(id).await,
            CommandOptionType::Role => self.role(id).await,
            CommandOptionType::Channel => self.channel(id, &option.channel_types).await,
            _ if is_role => self.role(id).await,
            _ => match self.user(id).await? {
                Some(user) => Ok(Some(user)),
                None => self.role(id).await,
            },
        }
    }

    /// Finds somebody or something by name. If it is not clear, the user picks.
    async fn by_name(&mut self, option: &CommandOption, word: &str) -> Result<Result<Option<AnyId>, Problem>> {
        let Some(guild) = self.guild else { return Ok(Ok(None)) };
        let name = word.trim_start_matches(['@', '#']).to_lowercase();
        if name.is_empty() {
            return Ok(Ok(None));
        }
        // Everything found: whether the name is the same, the ID and what to show.
        let mut found: Vec<(bool, AnyId, String)> = Vec::new();
        if matches!(option.kind, CommandOptionType::User | CommandOptionType::Mentionable) {
            let query = SearchGuildMembersQuery::new(&*name).limit(25_u32);
            for member in self.client.http().search_guild_members(guild, query).await? {
                let Some(user) = member.user else { continue };
                let names = [Some(&user.username), user.global_name.as_ref(), member.nick.as_ref()];
                let same = names.iter().flatten().any(|own| own.to_lowercase() == name);
                let shown = member.nick.as_ref().or(user.global_name.as_ref()).unwrap_or(&user.username);
                found.push((same, AnyId::new(user.id.get()), format!("{shown} (@{})", user.username)));
            }
        }
        if matches!(option.kind, CommandOptionType::Role | CommandOptionType::Mentionable) {
            let cached = self.client.cache().list::<Role>(guild).await;
            let mut roles: Vec<_> = cached.into_iter().map(|(_, role)| role).collect();
            if roles.is_empty() {
                roles = self.client.http().list_guild_roles(guild).await?.into_iter().map(Arc::new).collect();
            }
            let same = roles.into_iter().filter(|role| role.name.to_lowercase() == name);
            found.extend(same.map(|role| (true, AnyId::new(role.id.get()), format!("@{}", role.name))));
        }
        if option.kind == CommandOptionType::Channel {
            let cached = self.client.cache().list::<Channel>(guild).await;
            let mut channels: Vec<_> = cached.into_iter().map(|(_, channel)| channel).collect();
            if channels.is_empty() {
                channels = self.client.http().list_guild_channels(guild).await?.into_iter().map(Arc::new).collect();
            }
            for channel in channels {
                let same = channel.name.as_ref().is_some_and(|own| own.to_lowercase() == name);
                if same && self.channel(channel.id.get(), &option.channel_types).await?.is_some() {
                    found.push((true, AnyId::new(channel.id.get()), format!("#{name}")));
                }
            }
        }
        if found.iter().any(|(same, ..)| *same) {
            found.retain(|(same, ..)| *same);
            if let [(_, id, _)] = found.as_slice() {
                return Ok(Ok(Some(*id)));
            }
        }
        // `mi` may be mia, but that is for the user to say.
        if found.is_empty() || self.message.is_none() {
            return Ok(Ok(None));
        }
        found.truncate(25);
        let options: Vec<_> = found.into_iter().map(|(_, id, name)| SelectOption::new(name, id.to_string())).collect();
        let picked = dialog::ask(self.ctx, format!("Which one is `{}`?", option.name), Ask::Menu(options)).await?;
        Ok(picked.and_then(|id| id.parse().ok()).map(Some).ok_or(Problem::NotFound))
    }

    /// Asks for an option that was left out, if the bot wants that. `None` if the user does not say.
    async fn ask(&mut self, option: &CommandOption) -> Result<Option<Result<Value, Problem>>> {
        if !self.client.shared().prefixes.ask_missing {
            return Ok(None);
        }
        let choices = option.choices.iter().map(|choice| SelectOption::new(&*choice.name, &*choice.name));
        let what = option.item.as_deref().unwrap_or(option);
        let ask = match what.kind {
            _ if !option.choices.is_empty() => Ask::Menu(choices.collect()),
            CommandOptionType::User => Ask::User,
            CommandOptionType::Role => Ask::Role,
            CommandOptionType::Mentionable => Ask::Mentionable,
            CommandOptionType::Channel => Ask::Channel(option.channel_types.clone()),
            CommandOptionType::Boolean => Ask::YesOrNo,
            CommandOptionType::Attachment => return Ok(None),
            _ => Ask::Text(option.name.chars().take(45).collect()),
        };
        let question = format!("`{}` is missing. {}", option.name, option.description);
        let Some(word) = dialog::ask(self.ctx, question, ask).await? else { return Ok(None) };
        if let Some(item) = &option.item {
            let read = self.list(item, &mut Words(&word)).await?;
            return Ok(Some(read.and_then(|value| value.ok_or(Problem::Missing))));
        }
        self.value(option, &word).await.map(Some)
    }

    async fn user(&mut self, id: u64) -> Result<Option<String>, HttpError> {
        let id = UserId::new(id);
        let found = match (self.known_user(id).await, self.guild) {
            (Some(known), _) => Some(known),
            (None, Some(guild)) => {
                missing_is_none(self.client.http().get_guild_member(guild, id).await)?.and_then(with_user)
            }
            (None, None) => None,
        };
        let (user, member) = match found {
            Some(found) => found,
            None => match missing_is_none(self.client.http().get_user(id).await)? {
                Some(user) => (user, None),
                None => return Ok(None),
            },
        };
        let guild_id = self.guild;
        self.resolved.members.extend(member.map(|member| (id, Member { guild_id, ..member })));
        self.resolved.users.insert(id, user);
        Ok(Some(id.to_string()))
    }

    /// The user and their member data, if neither has to be asked for.
    async fn known_user(&self, id: UserId) -> Option<(User, Option<Member>)> {
        let mentions = self.message.map(|message| message.mentions.as_slice()).unwrap_or_default();
        let Some(guild) = self.guild else {
            let here = mentions.iter().map(|mentioned| &mentioned.user).chain([self.author]);
            let user = match here.into_iter().find(|user| user.id == id) {
                Some(user) => user.clone(),
                None => Arc::unwrap_or_clone(self.client.cache().find(id).await?),
            };
            return Some((user, None));
        };
        if let Some(mentioned) = mentions.iter().find(|mentioned| mentioned.id == id)
            && let Some(member) = &mentioned.member
        {
            return Some((mentioned.user.clone(), Some((**member).clone())));
        }
        if let Some(member) = self.member.filter(|_| self.author.id == id) {
            return Some((self.author.clone(), Some(member.clone())));
        }
        with_user(Arc::unwrap_or_clone(self.client.cache().find::<Member>((guild, id)).await?))
    }

    async fn role(&mut self, id: u64) -> Result<Option<String>, HttpError> {
        let Some(guild) = self.guild else { return Ok(None) };
        let role = match self.client.cache().find::<Role>((guild, RoleId::new(id))).await {
            Some(role) => Some(Arc::unwrap_or_clone(role)),
            None => missing_is_none(self.client.http().get_guild_role(guild, RoleId::new(id)).await)?,
        };
        Ok(role.map(|role| {
            self.resolved.roles.insert(role.id, role);
            id.to_string()
        }))
    }

    async fn channel(&mut self, id: u64, kinds: &[ChannelType]) -> Result<Option<String>, HttpError> {
        let Some(guild) = self.guild else { return Ok(None) };
        let channel = match self.client.cache().find::<Channel>((guild, ChannelId::new(id))).await {
            // Discord leaves the guild out where a channel arrives as a part of it.
            Some(channel) => Some(Channel { guild_id: Some(guild), ..Arc::unwrap_or_clone(channel) }),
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
        let visible = channel.id == self.channel || {
            let (user, member) = (self.author.id, self.member);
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

/// How a mention of this kind starts, and what is wrong with a word that is none.
fn mentionable(kind: CommandOptionType) -> Option<(&'static [&'static str], Problem)> {
    Some(match kind {
        CommandOptionType::User => (USER, Problem::NotAUser),
        CommandOptionType::Role => (&["@&"], Problem::NotARole),
        CommandOptionType::Channel => (&["#"], Problem::NotAChannel),
        CommandOptionType::Mentionable => (&["@&", "@!", "@"], Problem::NotMentionable),
        _ => return None,
    })
}

const USER: &[&str] = &["@!", "@"];

/// Takes `--name value` out of the text, for options by their index. `--` ends this.
fn flags(options: &[CommandOption], text: &str) -> (HashMap<usize, String>, String) {
    let (mut flags, mut kept) = (HashMap::new(), String::with_capacity(text.len()));
    let mut words = Words(text);
    loop {
        let before = words.0;
        let start = before.trim_start();
        // A flag in quotes is text.
        let Some(word) = words.next().filter(|_| !start.is_empty()) else { break };
        let flag = start.strip_prefix("--").and(word.strip_prefix("--"));
        if flag == Some("") {
            kept.push_str(words.0);
            return (flags, kept);
        }
        let found = flag.and_then(|flag| {
            let (name, value) = flag.split_once('=').map_or((flag, None), |(name, value)| (name, Some(value)));
            let name = name.to_lowercase().replace('_', "-");
            let index = options.iter().position(|option| option.name.replace('_', "-") == name)?;
            Some((index, options.get(index)?.kind, value.map(str::to_owned)))
        });
        match found {
            Some((index, kind, value)) => {
                let value = match (value, kind) {
                    (Some(value), _) => Some(value),
                    (None, CommandOptionType::Boolean) => Some("true".to_owned()),
                    (None, _) => words.next(),
                };
                flags.insert(index, value.unwrap_or_default());
            }
            None => kept.push_str(before.strip_suffix(words.0).unwrap_or(before)),
        }
    }
    (flags, kept)
}

/// Reads 403 and 404 as "there is no such thing".
/// Separates the two, as Discord does in slash commands.
fn with_user(mut member: Member) -> Option<(User, Option<Member>)> {
    Some((Arc::unwrap_or_clone(member.user.take()?), Some(member)))
}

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
            .and_then(|choice| crate::model::to_value(&choice.value).ok())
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
#[derive(Clone, Copy)]
pub(super) struct Words<'a>(pub &'a str);

impl Words<'_> {
    fn peek(mut self) -> Option<String> {
        self.next()
    }

    pub fn next(&mut self) -> Option<String> {
        let text = self.0.trim_start();
        if text.is_empty() {
            return None;
        }
        if let Some((quoted, rest)) = text.strip_prefix('"').and_then(|text| text.split_once('"')) {
            self.0 = rest;
            return Some(quoted.to_owned());
        }
        // So do the backticks around code.
        if let Some(end) = text.strip_prefix("```").and_then(|code| code.find("```"))
            && let Some((code, rest)) = text.split_at_checked(end + 6)
        {
            self.0 = rest;
            return Some(code.to_owned());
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
        assert_eq!(Words("```rs\na b\n``` c").next().unwrap(), "```rs\na b\n```");
        assert_eq!(Words(" \"all of it\" ").rest().unwrap(), "all of it");
        assert_eq!(Words("\"a\" and \"b\"").rest().unwrap(), "\"a\" and \"b\"");
    }

    #[test]
    fn flags_are_taken_out_of_the_text() {
        let option = |name: &str, kind| CommandOption { name: name.into(), kind, ..Default::default() };
        let options = [
            option("user", CommandOptionType::User),
            option("delete_days", CommandOptionType::Integer),
            option("silent", CommandOptionType::Boolean),
        ];
        let read = |text: &str| {
            let (flags, kept) = flags(&options, text);
            (flags.get(&1).cloned(), flags.get(&2).cloned(), kept.trim_end().to_owned())
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(read("@mia --delete-days 7 too  loud --silent"), (some("7"), some("true"), "@mia too  loud".into()));
        assert_eq!(read("--silent=no --Delete_Days=\"1\" x").1, some("no"));
        assert_eq!(read("a --other 5 \"--silent\""), (None, None, "a --other 5 \"--silent\"".into()));
        assert_eq!(read("a -- --silent b"), (None, None, "a --silent b".into()));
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

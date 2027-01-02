//! Keeping a server clean: words, links, invites, spam and raids.
//!
//! Discord has AutoMod itself, which stops a message before anybody sees it. This plugin is for what that cannot do,
//! such as spam over several messages, and for answers of your own.
//!
//! ```
//! use std::sync::Arc;
//! use std::time::Duration;
//!
//! use kido_core::Result;
//! use kido_core::automod::{AutoMod, Filter, Raid, Violation};
//! use kido_core::client::Client;
//!
//! async fn warn(client: Client, violation: Arc<Violation>) -> Result {
//!     let message = &violation.message;
//!     println!("{} broke the rule about {:?}", message.author.username, violation.kind);
//!     client.http().delete_message(message.channel_id, message.id).await?;
//!     Ok(())
//! }
//!
//! async fn close(_: Client, raid: Arc<Raid>) -> Result {
//!     println!("{} people joined at once", raid.members.len());
//!     Ok(())
//! }
//!
//! let rules = AutoMod::new()
//!     .filter(Filter::words(["badword", "worse*"]))
//!     .filter(Filter::invites())
//!     .filter(Filter::links().allow(["wikipedia.org"]))
//!     .filter(Filter::mentions(6))
//!     .filter(Filter::spam(5, Duration::from_secs(5)))
//!     .filter(Filter::repeats(3, Duration::from_secs(60)))
//!     .raid(20, Duration::from_secs(10));
//! let bot = Client::builder("token").plugin(rules).app_event(warn).app_event(close);
//! ```
//!
//! It only looks, and your handler decides what to do. Bots, webhooks and everyone who may manage messages can write
//! what they want. The bot needs [`Intents::MESSAGE_CONTENT`], and for raids [`Intents::GUILD_MEMBERS`], which both
//! have to be switched on in the Developer Portal.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::Result;
use crate::app_event::AppEvent;
use crate::client::{Client, ClientBuilder};
use crate::handler::State;
use crate::model::event::{GuildMemberAdd, MessageCreate, MessageUpdate};
use crate::model::*;
use crate::plugin::Plugin;
use crate::text::InviteCode;

/// A message broke a rule. Handle it with [`ClientBuilder::app_event`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Violation {
    /// The message. For spam, the last one.
    pub message: Message,
    /// What it did.
    pub kind: Kind,
    /// For spam and repeats, the messages that were counted, with this one. Otherwise only this one.
    pub messages: Vec<(ChannelId, MessageId)>,
}

impl AppEvent for Violation {
    const NAME: &'static str = "automod_violation";
}

/// What a message did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// It has this word.
    Word(String),
    /// It links to this host.
    Link(String),
    /// It has this invite.
    Invite(String),
    /// It mentions this many users and roles.
    Mentions(usize),
    /// The author wrote too many messages.
    Spam,
    /// The author wrote the same again and again.
    Repeat,
}

/// Many people joined at once. Handle it with [`ClientBuilder::app_event`].
///
/// It comes once, and again after nobody has joined for the time of the rule.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Raid {
    /// The guild.
    pub guild: GuildId,
    /// Who joined so far.
    pub members: Vec<UserId>,
}

impl AppEvent for Raid {
    const NAME: &'static str = "automod_raid";
}

/// What to look for in messages.
#[derive(Clone, Debug)]
pub struct Filter(Look);

#[derive(Clone, Debug)]
enum Look {
    Words(Vec<Word>),
    Links { allowed: Vec<String> },
    Invites { allowed: Vec<String> },
    Mentions(usize),
    Spam(usize, Duration),
    Repeats(usize, Duration),
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    /// Whether something may come before or after it.
    before: bool,
    after: bool,
}

impl Filter {
    /// Messages with one of these words, in large or small letters. Only whole words count, unless there is a `*`:
    /// `bad*` also finds `badly`, and `*bad*` finds it anywhere.
    pub fn words(words: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let word = |word: String| {
            let text = simplify(word.trim_matches('*'));
            Word { text, before: word.starts_with('*'), after: word.ends_with('*') }
        };
        let words = words.into_iter().map(|text| word(text.into())).filter(|word| !word.text.is_empty());
        Self(Look::Words(words.collect()))
    }

    /// Messages with links.
    pub fn links() -> Self {
        Self(Look::Links { allowed: Vec::new() })
    }

    /// Messages with invites to servers.
    pub fn invites() -> Self {
        Self(Look::Invites { allowed: Vec::new() })
    }

    /// Lets some through. For [`links`](Self::links) these are hosts, such as `example.com`, which includes
    /// `www.example.com`. For [`invites`](Self::invites) these are codes.
    #[must_use]
    pub fn allow(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Look::Links { allowed } | Look::Invites { allowed } = &mut self.0 {
            allowed.extend(names.into_iter().map(Into::into));
        }
        self
    }

    /// Messages that mention at least this many users and roles.
    pub fn mentions(least: usize) -> Self {
        Self(Look::Mentions(least.max(1)))
    }

    /// This many messages of one person within some time.
    pub fn spam(messages: usize, within: Duration) -> Self {
        Self(Look::Spam(messages.max(2), within))
    }

    /// This many messages with the same text from one person within some time, in any channel.
    pub fn repeats(messages: usize, within: Duration) -> Self {
        Self(Look::Repeats(messages.max(2), within))
    }

    /// Looks at the text of one message. Spam and repeats need more than one, so they find nothing here.
    pub fn check(&self, message: &Message) -> Option<Kind> {
        let content = &*message.content;
        match &self.0 {
            Look::Words(words) => find_word(words, &simplify(content)).map(|word| Kind::Word(word.to_owned())),
            Look::Links { allowed } => {
                let fits = |host: &str| {
                    allowed.iter().any(|name| {
                        host.strip_suffix(name.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
                    })
                };
                hosts(content).find(|host| !fits(host)).map(Kind::Link)
            }
            Look::Invites { allowed } => {
                let mut codes = InviteCode::find_all(content).map(|code| code.as_str().to_owned());
                codes.find(|code| !allowed.contains(code)).map(Kind::Invite)
            }
            Look::Mentions(least) => {
                let count = message.mentions.len() + message.mention_roles.len();
                (count >= *least).then_some(Kind::Mentions(count))
            }
            Look::Spam(..) | Look::Repeats(..) => None,
        }
    }
}

/// Small letters, without characters that cannot be seen and would break up a word.
fn simplify(text: &str) -> String {
    let hidden = |char: char| matches!(char, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}');
    text.chars().filter(|&char| !hidden(char)).flat_map(char::to_lowercase).collect()
}

fn find_word<'a>(words: &'a [Word], text: &str) -> Option<&'a str> {
    let inside = |char: Option<char>| char.is_some_and(char::is_alphanumeric);
    let fits = |word: &&Word| {
        text.match_indices(&word.text).any(|(start, found)| {
            let (before, rest) = text.split_at(start);
            let after = rest.get(found.len()..).unwrap_or_default();
            (word.before || !inside(before.chars().next_back())) && (word.after || !inside(after.chars().next()))
        })
    };
    words.iter().find(fits).map(|word| &*word.text)
}

/// The hosts of all links in small letters, without a user name or port.
fn hosts(text: &str) -> impl Iterator<Item = String> + '_ {
    let links = text.match_indices("://").filter_map(|(at, _)| {
        let (before, after) = text.split_at(at);
        let before = before.to_ascii_lowercase();
        (before.ends_with("http") || before.ends_with("https")).then(|| after.trim_start_matches("://"))
    });
    links.filter_map(|rest| {
        let end = rest.find(|char: char| char.is_whitespace() || "/?#<>\"'()|\\".contains(char)).unwrap_or(rest.len());
        let host = rest.get(..end)?.rsplit('@').next()?.split(':').next()?;
        (!host.is_empty()).then(|| host.trim_end_matches('.').to_lowercase())
    })
}

/// Rules for messages and for people who join. See [`automod`](self).
#[derive(Clone, Debug, Default)]
#[must_use = "add it with `ClientBuilder::plugin`"]
pub struct AutoMod {
    filters: Vec<Filter>,
    raid: Option<(usize, Duration)>,
}

impl AutoMod {
    /// Has no rules yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a rule. The first one that a message breaks counts.
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Tells when this many people join within some time.
    pub fn raid(mut self, members: usize, within: Duration) -> Self {
        self.raid = Some((members.max(2), within));
        self
    }
}

/// What one person wrote lately.
struct Written {
    at: Instant,
    text: u64,
    place: (ChannelId, MessageId),
}

/// Who joined a guild lately.
#[derive(Default)]
struct Joined {
    who: VecDeque<(Instant, UserId)>,
    /// Whether the handlers know of the raid.
    told: bool,
}

/// The rules and what is remembered for them.
struct Watch {
    rules: AutoMod,
    /// The longest time of a rule.
    memory: Duration,
    written: Mutex<HashMap<(GuildId, UserId), VecDeque<Written>>>,
    joined: Mutex<HashMap<GuildId, Joined>>,
}

/// Messages of one person that are remembered at most.
const MOST: usize = 100;

impl Watch {
    /// Remembers a message and looks for too many.
    fn count(&self, guild: GuildId, message: &Message) -> Option<(Kind, Vec<(ChannelId, MessageId)>)> {
        if self.memory.is_zero() {
            return None;
        }
        let now = Instant::now();
        let mut all = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() == all.capacity() {
            all.retain(|_, written| written.back().is_some_and(|last| now.duration_since(last.at) < self.memory));
        }
        let written = all.entry((guild, message.author.id)).or_default();
        while written.len() >= MOST || written.front().is_some_and(|old| now.duration_since(old.at) >= self.memory) {
            written.pop_front();
        }
        let text = hash(&simplify(&message.content));
        written.push_back(Written { at: now, text, place: (message.channel_id, message.id) });
        for filter in &self.rules.filters {
            let (kind, most, within) = match &filter.0 {
                Look::Spam(most, within) => (Kind::Spam, *most, *within),
                Look::Repeats(most, within) if !message.content.is_empty() => (Kind::Repeat, *most, *within),
                _ => continue,
            };
            let counts =
                |one: &&Written| now.duration_since(one.at) < within && (kind == Kind::Spam || one.text == text);
            let places: Vec<_> = written.iter().filter(counts).map(|one| one.place).collect();
            if places.len() >= most {
                // The next one begins at zero, so that a flood does not cause an event for each message.
                all.remove(&(guild, message.author.id));
                return Some((kind, places));
            }
        }
        None
    }

    fn join(&self, guild: GuildId, user: UserId) -> Option<Vec<UserId>> {
        let (most, within) = self.rules.raid?;
        let now = Instant::now();
        let mut all = self.joined.lock().unwrap_or_else(PoisonError::into_inner);
        let Joined { who: joined, told } = all.entry(guild).or_default();
        while joined.front().is_some_and(|(at, _)| now.duration_since(*at) >= within) {
            joined.pop_front();
        }
        *told &= !joined.is_empty();
        joined.push_back((now, user));
        if *told || joined.len() < most {
            return None;
        }
        *told = true;
        Some(joined.iter().map(|(_, user)| *user).collect())
    }
}

fn hash(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl fmt::Debug for Watch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watch").field("rules", &self.rules).finish_non_exhaustive()
    }
}

impl<S: State> Plugin<S> for AutoMod {
    fn install(self, client: ClientBuilder<S>) -> ClientBuilder<S> {
        let memory = self.filters.iter().filter_map(|filter| match filter.0 {
            Look::Spam(_, within) | Look::Repeats(_, within) => Some(within),
            _ => None,
        });
        let memory = memory.max().unwrap_or_default();
        let (messages, raid) = (!self.filters.is_empty(), self.raid.is_some());
        let watch = Watch { rules: self, memory, written: Mutex::default(), joined: Mutex::default() };
        let mut client = client.extension(watch);
        if messages {
            client = client.intents(Intents::MESSAGE_CONTENT).event(written::<S>).event(edited::<S>);
        }
        if raid {
            client = client.event(joined::<S>);
        }
        client
    }
}

async fn written<S: State>(client: Client<S>, message: Arc<MessageCreate>) -> Result {
    look(client, &message.0, true).await
}

async fn edited<S: State>(client: Client<S>, message: Arc<MessageUpdate>) -> Result {
    look(client, &message.0, false).await
}

async fn look<S: State>(client: Client<S>, message: &Message, new: bool) -> Result {
    let (Some(watch), Some(guild)) = (client.extension::<Watch>(), message.guild_id) else { return Ok(()) };
    if message.author.bot || message.webhook_id.is_some() {
        return Ok(());
    }
    let alone = |kind| (kind, vec![(message.channel_id, message.id)]);
    let found = watch.rules.filters.iter().find_map(|filter| filter.check(message)).map(alone);
    let counted = if new { watch.count(guild, message) } else { None };
    let Some((kind, messages)) = found.or(counted) else { return Ok(()) };
    // Only now, because it may take a request.
    let may = client.permissions(guild, message.channel_id, message.author.id).await?;
    if !may.contains(Permissions::MANAGE_MESSAGES) {
        client.emit(Violation { message: message.clone(), kind, messages });
    }
    Ok(())
}

async fn joined<S: State>(client: Client<S>, member: Arc<GuildMemberAdd>) -> Result {
    if let (Some(watch), Some(guild), Some(user)) = (client.extension::<Watch>(), member.guild_id, &member.user)
        && let Some(members) = watch.join(guild, user.id)
    {
        client.emit(Raid { guild, members });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(filter: &Filter, content: &str) -> Option<Kind> {
        filter.check(&Message { content: content.to_owned(), ..Message::default() })
    }

    #[test]
    fn finds_words() {
        let filter = Filter::words(["Bad", "worse*", "*awful*", "two words", ""]);
        for (text, found) in [
            ("so BAD!", Some("bad")),
            ("ba\u{200b}d", Some("bad")),
            ("badly", None),
            ("notbad", None),
            ("worsening", Some("worse")),
            ("unawfully", Some("awful")),
            ("ÄBad", None),
            ("these two words", Some("two words")),
            ("", None),
        ] {
            assert_eq!(check(&filter, text), found.map(|word| Kind::Word(word.into())), "{text}");
        }
    }

    #[test]
    fn finds_links_and_invites() {
        let links = Filter::links().allow(["example.com"]);
        for (text, found) in [
            ("https://example.com/a https://www.example.com", None),
            ("see HTTPS://Evil.com:80/x", Some("evil.com")),
            ("https://notexample.com", Some("notexample.com")),
            ("https://example.com@evil.com/", Some("evil.com")),
            ("[x](http://evil.com)", Some("evil.com")),
            ("example.com ://", None),
        ] {
            assert_eq!(check(&links, text), found.map(|host| Kind::Link(host.into())), "{text}");
        }
        let invites = Filter::invites().allow(["ours"]);
        assert_eq!(check(&invites, "discord.gg/ours"), None);
        assert_eq!(check(&invites, "discord.gg/ours discord.gg/theirs"), Some(Kind::Invite("theirs".into())));
    }

    #[tokio::test(start_paused = true)]
    async fn counts_messages_and_people() {
        let rules = AutoMod::new()
            .filter(Filter::repeats(2, Duration::from_secs(60)))
            .filter(Filter::spam(3, Duration::from_secs(5)))
            .raid(3, Duration::from_secs(10));
        let watch =
            Watch { rules, memory: Duration::from_secs(60), written: Mutex::default(), joined: Mutex::default() };
        let guild = GuildId::new(1);
        let write = |content: &str, id: u64| {
            let message = Message { content: content.to_owned(), id: MessageId::new(id), ..Message::default() };
            watch.count(guild, &message).map(|(kind, places)| (kind, places.len()))
        };
        assert_eq!((write("a", 1), write("b", 2), write("c", 3)), (None, None, Some((Kind::Spam, 3))));
        assert_eq!(write("a", 4), None, "it begins again");
        tokio::time::advance(Duration::from_secs(30)).await;
        assert_eq!(write("A", 5), Some((Kind::Repeat, 2)));
        write("x", 6);
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(write("x", 7), None);

        let join = |user: u64| watch.join(guild, UserId::new(user)).map(|users| users.len());
        assert_eq!([1, 2, 3, 4].map(join), [None, None, Some(3), None]);
        tokio::time::advance(Duration::from_secs(11)).await;
        assert_eq!([5, 6, 7].map(join), [None, None, Some(3)]);
    }
}

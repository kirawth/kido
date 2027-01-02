//! What a message has to start with to run a command.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::OnceCell;
use tokio::time::Instant;

use super::Client;
use super::answers::Habits;
use crate::model::event::MessageCreate;
use crate::model::{GuildId, UserId};
use crate::{BoxFuture, Result};

/// How long the prefixes of a guild are remembered. Other processes do not hear of a change, so it is short.
const LIFETIME: Duration = Duration::from_secs(60);

type Ask<S> = Box<dyn Fn(Client<S>, Option<GuildId>) -> BoxFuture<'static, Result<Prefixes>> + Send + Sync>;
type Optional<S> = Box<dyn Fn(Client<S>, Arc<MessageCreate>) -> BoxFuture<'static, bool> + Send + Sync>;
pub(super) type UnknownHook<S> = Box<dyn Fn(Client<S>, UnknownCommand) -> BoxFuture<'static, Result> + Send + Sync>;

/// Prefixes of one guild, for [`ClientBuilder::prefixes`](super::ClientBuilder::prefixes).
///
/// Made from a text, an `Option` of one, or a list. Without any, those from
/// [`ClientBuilder::prefix`](super::ClientBuilder::prefix) count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefixes(Arc<[String]>);

impl From<Vec<String>> for Prefixes {
    fn from(prefixes: Vec<String>) -> Self {
        // An empty one would turn every message into a command.
        Self(prefixes.into_iter().filter(|prefix| !prefix.trim().is_empty()).collect())
    }
}

impl From<Option<String>> for Prefixes {
    fn from(prefix: Option<String>) -> Self {
        Vec::from_iter(prefix).into()
    }
}

impl From<String> for Prefixes {
    fn from(prefix: String) -> Self {
        vec![prefix].into()
    }
}

impl From<&str> for Prefixes {
    fn from(prefix: &str) -> Self {
        prefix.to_owned().into()
    }
}

/// A message with a prefix, but without a command of that name.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct UnknownCommand {
    /// The message.
    pub message: Arc<MessageCreate>,
    /// What it started with.
    pub prefix: String,
    /// What followed instead of a command.
    pub word: String,
    /// Up to three commands with a similar name, the closest first.
    pub suggestions: Vec<&'static str>,
}

/// The settings for prefixes.
pub(super) struct PrefixRules<S> {
    pub fixed: Vec<String>,
    /// Asks for the prefixes of a guild.
    pub ask: Option<Ask<S>>,
    /// Whether a message needs no prefix.
    pub optional: Option<Optional<S>>,
    pub mention: bool,
    pub ignore_case: bool,
    /// Whether to ask for options that were left out.
    pub ask_missing: bool,
    /// Bots and webhooks that may use commands.
    pub bots: Vec<UserId>,
    pub habits: Habits,
    remembered: Mutex<Remembered>,
}

#[derive(Default)]
struct Remembered {
    guilds: HashMap<Option<GuildId>, (Instant, Arc<OnceCell<Prefixes>>)>,
    sweep_at: usize,
}

impl<S> PrefixRules<S> {
    /// The same rules for a bot with other data, without the hooks that use it.
    pub fn for_state<T>(self) -> PrefixRules<T> {
        let Self { fixed, ask: _, optional: _, mention, ignore_case, ask_missing, bots, habits, remembered: _ } = self;
        PrefixRules { fixed, mention, ignore_case, ask_missing, bots, habits, ..PrefixRules::default() }
    }
}

impl<S> Default for PrefixRules<S> {
    fn default() -> Self {
        Self {
            fixed: Vec::new(),
            ask: None,
            optional: None,
            mention: false,
            ignore_case: false,
            ask_missing: false,
            bots: Vec::new(),
            habits: Habits::default(),
            remembered: Mutex::default(),
        }
    }
}

impl<S> PrefixRules<S> {
    /// Whether any message can run a command.
    pub fn any(&self) -> bool {
        self.mention || self.needs_content()
    }

    /// Whether the bot has to read messages that do not mention it.
    pub fn needs_content(&self) -> bool {
        !self.fixed.is_empty() || self.ask.is_some() || self.optional.is_some()
    }

    /// The prefixes of a guild if nobody has to be asked.
    pub fn known(&self, guild: Option<GuildId>) -> Option<Prefixes> {
        match self.ask {
            None => Some(Prefixes::default()),
            Some(_) => self.remembered(guild).get().cloned(),
        }
    }

    /// The prefixes of a guild. Messages that come at the same time wait for one answer.
    pub async fn of(&self, client: &Client<S>, guild: Option<GuildId>) -> Prefixes {
        let Some(ask) = &self.ask else { return Prefixes::default() };
        match self.remembered(guild).get_or_try_init(|| ask(client.clone(), guild)).await {
            Ok(prefixes) => prefixes.clone(),
            Err(error) => {
                tracing::warn!(?guild, %error, "could not get the prefixes of a guild, so the usual ones count");
                Prefixes::default()
            }
        }
    }

    pub fn forget(&self, guild: Option<GuildId>) {
        self.remembered.lock().unwrap_or_else(PoisonError::into_inner).guilds.remove(&guild);
    }

    fn remembered(&self, guild: Option<GuildId>) -> Arc<OnceCell<Prefixes>> {
        let now = Instant::now();
        let mut remembered = self.remembered.lock().unwrap_or_else(PoisonError::into_inner);
        if remembered.guilds.len() >= remembered.sweep_at {
            remembered.guilds.retain(|_, (until, _)| *until > now);
            remembered.sweep_at = (remembered.guilds.len() * 2).max(1024);
        }
        let fresh = || (now + LIFETIME, Arc::default());
        let entry = remembered.guilds.entry(guild).or_insert_with(fresh);
        if entry.0 <= now {
            *entry = fresh();
        }
        entry.1.clone()
    }

    /// The prefixes that count, given those of the guild.
    pub fn or_fixed<'a>(&'a self, own: &'a Prefixes) -> &'a [String] {
        if own.0.is_empty() { &self.fixed } else { &own.0 }
    }

    /// Splits a message into its prefix and the rest. The longest prefix wins.
    pub fn split<'a>(&self, text: &'a str, own: &Prefixes, bot: UserId) -> Option<(&'a str, &'a str)> {
        let after = |prefix: &String| self.strip(text, prefix);
        let prefixed = self.or_fixed(own).iter().filter_map(after).min_by_key(|rest| rest.len());
        let rest = prefixed.or_else(|| after_mention(text, bot).filter(|_| self.mention))?;
        text.split_at_checked(text.len() - rest.len())
    }

    fn strip<'a>(&self, text: &'a str, prefix: &str) -> Option<&'a str> {
        if !self.ignore_case {
            return text.strip_prefix(prefix);
        }
        let mut rest = text.chars();
        let same = |wanted: char| {
            rest.next().is_some_and(|found| found == wanted || found.to_lowercase().eq(wanted.to_lowercase()))
        };
        prefix.chars().all(same).then_some(rest.as_str())
    }
}

/// The text after `<@123>` or `<@!123>`.
fn after_mention(text: &str, bot: UserId) -> Option<&str> {
    let (id, rest) = text.strip_prefix("<@")?.split_once('>')?;
    (id.strip_prefix('!').unwrap_or(id).parse() == Ok(bot.get())).then_some(rest)
}

/// The names that are closest to a word, if any is close.
pub(super) fn similar(word: &str, names: impl Iterator<Item = (impl AsRef<str>, &'static str)>) -> Vec<&'static str> {
    let word: Vec<char> = word.to_lowercase().chars().take(33).collect();
    // One mistake in short words, and up to one in three letters.
    let most = (word.len() / 3).max(1);
    let mut close: Vec<_> = names
        .map(|(name, command)| (distance(&word, &name.as_ref().to_lowercase().chars().collect::<Vec<_>>()), command))
        .filter(|(distance, _)| *distance <= most)
        .collect();
    close.sort();
    let mut commands = Vec::new();
    for (_, command) in close {
        if !commands.contains(&command) {
            commands.push(command);
        }
    }
    commands.truncate(3);
    commands
}

/// How many letters have to be added, left out, replaced or swapped with the next one.
fn distance(a: &[char], b: &[char]) -> usize {
    let (mut before, mut last): (Vec<usize>, Vec<usize>) = (Vec::new(), (0..=b.len()).collect());
    let at = |row: &[usize], index: usize| row.get(index).copied().unwrap_or(usize::MAX / 2);
    for (i, letter) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in b.iter().enumerate() {
            let mut cost = (at(&last, j) + usize::from(letter != other)).min(at(&last, j + 1) + 1).min(at(&row, j) + 1);
            let swapped = i > 0 && j > 0 && a.get(i - 1) == Some(other) && b.get(j - 1) == Some(letter);
            if swapped {
                cost = cost.min(at(&before, j - 1) + 1);
            }
            row.push(cost);
        }
        before = std::mem::replace(&mut last, row);
    }
    at(&last, b.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_off_the_longest_prefix() {
        let bot = UserId::new(5);
        let mut rules =
            PrefixRules::<()> { fixed: vec!["m!".into(), "m!!".into(), "É ".into()], ..Default::default() };
        let split = |rules: &PrefixRules<()>, text: &'static str| rules.split(text, &Prefixes::default(), bot);
        assert_eq!(split(&rules, "m!!ban"), Some(("m!!", "ban")));
        assert_eq!(split(&rules, "M!ban"), None);
        assert_eq!(split(&rules, "<@5> ban"), None);
        (rules.ignore_case, rules.mention) = (true, true);
        assert_eq!(split(&rules, "M!ban"), Some(("M!", "ban")));
        assert_eq!(split(&rules, "é ban"), Some(("é ", "ban")));
        assert_eq!(split(&rules, "<@!5> ban"), Some(("<@!5>", " ban")));
        for text in ["", "m", "ban", "<@6> ban", "<@5", "<@&5> ban"] {
            assert_eq!(split(&rules, text), None, "{text}");
        }
        let own = Prefixes::from("?");
        assert_eq!(rules.split("?ban", &own, bot), Some(("?", "ban")));
        assert_eq!(rules.split("m!ban", &own, bot), None, "a guild with its own prefix does not have the others");
        assert_eq!(Prefixes::from(" "), Prefixes::default());
    }

    #[test]
    fn finds_similar_names() {
        let names = ["ban", "unban", "kick", "help", "leaderboard", "k"];
        let similar = |word| similar(word, names.iter().map(|&name| (name, name)));
        assert_eq!(similar("bna"), ["ban"]);
        assert_eq!(similar("bann"), ["ban"]);
        assert_eq!(similar("HLEP"), ["help"]);
        assert_eq!(similar("leadrebord"), ["leaderboard"]);
        assert_eq!(similar("play"), [""; 0]);
        assert_eq!(distance(&[], &['a', 'b']), 2);
    }
}

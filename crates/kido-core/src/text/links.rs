//! Links and markup that point to something, read from text.

use std::fmt;
use std::str::FromStr;

use super::message_link;
use crate::http::{Http, HttpError};
use crate::model::{ChannelId, EmojiId, GuildId, Message, MessageId, PartialEmoji, WebhookId};

/// The text is not a link or piece of markup of this type. As text, it says what was expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("has to be {0}")]
pub struct NotALink(&'static str);

/// What follows the address of Discord.
fn on_discord(link: &str) -> Option<&str> {
    let link = link.trim().trim_start_matches('<').trim_end_matches('>');
    let rest = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://")).unwrap_or(link);
    let (host, path) = rest.split_once('/')?;
    let host = ["www.", "ptb.", "canary."].iter().find_map(|start| host.strip_prefix(start)).unwrap_or(host);
    let path = path.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    matches!(host, "discord.com" | "discordapp.com").then_some(path)
}

/// Every word of a text that can be read as `T`.
fn all<'t, T: FromStr + 't>(text: &'t str) -> impl Iterator<Item = T> + 't {
    let words = text.split(|letter: char| letter.is_whitespace() || "()[]\"'`|*".contains(letter));
    words.filter_map(|word| word.trim_end_matches(['.', ',', '!', '?', ':', ';']).parse().ok())
}

/// A link to a message. Also a command option, for users who paste one.
///
/// ```
/// use kido_core::text::MessageLink;
///
/// let link: MessageLink = "https://discord.com/channels/1/2/3".parse()?;
/// assert_eq!(link.message.get(), 3);
/// assert_eq!(MessageLink::find_all("See https://discord.com/channels/@me/2/3!").count(), 1);
/// # Ok::<(), kido_core::text::NotALink>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MessageLink {
    /// The guild. `None` for direct messages.
    pub guild: Option<GuildId>,
    /// The channel or thread.
    pub channel: ChannelId,
    /// The message.
    pub message: MessageId,
}

impl MessageLink {
    /// Every link to a message in a text.
    pub fn find_all(text: &str) -> impl Iterator<Item = Self> + '_ {
        all(text)
    }

    /// Gets the message. The bot may be able to read channels that the user who sent the link cannot, so check
    /// their permissions before you show it.
    pub async fn fetch(&self, http: impl AsRef<Http>) -> Result<Message, HttpError> {
        http.as_ref().get_message(self.channel, self.message).await
    }
}

impl fmt::Display for MessageLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&message_link(self.guild, self.channel, self.message))
    }
}

impl FromStr for MessageLink {
    type Err = NotALink;

    fn from_str(text: &str) -> Result<Self, NotALink> {
        let read = || {
            let mut ids = on_discord(text)?.strip_prefix("channels/")?.split('/');
            let guild = match ids.next()? {
                "@me" => None,
                guild => Some(guild.parse().ok()?),
            };
            let (channel, message) = (ids.next()?.parse().ok()?, ids.next()?.parse().ok()?);
            ids.next().is_none().then_some(Self { guild, channel, message })
        };
        read().ok_or(NotALink("a link to a message"))
    }
}

/// The code of an invite to a server, from a link or alone. Also a command option.
///
/// ```
/// use kido_core::text::InviteCode;
///
/// assert_eq!("discord.gg/rust".parse::<InviteCode>()?.as_str(), "rust");
/// assert_eq!(InviteCode::find_all("join https://discord.com/invite/rust now").count(), 1);
/// # Ok::<(), kido_core::text::NotALink>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InviteCode(String);

impl InviteCode {
    /// The code, as [`Http::get_invite`] wants it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Every invite link in a text. Codes alone are not found.
    pub fn find_all(text: &str) -> impl Iterator<Item = Self> + '_ {
        all::<Linked>(text).map(|linked| linked.0)
    }

    fn new(code: &str) -> Option<Self> {
        let fits = (2..=100).contains(&code.len())
            && code.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_');
        fits.then(|| Self(code.to_owned()))
    }

    fn from_link(text: &str) -> Option<Self> {
        let link = text.trim().trim_start_matches('<').trim_end_matches('>');
        let link = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://")).unwrap_or(link);
        let short = link.strip_prefix("www.").unwrap_or(link).strip_prefix("discord.gg/");
        let short = short.map(|code| code.split(['?', '#', '/']).next().unwrap_or_default());
        Self::new(short.or_else(|| on_discord(text)?.strip_prefix("invite/"))?)
    }
}

/// An invite that has to be a link.
struct Linked(InviteCode);

impl FromStr for Linked {
    type Err = NotALink;

    fn from_str(text: &str) -> Result<Self, NotALink> {
        InviteCode::from_link(text).map(Self).ok_or(NotALink("an invite"))
    }
}

impl fmt::Display for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for InviteCode {
    type Err = NotALink;

    fn from_str(text: &str) -> Result<Self, NotALink> {
        Self::from_link(text).or_else(|| Self::new(text.trim())).ok_or(NotALink("an invite"))
    }
}

/// The address of a webhook, which holds its token. Whoever has it can write messages with it, so it is hidden in
/// the log.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WebhookUrl {
    /// The webhook.
    pub id: WebhookId,
    token: String,
}

impl WebhookUrl {
    /// The token, as the methods of [`Http`] for webhooks want it.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Every address of a webhook in a text, such as to delete a message that gives one away.
    pub fn find_all(text: &str) -> impl Iterator<Item = Self> + '_ {
        all(text)
    }
}

impl fmt::Debug for WebhookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookUrl").field("id", &self.id).finish_non_exhaustive()
    }
}

impl FromStr for WebhookUrl {
    type Err = NotALink;

    fn from_str(text: &str) -> Result<Self, NotALink> {
        let read = || {
            let path = on_discord(text)?.strip_prefix("api/")?;
            // With or without a version of the API.
            let path = path.strip_prefix('v').and_then(|path| path.split_once('/')).map_or(path, |(_, path)| path);
            let (id, token) = path.strip_prefix("webhooks/")?.split_once('/')?;
            let fits = token.len() > 20
                && token.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter));
            fits.then(|| Some(Self { id: id.parse().ok()?, token: token.to_owned() }))?
        };
        read().ok_or(NotALink("the address of a webhook"))
    }
}

/// Reads `<:name:id>`, `<a:name:id>` and Unicode emoji, as users type them.
impl FromStr for PartialEmoji {
    type Err = NotALink;

    fn from_str(text: &str) -> Result<Self, NotALink> {
        let text = text.trim();
        let custom = || {
            let inner = text.strip_prefix('<')?.strip_suffix('>')?;
            let (animated, rest) = inner.split_once(':')?;
            let (name, id) = rest.split_once(':')?;
            let known = (animated.is_empty() || animated == "a") && !name.is_empty();
            let id: EmojiId = id.parse().ok()?;
            known.then(|| Self { animated: animated == "a", ..Self::custom(id, name) })
        };
        custom().or_else(|| is_emoji(text).then(|| Self::unicode(text))).ok_or(NotALink("an emoji"))
    }
}

/// Every custom emoji in a text.
pub fn custom_emojis(text: &str) -> impl Iterator<Item = PartialEmoji> + '_ {
    let tags = text.split('<').skip(1).filter_map(|rest| rest.split_once('>'));
    tags.filter_map(|(tag, _)| format!("<{tag}>").parse().ok())
}

/// Whether a text looks like one emoji. New emoji come every year, so this knows their places, not a list.
fn is_emoji(text: &str) -> bool {
    let joins = |letter: char| matches!(letter, '\u{200d}' | '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}');
    let pictures = |letter: char| {
        matches!(letter,
            '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21aa}'
            | '\u{231a}'..='\u{23ff}' | '\u{24c2}' | '\u{25aa}'..='\u{27bf}' | '\u{2934}'..='\u{2b55}' | '\u{3030}'
            | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1faff}')
    };
    let is_key =
        text.ends_with('\u{20e3}') && text.starts_with(|first: char| first.is_ascii_digit() || "#*".contains(first));
    let bases = text.chars().filter(|&letter| !joins(letter)).count();
    let parts = text.matches('\u{200d}').count() + 1;
    let flag = text.chars().filter(|letter| ('\u{1f1e6}'..='\u{1f1ff}').contains(letter)).count() == 2;
    is_key && text.chars().count() <= 3
        || !text.is_empty()
            && text.chars().all(|letter| joins(letter) || pictures(letter))
            && (bases == parts || flag && bases == 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_invites_are_found() {
        for link in [
            "https://discord.com/channels/1/2/3",
            "<https://ptb.discord.com/channels/1/2/3>",
            "discordapp.com/channels/1/2/3/",
        ] {
            assert_eq!(link.parse::<MessageLink>().unwrap().to_string(), "https://discord.com/channels/1/2/3");
        }
        for wrong in [
            "https://discord.com/channels/1/2",
            "https://evil.com/channels/1/2/3",
            "https://discord.com.evil.com/channels/1/2/3",
            "3",
        ] {
            assert!(wrong.parse::<MessageLink>().is_err(), "{wrong}");
        }
        let found: Vec<_> = InviteCode::find_all("(https://discord.gg/abc), discord.com/invite/x-y. hello").collect();
        assert_eq!(found, ["abc".parse().unwrap(), "x-y".parse().unwrap()]);
        assert!("not an invite".parse::<InviteCode>().is_err());
    }

    #[test]
    fn webhooks_keep_their_secret() {
        let url = format!("https://discord.com/api/v10/webhooks/5/{}", "t".repeat(30));
        let webhook: WebhookUrl = url.parse().unwrap();
        assert_eq!((webhook.id.get(), webhook.token().len()), (5, 30));
        assert!(!format!("{webhook:?}").contains("ttt"));
        assert!("https://discord.com/api/webhooks/5/short".parse::<WebhookUrl>().is_err());
    }

    #[test]
    fn emoji_are_one_picture() {
        for emoji in ["👍", "👍🏽", "👩‍👩‍👧", "🇩🇪", "❤️", "1️⃣", "⭐", "🏴‍☠️"]
        {
            assert_eq!(emoji.parse::<PartialEmoji>().unwrap(), PartialEmoji::unicode(emoji));
        }
        for wrong in ["a", "", "1", "👍👍", "👍 ok", "<:x:>", "<@5>"] {
            assert!(wrong.parse::<PartialEmoji>().is_err(), "{wrong}");
        }
        let found: Vec<_> = custom_emojis("hi <a:wave:5><:ok:6> <@7>").collect();
        assert_eq!((found[0].animated, found[1].id), (true, Some(EmojiId::new(6))));
        assert_eq!(found.len(), 2);
    }
}

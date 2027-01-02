//! Discord's message markup.
//!
//! What users typed can contain markup too. [`escape`] shows it as it was typed:
//!
//! ```
//! use kido_core::text::{bold, escape};
//!
//! assert_eq!(bold(escape("under_score")), r"**under\_score**");
//! ```
//!
//! IDs have a method `mention`, and [`Timestamp::format`](crate::model::Timestamp::format) writes times.

mod links;

use std::fmt::Display;

use crate::model::{ChannelId, GuildId, MessageId};

pub use links::{InviteCode, MessageLink, NotALink, WebhookUrl, custom_emojis};

/// Put into text to break up markup. It is not visible.
const ZERO_WIDTH_SPACE: char = '\u{200b}';

/// **Bold** text.
pub fn bold(text: impl Display) -> String {
    format!("**{text}**")
}

/// *Italic* text.
pub fn italic(text: impl Display) -> String {
    // With `_`, it can stand right next to `bold`.
    format!("_{text}_")
}

/// Underlined text.
pub fn underline(text: impl Display) -> String {
    format!("__{text}__")
}

/// Crossed out text.
pub fn strike(text: impl Display) -> String {
    format!("~~{text}~~")
}

/// Text that is hidden until someone clicks it.
pub fn spoiler(text: impl Display) -> String {
    format!("||{text}||")
}

/// `Code` within a line. The text needs no [`escape`].
pub fn code(text: impl Display) -> String {
    let text = text.to_string();
    if text.contains('`') { format!("`` {} ``", split_backticks(&text)) } else { format!("`{text}`") }
}

/// Lines of code. The language, such as `rust`, decides the colors and may be empty. The text needs no
/// [`escape`].
pub fn code_block(language: &str, text: impl Display) -> String {
    format!("```{language}\n{}\n```", split_backticks(&text.to_string()))
}

/// Backticks next to each other would end the code.
fn split_backticks(text: &str) -> String {
    text.replace("``", &format!("`{ZERO_WIDTH_SPACE}`")).replace("``", &format!("`{ZERO_WIDTH_SPACE}`"))
}

/// A quote, of one or more lines.
pub fn quote(text: impl Display) -> String {
    each_line("> ", &text.to_string())
}

/// Small, gray text.
pub fn small(text: impl Display) -> String {
    each_line("-# ", &text.to_string())
}

fn each_line(start: &str, text: &str) -> String {
    text.split('\n').map(|line| format!("{start}{line}")).collect::<Vec<_>>().join("\n")
}

/// A heading on a line of its own. Level 1 is the largest and 3 the smallest.
pub fn heading(level: u8, text: impl Display) -> String {
    format!("{} {text}", "#".repeat(level.clamp(1, 3).into()))
}

/// A list with a dot before each item.
pub fn list<T: Display>(items: impl IntoIterator<Item = T>) -> String {
    let item = |item: T| format!("- {}", item.to_string().replace('\n', "\n  "));
    items.into_iter().map(item).collect::<Vec<_>>().join("\n")
}

/// Text that opens a web page.
pub fn link(text: impl Display, url: &str) -> String {
    // These would end the link early.
    let url = url.replace(' ', "%20").replace('(', "%28").replace(')', "%29");
    format!("[{text}]({url})")
}

/// The address of a message. The guild is `None` for direct messages.
pub fn message_link(guild: Option<GuildId>, channel: ChannelId, message: MessageId) -> String {
    let guild = guild.map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
    format!("https://discord.com/channels/{guild}/{channel}/{message}")
}

/// Shows text as it was typed, without markup and mentions. Web addresses stay links.
///
/// Whom a message notifies is not decided here, but by its
/// [`AllowedMentions`](crate::model::AllowedMentions).
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + text.len() / 8);
    for line in text.split_inclusive('\n') {
        let words = line.trim_start();
        let (indent, _) = line.split_at(line.len() - words.len());
        escaped.push_str(indent);
        // Headings, quotes and lists only count at the start of a line.
        let digits = words.chars().take_while(char::is_ascii_digit).count();
        let (number, rest) = words.split_at(digits);
        escaped.push_str(number);
        if rest.starts_with(['#', '>', '-', '+']) || (digits > 0 && rest.starts_with('.')) {
            escaped.push('\\');
        }
        for word in rest.split_inclusive(char::is_whitespace) {
            if word.starts_with("https://") || word.starts_with("http://") {
                escaped.push_str(word);
                continue;
            }
            for letter in word.chars() {
                if matches!(letter, '\\' | '*' | '_' | '~' | '`' | '|' | '[' | ']' | '<') {
                    escaped.push('\\');
                }
                escaped.push(letter);
            }
        }
    }
    escaped
}

/// Cuts a text into parts of at most `limit` characters, such as 2000 for the content of a message.
///
/// It cuts between lines if it can, otherwise between words. Emoji and mentions stay whole. A block of code
/// that goes on in the next part is closed and opened again. Parts of less than 100 characters are not possible.
///
/// ```
/// use kido_core::text::split;
///
/// let parts = split(&"Some words. ".repeat(300), 2000);
/// assert_eq!(parts.len(), 2);
/// ```
pub fn split(text: &str, limit: usize) -> Vec<String> {
    const CLOSING: &str = "\n```";
    let limit = limit.max(100);
    let mut parts = Vec::new();
    let mut rest = text;
    // The language of the block of code that the last part was in.
    let mut block: Option<&str> = None;
    loop {
        let start = block.map_or_else(String::new, |language| format!("```{language}\n"));
        let room = limit - start.chars().count();
        if rest.char_indices().nth(room).is_none() {
            if !rest.trim().is_empty() {
                parts.push(start + rest);
            }
            return parts;
        }
        let end = rest.char_indices().nth(room - CLOSING.len()).map_or(rest.len(), |(index, _)| index);
        let (mut piece, mut after) = rest.split_at(cut(rest, end));
        let mut open = block;
        for (fence, _) in piece.match_indices("```") {
            open = if open.is_some() { None } else { Some(language(rest.get(fence + 3..).unwrap_or_default())) };
        }
        if let Some(language) = open
            && let Some(fence) = piece.rfind("```")
            && fence > 0
            && piece.get(fence + 3..).is_some_and(|code| code.trim_end().len() <= language.len())
            && piece.matches("```").count() % 2 == usize::from(block.is_none())
        {
            // Only the start of a block would be left here. It moves to the next part.
            (piece, after) = rest.split_at(fence);
            open = None;
        }
        let empty = piece.trim().is_empty();
        let mut part = start + piece.trim_end();
        rest = if open.is_some() {
            part.push_str(CLOSING);
            after.strip_prefix('\n').unwrap_or(after)
        } else {
            after.trim_start()
        };
        if !empty {
            parts.push(part);
        }
        block = open;
    }
}

/// The language behind the start of a block of code.
fn language(code: &str) -> &str {
    let line = code.split_once('\n').map_or("", |(line, _)| line);
    let fits =
        line.len() <= 20 && line.chars().all(|letter| letter.is_ascii_alphanumeric() || "+-#_.".contains(letter));
    if fits { line } else { "" }
}

/// Where to cut so that at most `end` bytes come before. Never 0.
fn cut(text: &str, end: usize) -> usize {
    let (window, after) = text.split_at(end);
    let line = if after.starts_with('\n') { Some(end) } else { window.rfind('\n').filter(|line| line * 2 >= end) };
    let word = || if after.starts_with(char::is_whitespace) { Some(end) } else { window.rfind(char::is_whitespace) };
    if let Some(space) = line.or_else(word).filter(|space| *space > 0) {
        return space;
    }
    let inner = window.char_indices().rev().map(|(index, _)| index);
    std::iter::once(end).chain(inner).find(|index| *index > 0 && can_cut(text, *index)).unwrap_or(end)
}

/// Whether what users see as one letter stays whole.
fn can_cut(text: &str, index: usize) -> bool {
    let (before, after) = text.split_at(index);
    let (Some(last), Some(next)) = (before.chars().next_back(), after.chars().next()) else { return true };
    let is_flag = |letter: &char| ('\u{1f1e6}'..='\u{1f1ff}').contains(letter);
    if is_flag(&last) && is_flag(&next) {
        return before.chars().rev().take_while(is_flag).count() % 2 == 0;
    }
    let joins = matches!(next,
        '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}' | '\u{300}'..='\u{36f}' | '\u{1f3fb}'..='\u{1f3ff}'
        | '\u{e0020}'..='\u{e007f}');
    // `<:name:id>`, `<@id>` and the like.
    let in_tag = before.rfind('<').is_some_and(|start| {
        let tag = text.get(start..).unwrap_or_default();
        let inside = |end: usize| start + end >= index && end < 70;
        tag.find('>').is_some_and(inside)
            && tag.get(1..).is_some_and(|tag| tag.starts_with([':', 'a', '@', '#', 't', '/']))
    });
    !(joins || in_tag || matches!(last, '\u{200d}' | '\\') || last == '`' && next == '`')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_written_around_text() {
        assert_eq!(bold(italic("hi")), "**_hi_**");
        assert_eq!(underline(strike(1)), "__~~1~~__");
        assert_eq!(spoiler("x"), "||x||");
        assert_eq!(quote("a\nb"), "> a\n> b");
        assert_eq!(small("a\nb"), "-# a\n-# b");
        assert_eq!(heading(2, "Rules"), "## Rules");
        assert_eq!(heading(9, "Rules"), "### Rules");
        assert_eq!(list(["a", "b\nc"]), "- a\n- b\n  c");
        assert_eq!(link("Wiki", "https://a.b/Rust_(x y)"), "[Wiki](https://a.b/Rust_%28x%20y%29)");
    }

    #[test]
    fn code_cannot_be_left() {
        assert_eq!(code("a*b"), "`a*b`");
        assert_eq!(code("a`b"), "`` a`b ``");
        assert_eq!(code_block("rust", "fn main() {}"), "```rust\nfn main() {}\n```");
        for backticks in 2..8 {
            let text = "`".repeat(backticks);
            assert!(!code(&text).trim_matches('`').contains("``"), "{backticks}");
            assert_eq!(code_block("", &text).matches("```").count(), 2, "{backticks}");
        }
    }

    #[test]
    #[allow(clippy::indexing_slicing, reason = "a failure here is a failed test")]
    fn long_text_is_cut_where_it_does_not_hurt() {
        let lengths = |parts: &[String]| parts.iter().map(|part| part.chars().count()).collect::<Vec<_>>();
        assert!(split(" \n", 100).is_empty());
        assert_eq!(split("short ", 100), ["short "]);

        let words = "word ".repeat(100);
        let parts = split(&words, 100);
        assert!(lengths(&parts)[..5].iter().all(|length| (80..=100).contains(length)), "{parts:?}");
        assert_eq!(parts.join(" ").trim_end(), words.trim_end());

        // Lines are better than words.
        let lines = format!("{}\n{}", "a b ".repeat(15), "c d ".repeat(20));
        assert!(split(&lines, 100)[1].starts_with("c d"), "{lines}");

        for whole in ["👩‍👩‍👧", "🇩🇪", "<:blob:123456789012345678>", "👍🏽", "e\u{301}", "<@123456789012345678>"]
        {
            for before in 0..30 {
                let parts = split(&format!("{}{}", "x".repeat(before), whole.repeat(30)), 100);
                let count = parts.iter().map(|part| part.matches(whole).count()).sum::<usize>();
                assert_eq!(count, 30, "{whole} {parts:?}");
                assert!(lengths(&parts).iter().all(|length| *length <= 100), "{parts:?}");
            }
        }
        assert_eq!(lengths(&split(&"x".repeat(250), 100)), [96, 96, 58]);
    }

    #[test]
    fn code_goes_on_in_the_next_part() {
        let code: String = (0..40).map(|line| format!("    let x{line} = 1;\n")).collect();
        for before in 0..120 {
            let text = format!("{}\n```rust\n{code}```\nafter", "y".repeat(before));
            let parts = split(&text, 100);
            for part in &parts {
                assert!(part.chars().count() <= 100, "{part}");
                assert_eq!(part.matches("```").count() % 2, 0, "{part}");
                assert!(!part.contains("```rust\n```"), "{part}");
            }
            let lines = parts.iter().flat_map(|part| part.lines()).filter(|line| line.starts_with("    let")).count();
            assert_eq!(lines, 40, "{parts:?}");
        }
    }

    #[test]
    fn messages_have_an_address() {
        let (channel, message) = (ChannelId::new(2), MessageId::new(3));
        assert_eq!(message_link(Some(GuildId::new(1)), channel, message), "https://discord.com/channels/1/2/3");
        assert_eq!(message_link(None, channel, message), "https://discord.com/channels/@me/2/3");
    }

    #[test]
    fn escaped_text_has_no_markup() {
        for (text, escaped) in [
            ("plain text, 1.5 - 2 > 1 #1", "plain text, 1.5 - 2 > 1 #1"),
            ("**b** __u__ ~~s~~", r"\*\*b\*\* \_\_u\_\_ \~\~s\~\~"),
            ("`c` ||s|| \\", r"\`c\` \|\|s\|\| \\"),
            ("# a\n  > b\n- c\n-# d\n1. e\n2024", "\\# a\n  \\> b\n\\- c\n\\-# d\n1\\. e\n2024"),
            ("<@1> [x](https://a.b)", r"\<@1> \[x\](https://a.b)"),
            ("see https://a.b/x_y_z _", r"see https://a.b/x_y_z \_"),
            ("äöü 😀\r\n", "äöü 😀\r\n"),
            ("", ""),
        ] {
            assert_eq!(escape(text), escaped, "{text}");
        }
    }
}

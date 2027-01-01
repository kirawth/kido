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

use std::fmt::Display;

use crate::model::{ChannelId, GuildId, MessageId};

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

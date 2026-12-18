use std::fmt;

use super::{Emoji, EmojiId, Param, PartialEmoji};

/// An emoji as reactions name it in URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReactionEmoji {
    /// A Unicode emoji.
    Unicode(String),
    /// A custom emoji.
    Custom {
        /// The emoji's name. Discord accepts any text here.
        name: String,
        /// The emoji's ID.
        id: EmojiId,
    },
}

impl fmt::Display for ReactionEmoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unicode(text) => f.write_str(text),
            Self::Custom { name, id } => write!(f, "{name}:{id}"),
        }
    }
}

impl From<&str> for ReactionEmoji {
    fn from(text: &str) -> Self {
        Self::Unicode(text.to_owned())
    }
}

impl From<&Emoji> for ReactionEmoji {
    fn from(emoji: &Emoji) -> Self {
        Self::Custom { name: emoji.name.clone(), id: emoji.id }
    }
}

impl From<&PartialEmoji> for ReactionEmoji {
    fn from(emoji: &PartialEmoji) -> Self {
        let name = emoji.name.clone().unwrap_or_default();
        match emoji.id {
            Some(id) => Self::Custom { name, id },
            None => Self::Unicode(name),
        }
    }
}

impl PartialEmoji {
    /// A custom emoji.
    pub fn custom(id: EmojiId, name: &str) -> Self {
        Self { id: Some(id), name: Some(name.to_owned()), animated: false }
    }

    /// A Unicode emoji.
    pub fn unicode(emoji: &str) -> Self {
        Self { id: None, name: Some(emoji.to_owned()), animated: false }
    }
}

impl From<&str> for PartialEmoji {
    fn from(emoji: &str) -> Self {
        Self::unicode(emoji)
    }
}

impl From<&Emoji> for PartialEmoji {
    fn from(emoji: &Emoji) -> Self {
        Self { id: Some(emoji.id), name: Some(emoji.name.clone()), animated: emoji.animated }
    }
}

impl Param<PartialEmoji> for &str {
    fn param(self) -> PartialEmoji {
        self.into()
    }
}

impl fmt::Display for Emoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}:{}:{}>", if self.animated { "a" } else { "" }, self.name, self.id)
    }
}

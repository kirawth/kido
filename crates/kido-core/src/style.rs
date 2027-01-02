//! One look for the whole bot: its color, and cards for success, information, warnings and errors.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::context::BaseContext;
//! use kido_core::handler::State;
//! use kido_core::style::{Look, Style};
//!
//! let bot = Client::builder("token").style(Style {
//!     color: 0x6c5ce7,
//!     success: Look::new(0x00b894, "<:yes:123456789012345678>"),
//!     ..Style::default()
//! });
//!
//! async fn save<S: State>(ctx: &BaseContext<S>) -> Result {
//!     ctx.success("Your settings are saved.").await?;
//!     Ok(())
//! }
//! ```
//!
//! With a style of your own, what Kido says itself is a card too, such as that a permission is missing.

use crate::Result;
use crate::client::Client;
use crate::context::BaseContext;
use crate::handler::State;
use crate::model::{CreateMessage, Embed};
use crate::reply::Reply;

/// The look of a bot. See [`style`](crate::style).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::exhaustive_structs, reason = "made with `..Default::default()`")]
pub struct Style {
    /// The color of the bot, for [`card`](Self::card).
    pub color: u32,
    /// Something worked.
    pub success: Look,
    /// Something to know.
    pub info: Look,
    /// Something did not run, mostly because of the user.
    pub warning: Look,
    /// Something went wrong.
    pub error: Look,
}

/// The color and the emoji of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::exhaustive_structs, reason = "there is nothing else to a look")]
pub struct Look {
    /// The color as `0xRRGGBB`.
    pub color: u32,
    /// Goes before the text. An emoji of your own is written as `<:name:id>`. Can be empty.
    pub emoji: String,
}

impl Look {
    /// A color as `0xRRGGBB` and an emoji.
    pub fn new(color: u32, emoji: impl Into<String>) -> Self {
        Self { color, emoji: emoji.into() }
    }

    fn card(&self, text: String) -> Embed {
        let text = if self.emoji.is_empty() { text } else { format!("{} {text}", self.emoji) };
        Embed::new().color(self.color).description(text)
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: 0x58_65_f2,
            success: Look::new(0x57_f2_87, "✅"),
            info: Look::new(0x58_65_f2, "ℹ️"),
            warning: Look::new(0xfe_e7_5c, "⚠️"),
            error: Look::new(0xed_42_45, "❌"),
        }
    }
}

impl Style {
    /// An empty card in the color of the bot.
    pub fn card(&self) -> Embed {
        Embed::new().color(self.color)
    }

    /// A card that says that something worked.
    pub fn success(&self, text: impl Into<String>) -> Embed {
        self.success.card(text.into())
    }

    /// A card with something to know.
    pub fn info(&self, text: impl Into<String>) -> Embed {
        self.info.card(text.into())
    }

    /// A card that says why something did not run.
    pub fn warning(&self, text: impl Into<String>) -> Embed {
        self.warning.card(text.into())
    }

    /// A card that says that something went wrong.
    pub fn error(&self, text: impl Into<String>) -> Embed {
        self.error.card(text.into())
    }
}

impl<S> Client<S> {
    /// The look of the bot, from [`ClientBuilder::style`](crate::client::ClientBuilder::style).
    pub fn style(&self) -> &Style {
        self.own_style().unwrap_or_else(|| {
            static DEFAULT: std::sync::LazyLock<Style> = std::sync::LazyLock::new(Style::default);
            &DEFAULT
        })
    }
}

impl<S: State> BaseContext<S> {
    /// Answers with a [card](Style::success) that says that something worked.
    pub async fn success(&self, text: impl Into<String>) -> Result<Reply> {
        self.reply(self.client().style().success(text)).await
    }

    /// Answers with a [card](Style::info) with something to know.
    pub async fn info(&self, text: impl Into<String>) -> Result<Reply> {
        self.reply(self.client().style().info(text)).await
    }

    /// Answers with a [card](Style::warning) that says why something did not run. Only the user sees it, except after
    /// a prefix command.
    pub async fn warning(&self, text: impl Into<String>) -> Result<Reply> {
        self.reply_alone(self.client().style().warning(text)).await
    }

    /// Answers with a [card](Style::error) that says that something went wrong. Only the user sees it, except after a
    /// prefix command.
    pub async fn error(&self, text: impl Into<String>) -> Result<Reply> {
        self.reply_alone(self.client().style().error(text)).await
    }

    async fn reply_alone(&self, card: Embed) -> Result<Reply> {
        let message = CreateMessage::from(card);
        self.reply(if self.interaction().is_some() { message.ephemeral() } else { message }).await
    }
}

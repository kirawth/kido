use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::{Application, ApplicationId, Emoji, EmojiId, Guild, GuildId, Role, User, UserId};

const CDN: &str = "https://cdn.discordapp.com";

/// Hash of an uploaded image. Animated images start with `a_`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImageHash(Box<str>);

impl ImageHash {
    /// The hash as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the image is animated.
    pub fn is_animated(&self) -> bool {
        self.0.starts_with("a_")
    }

    fn url(&self, path: std::fmt::Arguments<'_>) -> String {
        let extension = if self.is_animated() { "gif" } else { "png" };
        format!("{CDN}/{path}/{}.{extension}", self.0)
    }
}

impl From<&str> for ImageHash {
    fn from(hash: &str) -> Self {
        Self(hash.into())
    }
}

/// An image or sound to upload inside a JSON body, as a data URI.
#[derive(Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct ImageData(String);

impl ImageData {
    /// Encodes a file. `mime` is its media type, such as `image/png` or `audio/ogg`.
    pub fn new(mime: &str, bytes: &[u8]) -> Self {
        Self(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
    }

    /// Encodes a PNG file.
    pub fn png(bytes: &[u8]) -> Self {
        Self::new("image/png", bytes)
    }
}

impl std::fmt::Debug for ImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageData({} bytes)", self.0.len())
    }
}

/// URL of a user's banner, avatar and similar images.
impl User {
    /// The avatar, or the default one if the user has not set any.
    pub fn avatar_url(&self) -> String {
        self.avatar
            .as_ref()
            .map_or_else(|| default_avatar(self.id, &self.discriminator), |hash| avatar_url(self.id, hash))
    }

    /// The banner, if set.
    pub fn banner_url(&self) -> Option<String> {
        self.banner.as_ref().map(|hash| hash.url(format_args!("banners/{}", self.id)))
    }
}

/// URL of a user's avatar.
pub fn avatar_url(user: UserId, hash: &ImageHash) -> String {
    hash.url(format_args!("avatars/{user}"))
}

/// URL of a member's guild avatar.
pub fn member_avatar_url(guild: GuildId, user: UserId, hash: &ImageHash) -> String {
    hash.url(format_args!("guilds/{guild}/users/{user}/avatars"))
}

/// URL of a guild's icon.
pub fn guild_icon_url(guild: GuildId, hash: &ImageHash) -> String {
    hash.url(format_args!("icons/{guild}"))
}

/// URL of an application's icon.
pub fn application_icon_url(application: ApplicationId, hash: &ImageHash) -> String {
    hash.url(format_args!("app-icons/{application}"))
}

/// URL of a custom emoji.
pub fn emoji_url(emoji: EmojiId, animated: bool) -> String {
    format!("{CDN}/emojis/{emoji}.{}", if animated { "gif" } else { "png" })
}

fn default_avatar(user: UserId, discriminator: &str) -> String {
    let index = match discriminator.parse::<u64>() {
        Ok(legacy) if legacy != 0 => legacy % 5,
        _ => (user.get() >> 22) % 6,
    };
    format!("{CDN}/embed/avatars/{index}.png")
}

impl Guild {
    /// The guild's icon, if set.
    pub fn icon_url(&self) -> Option<String> {
        self.icon.as_ref().map(|hash| guild_icon_url(self.id, hash))
    }
}

impl Role {
    /// The role's icon, if set.
    pub fn icon_url(&self) -> Option<String> {
        self.icon.as_ref().map(|hash| hash.url(format_args!("role-icons/{}", self.id)))
    }
}

impl Application {
    /// The application's icon, if set.
    pub fn icon_url(&self) -> Option<String> {
        self.icon.as_ref().map(|hash| application_icon_url(self.id, hash))
    }
}

impl Emoji {
    /// The emoji's image.
    pub fn url(&self) -> String {
        emoji_url(self.id, self.animated)
    }
}

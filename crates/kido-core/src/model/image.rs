use std::borrow::Cow;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Application, ApplicationId, Emoji, EmojiId, Guild, GuildId, Role, User, UserId};

const CDN: &str = "https://cdn.discordapp.com";

/// Hash of an uploaded image. Animated images start with `a_`.
///
/// It is text for everyone else, from [`Display`](std::fmt::Display), but takes a third of the space here.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ImageHash(Hash);

#[derive(Clone, PartialEq, Eq, Hash)]
enum Hash {
    /// What nearly all look like: 32 digits, after `a_` if it is animated.
    Known { animated: bool, digits: [u8; 16] },
    /// Such as those of default images.
    Other(Box<str>),
}

impl ImageHash {
    /// Whether the image is animated.
    pub fn is_animated(&self) -> bool {
        match &self.0 {
            Hash::Known { animated, .. } => *animated,
            Hash::Other(text) => text.starts_with("a_"),
        }
    }

    fn url(&self, path: std::fmt::Arguments<'_>) -> String {
        let extension = if self.is_animated() { "gif" } else { "png" };
        format!("{CDN}/{path}/{}.{extension}", self)
    }
}

impl From<&str> for ImageHash {
    fn from(hash: &str) -> Self {
        let (animated, text) = hash.strip_prefix("a_").map_or((false, hash), |rest| (true, rest));
        Self(match digits(text) {
            Some(digits) => Hash::Known { animated, digits },
            None => Hash::Other(hash.into()),
        })
    }
}

/// Reads 32 digits, if they are written as Discord does, so that they look the same again later.
fn digits(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || text.bytes().any(|digit| !matches!(digit, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    Some(u128::from_str_radix(text, 16).ok()?.to_be_bytes())
}

impl Default for ImageHash {
    fn default() -> Self {
        Self(Hash::Other(Box::default()))
    }
}

impl fmt::Display for ImageHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Hash::Known { animated, digits } => {
                write!(f, "{}{:032x}", if *animated { "a_" } else { "" }, u128::from_be_bytes(*digits))
            }
            Hash::Other(text) => f.write_str(text),
        }
    }
}

impl fmt::Debug for ImageHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImageHash({self})")
    }
}

impl Serialize for ImageHash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ImageHash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Cow::<str>::deserialize(deserializer).map(|hash| hash.as_ref().into())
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

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hash_comes_out_as_it_went_in() {
        let usual = "0123456789abcdef0123456789abcdef";
        let animated = format!("a_{usual}");
        let upper = usual.to_uppercase();
        for text in [
            usual,
            &animated,
            &upper,
            "a_short",
            "",
            "00000000000000000000000000000000",
            "+1234567890123456789012345678901",
        ] {
            let hash = ImageHash::from(text);
            assert_eq!(hash.to_string(), text);
            assert_eq!(hash.is_animated(), text.starts_with("a_"));
            let json = serde_json::to_string(&hash).unwrap();
            assert_eq!(serde_json::from_str::<ImageHash>(&json).unwrap(), hash);
        }
        assert_eq!(size_of::<Option<ImageHash>>(), 24);
    }
}

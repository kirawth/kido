// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord premium type.
pub enum PremiumType {
    None = 0,
    Tier1 = 1,
    Tier2 = 2,
    Tier0 = 3,
}
}

string_enum! {
/// Discord nameplate palette.
pub enum NameplatePalette {
    Crimson = "crimson",
    Berry = "berry",
    Sky = "sky",
    Teal = "teal",
    Forest = "forest",
    BubbleGum = "bubble_gum",
    Violet = "violet",
    Cobalt = "cobalt",
    Clover = "clover",
    Lemon = "lemon",
    White = "white",
    Black = "black",
}
}

string_enum! {
/// Discord locale.
pub enum Locale {
    Arabic = "ar",
    Bulgarian = "bg",
    Czech = "cs",
    Danish = "da",
    German = "de",
    Greek = "el",
    EnglishGb = "en-GB",
    EnglishUs = "en-US",
    SpanishLatam = "es-419",
    SpanishSpain = "es-ES",
    Finnish = "fi",
    French = "fr",
    Hebrew = "he",
    Hindi = "hi",
    Croatian = "hr",
    Hungarian = "hu",
    Indonesian = "id",
    Italian = "it",
    Japanese = "ja",
    Korean = "ko",
    Lithuanian = "lt",
    Dutch = "nl",
    Norwegian = "no",
    Polish = "pl",
    PortugueseBrazil = "pt-BR",
    Romanian = "ro",
    Russian = "ru",
    Swedish = "sv-SE",
    Thai = "th",
    Turkish = "tr",
    Ukrainian = "uk",
    Vietnamese = "vi",
    ChineseSimplified = "zh-CN",
    ChineseTraditional = "zh-TW",
}
}

object! {
/// A Discord user. `email`, `locale` and `mfa_enabled` are only set for the bot's own user.
pub struct User {
    pub id: UserId,
    pub username: String,
    pub avatar: Option<ImageHash>,
    pub discriminator: String,
    pub public_flags: UserFlags,
    pub flags: i64,
    pub bot: bool,
    pub system: bool,
    pub banner: Option<ImageHash>,
    pub accent_color: Option<u32>,
    pub global_name: Option<String>,
    pub avatar_decoration_data: Option<Box<AvatarDecoration>>,
    pub collectibles: Option<Box<Collectibles>>,
    pub primary_guild: Option<Box<PrimaryGuild>>,
    pub mfa_enabled: bool,
    pub locale: Option<Locale>,
    pub premium_type: Option<PremiumType>,
    pub email: Option<String>,
    pub verified: bool,
}
}

object! {
/// Discord invite recipient object.
pub struct InviteRecipient {
    pub id: AnyId,
    pub username: String,
    pub avatar: Option<ImageHash>,
}
}

object! {
/// Discord avatar decoration object.
pub struct AvatarDecoration {
    pub asset: String,
    pub sku_id: Option<SkuId>,
}
}

object! {
/// Discord collectibles object.
pub struct Collectibles {
    pub nameplate: Option<Nameplate>,
}
}

object! {
/// Discord nameplate object.
pub struct Nameplate {
    pub sku_id: Option<SkuId>,
    pub asset: String,
    pub label: String,
    pub palette: NameplatePalette,
}
}

object! {
/// Discord primary guild object.
pub struct PrimaryGuild {
    pub identity_guild_id: Option<GuildId>,
    pub identity_enabled: Option<bool>,
    pub tag: Option<String>,
    pub badge: Option<ImageHash>,
}
}

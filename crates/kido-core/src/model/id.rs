use std::fmt;
use std::num::ParseIntError;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::param::patch_param;
use super::{Param, Patch, Timestamp};

macro_rules! ids {
    ($($(#[$meta:meta])* $name:ident;)*) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            /// Wraps a raw ID.
            pub const fn new(id: u64) -> Self {
                Self(id)
            }

            /// The raw number.
            pub const fn get(self) -> u64 {
                self.0
            }

            /// When the object was created.
            pub const fn created_at(self) -> Timestamp {
                Timestamp::from_snowflake(self.0)
            }
        }

        impl From<u64> for $name {
            fn from(id: u64) -> Self {
                Self(id)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }

        impl FromStr for $name {
            type Err = ParseIntError;

            fn from_str(text: &str) -> Result<Self, ParseIntError> {
                text.parse().map(Self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                super::int::deserialize(deserializer).map(Self)
            }
        }
    )*};
}

ids! {
    /// ID of a user.
    UserId;
    /// ID of a guild. The guild's `@everyone` role has the same number.
    GuildId;
    /// ID of a channel or thread.
    ChannelId;
    /// ID of a message.
    MessageId;
    /// ID of a role.
    RoleId;
    /// ID of an application.
    ApplicationId;
    /// ID of a custom emoji.
    EmojiId;
    /// ID of a sticker.
    StickerId;
    /// ID of a sticker pack.
    StickerPackId;
    /// ID of a soundboard sound.
    SoundId;
    /// ID of a lobby of the Social SDK.
    LobbyId;
    /// ID of a webhook.
    WebhookId;
    /// ID of an interaction.
    InteractionId;
    /// ID of an application command.
    CommandId;
    /// ID of an attachment.
    AttachmentId;
    /// ID of an integration.
    IntegrationId;
    /// ID of an audit log entry.
    AuditLogEntryId;
    /// ID of an auto moderation rule.
    AutoModerationRuleId;
    /// ID of a guild scheduled event.
    ScheduledEventId;
    /// ID of a stage instance.
    StageInstanceId;
    /// ID of a SKU.
    SkuId;
    /// ID of an entitlement.
    EntitlementId;
    /// ID of a subscription.
    SubscriptionId;
    /// ID of a team.
    TeamId;
    /// ID of a forum tag.
    ForumTagId;
    /// ID of a guild join request.
    JoinRequestId;
    /// ID whose kind depends on other fields.
    AnyId;
}

macro_rules! into_any {
    ($($name:ident),*) => {$(
        impl From<$name> for AnyId {
            fn from(id: $name) -> Self {
                Self(id.0)
            }
        }

        impl Param<AnyId> for $name {
            fn param(self) -> AnyId {
                self.into()
            }
        }
    )*};
}

into_any!(UserId, GuildId, ChannelId, MessageId, RoleId, ApplicationId, WebhookId, ScheduledEventId, StageInstanceId);
patch_param!(UserId, GuildId, ChannelId, MessageId, RoleId, ApplicationId, EmojiId, TeamId, ForumTagId);

impl GuildId {
    /// The guild's `@everyone` role.
    pub const fn everyone_role(self) -> RoleId {
        RoleId(self.0)
    }

    /// Which of `total` shards receives this guild's events.
    pub const fn shard(self, total: u32) -> u32 {
        match (self.0 >> 22).checked_rem(total as u64) {
            Some(shard) => shard as u32,
            None => 0,
        }
    }
}

macro_rules! mentions {
    ($($name:ident => $format:literal),*) => {$(
        impl $name {
            /// Text that mentions this in a message.
            pub fn mention(self) -> String {
                format!($format, self.0)
            }
        }
    )*};
}

mentions!(UserId => "<@{}>", RoleId => "<@&{}>", ChannelId => "<#{}>");

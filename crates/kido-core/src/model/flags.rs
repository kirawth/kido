use super::param::patch_param;
use super::{Param, Patch};

flags! {
    /// What a member or role may do.
    pub struct Permissions as string {
        CREATE_INSTANT_INVITE = 0;
        KICK_MEMBERS = 1;
        BAN_MEMBERS = 2;
        /// Grants everything and ignores channel overwrites.
        ADMINISTRATOR = 3;
        MANAGE_CHANNELS = 4;
        MANAGE_GUILD = 5;
        ADD_REACTIONS = 6;
        VIEW_AUDIT_LOG = 7;
        PRIORITY_SPEAKER = 8;
        STREAM = 9;
        VIEW_CHANNEL = 10;
        SEND_MESSAGES = 11;
        SEND_TTS_MESSAGES = 12;
        MANAGE_MESSAGES = 13;
        EMBED_LINKS = 14;
        ATTACH_FILES = 15;
        READ_MESSAGE_HISTORY = 16;
        MENTION_EVERYONE = 17;
        USE_EXTERNAL_EMOJIS = 18;
        VIEW_GUILD_INSIGHTS = 19;
        CONNECT = 20;
        SPEAK = 21;
        MUTE_MEMBERS = 22;
        DEAFEN_MEMBERS = 23;
        MOVE_MEMBERS = 24;
        USE_VAD = 25;
        CHANGE_NICKNAME = 26;
        MANAGE_NICKNAMES = 27;
        MANAGE_ROLES = 28;
        MANAGE_WEBHOOKS = 29;
        MANAGE_GUILD_EXPRESSIONS = 30;
        USE_APPLICATION_COMMANDS = 31;
        REQUEST_TO_SPEAK = 32;
        MANAGE_EVENTS = 33;
        MANAGE_THREADS = 34;
        CREATE_PUBLIC_THREADS = 35;
        CREATE_PRIVATE_THREADS = 36;
        USE_EXTERNAL_STICKERS = 37;
        SEND_MESSAGES_IN_THREADS = 38;
        USE_EMBEDDED_ACTIVITIES = 39;
        MODERATE_MEMBERS = 40;
        VIEW_CREATOR_MONETIZATION_ANALYTICS = 41;
        USE_SOUNDBOARD = 42;
        CREATE_GUILD_EXPRESSIONS = 43;
        CREATE_EVENTS = 44;
        USE_EXTERNAL_SOUNDS = 45;
        SEND_VOICE_MESSAGES = 46;
        SET_VOICE_CHANNEL_STATUS = 48;
        SEND_POLLS = 49;
        USE_EXTERNAL_APPS = 50;
        PIN_MESSAGES = 51;
        BYPASS_SLOWMODE = 52;
    }
}

flags! {
    /// Which gateway events Discord sends.
    pub struct Intents as number {
        GUILDS = 0;
        /// Privileged: enable it in the Developer Portal.
        GUILD_MEMBERS = 1;
        GUILD_MODERATION = 2;
        GUILD_EXPRESSIONS = 3;
        GUILD_INTEGRATIONS = 4;
        GUILD_WEBHOOKS = 5;
        GUILD_INVITES = 6;
        GUILD_VOICE_STATES = 7;
        /// Privileged: enable it in the Developer Portal.
        GUILD_PRESENCES = 8;
        GUILD_MESSAGES = 9;
        GUILD_MESSAGE_REACTIONS = 10;
        GUILD_MESSAGE_TYPING = 11;
        DIRECT_MESSAGES = 12;
        DIRECT_MESSAGE_REACTIONS = 13;
        DIRECT_MESSAGE_TYPING = 14;
        /// Privileged: enable it in the Developer Portal. Fills in message content fields.
        MESSAGE_CONTENT = 15;
        GUILD_SCHEDULED_EVENTS = 16;
        AUTO_MODERATION_CONFIGURATION = 20;
        AUTO_MODERATION_EXECUTION = 21;
        GUILD_MESSAGE_POLLS = 24;
        DIRECT_MESSAGE_POLLS = 25;
    }
}

impl Intents {
    /// The intents that have to be switched on in the Developer Portal.
    pub const PRIVILEGED: Self = Self::GUILD_MEMBERS.union(Self::GUILD_PRESENCES).union(Self::MESSAGE_CONTENT);
}

flags! {
    /// Badges and account traits.
    pub struct UserFlags as number {
        STAFF = 0;
        PARTNER = 1;
        HYPESQUAD = 2;
        BUG_HUNTER_LEVEL_1 = 3;
        HYPESQUAD_ONLINE_HOUSE_1 = 6;
        HYPESQUAD_ONLINE_HOUSE_2 = 7;
        HYPESQUAD_ONLINE_HOUSE_3 = 8;
        PREMIUM_EARLY_SUPPORTER = 9;
        TEAM_PSEUDO_USER = 10;
        BUG_HUNTER_LEVEL_2 = 14;
        VERIFIED_BOT = 16;
        VERIFIED_DEVELOPER = 17;
        CERTIFIED_MODERATOR = 18;
        BOT_HTTP_INTERACTIONS = 19;
    }
}

flags! {
    /// State of a guild member.
    pub struct MemberFlags as number {
        DID_REJOIN = 0;
        COMPLETED_ONBOARDING = 1;
        BYPASSES_VERIFICATION = 2;
        STARTED_ONBOARDING = 3;
        IS_GUEST = 4;
        STARTED_HOME_ACTIONS = 5;
        COMPLETED_HOME_ACTIONS = 6;
        AUTOMOD_QUARANTINED_USERNAME = 7;
        DM_SETTINGS_UPSELL_ACKNOWLEDGED = 9;
        AUTOMOD_QUARANTINED_GUILD_TAG = 10;
    }
}

flags! {
    /// Traits of a role.
    pub struct RoleFlags as number {
        IN_PROMPT = 0;
    }
}

flags! {
    /// Traits of a channel or thread.
    pub struct ChannelFlags as number {
        PINNED = 1;
        REQUIRE_TAG = 4;
        HIDE_MEDIA_DOWNLOAD_OPTIONS = 15;
        CHANNEL_OBFUSCATED = 17;
        IS_SPOILER_CHANNEL = 21;
    }
}

flags! {
    /// Which system messages a guild hides.
    pub struct SystemChannelFlags as number {
        SUPPRESS_JOIN_NOTIFICATIONS = 0;
        SUPPRESS_PREMIUM_SUBSCRIPTIONS = 1;
        SUPPRESS_GUILD_REMINDER_NOTIFICATIONS = 2;
        SUPPRESS_JOIN_NOTIFICATION_REPLIES = 3;
        SUPPRESS_ROLE_SUBSCRIPTION_PURCHASE_NOTIFICATIONS = 4;
        SUPPRESS_ROLE_SUBSCRIPTION_PURCHASE_NOTIFICATION_REPLIES = 5;
    }
}

flags! {
    /// Traits of a message.
    pub struct MessageFlags as number {
        CROSSPOSTED = 0;
        IS_CROSSPOST = 1;
        SUPPRESS_EMBEDS = 2;
        SOURCE_MESSAGE_DELETED = 3;
        URGENT = 4;
        HAS_THREAD = 5;
        EPHEMERAL = 6;
        LOADING = 7;
        FAILED_TO_MENTION_SOME_ROLES_IN_THREAD = 8;
        SUPPRESS_NOTIFICATIONS = 12;
        IS_VOICE_MESSAGE = 13;
        HAS_SNAPSHOT = 14;
        /// Set by Kido whenever a message uses layout components.
        IS_COMPONENTS_V2 = 15;
    }
}

flags! {
    /// Traits of an attachment.
    pub struct AttachmentFlags as number {
        IS_CLIP = 0;
        IS_THUMBNAIL = 1;
        IS_REMIX = 2;
        IS_SPOILER = 3;
        CONTAINS_EXPLICIT_CONTENT = 4;
        IS_ANIMATED = 5;
        CONTAINS_GORE_CONTENT = 6;
        CONTAINS_SELF_HARM_CONTENT = 7;
    }
}

flags! {
    /// Traits of an embed.
    pub struct EmbedFlags as number {
        CONTAINS_EXPLICIT_CONTENT = 4;
        IS_CONTENT_INVENTORY_ENTRY = 5;
        CONTAINS_GORE_CONTENT = 6;
        CONTAINS_SELF_HARM_CONTENT = 7;
    }
}

flags! {
    /// Traits of an application.
    pub struct ApplicationFlags as number {
        APPLICATION_AUTO_MODERATION_RULE_CREATE_BADGE = 6;
        GATEWAY_PRESENCE = 12;
        GATEWAY_PRESENCE_LIMITED = 13;
        GATEWAY_GUILD_MEMBERS = 14;
        GATEWAY_GUILD_MEMBERS_LIMITED = 15;
        VERIFICATION_PENDING_GUILD_LIMIT = 16;
        EMBEDDED = 17;
        GATEWAY_MESSAGE_CONTENT = 18;
        GATEWAY_MESSAGE_CONTENT_LIMITED = 19;
        APPLICATION_COMMAND_BADGE = 23;
    }
}

flags! {
    /// Traits of an invite.
    pub struct InviteFlags as number {
        IS_GUEST_INVITE = 0;
    }
}

flags! {
    /// Traits of a SKU.
    pub struct SkuFlags as number {
        AVAILABLE = 2;
        GUILD_SUBSCRIPTION = 7;
        USER_SUBSCRIPTION = 8;
    }
}

flags! {
    /// What an activity supports.
    pub struct ActivityFlags as number {
        INSTANCE = 0;
        JOIN = 1;
        SPECTATE = 2;
        JOIN_REQUEST = 3;
        SYNC = 4;
        PLAY = 5;
        PARTY_PRIVACY_FRIENDS = 6;
        PARTY_PRIVACY_VOICE_CHANNEL = 7;
        EMBEDDED = 8;
    }
}

flags! {
    /// What a member of a lobby may do.
    pub struct LobbyMemberFlags as number {
        CAN_LINK_LOBBY = 0;
    }
}

patch_param!(Permissions, MemberFlags, ChannelFlags, SystemChannelFlags, MessageFlags, ApplicationFlags);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_has_only_known_bits_and_unknown_ones_are_kept() {
        // Discord closes the connection when an intent does not exist.
        assert_eq!(Intents::all().bits(), 0x331_FFFF);
        assert!(!(!Intents::GUILDS).contains(Intents::GUILDS));
        let read: Permissions = serde_json::from_str("\"9223372036854775809\"").unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), "\"9223372036854775809\"");
        assert_eq!((read - Permissions::CREATE_INSTANT_INVITE).bits(), 1 << 63);
    }
}

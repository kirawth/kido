//! Events received from the gateway or as webhook events over HTTP.
//!
//! Every event is a type that implements [`Event`]. Events whose payload is a plain Discord object
//! wrap it and dereference to it, so a [`MessageCreate`] can be used like a [`Message`].

use std::ops::Deref;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

use super::presence::Presence;
use super::*;

/// Something that happened on Discord.
pub trait Event: DeserializeOwned + Send + Sync + 'static {
    /// Which event this is.
    const KIND: EventKind;
    /// Intents that make the gateway send it. Empty if it is always sent, or only over HTTP.
    const INTENTS: Intents;
}

macro_rules! events {
    ($($variant:ident = $name:literal $(($($intent:ident)|+))?,)*) => {
        /// Names every event.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        #[non_exhaustive]
        pub enum EventKind {
            $(#[doc = concat!("`", $name, "`, see [`", stringify!($variant), "`].")] $variant,)*
        }

        impl EventKind {
            /// Every known event.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The name Discord uses.
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }

            /// Looks up a name. `None` for events added after this version of Kido.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// Intents that make Discord send the event.
            pub const fn intents(self) -> Intents {
                match self { $(Self::$variant => Intents::empty()$($(.union(Intents::$intent))+)?,)* }
            }
        }

        $(impl Event for $variant {
            const KIND: EventKind = EventKind::$variant;
            const INTENTS: Intents = EventKind::$variant.intents();
        })*
    };
}

events! {
    Ready = "READY",
    Resumed = "RESUMED",
    ApplicationCommandPermissionsUpdate = "APPLICATION_COMMAND_PERMISSIONS_UPDATE",
    AutoModerationRuleCreate = "AUTO_MODERATION_RULE_CREATE" (AUTO_MODERATION_CONFIGURATION),
    AutoModerationRuleUpdate = "AUTO_MODERATION_RULE_UPDATE" (AUTO_MODERATION_CONFIGURATION),
    AutoModerationRuleDelete = "AUTO_MODERATION_RULE_DELETE" (AUTO_MODERATION_CONFIGURATION),
    AutoModerationActionExecution = "AUTO_MODERATION_ACTION_EXECUTION" (AUTO_MODERATION_EXECUTION),
    ChannelCreate = "CHANNEL_CREATE" (GUILDS),
    ChannelUpdate = "CHANNEL_UPDATE" (GUILDS),
    ChannelDelete = "CHANNEL_DELETE" (GUILDS),
    ChannelInfo = "CHANNEL_INFO",
    ChannelPinsUpdate = "CHANNEL_PINS_UPDATE" (GUILDS | DIRECT_MESSAGES),
    VoiceChannelStatusUpdate = "VOICE_CHANNEL_STATUS_UPDATE" (GUILDS),
    VoiceChannelStartTimeUpdate = "VOICE_CHANNEL_START_TIME_UPDATE" (GUILDS),
    ThreadCreate = "THREAD_CREATE" (GUILDS),
    ThreadUpdate = "THREAD_UPDATE" (GUILDS),
    ThreadDelete = "THREAD_DELETE" (GUILDS),
    ThreadListSync = "THREAD_LIST_SYNC" (GUILDS),
    ThreadMemberUpdate = "THREAD_MEMBER_UPDATE" (GUILDS),
    ThreadMembersUpdate = "THREAD_MEMBERS_UPDATE" (GUILDS),
    EntitlementCreate = "ENTITLEMENT_CREATE",
    EntitlementUpdate = "ENTITLEMENT_UPDATE",
    EntitlementDelete = "ENTITLEMENT_DELETE",
    GuildCreate = "GUILD_CREATE" (GUILDS),
    GuildUpdate = "GUILD_UPDATE" (GUILDS),
    GuildDelete = "GUILD_DELETE" (GUILDS),
    GuildAuditLogEntryCreate = "GUILD_AUDIT_LOG_ENTRY_CREATE" (GUILD_MODERATION),
    GuildBanAdd = "GUILD_BAN_ADD" (GUILD_MODERATION),
    GuildBanRemove = "GUILD_BAN_REMOVE" (GUILD_MODERATION),
    GuildEmojisUpdate = "GUILD_EMOJIS_UPDATE" (GUILD_EXPRESSIONS),
    GuildStickersUpdate = "GUILD_STICKERS_UPDATE" (GUILD_EXPRESSIONS),
    GuildIntegrationsUpdate = "GUILD_INTEGRATIONS_UPDATE" (GUILD_INTEGRATIONS),
    GuildMemberAdd = "GUILD_MEMBER_ADD" (GUILD_MEMBERS),
    GuildMemberRemove = "GUILD_MEMBER_REMOVE" (GUILD_MEMBERS),
    GuildMemberUpdate = "GUILD_MEMBER_UPDATE" (GUILD_MEMBERS),
    GuildMembersChunk = "GUILD_MEMBERS_CHUNK",
    GuildRoleCreate = "GUILD_ROLE_CREATE" (GUILDS),
    GuildRoleUpdate = "GUILD_ROLE_UPDATE" (GUILDS),
    GuildRoleDelete = "GUILD_ROLE_DELETE" (GUILDS),
    GuildScheduledEventCreate = "GUILD_SCHEDULED_EVENT_CREATE" (GUILD_SCHEDULED_EVENTS),
    GuildScheduledEventUpdate = "GUILD_SCHEDULED_EVENT_UPDATE" (GUILD_SCHEDULED_EVENTS),
    GuildScheduledEventDelete = "GUILD_SCHEDULED_EVENT_DELETE" (GUILD_SCHEDULED_EVENTS),
    GuildScheduledEventUserAdd = "GUILD_SCHEDULED_EVENT_USER_ADD" (GUILD_SCHEDULED_EVENTS),
    GuildScheduledEventUserRemove = "GUILD_SCHEDULED_EVENT_USER_REMOVE" (GUILD_SCHEDULED_EVENTS),
    GuildSoundboardSoundCreate = "GUILD_SOUNDBOARD_SOUND_CREATE" (GUILD_EXPRESSIONS),
    GuildSoundboardSoundUpdate = "GUILD_SOUNDBOARD_SOUND_UPDATE" (GUILD_EXPRESSIONS),
    GuildSoundboardSoundDelete = "GUILD_SOUNDBOARD_SOUND_DELETE" (GUILD_EXPRESSIONS),
    GuildSoundboardSoundsUpdate = "GUILD_SOUNDBOARD_SOUNDS_UPDATE" (GUILD_EXPRESSIONS),
    SoundboardSoundsReceived = "SOUNDBOARD_SOUNDS",
    IntegrationCreate = "INTEGRATION_CREATE" (GUILD_INTEGRATIONS),
    IntegrationUpdate = "INTEGRATION_UPDATE" (GUILD_INTEGRATIONS),
    IntegrationDelete = "INTEGRATION_DELETE" (GUILD_INTEGRATIONS),
    InteractionCreate = "INTERACTION_CREATE",
    InviteCreate = "INVITE_CREATE" (GUILD_INVITES),
    InviteDelete = "INVITE_DELETE" (GUILD_INVITES),
    MessageCreate = "MESSAGE_CREATE" (GUILD_MESSAGES | DIRECT_MESSAGES),
    MessageUpdate = "MESSAGE_UPDATE" (GUILD_MESSAGES | DIRECT_MESSAGES),
    MessageDelete = "MESSAGE_DELETE" (GUILD_MESSAGES | DIRECT_MESSAGES),
    MessageDeleteBulk = "MESSAGE_DELETE_BULK" (GUILD_MESSAGES),
    MessageReactionAdd = "MESSAGE_REACTION_ADD" (GUILD_MESSAGE_REACTIONS | DIRECT_MESSAGE_REACTIONS),
    MessageReactionRemove = "MESSAGE_REACTION_REMOVE" (GUILD_MESSAGE_REACTIONS | DIRECT_MESSAGE_REACTIONS),
    MessageReactionRemoveAll = "MESSAGE_REACTION_REMOVE_ALL" (GUILD_MESSAGE_REACTIONS | DIRECT_MESSAGE_REACTIONS),
    MessageReactionRemoveEmoji = "MESSAGE_REACTION_REMOVE_EMOJI" (GUILD_MESSAGE_REACTIONS | DIRECT_MESSAGE_REACTIONS),
    MessagePollVoteAdd = "MESSAGE_POLL_VOTE_ADD" (GUILD_MESSAGE_POLLS | DIRECT_MESSAGE_POLLS),
    MessagePollVoteRemove = "MESSAGE_POLL_VOTE_REMOVE" (GUILD_MESSAGE_POLLS | DIRECT_MESSAGE_POLLS),
    PresenceUpdate = "PRESENCE_UPDATE" (GUILD_PRESENCES),
    RateLimited = "RATE_LIMITED",
    StageInstanceCreate = "STAGE_INSTANCE_CREATE" (GUILDS),
    StageInstanceUpdate = "STAGE_INSTANCE_UPDATE" (GUILDS),
    StageInstanceDelete = "STAGE_INSTANCE_DELETE" (GUILDS),
    SubscriptionCreate = "SUBSCRIPTION_CREATE",
    SubscriptionUpdate = "SUBSCRIPTION_UPDATE",
    SubscriptionDelete = "SUBSCRIPTION_DELETE",
    TypingStart = "TYPING_START" (GUILD_MESSAGE_TYPING | DIRECT_MESSAGE_TYPING),
    UserUpdate = "USER_UPDATE",
    VoiceChannelEffectSend = "VOICE_CHANNEL_EFFECT_SEND" (GUILD_VOICE_STATES),
    VoiceStateUpdate = "VOICE_STATE_UPDATE" (GUILD_VOICE_STATES),
    VoiceServerUpdate = "VOICE_SERVER_UPDATE",
    WebhooksUpdate = "WEBHOOKS_UPDATE" (GUILD_WEBHOOKS),
    ApplicationAuthorized = "APPLICATION_AUTHORIZED",
    ApplicationDeauthorized = "APPLICATION_DEAUTHORIZED",
    LobbyMessageCreate = "LOBBY_MESSAGE_CREATE",
    LobbyMessageUpdate = "LOBBY_MESSAGE_UPDATE",
    LobbyMessageDelete = "LOBBY_MESSAGE_DELETE",
    GameDirectMessageCreate = "GAME_DIRECT_MESSAGE_CREATE",
    GameDirectMessageUpdate = "GAME_DIRECT_MESSAGE_UPDATE",
    GameDirectMessageDelete = "GAME_DIRECT_MESSAGE_DELETE",
}

impl EventKind {
    /// Webhook events, which Discord sends over HTTP. The three about entitlements also come through
    /// the gateway.
    pub const WEBHOOK: &'static [Self] = &[
        Self::ApplicationAuthorized,
        Self::ApplicationDeauthorized,
        Self::EntitlementCreate,
        Self::EntitlementUpdate,
        Self::EntitlementDelete,
        Self::LobbyMessageCreate,
        Self::LobbyMessageUpdate,
        Self::LobbyMessageDelete,
        Self::GameDirectMessageCreate,
        Self::GameDirectMessageUpdate,
        Self::GameDirectMessageDelete,
    ];
}

macro_rules! wrappers {
    ($($(#[$meta:meta])* $name:ident($inner:ty);)*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub $inner);

        impl Deref for $name {
            type Target = $inner;

            fn deref(&self) -> &$inner {
                &self.0
            }
        }
    )*};
}

wrappers! {
    /// Someone changed who may use a command.
    ApplicationCommandPermissionsUpdate(CommandPermissions);
    /// An auto moderation rule was created.
    AutoModerationRuleCreate(AutoModerationRule);
    /// An auto moderation rule was changed.
    AutoModerationRuleUpdate(AutoModerationRule);
    /// An auto moderation rule was deleted.
    AutoModerationRuleDelete(AutoModerationRule);
    /// A channel was created.
    ChannelCreate(Channel);
    /// A channel was changed.
    ChannelUpdate(Channel);
    /// A channel was deleted.
    ChannelDelete(Channel);
    /// A thread was created, or the bot was added to a private one.
    ThreadCreate(Channel);
    /// A thread was changed.
    ThreadUpdate(Channel);
    /// A thread was deleted. Only the IDs and type are set.
    ThreadDelete(Channel);
    /// The bot's own membership in a thread changed.
    ThreadMemberUpdate(ThreadMember);
    /// An entitlement was created.
    EntitlementCreate(Entitlement);
    /// An entitlement was changed.
    EntitlementUpdate(Entitlement);
    /// An entitlement was deleted. This does not happen when it expires.
    EntitlementDelete(Entitlement);
    /// A guild became available, or the bot joined one. Check `unavailable` before using it.
    GuildCreate(Guild);
    /// A guild was changed.
    GuildUpdate(Guild);
    /// Something was written to the audit log.
    GuildAuditLogEntryCreate(AuditLogEntry);
    /// Someone joined a guild.
    GuildMemberAdd(Member);
    /// A member was changed.
    GuildMemberUpdate(Member);
    /// A scheduled event was created.
    GuildScheduledEventCreate(ScheduledEvent);
    /// A scheduled event was changed.
    GuildScheduledEventUpdate(ScheduledEvent);
    /// A scheduled event was deleted.
    GuildScheduledEventDelete(ScheduledEvent);
    /// A soundboard sound was created.
    GuildSoundboardSoundCreate(SoundboardSound);
    /// A soundboard sound was changed.
    GuildSoundboardSoundUpdate(SoundboardSound);
    /// An integration was added.
    IntegrationCreate(Integration);
    /// An integration was changed.
    IntegrationUpdate(Integration);
    /// A user ran a command, clicked a component or submitted a modal.
    InteractionCreate(Interaction);
    /// A message was sent.
    MessageCreate(Message);
    /// A message was edited.
    MessageUpdate(Message);
    /// A user's status changed.
    PresenceUpdate(Presence);
    /// A stage started.
    StageInstanceCreate(StageInstance);
    /// A stage was changed.
    StageInstanceUpdate(StageInstance);
    /// A stage ended.
    StageInstanceDelete(StageInstance);
    /// A subscription was created.
    SubscriptionCreate(Subscription);
    /// A subscription was changed.
    SubscriptionUpdate(Subscription);
    /// A subscription was deleted.
    SubscriptionDelete(Subscription);
    /// The bot's own user changed.
    UserUpdate(User);
    /// Someone joined, left or changed their state in a voice channel.
    VoiceStateUpdate(VoiceState);
    /// A message was sent in a lobby. Only sent over HTTP.
    LobbyMessageCreate(LobbyMessage);
    /// A message in a lobby was edited. Only sent over HTTP.
    LobbyMessageUpdate(LobbyMessage);
    /// A user of a game with the Social SDK sent a direct message. Only sent over HTTP.
    GameDirectMessageCreate(GameDirectMessage);
    /// Such a direct message was edited. Only sent over HTTP.
    GameDirectMessageUpdate(GameDirectMessage);
    /// Such a direct message was deleted. Only sent over HTTP.
    GameDirectMessageDelete(GameDirectMessage);
}

object! {
    /// The session started.
    pub struct Ready {
        pub v: u32,
        pub user: User,
        pub guilds: Vec<UnavailableGuild>,
        pub session_id: String,
        pub resume_gateway_url: String,
        /// Shard ID and shard count.
        pub shard: Option<[u32; 2]>,
        pub application: Application,
    }
}

object! {
    /// A guild that has not been sent yet or has an outage.
    pub struct UnavailableGuild {
        pub id: GuildId,
        pub unavailable: bool,
    }
}

object! {
    /// A dropped session was resumed and every missed event was sent.
    pub struct Resumed {}
}

object! {
    /// Auto moderation acted on something a user wrote.
    pub struct AutoModerationActionExecution {
        pub guild_id: GuildId,
        pub action: AutoModerationAction,
        pub rule_id: AutoModerationRuleId,
        pub rule_trigger_type: AutoModerationTrigger,
        pub user_id: UserId,
        pub channel_id: Option<ChannelId>,
        pub message_id: Option<MessageId>,
        pub alert_system_message_id: Option<MessageId>,
        pub content: String,
        pub matched_keyword: Option<String>,
        pub matched_content: Option<String>,
    }
}

object! {
    /// Answer to a channel info request.
    pub struct ChannelInfo {
        pub guild_id: GuildId,
        pub channels: Vec<ChannelInfoEntry>,
    }
}

object! {
    /// Short-lived data of one voice channel.
    pub struct ChannelInfoEntry {
        pub id: ChannelId,
        pub status: Option<String>,
        /// Unix seconds.
        pub voice_start_time: Option<i64>,
    }
}

object! {
    /// A message was pinned or unpinned.
    pub struct ChannelPinsUpdate {
        pub guild_id: Option<GuildId>,
        pub channel_id: ChannelId,
        pub last_pin_timestamp: Option<Timestamp>,
    }
}

object! {
    /// A voice channel's status text changed.
    pub struct VoiceChannelStatusUpdate {
        pub id: ChannelId,
        pub guild_id: GuildId,
        pub status: Option<String>,
    }
}

object! {
    /// A voice session started or ended.
    pub struct VoiceChannelStartTimeUpdate {
        pub id: ChannelId,
        pub guild_id: GuildId,
        /// Unix seconds.
        pub voice_start_time: Option<i64>,
    }
}

object! {
    /// The bot gained access to channels with threads.
    pub struct ThreadListSync {
        pub guild_id: GuildId,
        /// Empty if the whole guild was synced.
        pub channel_ids: Vec<ChannelId>,
        pub threads: Vec<Channel>,
        pub members: Vec<ThreadMember>,
    }
}

object! {
    /// People joined or left a thread.
    pub struct ThreadMembersUpdate {
        pub id: ChannelId,
        pub guild_id: GuildId,
        pub member_count: u32,
        pub added_members: Vec<ThreadMember>,
        pub removed_member_ids: Vec<UserId>,
    }
}

object! {
    /// The bot left a guild, or the guild has an outage.
    pub struct GuildDelete {
        pub id: GuildId,
        /// `true` for an outage. The bot is still a member then.
        pub unavailable: bool,
    }
}

object! {
    /// Someone was banned.
    pub struct GuildBanAdd {
        pub guild_id: GuildId,
        pub user: User,
    }
}

object! {
    /// Someone was unbanned.
    pub struct GuildBanRemove {
        pub guild_id: GuildId,
        pub user: User,
    }
}

object! {
    /// A guild's emoji changed. Holds all of them.
    pub struct GuildEmojisUpdate {
        pub guild_id: GuildId,
        pub emojis: Vec<Emoji>,
    }
}

object! {
    /// A guild's stickers changed. Holds all of them.
    pub struct GuildStickersUpdate {
        pub guild_id: GuildId,
        pub stickers: Vec<Sticker>,
    }
}

object! {
    /// A guild's integrations changed.
    pub struct GuildIntegrationsUpdate {
        pub guild_id: GuildId,
    }
}

object! {
    /// Someone left a guild or was removed.
    pub struct GuildMemberRemove {
        pub guild_id: GuildId,
        pub user: User,
    }
}

object! {
    /// Part of the answer to a member request.
    pub struct GuildMembersChunk {
        pub guild_id: GuildId,
        pub members: Vec<Member>,
        pub chunk_index: u32,
        pub chunk_count: u32,
        pub not_found: Vec<AnyId>,
        pub presences: Vec<Presence>,
        pub nonce: Option<String>,
    }
}

object! {
    /// A role was created.
    pub struct GuildRoleCreate {
        pub guild_id: GuildId,
        pub role: Role,
    }
}

object! {
    /// A role was changed.
    pub struct GuildRoleUpdate {
        pub guild_id: GuildId,
        pub role: Role,
    }
}

object! {
    /// A role was deleted.
    pub struct GuildRoleDelete {
        pub guild_id: GuildId,
        pub role_id: RoleId,
    }
}

object! {
    /// Someone is interested in a scheduled event.
    pub struct GuildScheduledEventUserAdd {
        pub guild_scheduled_event_id: ScheduledEventId,
        pub user_id: UserId,
        pub guild_id: GuildId,
    }
}

object! {
    /// Someone is no longer interested in a scheduled event.
    pub struct GuildScheduledEventUserRemove {
        pub guild_scheduled_event_id: ScheduledEventId,
        pub user_id: UserId,
        pub guild_id: GuildId,
    }
}

object! {
    /// A soundboard sound was deleted.
    pub struct GuildSoundboardSoundDelete {
        pub sound_id: SoundId,
        pub guild_id: GuildId,
    }
}

object! {
    /// Several soundboard sounds changed.
    pub struct GuildSoundboardSoundsUpdate {
        pub guild_id: GuildId,
        pub soundboard_sounds: Vec<SoundboardSound>,
    }
}

object! {
    /// Answer to a soundboard request.
    pub struct SoundboardSoundsReceived {
        pub guild_id: GuildId,
        pub soundboard_sounds: Vec<SoundboardSound>,
    }
}

object! {
    /// An integration was removed.
    pub struct IntegrationDelete {
        pub id: IntegrationId,
        pub guild_id: GuildId,
        pub application_id: Option<ApplicationId>,
    }
}

object! {
    /// An invite was created.
    pub struct InviteCreate {
        pub channel_id: ChannelId,
        pub code: String,
        pub created_at: Timestamp,
        pub guild_id: Option<GuildId>,
        pub inviter: Option<User>,
        /// Seconds until it expires, 0 for never.
        pub max_age: u32,
        /// How often it can be used, 0 for unlimited.
        pub max_uses: u32,
        pub target_type: Option<InviteTargetType>,
        pub target_user: Option<User>,
        pub target_application: Option<Application>,
        pub temporary: bool,
        pub uses: u32,
        pub expires_at: Option<Timestamp>,
        pub role_ids: Vec<RoleId>,
    }
}

object! {
    /// An invite was deleted.
    pub struct InviteDelete {
        pub channel_id: ChannelId,
        pub guild_id: Option<GuildId>,
        pub code: String,
    }
}

object! {
    /// A message was deleted.
    pub struct MessageDelete {
        pub id: MessageId,
        pub channel_id: ChannelId,
        pub guild_id: Option<GuildId>,
    }
}

object! {
    /// Several messages were deleted at once.
    pub struct MessageDeleteBulk {
        pub ids: Vec<MessageId>,
        pub channel_id: ChannelId,
        pub guild_id: Option<GuildId>,
    }
}

object! {
    /// Someone reacted to a message.
    pub struct MessageReactionAdd {
        pub user_id: UserId,
        pub channel_id: ChannelId,
        pub message_id: MessageId,
        pub guild_id: Option<GuildId>,
        pub member: Option<Member>,
        pub emoji: PartialEmoji,
        pub message_author_id: Option<UserId>,
        /// Whether it is a super reaction.
        pub burst: bool,
        /// Colors as `#rrggbb`.
        pub burst_colors: Vec<String>,
        #[serde(rename = "type")]
        pub kind: ReactionType,
    }
}

object! {
    /// Someone removed a reaction.
    pub struct MessageReactionRemove {
        pub user_id: UserId,
        pub channel_id: ChannelId,
        pub message_id: MessageId,
        pub guild_id: Option<GuildId>,
        pub emoji: PartialEmoji,
        pub burst: bool,
        #[serde(rename = "type")]
        pub kind: ReactionType,
    }
}

object! {
    /// All reactions were removed from a message.
    pub struct MessageReactionRemoveAll {
        pub channel_id: ChannelId,
        pub message_id: MessageId,
        pub guild_id: Option<GuildId>,
    }
}

object! {
    /// All reactions with one emoji were removed from a message.
    pub struct MessageReactionRemoveEmoji {
        pub channel_id: ChannelId,
        pub guild_id: Option<GuildId>,
        pub message_id: MessageId,
        pub emoji: PartialEmoji,
    }
}

object! {
    /// Someone voted in a poll.
    pub struct MessagePollVoteAdd {
        pub user_id: UserId,
        pub channel_id: ChannelId,
        pub message_id: MessageId,
        pub guild_id: Option<GuildId>,
        pub answer_id: u32,
    }
}

object! {
    /// Someone took back a vote.
    pub struct MessagePollVoteRemove {
        pub user_id: UserId,
        pub channel_id: ChannelId,
        pub message_id: MessageId,
        pub guild_id: Option<GuildId>,
        pub answer_id: u32,
    }
}

object! {
    /// A gateway command was refused because of a rate limit.
    pub struct RateLimited {
        pub opcode: u8,
        /// Seconds to wait.
        pub retry_after: f64,
        pub meta: RateLimitedMeta,
    }
}

object! {
    /// What a [`RateLimited`] command was about.
    pub struct RateLimitedMeta {
        pub guild_id: Option<GuildId>,
        pub nonce: Option<String>,
    }
}

object! {
    /// Someone started typing.
    pub struct TypingStart {
        pub channel_id: ChannelId,
        pub guild_id: Option<GuildId>,
        pub user_id: UserId,
        /// Unix seconds.
        pub timestamp: i64,
        pub member: Option<Member>,
    }
}

int_enum! {
    /// How a voice channel effect is animated.
    pub enum EffectAnimation {
        Premium = 0,
        Basic = 1,
    }
}

object! {
    /// Someone sent an emoji reaction or soundboard sound in a voice channel.
    pub struct VoiceChannelEffectSend {
        pub channel_id: ChannelId,
        pub guild_id: GuildId,
        pub user_id: UserId,
        pub emoji: Option<PartialEmoji>,
        pub animation_type: Option<EffectAnimation>,
        pub animation_id: Option<u64>,
        pub sound_id: Option<SoundId>,
        pub sound_volume: Option<f64>,
    }
}

object! {
    /// The voice server for a guild was assigned or changed.
    pub struct VoiceServerUpdate {
        pub token: Secret,
        pub guild_id: GuildId,
        /// `None` while Discord looks for a new server.
        pub endpoint: Option<String>,
    }
}

object! {
    /// A channel's webhooks changed.
    pub struct WebhooksUpdate {
        pub guild_id: GuildId,
        pub channel_id: ChannelId,
    }
}

object! {
    /// Someone added the application to a guild or to their account. Only sent over HTTP.
    pub struct ApplicationAuthorized {
        /// `None` if the user only logged in with OAuth2.
        pub integration_type: Option<InstallationKind>,
        pub user: User,
        pub scopes: Vec<OAuth2Scope>,
        /// Set if it was added to a guild.
        pub guild: Option<Box<Guild>>,
    }
}

object! {
    /// Someone took their authorization back. Tokens for this user no longer work. Only sent over HTTP.
    pub struct ApplicationDeauthorized {
        pub user: User,
    }
}

object! {
    /// A message in a lobby was deleted. Only sent over HTTP.
    pub struct LobbyMessageDelete {
        pub id: MessageId,
        pub lobby_id: LobbyId,
    }
}

/// A direct message during a session of the Social SDK. It dereferences to the [`Message`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct GameDirectMessage {
    /// The message.
    #[serde(flatten)]
    pub message: Message,
    /// The channel with its recipients.
    pub channel: Option<Box<Channel>>,
    /// Who it is for.
    pub recipient_id: Option<UserId>,
    /// The lobby, for messages in a linked channel.
    pub lobby_id: Option<LobbyId>,
}

impl<'de> Deserialize<'de> for GameDirectMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Rest {
            channel: Option<Box<Channel>>,
            recipient_id: Option<UserId>,
            lobby_id: Option<LobbyId>,
        }
        // Components need the JSON as it is, which `flatten` does not hand over.
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        let message = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        let Rest { channel, recipient_id, lobby_id } = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        Ok(Self { message, channel, recipient_id, lobby_id })
    }
}

impl Deref for GameDirectMessage {
    type Target = Message;

    fn deref(&self) -> &Message {
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for &kind in EventKind::ALL {
            assert_eq!(EventKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(EventKind::from_name("SOMETHING_NEW"), None);
    }

    #[test]
    fn direct_messages_of_games_may_have_components() {
        let json = r#"{"id":"1","channel_id":"2","components":[{"type":10,"content":"Hi"}],"lobby_id":"3"}"#;
        let message: GameDirectMessage = serde_json::from_str(json).unwrap();
        assert_eq!((message.components.len(), message.lobby_id), (1, Some(LobbyId::new(3))));
    }
}

// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord audit log event.
pub enum AuditLogEvent {
    GuildUpdate = 1,
    ChannelCreate = 10,
    ChannelUpdate = 11,
    ChannelDelete = 12,
    ChannelOverwriteCreate = 13,
    ChannelOverwriteUpdate = 14,
    ChannelOverwriteDelete = 15,
    ChannelPositionUpdate = 16,
    MemberKick = 20,
    MemberPrune = 21,
    MemberBanAdd = 22,
    MemberBanRemove = 23,
    MemberUpdate = 24,
    MemberRoleUpdate = 25,
    MemberMove = 26,
    MemberDisconnect = 27,
    BotAdd = 28,
    RoleCreate = 30,
    RoleUpdate = 31,
    RoleDelete = 32,
    RolePositionUpdate = 33,
    InviteCreate = 40,
    InviteUpdate = 41,
    InviteDelete = 42,
    WebhookCreate = 50,
    WebhookUpdate = 51,
    WebhookDelete = 52,
    EmojiCreate = 60,
    EmojiUpdate = 61,
    EmojiDelete = 62,
    MessageDelete = 72,
    MessageBulkDelete = 73,
    MessagePin = 74,
    MessageUnpin = 75,
    IntegrationCreate = 80,
    IntegrationUpdate = 81,
    IntegrationDelete = 82,
    StageInstanceCreate = 83,
    StageInstanceUpdate = 84,
    StageInstanceDelete = 85,
    StickerCreate = 90,
    StickerUpdate = 91,
    StickerDelete = 92,
    GuildScheduledEventCreate = 100,
    GuildScheduledEventUpdate = 101,
    GuildScheduledEventDelete = 102,
    ThreadCreate = 110,
    ThreadUpdate = 111,
    ThreadDelete = 112,
    ApplicationCommandPermissionUpdate = 121,
    SoundboardSoundCreate = 130,
    SoundboardSoundUpdate = 131,
    SoundboardSoundDelete = 132,
    AutoModerationRuleCreate = 140,
    AutoModerationRuleUpdate = 141,
    AutoModerationRuleDelete = 142,
    AutoModerationBlockMessage = 143,
    AutoModerationFlagToChannel = 144,
    AutoModerationUserCommDisabled = 145,
    AutoModerationQuarantineUser = 146,
    CreatorMonetizationRequestCreated = 150,
    CreatorMonetizationTermsAccepted = 151,
    OnboardingPromptCreate = 163,
    OnboardingPromptUpdate = 164,
    OnboardingPromptDelete = 165,
    OnboardingCreate = 166,
    OnboardingUpdate = 167,
    GuildHomeFeatureItem = 171,
    GuildHomeRemoveItem = 172,
    HarmfulLinksBlockedMessage = 180,
    HomeSettingsCreate = 190,
    HomeSettingsUpdate = 191,
    VoiceChannelStatusCreate = 192,
    VoiceChannelStatusDelete = 193,
    GuildScheduledEventExceptionCreate = 200,
    GuildScheduledEventExceptionUpdate = 201,
    GuildScheduledEventExceptionDelete = 202,
    GuildProfileUpdate = 211,
}
}

int_enum! {
/// Discord auto moderation trigger.
pub enum AutoModerationTrigger {
    Keyword = 1,
    MlSpam = 3,
    DefaultKeywordList = 4,
    MentionSpam = 5,
    UserProfile = 6,
}
}

int_enum! {
/// Discord auto moderation event.
pub enum AutoModerationEvent {
    MessageSend = 1,
    GuildMemberJoinOrUpdate = 2,
}
}

int_enum! {
/// Discord auto moderation action type.
pub enum AutoModerationActionType {
    BlockMessage = 1,
    FlagToChannel = 2,
    UserCommunicationDisabled = 3,
    QuarantineUser = 4,
}
}

int_enum! {
/// Discord keyword preset.
pub enum KeywordPreset {
    Profanity = 1,
    SexualContent = 2,
    Slurs = 3,
}
}

object! {
/// Discord audit log object.
pub struct AuditLog {
    pub audit_log_entries: Vec<AuditLogEntry>,
    pub users: Vec<User>,
    pub integrations: Vec<Integration>,
    pub webhooks: Vec<Webhook>,
    pub guild_scheduled_events: Vec<ScheduledEvent>,
    pub threads: Vec<Channel>,
    pub application_commands: Vec<ApplicationCommand>,
    pub auto_moderation_rules: Vec<AutoModerationRule>,
}
}

object! {
/// Discord audit log entry object.
pub struct AuditLogEntry {
    pub id: AuditLogEntryId,
    pub action_type: AuditLogEvent,
    pub user_id: Option<UserId>,
    pub target_id: Option<AnyId>,
    pub changes: Vec<AuditLogChange>,
    pub options: HashMap<String, String>,
    pub reason: Option<String>,
    /// Guild it belongs to. Only set on gateway events.
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord audit log change object.
pub struct AuditLogChange {
    pub key: Option<String>,
    pub new_value: Option<serde_json::Value>,
    pub old_value: Option<serde_json::Value>,
}
}

object! {
/// Discord auto moderation rule object.
pub struct AutoModerationRule {
    pub id: AutoModerationRuleId,
    pub guild_id: GuildId,
    pub creator_id: UserId,
    pub name: String,
    pub event_type: AutoModerationEvent,
    pub actions: Vec<AutoModerationAction>,
    pub trigger_type: AutoModerationTrigger,
    pub enabled: bool,
    pub exempt_roles: Vec<RoleId>,
    pub exempt_channels: Vec<ChannelId>,
    pub trigger_metadata: TriggerMetadata,
}
}

object! {
/// Discord trigger metadata object.
pub struct TriggerMetadata {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keyword_filter: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regex_patterns: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow_list: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<KeywordPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention_total_limit: Option<u32>,
    pub mention_raid_protection_enabled: bool,
}
}

object! {
/// Discord auto moderation action object.
pub struct AutoModerationAction {
    #[serde(rename = "type")]
    pub kind: AutoModerationActionType,
    pub metadata: ActionMetadata,
}
}

object! {
/// Discord action metadata object.
pub struct ActionMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
}
}

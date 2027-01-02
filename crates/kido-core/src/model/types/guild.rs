// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

string_enum! {
/// Discord guild feature.
pub enum GuildFeature {
    AnimatedBanner = "ANIMATED_BANNER",
    AnimatedIcon = "ANIMATED_ICON",
    ApplicationCommandPermissionsV2 = "APPLICATION_COMMAND_PERMISSIONS_V2",
    AutoModeration = "AUTO_MODERATION",
    Banner = "BANNER",
    Community = "COMMUNITY",
    CreatorMonetizableProvisional = "CREATOR_MONETIZABLE_PROVISIONAL",
    CreatorStorePage = "CREATOR_STORE_PAGE",
    DeveloperSupportServer = "DEVELOPER_SUPPORT_SERVER",
    Discoverable = "DISCOVERABLE",
    Featurable = "FEATURABLE",
    InvitesDisabled = "INVITES_DISABLED",
    InviteSplash = "INVITE_SPLASH",
    MemberVerificationGateEnabled = "MEMBER_VERIFICATION_GATE_ENABLED",
    MoreStickers = "MORE_STICKERS",
    News = "NEWS",
    Partnered = "PARTNERED",
    PreviewEnabled = "PREVIEW_ENABLED",
    RaidAlertsDisabled = "RAID_ALERTS_DISABLED",
    PruneRequiresAdmin = "PRUNE_REQUIRES_ADMIN",
    RoleIcons = "ROLE_ICONS",
    RoleSubscriptionsAvailableForPurchase = "ROLE_SUBSCRIPTIONS_AVAILABLE_FOR_PURCHASE",
    RoleSubscriptionsEnabled = "ROLE_SUBSCRIPTIONS_ENABLED",
    TicketedEventsEnabled = "TICKETED_EVENTS_ENABLED",
    VanityUrl = "VANITY_URL",
    Verified = "VERIFIED",
    VipRegions = "VIP_REGIONS",
    WelcomeScreenEnabled = "WELCOME_SCREEN_ENABLED",
    OfficialGameGuild = "OFFICIAL_GAME_GUILD",
}
}

int_enum! {
/// Discord verification level.
pub enum VerificationLevel {
    None = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    VeryHigh = 4,
}
}

int_enum! {
/// Discord notification level.
pub enum NotificationLevel {
    AllMessages = 0,
    OnlyMentions = 1,
}
}

int_enum! {
/// Discord mfa level.
pub enum MfaLevel {
    None = 0,
    Elevated = 1,
}
}

int_enum! {
/// Discord explicit content filter.
pub enum ExplicitContentFilter {
    Disabled = 0,
    MembersWithoutRoles = 1,
    AllMembers = 2,
}
}

int_enum! {
/// Discord premium tier.
pub enum PremiumTier {
    None = 0,
    Tier1 = 1,
    Tier2 = 2,
    Tier3 = 3,
}
}

int_enum! {
/// Discord nsfw level.
pub enum NsfwLevel {
    Default = 0,
    Explicit = 1,
    Safe = 2,
    AgeRestricted = 3,
}
}

int_enum! {
/// Discord afk timeout.
pub enum AfkTimeout {
    OneMinute = 60,
    FiveMinutes = 300,
    FifteenMinutes = 900,
    ThirtyMinutes = 1800,
    OneHour = 3600,
}
}

int_enum! {
/// Discord onboarding mode.
pub enum OnboardingMode {
    OnboardingDefault = 0,
    OnboardingAdvanced = 1,
}
}

int_enum! {
/// Discord onboarding prompt type.
pub enum OnboardingPromptType {
    MultipleChoice = 0,
    Dropdown = 1,
}
}

string_enum! {
/// Discord widget style.
pub enum WidgetStyle {
    Shield = "shield",
    Banner1 = "banner1",
    Banner2 = "banner2",
    Banner3 = "banner3",
    Banner4 = "banner4",
}
}

int_enum! {
/// Discord new member action type.
pub enum NewMemberActionType {
    View = 0,
    Talk = 1,
}
}

string_enum! {
/// Discord join request status.
pub enum JoinRequestStatus {
    Started = "STARTED",
    Submitted = "SUBMITTED",
    Rejected = "REJECTED",
    Approved = "APPROVED",
}
}

string_enum! {
/// Discord join request field type.
pub enum JoinRequestFieldType {
    Terms = "TERMS",
    TextInput = "TEXT_INPUT",
    Paragraph = "PARAGRAPH",
    MultipleChoice = "MULTIPLE_CHOICE",
}
}

string_enum! {
/// Discord integration type.
pub enum IntegrationType {
    Discord = "discord",
    Twitch = "twitch",
    Youtube = "youtube",
    GuildSubscription = "guild_subscription",
}
}

int_enum! {
/// Discord expire behavior.
pub enum ExpireBehavior {
    RemoveRole = 0,
    Kick = 1,
}
}

int_enum! {
/// Discord expire grace period.
pub enum ExpireGracePeriod {
    OneDay = 1,
    ThreeDays = 3,
    SevenDays = 7,
    FourteenDays = 14,
    ThirtyDays = 30,
}
}

int_enum! {
/// Discord webhook type.
pub enum WebhookType {
    GuildIncoming = 1,
    ChannelFollower = 2,
    ApplicationIncoming = 3,
}
}

int_enum! {
/// Discord invite type.
pub enum InviteType {
    Guild = 0,
    GroupDm = 1,
    Friend = 2,
}
}

int_enum! {
/// Discord invite target type.
pub enum InviteTargetType {
    Stream = 1,
    EmbeddedApplication = 2,
    RoleSubscriptionsPurchase = 3,
}
}

int_enum! {
/// Discord invite job status.
pub enum InviteJobStatus {
    Unspecified = 0,
    Processing = 1,
    Completed = 2,
    Failed = 3,
}
}

object! {
/// A guild. The fields after `approximate_presence_count` are only set on `GUILD_CREATE`.
pub struct Guild {
    pub id: GuildId,
    pub name: String,
    pub icon: Option<ImageHash>,
    pub description: Option<String>,
    pub home_header: Option<ImageHash>,
    pub splash: Option<ImageHash>,
    pub discovery_splash: Option<ImageHash>,
    pub features: Vec<GuildFeature>,
    pub banner: Option<ImageHash>,
    pub owner_id: UserId,
    pub application_id: Option<ApplicationId>,
    pub region: Option<String>,
    pub afk_channel_id: Option<ChannelId>,
    pub afk_timeout: AfkTimeout,
    pub system_channel_id: Option<ChannelId>,
    pub system_channel_flags: SystemChannelFlags,
    pub widget_enabled: bool,
    pub widget_channel_id: Option<ChannelId>,
    pub verification_level: VerificationLevel,
    pub roles: Vec<Role>,
    pub default_message_notifications: NotificationLevel,
    pub mfa_level: MfaLevel,
    pub explicit_content_filter: ExplicitContentFilter,
    pub max_presences: Option<u32>,
    pub max_members: u32,
    pub max_stage_video_channel_users: u32,
    pub max_video_channel_users: u32,
    pub vanity_url_code: Option<String>,
    pub premium_tier: PremiumTier,
    pub premium_subscription_count: u32,
    pub preferred_locale: Locale,
    pub rules_channel_id: Option<ChannelId>,
    pub safety_alerts_channel_id: Option<ChannelId>,
    pub public_updates_channel_id: Option<ChannelId>,
    pub premium_progress_bar_enabled: bool,
    pub premium_progress_bar_enabled_user_updated_at: Option<Timestamp>,
    pub nsfw: bool,
    pub nsfw_level: NsfwLevel,
    pub emojis: Vec<Emoji>,
    pub stickers: Vec<Sticker>,
    pub incidents_data: Option<GuildIncidents>,
    pub approximate_member_count: Option<u32>,
    pub approximate_presence_count: Option<u32>,
    /// When the bot joined.
    pub joined_at: Option<Timestamp>,
    /// Whether offline members are left out.
    pub large: bool,
    /// Whether the guild has an outage. Only `id` is set then.
    pub unavailable: bool,
    /// Number of members.
    pub member_count: Option<u32>,
    /// Who is in a voice channel. `guild_id` is not set.
    pub voice_states: Vec<VoiceState>,
    /// Members, incomplete for large guilds.
    pub members: Vec<Member>,
    /// Channels.
    pub channels: Vec<Channel>,
    /// Active threads the bot can see.
    pub threads: Vec<Channel>,
    /// Presences of the members.
    pub presences: Vec<presence::Presence>,
    /// Running stages.
    pub stage_instances: Vec<StageInstance>,
    /// Scheduled events.
    pub guild_scheduled_events: Vec<ScheduledEvent>,
    /// Soundboard sounds.
    pub soundboard_sounds: Vec<SoundboardSound>,
}
}

object! {
/// Discord guild incidents object.
pub struct GuildIncidents {
    pub invites_disabled_until: Option<Timestamp>,
    pub dms_disabled_until: Option<Timestamp>,
}
}

object! {
/// A user's membership in a guild. `user` is missing on messages and in resolved data.
pub struct Member {
    pub avatar: Option<ImageHash>,
    pub avatar_decoration_data: Option<Box<AvatarDecoration>>,
    pub banner: Option<ImageHash>,
    pub communication_disabled_until: Option<Timestamp>,
    pub flags: MemberFlags,
    pub joined_at: Option<Timestamp>,
    pub nick: Option<String>,
    pub pending: bool,
    pub premium_since: Option<Timestamp>,
    pub roles: Vec<RoleId>,
    pub collectibles: Option<Box<Collectibles>>,
    pub user: Option<Arc<User>>,
    pub mute: bool,
    pub deaf: bool,
    pub permissions: Option<Permissions>,
    /// Guild of the member. Only set on gateway events.
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord role object.
pub struct Role {
    pub id: RoleId,
    pub name: String,
    pub permissions: Permissions,
    pub position: i32,
    pub color: u32,
    pub colors: RoleColors,
    pub hoist: bool,
    pub managed: bool,
    pub mentionable: bool,
    pub icon: Option<ImageHash>,
    pub unicode_emoji: Option<String>,
    pub tags: Option<RoleTags>,
    pub flags: RoleFlags,
}
}

object! {
/// Discord role colors object.
pub struct RoleColors {
    pub primary_color: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tertiary_color: Option<u32>,
}
}

object! {
/// Discord role tags object.
pub struct RoleTags {
    #[serde(skip_serializing_if = "Present::is_unset")]
    pub premium_subscriber: Present,
    pub bot_id: Option<UserId>,
    pub integration_id: Option<IntegrationId>,
    pub subscription_listing_id: Option<AnyId>,
    #[serde(skip_serializing_if = "Present::is_unset")]
    pub available_for_purchase: Present,
    #[serde(skip_serializing_if = "Present::is_unset")]
    pub guild_connections: Present,
}
}

object! {
/// Discord guild preview object.
pub struct GuildPreview {
    pub id: GuildId,
    pub name: String,
    pub icon: Option<ImageHash>,
    pub description: Option<String>,
    pub home_header: Option<ImageHash>,
    pub splash: Option<ImageHash>,
    pub discovery_splash: Option<ImageHash>,
    pub features: Vec<GuildFeature>,
    pub approximate_member_count: u32,
    pub approximate_presence_count: u32,
    pub emojis: Vec<Emoji>,
    pub stickers: Vec<Sticker>,
}
}

object! {
/// A guild as listed for the current user.
pub struct UserGuild {
    pub id: GuildId,
    pub name: String,
    pub icon: Option<ImageHash>,
    pub banner: Option<ImageHash>,
    pub owner: bool,
    pub permissions: Permissions,
    pub features: Vec<GuildFeature>,
    pub approximate_member_count: Option<u32>,
    pub approximate_presence_count: Option<u32>,
}
}

object! {
/// Discord ban object.
pub struct Ban {
    pub user: User,
    pub reason: Option<String>,
}
}

object! {
/// Discord bulk ban object.
pub struct BulkBan {
    pub banned_users: Vec<UserId>,
    pub failed_users: Vec<UserId>,
}
}

object! {
/// Discord prune object.
pub struct Prune {
    pub pruned: Option<u32>,
}
}

object! {
/// Discord vanity url object.
pub struct VanityUrl {
    pub code: Option<String>,
    pub uses: u32,
    pub error: Option<VanityUrlError>,
}
}

object! {
/// Discord vanity url error object.
pub struct VanityUrlError {
    pub message: String,
    pub code: u32,
}
}

object! {
/// Discord welcome screen object.
pub struct WelcomeScreen {
    pub description: Option<String>,
    pub welcome_channels: Vec<WelcomeChannel>,
}
}

object! {
/// Discord welcome channel object.
pub struct WelcomeChannel {
    pub channel_id: ChannelId,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<EmojiId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_name: Option<String>,
}
}

object! {
/// Discord onboarding object.
pub struct Onboarding {
    pub guild_id: GuildId,
    pub prompts: Vec<OnboardingPrompt>,
    pub default_channel_ids: Vec<ChannelId>,
    pub enabled: bool,
    pub mode: OnboardingMode,
}
}

object! {
/// Discord onboarding prompt object.
pub struct OnboardingPrompt {
    pub id: AnyId,
    pub title: String,
    pub options: Vec<OnboardingOption>,
    pub single_select: bool,
    pub required: bool,
    pub in_onboarding: bool,
    #[serde(rename = "type")]
    pub kind: OnboardingPromptType,
}
}

object! {
/// Discord onboarding option object.
pub struct OnboardingOption {
    pub id: AnyId,
    pub title: String,
    pub description: String,
    pub emoji: PartialEmoji,
    pub role_ids: Vec<RoleId>,
    pub channel_ids: Vec<ChannelId>,
}
}

object! {
/// Discord onboarding prompt update object.
pub struct OnboardingPromptUpdate {
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OnboardingOptionUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_select: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_onboarding: Option<bool>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<OnboardingPromptType>,
    pub id: AnyId,
}
}

object! {
/// Discord onboarding option update object.
pub struct OnboardingOptionUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<AnyId>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<EmojiId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_animated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_ids: Option<Vec<RoleId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_ids: Option<Vec<ChannelId>>,
}
}

object! {
/// Discord widget object.
pub struct Widget {
    pub id: GuildId,
    pub name: String,
    pub instant_invite: Option<String>,
    pub channels: Vec<WidgetChannel>,
    pub members: Vec<WidgetMember>,
    pub presence_count: u32,
}
}

object! {
/// Discord widget member object.
pub struct WidgetMember {
    pub id: String,
    pub username: String,
    pub discriminator: String,
    pub avatar: Option<ImageHash>,
    pub status: String,
    pub avatar_url: String,
    pub activity: Option<WidgetActivity>,
    pub deaf: bool,
    pub mute: bool,
    pub self_deaf: bool,
    pub self_mute: bool,
    pub suppress: bool,
    pub channel_id: Option<ChannelId>,
}
}

object! {
/// Discord widget channel object.
pub struct WidgetChannel {
    pub id: ChannelId,
    pub name: String,
    pub position: i32,
}
}

object! {
/// Discord widget activity object.
pub struct WidgetActivity {
    pub name: String,
}
}

object! {
/// Discord widget settings object.
pub struct WidgetSettings {
    pub enabled: bool,
    pub channel_id: Option<ChannelId>,
}
}

object! {
/// Discord home settings object.
pub struct HomeSettings {
    pub guild_id: GuildId,
    pub enabled: bool,
    pub welcome_message: Option<WelcomeMessage>,
    pub new_member_actions: Vec<NewMemberAction>,
    pub resource_channels: Vec<ResourceChannel>,
}
}

object! {
/// Discord welcome message object.
pub struct WelcomeMessage {
    pub author_ids: Vec<UserId>,
    pub message: String,
}
}

object! {
/// Discord new member action object.
pub struct NewMemberAction {
    pub channel_id: ChannelId,
    pub action_type: NewMemberActionType,
    pub title: String,
    pub description: String,
    pub emoji: Option<PartialEmoji>,
    pub icon: Option<ImageHash>,
}
}

object! {
/// Discord resource channel object.
pub struct ResourceChannel {
    pub channel_id: ChannelId,
    pub title: String,
    pub emoji: Option<PartialEmoji>,
    pub icon: Option<ImageHash>,
    pub description: String,
}
}

object! {
/// Discord join request object.
pub struct JoinRequest {
    pub id: JoinRequestId,
    pub created_at: Timestamp,
    pub reviewed_at: Option<Timestamp>,
    pub application_status: Option<JoinRequestStatus>,
    pub rejection_reason: Option<String>,
    pub guild_id: GuildId,
    pub user_id: UserId,
    pub user: Option<User>,
    pub form_responses: Option<Vec<JoinRequestField>>,
    pub actioned_by_user: Option<User>,
}
}

object! {
/// Discord join requests object.
pub struct JoinRequests {
    pub total: Option<u32>,
    pub guild_join_requests: Vec<JoinRequest>,
}
}

object! {
/// Discord join request field object.
pub struct JoinRequestField {
    pub field_type: String,
    pub label: Option<String>,
    pub description: Option<String>,
    pub required: bool,
    pub placeholder: Option<String>,
    pub response: Option<serde_json::Value>,
    pub values: Vec<String>,
    pub choices: Vec<String>,
}
}

object! {
/// Discord integration object.
pub struct Integration {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: Option<String>,
    pub account: IntegrationAccount,
    pub enabled: bool,
    pub id: IntegrationId,
    pub application: Option<Application>,
    pub scopes: Vec<String>,
    pub user: Option<User>,
    pub revoked: bool,
    pub expire_behavior: Option<ExpireBehavior>,
    pub expire_grace_period: Option<ExpireGracePeriod>,
    pub subscriber_count: Option<u32>,
    pub synced_at: Option<Timestamp>,
    pub role_id: Option<RoleId>,
    pub syncing: bool,
    pub enable_emoticons: bool,
    pub application_id: Option<ApplicationId>,
    /// Guild it belongs to. Only set on gateway events.
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord integration account object.
pub struct IntegrationAccount {
    pub id: String,
    pub name: Option<String>,
}
}

object! {
/// Discord invite object.
pub struct Invite {
    #[serde(rename = "type")]
    pub kind: InviteType,
    pub code: String,
    pub inviter: Option<User>,
    pub max_age: Option<u32>,
    pub created_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub is_contact: bool,
    pub flags: Option<InviteFlags>,
    pub guild: Option<InviteGuild>,
    pub guild_id: Option<GuildId>,
    pub channel: Option<InviteChannel>,
    pub target_type: Option<InviteTargetType>,
    pub target_user: Option<User>,
    pub target_application: Option<Box<Application>>,
    pub guild_scheduled_event: Option<Box<ScheduledEvent>>,
    pub target_channel_id: Option<ChannelId>,
    pub target_message_id: Option<MessageId>,
    pub uses: Option<u32>,
    pub max_uses: Option<u32>,
    pub temporary: bool,
    pub approximate_member_count: Option<u32>,
    pub approximate_presence_count: Option<u32>,
    pub is_nickname_changeable: bool,
    pub roles: Option<Vec<InviteRole>>,
    pub friends_count: Option<u32>,
}
}

object! {
/// Discord invite guild object.
pub struct InviteGuild {
    pub id: GuildId,
    pub name: String,
    pub splash: Option<ImageHash>,
    pub banner: Option<ImageHash>,
    pub description: Option<String>,
    pub icon: Option<ImageHash>,
    pub features: Vec<GuildFeature>,
    pub verification_level: Option<VerificationLevel>,
    pub vanity_url_code: Option<String>,
    pub nsfw_level: Option<NsfwLevel>,
    pub nsfw: Option<bool>,
    pub premium_subscription_count: u32,
}
}

object! {
/// Discord invite channel object.
pub struct InviteChannel {
    pub id: ChannelId,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    pub name: Option<String>,
    pub icon: Option<ImageHash>,
    pub nsfw: bool,
    pub recipients: Vec<InviteRecipient>,
}
}

object! {
/// Discord invite role object.
pub struct InviteRole {
    pub id: RoleId,
    pub name: String,
    pub position: i32,
    pub color: u32,
    pub colors: RoleColors,
    pub icon: Option<ImageHash>,
    pub unicode_emoji: Option<String>,
    pub permissions: Option<Permissions>,
}
}

object! {
/// Discord invite target job object.
pub struct InviteTargetJob {
    pub status: InviteJobStatus,
    pub total_users: u32,
    pub processed_users: u32,
    pub created_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub error_message: Option<String>,
}
}

object! {
/// Discord template object.
pub struct Template {
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    pub usage_count: u32,
    pub creator_id: UserId,
    pub creator: Option<User>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub source_guild_id: GuildId,
    pub serialized_source_guild: GuildSnapshot,
    pub is_dirty: Option<bool>,
}
}

object! {
/// Discord guild snapshot object.
pub struct GuildSnapshot {
    pub name: String,
    pub description: Option<String>,
    pub region: Option<String>,
    pub verification_level: VerificationLevel,
    pub default_message_notifications: NotificationLevel,
    pub explicit_content_filter: ExplicitContentFilter,
    pub preferred_locale: Locale,
    pub afk_channel_id: Option<ChannelId>,
    pub afk_timeout: u32,
    pub system_channel_id: Option<ChannelId>,
    pub system_channel_flags: SystemChannelFlags,
    pub roles: Vec<SnapshotRole>,
    pub channels: Vec<SnapshotChannel>,
}
}

object! {
/// Discord snapshot role object.
pub struct SnapshotRole {
    pub id: AnyId,
    pub name: String,
    pub permissions: Permissions,
    pub color: u32,
    pub colors: Option<RoleColors>,
    pub hoist: bool,
    pub mentionable: bool,
    pub icon: Option<ImageHash>,
    pub unicode_emoji: Option<String>,
}
}

object! {
/// Discord snapshot channel object.
pub struct SnapshotChannel {
    pub id: Option<AnyId>,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    pub name: Option<String>,
    pub position: Option<i32>,
    pub topic: Option<String>,
    pub bitrate: u32,
    pub user_limit: u32,
    pub nsfw: bool,
    pub rate_limit_per_user: u32,
    pub parent_id: Option<ChannelId>,
    pub default_auto_archive_duration: Option<AutoArchiveDuration>,
    pub permission_overwrites: Vec<PermissionOverwrite>,
    pub available_tags: Option<Vec<SnapshotTag>>,
    pub template: String,
    pub default_reaction_emoji: Option<DefaultReaction>,
    pub default_thread_rate_limit_per_user: Option<u32>,
    pub default_sort_order: Option<ForumSortOrder>,
    pub default_forum_layout: Option<ForumLayout>,
    pub default_tag_setting: Option<ThreadTagSetting>,
    pub theme_color: Option<u32>,
}
}

object! {
/// Discord snapshot tag object.
pub struct SnapshotTag {
    pub id: Option<AnyId>,
    pub name: String,
    pub emoji_id: Option<EmojiId>,
    pub emoji_name: Option<String>,
    pub moderated: Option<bool>,
}
}

object! {
/// Discord voice state object.
pub struct VoiceState {
    pub channel_id: Option<ChannelId>,
    pub deaf: bool,
    pub guild_id: Option<GuildId>,
    pub member: Option<Box<Member>>,
    pub mute: bool,
    pub request_to_speak_timestamp: Option<Timestamp>,
    pub suppress: bool,
    pub self_stream: Option<bool>,
    pub self_deaf: bool,
    pub self_mute: bool,
    pub self_video: bool,
    pub session_id: String,
    pub user_id: UserId,
}
}

object! {
/// Discord voice region object.
pub struct VoiceRegion {
    pub id: String,
    pub name: String,
    pub custom: bool,
    pub deprecated: bool,
    pub optimal: bool,
}
}

object! {
/// Discord webhook object.
pub struct Webhook {
    pub application_id: Option<ApplicationId>,
    pub avatar: Option<ImageHash>,
    pub channel_id: Option<ChannelId>,
    pub guild_id: Option<GuildId>,
    pub id: WebhookId,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: WebhookType,
    pub user: Option<User>,
    pub token: Option<Secret>,
    pub url: Option<String>,
    pub source_guild: Option<WebhookSourceGuild>,
    pub source_channel: Option<WebhookSourceChannel>,
}
}

object! {
/// Discord webhook source guild object.
pub struct WebhookSourceGuild {
    pub id: GuildId,
    pub icon: Option<ImageHash>,
    pub name: String,
}
}

object! {
/// Discord webhook source channel object.
pub struct WebhookSourceChannel {
    pub id: ChannelId,
    pub name: String,
}
}

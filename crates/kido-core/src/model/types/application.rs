// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

string_enum! {
/// Discord oauth2 scope.
pub enum OAuth2Scope {
    Identify = "identify",
    Email = "email",
    Connections = "connections",
    Guilds = "guilds",
    GuildsJoin = "guilds.join",
    GuildsMembersRead = "guilds.members.read",
    GdmJoin = "gdm.join",
    Bot = "bot",
    Rpc = "rpc",
    RpcNotificationsRead = "rpc.notifications.read",
    RpcVoiceRead = "rpc.voice.read",
    RpcVoiceWrite = "rpc.voice.write",
    RpcVideoRead = "rpc.video.read",
    RpcVideoWrite = "rpc.video.write",
    RpcScreenshareRead = "rpc.screenshare.read",
    RpcScreenshareWrite = "rpc.screenshare.write",
    RpcActivitiesWrite = "rpc.activities.write",
    WebhookIncoming = "webhook.incoming",
    MessagesRead = "messages.read",
    ApplicationsBuildsUpload = "applications.builds.upload",
    ApplicationsBuildsRead = "applications.builds.read",
    ApplicationsCommands = "applications.commands",
    ApplicationsCommandsPermissionsUpdate = "applications.commands.permissions.update",
    ApplicationsCommandsUpdate = "applications.commands.update",
    ApplicationsStoreUpdate = "applications.store.update",
    ApplicationsEntitlements = "applications.entitlements",
    ActivitiesRead = "activities.read",
    ActivitiesWrite = "activities.write",
    ActivitiesInvitesWrite = "activities.invites.write",
    RelationshipsRead = "relationships.read",
    Voice = "voice",
    DmChannelsRead = "dm_channels.read",
    RoleConnectionsWrite = "role_connections.write",
    Openid = "openid",
}
}

int_enum! {
/// Discord application type.
pub enum ApplicationType {
    GuildRoleSubscriptions = 4,
}
}

int_enum! {
/// Discord application content filter.
pub enum ApplicationContentFilter {
    Inherit = 0,
    Always = 1,
}
}

int_enum! {
/// Discord event webhooks status.
pub enum EventWebhooksStatus {
    Disabled = 1,
    Enabled = 2,
    DisabledByDiscord = 3,
}
}

string_enum! {
/// Discord event webhook type.
pub enum EventWebhookType {
    TypingStart = "TYPING_START",
    InviteCreate = "INVITE_CREATE",
    InviteDelete = "INVITE_DELETE",
    WebhooksUpdate = "WEBHOOKS_UPDATE",
    ChannelCreate = "CHANNEL_CREATE",
    VoiceChannelStatusUpdate = "VOICE_CHANNEL_STATUS_UPDATE",
    ChannelUpdate = "CHANNEL_UPDATE",
    ChannelDelete = "CHANNEL_DELETE",
    ChannelPinsUpdate = "CHANNEL_PINS_UPDATE",
    ThreadCreate = "THREAD_CREATE",
    ThreadUpdate = "THREAD_UPDATE",
    ThreadDelete = "THREAD_DELETE",
    ThreadListSync = "THREAD_LIST_SYNC",
    ThreadMemberUpdate = "THREAD_MEMBER_UPDATE",
    ThreadMembersUpdate = "THREAD_MEMBERS_UPDATE",
    GuildCreate = "GUILD_CREATE",
    GuildUpdate = "GUILD_UPDATE",
    GuildDelete = "GUILD_DELETE",
    GuildEmojisUpdate = "GUILD_EMOJIS_UPDATE",
    GuildStickersUpdate = "GUILD_STICKERS_UPDATE",
    GuildIntegrationsUpdate = "GUILD_INTEGRATIONS_UPDATE",
    GuildMemberAdd = "GUILD_MEMBER_ADD",
    GuildMemberUpdate = "GUILD_MEMBER_UPDATE",
    GuildMemberRemove = "GUILD_MEMBER_REMOVE",
    GuildBanAdd = "GUILD_BAN_ADD",
    GuildBanRemove = "GUILD_BAN_REMOVE",
    GuildRoleCreate = "GUILD_ROLE_CREATE",
    GuildRoleUpdate = "GUILD_ROLE_UPDATE",
    GuildRoleDelete = "GUILD_ROLE_DELETE",
    GuildMembersChunk = "GUILD_MEMBERS_CHUNK",
    MessageCreate = "MESSAGE_CREATE",
    MessageUpdate = "MESSAGE_UPDATE",
    MessageDelete = "MESSAGE_DELETE",
    MessageDeleteBulk = "MESSAGE_DELETE_BULK",
    MessageReactionAdd = "MESSAGE_REACTION_ADD",
    MessageReactionRemove = "MESSAGE_REACTION_REMOVE",
    MessageReactionRemoveAll = "MESSAGE_REACTION_REMOVE_ALL",
    MessageReactionRemoveEmoji = "MESSAGE_REACTION_REMOVE_EMOJI",
    UserUpdate = "USER_UPDATE",
    EntitlementCreate = "ENTITLEMENT_CREATE",
    EntitlementUpdate = "ENTITLEMENT_UPDATE",
    EntitlementDelete = "ENTITLEMENT_DELETE",
    Ready = "READY",
    Resumed = "RESUMED",
    PresenceUpdate = "PRESENCE_UPDATE",
    VoiceStateUpdate = "VOICE_STATE_UPDATE",
    VoiceServerUpdate = "VOICE_SERVER_UPDATE",
    LobbyMessageCreate = "LOBBY_MESSAGE_CREATE",
    LobbyMessageUpdate = "LOBBY_MESSAGE_UPDATE",
    LobbyMessageDelete = "LOBBY_MESSAGE_DELETE",
    GameDirectMessageCreate = "GAME_DIRECT_MESSAGE_CREATE",
    GameDirectMessageDelete = "GAME_DIRECT_MESSAGE_DELETE",
    GameDirectMessageUpdate = "GAME_DIRECT_MESSAGE_UPDATE",
    InteractionCreate = "INTERACTION_CREATE",
    IntegrationCreate = "INTEGRATION_CREATE",
    IntegrationUpdate = "INTEGRATION_UPDATE",
    IntegrationDelete = "INTEGRATION_DELETE",
    ApplicationCommandPermissionsUpdate = "APPLICATION_COMMAND_PERMISSIONS_UPDATE",
    ApplicationAuthorized = "APPLICATION_AUTHORIZED",
    ApplicationDeauthorized = "APPLICATION_DEAUTHORIZED",
    StageInstanceCreate = "STAGE_INSTANCE_CREATE",
    StageInstanceUpdate = "STAGE_INSTANCE_UPDATE",
    StageInstanceDelete = "STAGE_INSTANCE_DELETE",
    GuildAuditLogEntryCreate = "GUILD_AUDIT_LOG_ENTRY_CREATE",
    GuildScheduledEventCreate = "GUILD_SCHEDULED_EVENT_CREATE",
    GuildScheduledEventUpdate = "GUILD_SCHEDULED_EVENT_UPDATE",
    GuildScheduledEventDelete = "GUILD_SCHEDULED_EVENT_DELETE",
    GuildScheduledEventUserAdd = "GUILD_SCHEDULED_EVENT_USER_ADD",
    GuildScheduledEventUserRemove = "GUILD_SCHEDULED_EVENT_USER_REMOVE",
    AutoModerationRuleCreate = "AUTO_MODERATION_RULE_CREATE",
    AutoModerationRuleUpdate = "AUTO_MODERATION_RULE_UPDATE",
    AutoModerationRuleDelete = "AUTO_MODERATION_RULE_DELETE",
    AutoModerationActionExecution = "AUTO_MODERATION_ACTION_EXECUTION",
    GuildSoundboardSoundsUpdate = "GUILD_SOUNDBOARD_SOUNDS_UPDATE",
    GuildSoundboardSoundCreate = "GUILD_SOUNDBOARD_SOUND_CREATE",
    GuildSoundboardSoundUpdate = "GUILD_SOUNDBOARD_SOUND_UPDATE",
    GuildSoundboardSoundDelete = "GUILD_SOUNDBOARD_SOUND_DELETE",
    QuestUserEnrollment = "QUEST_USER_ENROLLMENT",
    RateLimited = "RATE_LIMITED",
}
}

string_enum! {
/// Discord team role.
pub enum TeamRole {
    Admin = "admin",
    Developer = "developer",
    ReadOnly = "read_only",
}
}

int_enum! {
/// Discord membership state.
pub enum MembershipState {
    Invited = 1,
    Accepted = 2,
}
}

int_enum! {
/// Discord role connection metadata type.
pub enum RoleConnectionMetadataType {
    IntegerLessThanEqual = 1,
    IntegerGreaterThanEqual = 2,
    IntegerEqual = 3,
    IntegerNotEqual = 4,
    DatetimeLessThanEqual = 5,
    DatetimeGreaterThanEqual = 6,
    BooleanEqual = 7,
    BooleanNotEqual = 8,
}
}

string_enum! {
/// Discord activity location kind.
pub enum ActivityLocationKind {
    GuildChannel = "gc",
    PrivateChannel = "pc",
    Party = "party",
}
}

int_enum! {
/// Discord entitlement type.
pub enum EntitlementType {
    Purchase = 1,
    PremiumSubscription = 2,
    DeveloperGift = 3,
    TestModePurchase = 4,
    FreePurchase = 5,
    UserGift = 6,
    PremiumPurchase = 7,
    ApplicationSubscription = 8,
    QuestReward = 10,
}
}

int_enum! {
/// Discord entitlement owner kind.
pub enum EntitlementOwnerKind {
    Guild = 1,
    User = 2,
}
}

int_enum! {
/// Discord fulfillment status.
pub enum FulfillmentStatus {
    Unset = 0,
    FulfillmentNotNeeded = 1,
    FulfillmentNeeded = 2,
    Fulfilled = 3,
    FulfillmentFailed = 4,
    UnfulfillmentNeeded = 5,
    Unfulfilled = 6,
    UnfulfillmentFailed = 7,
}
}

int_enum! {
/// Discord subscription status.
pub enum SubscriptionStatus {
    Active = 0,
    Inactive = 1,
    Ending = 2,
}
}

string_enum! {
/// Discord connected service.
pub enum ConnectedService {
    Battlenet = "battlenet",
    Bluesky = "bluesky",
    Bungie = "bungie",
    Ebay = "ebay",
    EpicGames = "epicgames",
    Facebook = "facebook",
    Github = "github",
    Instagram = "instagram",
    Letterboxd = "letterboxd",
    Mastodon = "mastodon",
    LeagueOfLegends = "leagueoflegends",
    Paypal = "paypal",
    Playstation = "playstation",
    Reddit = "reddit",
    RiotGames = "riotgames",
    Roblox = "roblox",
    Skype = "skype",
    Spotify = "spotify",
    Steam = "steam",
    Tiktok = "tiktok",
    Twitch = "twitch",
    Twitter = "twitter",
    Xbox = "xbox",
    Youtube = "youtube",
    Domain = "domain",
}
}

int_enum! {
/// Discord connection visibility.
pub enum ConnectionVisibility {
    None = 0,
    Everyone = 1,
}
}

object! {
/// An application. Most fields are only set for the bot's own application.
pub struct Application {
    pub id: ApplicationId,
    pub name: String,
    pub icon: Option<ImageHash>,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: Option<ApplicationType>,
    pub cover_image: Option<ImageHash>,
    pub primary_sku_id: Option<SkuId>,
    pub flags: ApplicationFlags,
    pub flags_new: String,
    pub conjure_project_id: Option<AnyId>,
    pub bot: Option<User>,
    pub slug: Option<String>,
    pub guild_id: Option<GuildId>,
    pub rpc_origins: Vec<String>,
    pub bot_public: bool,
    pub bot_require_code_grant: bool,
    pub terms_of_service_url: Option<String>,
    pub privacy_policy_url: Option<String>,
    pub custom_install_url: Option<String>,
    pub install_params: Option<InstallParams>,
    pub integration_types_config: HashMap<InstallationKind, InstallConfig>,
    pub verify_key: Option<String>,
    pub max_participants: Option<i32>,
    pub tags: Vec<String>,
    pub redirect_uris: Vec<String>,
    pub interactions_endpoint_url: Option<String>,
    pub role_connections_verification_url: Option<String>,
    pub owner: Option<User>,
    pub approximate_guild_count: Option<u32>,
    pub approximate_user_install_count: Option<u32>,
    pub approximate_user_authorization_count: Option<u32>,
    pub event_webhooks_url: Option<String>,
    pub event_webhooks_status: Option<EventWebhooksStatus>,
    pub event_webhooks_types: Vec<String>,
    pub explicit_content_filter: Option<ApplicationContentFilter>,
    pub team: Option<Team>,
    pub eligible_oauth2_scopes: Vec<OAuth2Scope>,
}
}

object! {
/// Discord install params object.
pub struct InstallParams {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    pub permissions: Permissions,
}
}

object! {
/// Discord install config object.
pub struct InstallConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth2_install_params: Option<InstallParams>,
}
}

object! {
/// Discord team object.
pub struct Team {
    pub id: TeamId,
    pub icon: Option<ImageHash>,
    pub name: String,
    pub owner_user_id: UserId,
    pub members: Vec<TeamMember>,
}
}

object! {
/// Discord team member object.
pub struct TeamMember {
    pub user: User,
    pub team_id: TeamId,
    pub membership_state: MembershipState,
    pub role: TeamRole,
    pub permissions: Vec<String>,
}
}

object! {
/// Discord entitlement object.
pub struct Entitlement {
    pub id: EntitlementId,
    pub sku_id: SkuId,
    pub application_id: ApplicationId,
    pub user_id: UserId,
    pub guild_id: Option<GuildId>,
    pub deleted: bool,
    pub starts_at: Option<Timestamp>,
    pub ends_at: Option<Timestamp>,
    #[serde(rename = "type")]
    pub kind: EntitlementType,
    pub fulfilled_at: Option<Timestamp>,
    pub fulfillment_status: Option<FulfillmentStatus>,
    pub consumed: bool,
    pub gifter_user_id: Option<UserId>,
    pub parent_id: Option<AnyId>,
}
}

object! {
/// Discord subscription object.
pub struct Subscription {
    pub id: SubscriptionId,
    pub user_id: UserId,
    pub sku_ids: Vec<SkuId>,
    pub renewal_sku_ids: Option<Vec<SkuId>>,
    pub entitlement_ids: Vec<EntitlementId>,
    pub current_period_start: Timestamp,
    pub current_period_end: Timestamp,
    pub status: SubscriptionStatus,
    pub canceled_at: Option<Timestamp>,
    pub country: Option<String>,
}
}

object! {
/// Discord activity instance object.
pub struct ActivityInstance {
    pub application_id: ApplicationId,
    pub instance_id: String,
    pub launch_id: String,
    pub location: ActivityLocation,
    pub users: Vec<UserId>,
}
}

object! {
/// Discord activity location object.
pub struct ActivityLocation {
    pub id: String,
    pub kind: String,
    pub channel_id: ChannelId,
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord role connection metadata object.
pub struct RoleConnectionMetadata {
    #[serde(rename = "type")]
    pub kind: RoleConnectionMetadataType,
    pub key: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_localizations: Option<HashMap<Locale, String>>,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_localizations: Option<HashMap<Locale, String>>,
}
}

object! {
/// Discord gateway info object.
pub struct GatewayInfo {
    pub url: String,
}
}

object! {
/// Discord gateway bot info object.
pub struct GatewayBotInfo {
    pub url: String,
    pub session_start_limit: SessionStartLimit,
    pub shards: u32,
}
}

object! {
/// Discord session start limit object.
pub struct SessionStartLimit {
    pub max_concurrency: u32,
    pub remaining: u32,
    pub reset_after: u32,
    pub total: u32,
}
}

object! {
/// What a user token may do. `user` needs the `identify` scope.
pub struct Authorization {
    pub application: Application,
    pub expires: Timestamp,
    pub scopes: Vec<OAuth2Scope>,
    pub user: Option<User>,
}
}

object! {
/// Public keys that Discord signs OpenID Connect tokens with.
pub struct OAuth2Keys {
    pub keys: Vec<OAuth2Key>,
}
}

object! {
/// Discord oauth2 key object.
pub struct OAuth2Key {
    pub kty: String,
    #[serde(rename = "use")]
    pub usage: String,
    pub kid: String,
    pub n: String,
    pub e: String,
    pub alg: String,
}
}

object! {
/// A user as OpenID Connect describes them.
pub struct OpenIdUser {
    pub sub: UserId,
    pub email: Option<String>,
    pub email_verified: bool,
    pub preferred_username: Option<String>,
    pub nickname: Option<String>,
    pub picture: Option<String>,
    pub locale: Option<String>,
}
}

object! {
/// What an application says about a user for linked roles.
pub struct RoleConnection {
    pub platform_name: Option<String>,
    pub platform_username: Option<String>,
    pub metadata: HashMap<String, String>,
}
}

object! {
/// An account on another service that a user linked.
pub struct ConnectedAccount {
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: ConnectedService,
    pub friend_sync: bool,
    pub integrations: Vec<ConnectedAccountIntegration>,
    pub show_activity: bool,
    pub two_way_link: bool,
    pub verified: bool,
    pub visibility: ConnectionVisibility,
    pub revoked: bool,
}
}

object! {
/// Discord connected account integration object.
pub struct ConnectedAccountIntegration {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: IntegrationType,
    pub account: IntegrationAccount,
    pub guild: ConnectedAccountGuild,
}
}

object! {
/// Discord connected account guild object.
pub struct ConnectedAccountGuild {
    pub id: GuildId,
    pub name: String,
    pub icon: Option<ImageHash>,
}
}

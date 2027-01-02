// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord message type.
pub enum MessageType {
    Default = 0,
    RecipientAdd = 1,
    RecipientRemove = 2,
    Call = 3,
    ChannelNameChange = 4,
    ChannelIconChange = 5,
    ChannelPinnedMessage = 6,
    UserJoin = 7,
    GuildBoost = 8,
    GuildBoostTier1 = 9,
    GuildBoostTier2 = 10,
    GuildBoostTier3 = 11,
    ChannelFollowAdd = 12,
    GuildDiscoveryDisqualified = 14,
    GuildDiscoveryRequalified = 15,
    GuildDiscoveryGracePeriodInitialWarning = 16,
    GuildDiscoveryGracePeriodFinalWarning = 17,
    ThreadCreated = 18,
    Reply = 19,
    ChatInputCommand = 20,
    ThreadStarterMessage = 21,
    GuildInviteReminder = 22,
    ContextMenuCommand = 23,
    AutoModerationAction = 24,
    RoleSubscriptionPurchase = 25,
    InteractionPremiumUpsell = 26,
    StageStart = 27,
    StageEnd = 28,
    StageSpeaker = 29,
    StageTopic = 31,
    GuildApplicationPremiumSubscription = 32,
    GuildIncidentAlertModeEnabled = 36,
    GuildIncidentAlertModeDisabled = 37,
    GuildIncidentReportRaid = 38,
    GuildIncidentReportFalseAlarm = 39,
    PurchaseNotification = 44,
    PollResult = 46,
    HdStreamingUpgraded = 55,
}
}

int_enum! {
/// Discord message reference type.
pub enum MessageReferenceType {
    Default = 0,
    Forward = 1,
}
}

int_enum! {
/// Discord reaction type.
pub enum ReactionType {
    Normal = 0,
    Burst = 1,
}
}

int_enum! {
/// Discord message activity type.
pub enum MessageActivityType {
    Join = 1,
    Spectate = 2,
    Listen = 3,
    JoinRequest = 5,
    StreamRequest = 6,
}
}

int_enum! {
/// Discord poll layout.
pub enum PollLayout {
    Default = 1,
}
}

int_enum! {
/// Discord base theme.
pub enum BaseTheme {
    Unset = 0,
    Dark = 1,
    Light = 2,
    Darker = 3,
    Midnight = 4,
}
}

int_enum! {
/// Discord purchase type.
pub enum PurchaseType {
    GuildProduct = 0,
}
}

string_enum! {
/// Discord mention kind.
pub enum MentionKind {
    Users = "users",
    Roles = "roles",
    Everyone = "everyone",
}
}

int_enum! {
/// Discord sticker type.
pub enum StickerType {
    Standard = 1,
    Guild = 2,
}
}

int_enum! {
/// Discord sticker format.
pub enum StickerFormat {
    Png = 1,
    Apng = 2,
    Lottie = 3,
    Gif = 4,
}
}

string_enum! {
/// Discord message sort.
pub enum MessageSort {
    Relevance = "relevance",
    Timestamp = "timestamp",
}
}

string_enum! {
/// Discord search author.
pub enum SearchAuthor {
    User = "user",
    Bot = "bot",
    Webhook = "webhook",
    NoUser = "-user",
    NoBot = "-bot",
    NoWebhook = "-webhook",
}
}

string_enum! {
/// Discord search has.
pub enum SearchHas {
    Link = "link",
    Embed = "embed",
    File = "file",
    Image = "image",
    Video = "video",
    Sound = "sound",
    Sticker = "sticker",
    Poll = "poll",
    Snapshot = "snapshot",
    NoLink = "-link",
    NoEmbed = "-embed",
    NoFile = "-file",
    NoImage = "-image",
    NoVideo = "-video",
    NoSound = "-sound",
    NoSticker = "-sticker",
    NoPoll = "-poll",
    NoSnapshot = "-snapshot",
}
}

string_enum! {
/// Discord search embed type.
pub enum SearchEmbedType {
    Image = "image",
    Video = "video",
    Gifv = "gif",
    Sound = "sound",
    Article = "article",
}
}

object! {
/// A message in a channel.
pub struct Message {
    #[serde(rename = "type")]
    pub kind: MessageType,
    pub content: String,
    pub mentions: Vec<MentionedUser>,
    pub mention_roles: Vec<RoleId>,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    pub timestamp: Timestamp,
    pub edited_timestamp: Option<Timestamp>,
    pub flags: MessageFlags,
    pub components: Vec<AnyComponent>,
    pub stickers: Vec<Sticker>,
    pub sticker_items: Vec<StickerItem>,
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub author: User,
    pub pinned: bool,
    pub mention_everyone: bool,
    pub tts: bool,
    pub call: Option<Box<MessageCall>>,
    pub activity: Option<Box<MessageActivity>>,
    pub application: Option<Box<Application>>,
    pub application_id: Option<ApplicationId>,
    pub interaction: Option<Box<MessageInteraction>>,
    pub nonce: Option<Nonce>,
    pub webhook_id: Option<WebhookId>,
    pub message_reference: Option<MessageReference>,
    pub thread: Option<Box<Channel>>,
    pub mention_channels: Vec<ChannelMention>,
    pub role_subscription_data: Option<Box<RoleSubscriptionData>>,
    pub purchase_notification: Option<Box<PurchaseNotification>>,
    pub position: Option<i32>,
    pub resolved: Option<Box<ResolvedData>>,
    pub poll: Option<Box<Poll>>,
    pub shared_client_theme: Option<Box<ClientTheme>>,
    pub interaction_metadata: Option<Box<InteractionMetadata>>,
    pub message_snapshots: Vec<MessageSnapshot>,
    pub lobby_member: Option<MessageLobbyMember>,
    pub actor: Option<Box<User>>,
    pub reactions: Vec<MessageReaction>,
    pub referenced_message: Option<Box<Message>>,
    pub hit: bool,
    pub restriction_count: Option<u32>,
    pub author_restriction_count: Option<u32>,
    pub source_author_restriction_count: Option<u32>,
    pub forward_source_author_id: Option<UserId>,
    /// Guild it was sent in. Only set on gateway events.
    pub guild_id: Option<GuildId>,
    /// The author's member data. Only set on gateway events.
    pub member: Option<Member>,
    /// Type of the channel. Only set on gateway events.
    pub channel_type: Option<ChannelType>,
}
}

object! {
/// Discord message snapshot object.
pub struct MessageSnapshot {
    pub message: MessageSnapshotContent,
}
}

object! {
/// Discord message snapshot content object.
pub struct MessageSnapshotContent {
    #[serde(rename = "type")]
    pub kind: MessageType,
    pub content: String,
    pub mentions: Vec<User>,
    pub mention_roles: Vec<RoleId>,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    pub timestamp: Timestamp,
    pub edited_timestamp: Option<Timestamp>,
    pub flags: MessageFlags,
    pub components: Vec<AnyComponent>,
    pub stickers: Vec<Sticker>,
    pub sticker_items: Vec<StickerItem>,
}
}

object! {
/// Discord message lobby member object.
pub struct MessageLobbyMember {
    pub additional_name: String,
}
}

object! {
/// Discord attachment object.
pub struct Attachment {
    pub id: AttachmentId,
    pub filename: String,
    pub size: u32,
    pub url: String,
    pub proxy_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_secs: Option<f64>,
    pub waveform: Option<String>,
    pub description: Option<String>,
    pub content_type: Option<String>,
    pub ephemeral: bool,
    pub flags: Option<AttachmentFlags>,
    pub placeholder: Option<String>,
    pub placeholder_version: Option<u32>,
    pub title: Option<String>,
    pub application: Option<Box<Application>>,
    pub clip_created_at: Option<Timestamp>,
    pub clip_participants: Vec<User>,
}
}

object! {
/// Discord application attachment object.
pub struct ApplicationAttachment {
    pub attachment: Attachment,
}
}

object! {
/// Discord message reaction object.
pub struct MessageReaction {
    pub emoji: PartialEmoji,
    pub count: u32,
    pub count_details: ReactionCounts,
    pub burst_colors: Vec<String>,
    pub me_burst: bool,
    pub me: bool,
}
}

object! {
/// Discord reaction counts object.
pub struct ReactionCounts {
    pub burst: u32,
    pub normal: u32,
}
}

object! {
/// An emoji by ID and name. Unicode emoji have no ID.
pub struct PartialEmoji {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<EmojiId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub animated: bool,
}
}

object! {
/// Discord message reference object.
pub struct MessageReference {
    #[serde(rename = "type")]
    pub kind: MessageReferenceType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<GuildId>,
    pub fail_if_not_exists: bool,
}
}

object! {
/// Discord message call object.
pub struct MessageCall {
    pub ended_timestamp: Option<Timestamp>,
    pub participants: Vec<UserId>,
}
}

object! {
/// Discord message activity object.
pub struct MessageActivity {
    #[serde(rename = "type")]
    pub kind: MessageActivityType,
    pub party_id: Option<String>,
}
}

object! {
/// Discord sticker item object.
pub struct StickerItem {
    pub id: StickerId,
    pub name: String,
    pub format_type: StickerFormat,
}
}

object! {
/// Discord role subscription data object.
pub struct RoleSubscriptionData {
    pub role_subscription_listing_id: AnyId,
    pub tier_name: String,
    pub total_months_subscribed: u32,
    pub is_renewal: bool,
}
}

object! {
/// Discord purchase notification object.
pub struct PurchaseNotification {
    #[serde(rename = "type")]
    pub kind: PurchaseType,
    pub guild_product_purchase: Option<ProductPurchase>,
}
}

object! {
/// Discord product purchase object.
pub struct ProductPurchase {
    pub listing_id: AnyId,
    pub product_name: String,
}
}

object! {
/// Discord channel mention object.
pub struct ChannelMention {
    pub id: ChannelId,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    pub guild_id: GuildId,
}
}

object! {
/// Discord interaction metadata object.
pub struct InteractionMetadata {
    pub id: InteractionId,
    #[serde(rename = "type")]
    pub kind: InteractionType,
    pub user: Option<User>,
    pub authorizing_integration_owners: HashMap<InstallationKind, AnyId>,
    pub original_response_message_id: Option<MessageId>,
    pub target_user: Option<User>,
    pub target_message_id: Option<MessageId>,
    pub interacted_message_id: Option<MessageId>,
    pub triggering_interaction_metadata: Option<Box<InteractionMetadata>>,
}
}

object! {
/// Discord message interaction object.
pub struct MessageInteraction {
    pub id: InteractionId,
    #[serde(rename = "type")]
    pub kind: InteractionType,
    pub name: String,
    pub user: Option<User>,
    pub name_localized: Option<String>,
}
}

object! {
/// Full objects for the IDs in an interaction or message.
pub struct ResolvedData {
    #[serde(deserialize_with = "crate::model::int::or_default")]
    pub users: HashMap<UserId, User>,
    #[serde(deserialize_with = "crate::model::int::or_default")]
    pub members: HashMap<UserId, Member>,
    #[serde(deserialize_with = "crate::model::int::or_default")]
    pub channels: HashMap<ChannelId, Channel>,
    #[serde(deserialize_with = "crate::model::int::or_default")]
    pub roles: HashMap<RoleId, Role>,
    /// Messages by ID.
    pub messages: HashMap<MessageId, Message>,
    /// Attachments by ID.
    pub attachments: HashMap<AttachmentId, Attachment>,
}
}

object! {
/// An embed. Build one with [`Embed::new`].
pub struct Embed {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<Timestamp>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<EmbedField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<EmbedAuthor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<EmbedProvider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<EmbedMedia>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<EmbedMedia>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<EmbedMedia>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<EmbedMedia>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footer: Option<EmbedFooter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<EmbedFlags>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<AnyComponent>,
}
}

object! {
/// Discord embed field object.
pub struct EmbedField {
    pub name: String,
    pub value: String,
    pub inline: bool,
}
}

object! {
/// Discord embed author object.
pub struct EmbedAuthor {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_icon_url: Option<String>,
}
}

object! {
/// Discord embed footer object.
pub struct EmbedFooter {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_icon_url: Option<String>,
}
}

object! {
/// Discord embed media object.
pub struct EmbedMedia {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
    pub is_animated: bool,
}
}

object! {
/// Discord embed provider object.
pub struct EmbedProvider {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}
}

object! {
/// Discord poll object.
pub struct Poll {
    pub question: PollMedia,
    pub answers: Vec<PollAnswer>,
    pub expiry: Timestamp,
    pub allow_multiselect: bool,
    pub layout_type: PollLayout,
    pub results: PollResults,
}
}

object! {
/// Discord poll media object.
pub struct PollMedia {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<PartialEmoji>,
}
}

object! {
/// Discord poll answer object.
pub struct PollAnswer {
    pub answer_id: u32,
    pub poll_media: PollMedia,
}
}

object! {
/// Discord poll results object.
pub struct PollResults {
    pub answer_counts: Vec<PollAnswerCount>,
    pub is_finalized: bool,
}
}

object! {
/// Discord poll answer count object.
pub struct PollAnswerCount {
    pub id: u32,
    pub count: u32,
    pub me_voted: bool,
}
}

object! {
/// Discord poll voters object.
pub struct PollVoters {
    pub users: Vec<User>,
}
}

object! {
/// Discord client theme object.
pub struct ClientTheme {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<String>,
    pub gradient_angle: u32,
    pub base_mix: u32,
    pub base_theme: BaseTheme,
}
}

object! {
/// Discord pinned messages object.
pub struct PinnedMessages {
    pub items: Vec<PinnedMessage>,
    pub has_more: bool,
}
}

object! {
/// Discord pinned message object.
pub struct PinnedMessage {
    pub pinned_at: Timestamp,
    pub message: Message,
}
}

object! {
/// Discord guild search object.
pub struct GuildSearch {
    pub messages: Vec<Vec<Message>>,
    pub doing_deep_historical_index: bool,
    pub total_results: u32,
    pub threads: Option<Vec<Channel>>,
    pub members: Option<Vec<ThreadMember>>,
    pub documents_indexed: Option<u32>,
}
}

object! {
/// Discord is still building the search index. Try again after `retry_after` seconds.
pub struct SearchIndexing {
    pub message: String,
    pub code: u32,
    pub documents_indexed: u32,
    pub retry_after: u32,
}
}

object! {
/// Discord sticker object.
pub struct Sticker {
    pub id: StickerId,
    pub name: String,
    pub tags: String,
    #[serde(rename = "type")]
    pub kind: StickerType,
    pub format_type: Option<StickerFormat>,
    pub description: Option<String>,
    pub available: bool,
    pub guild_id: Option<GuildId>,
    pub user: Option<Box<User>>,
    pub pack_id: Option<StickerPackId>,
    pub sort_value: Option<u32>,
}
}

object! {
/// Discord sticker pack object.
pub struct StickerPack {
    pub id: StickerPackId,
    pub sku_id: SkuId,
    pub name: String,
    pub description: Option<String>,
    pub stickers: Vec<Sticker>,
    pub cover_sticker_id: Option<StickerId>,
    pub banner_asset_id: Option<AnyId>,
}
}

object! {
/// Discord sticker packs object.
pub struct StickerPacks {
    pub sticker_packs: Vec<StickerPack>,
}
}

object! {
/// Discord emoji object.
pub struct Emoji {
    pub id: EmojiId,
    pub name: String,
    pub user: Option<Box<User>>,
    pub roles: Vec<RoleId>,
    pub require_colons: bool,
    pub managed: bool,
    pub animated: bool,
    pub available: bool,
}
}

object! {
/// Discord emojis object.
pub struct Emojis {
    pub items: Vec<Emoji>,
}
}

object! {
/// Discord soundboard sound object.
pub struct SoundboardSound {
    pub name: String,
    pub sound_id: SoundId,
    pub volume: f64,
    pub emoji_id: Option<EmojiId>,
    pub emoji_name: Option<String>,
    pub guild_id: Option<GuildId>,
    pub available: bool,
    pub user: Option<Box<User>>,
}
}

object! {
/// Discord soundboard sounds object.
pub struct SoundboardSounds {
    pub items: Vec<SoundboardSound>,
}
}

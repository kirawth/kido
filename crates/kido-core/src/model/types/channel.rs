// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord channel type.
pub enum ChannelType {
    GuildText = 0,
    Dm = 1,
    GuildVoice = 2,
    GroupDm = 3,
    GuildCategory = 4,
    GuildAnnouncement = 5,
    AnnouncementThread = 10,
    PublicThread = 11,
    PrivateThread = 12,
    GuildStageVoice = 13,
    GuildDirectory = 14,
    GuildForum = 15,
    GuildMedia = 16,
}
}

int_enum! {
/// Discord overwrite kind.
pub enum OverwriteKind {
    Role = 0,
    Member = 1,
}
}

int_enum! {
/// Discord video quality mode.
pub enum VideoQualityMode {
    Auto = 1,
    Full = 2,
}
}

int_enum! {
/// Discord forum sort order.
pub enum ForumSortOrder {
    LatestActivity = 0,
    CreationDate = 1,
}
}

int_enum! {
/// Discord forum layout.
pub enum ForumLayout {
    Default = 0,
    List = 1,
    Grid = 2,
}
}

string_enum! {
/// Discord thread tag setting.
pub enum ThreadTagSetting {
    MatchAll = "match_all",
    MatchSome = "match_some",
}
}

string_enum! {
/// Discord thread sort.
pub enum ThreadSort {
    Relevance = "relevance",
    CreationTime = "creation_time",
    LastMessageTime = "last_message_time",
    ArchiveTime = "archive_time",
}
}

string_enum! {
/// Discord sort order.
pub enum SortOrder {
    Asc = "asc",
    Desc = "desc",
}
}

int_enum! {
/// Discord stage privacy.
pub enum StagePrivacy {
    Public = 1,
    GuildOnly = 2,
}
}

int_enum! {
/// Discord auto archive duration.
pub enum AutoArchiveDuration {
    OneHour = 60,
    OneDay = 1440,
    ThreeDay = 4320,
    SevenDay = 10080,
}
}

object! {
/// Any kind of channel, including threads and DMs. `kind` says which fields apply.
pub struct Channel {
    pub id: ChannelId,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    pub last_message_id: Option<MessageId>,
    pub flags: ChannelFlags,
    pub last_pin_timestamp: Option<Timestamp>,
    pub guild_id: Option<GuildId>,
    pub name: Option<String>,
    pub parent_id: Option<ChannelId>,
    pub rate_limit_per_user: Option<u32>,
    pub bitrate: Option<u32>,
    pub user_limit: Option<u32>,
    pub rtc_region: Option<String>,
    pub video_quality_mode: Option<VideoQualityMode>,
    pub permissions: Option<Permissions>,
    pub topic: Option<String>,
    pub default_auto_archive_duration: Option<AutoArchiveDuration>,
    pub default_thread_rate_limit_per_user: Option<u32>,
    pub position: Option<i32>,
    pub permission_overwrites: Vec<PermissionOverwrite>,
    pub nsfw: bool,
    pub available_tags: Vec<ForumTag>,
    pub default_reaction_emoji: Option<Box<DefaultReaction>>,
    pub default_sort_order: Option<ForumSortOrder>,
    pub default_forum_layout: Option<ForumLayout>,
    pub default_tag_setting: Option<ThreadTagSetting>,
    pub recipients: Vec<User>,
    pub icon: Option<ImageHash>,
    pub owner_id: Option<UserId>,
    pub managed: bool,
    pub application_id: Option<ApplicationId>,
    pub thread_metadata: Option<Box<ThreadMetadata>>,
    pub message_count: Option<u32>,
    pub member_count: Option<u32>,
    pub total_message_sent: Option<u32>,
    pub applied_tags: Vec<ForumTagId>,
    pub member: Option<Box<ThreadMember>>,
    /// Set on `THREAD_CREATE` when the thread was just created.
    pub newly_created: bool,
}
}

object! {
/// Discord thread metadata object.
pub struct ThreadMetadata {
    pub archived: bool,
    pub archive_timestamp: Option<Timestamp>,
    pub auto_archive_duration: u32,
    pub locked: bool,
    pub create_timestamp: Option<Timestamp>,
    pub invitable: bool,
}
}

object! {
/// Discord thread member object.
pub struct ThreadMember {
    pub id: Option<ChannelId>,
    pub user_id: Option<UserId>,
    pub join_timestamp: Timestamp,
    pub flags: u64,
    pub member: Option<Box<Member>>,
    /// Guild of the thread. Only set on gateway events.
    pub guild_id: Option<GuildId>,
}
}

object! {
/// Discord forum tag object.
pub struct ForumTag {
    pub id: ForumTagId,
    pub name: String,
    pub moderated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<EmojiId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_name: Option<String>,
}
}

object! {
/// Discord default reaction object.
pub struct DefaultReaction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<EmojiId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_name: Option<String>,
}
}

object! {
/// Discord permission overwrite object.
pub struct PermissionOverwrite {
    pub id: AnyId,
    #[serde(rename = "type")]
    pub kind: OverwriteKind,
    pub allow: Permissions,
    pub deny: Permissions,
}
}

object! {
/// Discord thread list object.
pub struct ThreadList {
    pub threads: Vec<Channel>,
    pub members: Vec<ThreadMember>,
    pub has_more: bool,
    pub first_messages: Vec<Message>,
}
}

object! {
/// Discord thread search object.
pub struct ThreadSearch {
    pub threads: Vec<Channel>,
    pub members: Vec<ThreadMember>,
    pub has_more: bool,
    pub first_messages: Vec<Message>,
    pub total_results: u32,
}
}

object! {
/// Discord followed channel object.
pub struct FollowedChannel {
    pub channel_id: ChannelId,
    pub webhook_id: WebhookId,
}
}

object! {
/// Discord stage instance object.
pub struct StageInstance {
    pub guild_id: GuildId,
    pub channel_id: ChannelId,
    pub topic: String,
    pub privacy_level: StagePrivacy,
    pub id: StageInstanceId,
    pub discoverable_disabled: bool,
    pub guild_scheduled_event_id: Option<ScheduledEventId>,
}
}

object! {
/// Discord permissions result object.
pub struct PermissionsResult {
    pub permissions: Permissions,
}
}

// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

body! {
/// A user to put into a lobby.
pub struct NewLobbyMember {
    required {
        id: UserId,
    }
    optional {
        metadata: HashMap<String, String>,
        flags: LobbyMemberFlags,
        additional_name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_my_application`](crate::http::Http::update_my_application).
pub struct UpdateMyApplication {
    required {}
    optional {}
    nullable {
        description: ApplicationDescription,
        icon: ImageData,
        cover_image: ImageData,
        team_id: TeamId,
        flags: ApplicationFlags,
        interactions_endpoint_url: String,
        explicit_content_filter: ApplicationContentFilter,
        max_participants: i32,
        tags: Vec<String>,
        custom_install_url: String,
        install_params: InstallParams,
        role_connections_verification_url: String,
        integration_types_config: HashMap<InstallationKind, InstallConfig>,
        event_webhooks_status: u32,
        event_webhooks_url: String,
        event_webhooks_types: Vec<String>,
    }
}
}

body! {
/// Body of [`Http::update_application`](crate::http::Http::update_application).
pub struct UpdateApplication {
    required {}
    optional {}
    nullable {
        description: ApplicationDescription,
        icon: ImageData,
        cover_image: ImageData,
        team_id: TeamId,
        flags: ApplicationFlags,
        interactions_endpoint_url: String,
        explicit_content_filter: ApplicationContentFilter,
        max_participants: i32,
        tags: Vec<String>,
        custom_install_url: String,
        install_params: InstallParams,
        role_connections_verification_url: String,
        integration_types_config: HashMap<InstallationKind, InstallConfig>,
        event_webhooks_status: u32,
        event_webhooks_url: String,
        event_webhooks_types: Vec<String>,
    }
}
}

body! {
/// Body of [`Http::create_application_emoji`](crate::http::Http::create_application_emoji).
pub struct CreateApplicationEmoji {
    required {
        name: String,
        image: ImageData,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::update_application_emoji`](crate::http::Http::update_application_emoji).
pub struct UpdateApplicationEmoji {
    required {}
    optional {
        name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_entitlement`](crate::http::Http::create_entitlement).
pub struct CreateEntitlement {
    required {
        sku_id: SkuId,
        owner_id: AnyId,
        owner_type: EntitlementOwnerKind,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::set_guild_application_command_permissions`](crate::http::Http::set_guild_application_command_permissions).
pub struct SetGuildApplicationCommandPermissions {
    required {}
    optional {
        permissions: Vec<CommandPermission>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_channel`](crate::http::Http::update_channel).
pub struct UpdateChannel {
    required {}
    optional {}
    nullable {
        name: String,
        icon: ImageData,
        kind = "type": u32,
        position: i32,
        topic: String,
        bitrate: u32,
        user_limit: u32,
        nsfw: bool,
        rate_limit_per_user: u32,
        parent_id: ChannelId,
        permission_overwrites: Vec<PermissionOverwrite>,
        rtc_region: String,
        video_quality_mode: VideoQualityMode,
        default_auto_archive_duration: AutoArchiveDuration,
        default_reaction_emoji: DefaultReaction,
        default_thread_rate_limit_per_user: u32,
        default_sort_order: ForumSortOrder,
        default_forum_layout: ForumLayout,
        default_tag_setting: ThreadTagSetting,
        flags: ChannelFlags,
        available_tags: Vec<ForumTag>,
        archived: bool,
        locked: bool,
        invitable: bool,
        auto_archive_duration: AutoArchiveDuration,
        applied_tags: Vec<ForumTagId>,
    }
}
}

body! {
/// Body of [`Http::follow_channel`](crate::http::Http::follow_channel).
pub struct FollowChannel {
    required {
        webhook_channel_id: ChannelId,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::create_channel_invite`](crate::http::Http::create_channel_invite).
pub struct CreateChannelInvite {
    required {}
    optional {
        max_age: u32,
        temporary: bool,
        max_uses: u32,
        unique: bool,
        target_user_id: UserId,
        target_application_id: ApplicationId,
        target_type: InviteTargetType,
        role_ids: Vec<RoleId>,
        target_user_ids: Vec<UserId>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::bulk_delete_messages`](crate::http::Http::bulk_delete_messages).
pub struct BulkDeleteMessages {
    required {
        messages: Vec<MessageId>,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::create_thread_from_message`](crate::http::Http::create_thread_from_message).
pub struct CreateThreadFromMessage {
    required {
        name: String,
    }
    optional {
        auto_archive_duration: AutoArchiveDuration,
        rate_limit_per_user: u32,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::set_channel_permission_overwrite`](crate::http::Http::set_channel_permission_overwrite).
pub struct SetChannelPermissionOverwrite {
    required {}
    optional {
        kind = "type": OverwriteKind,
        allow: Permissions,
        deny: Permissions,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::add_group_dm_user`](crate::http::Http::add_group_dm_user).
pub struct AddGroupDmUser {
    required {}
    optional {
        access_token: String,
        nick: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::send_soundboard_sound`](crate::http::Http::send_soundboard_sound).
pub struct SendSoundboardSound {
    required {
        sound_id: SoundId,
    }
    optional {
        source_guild_id: GuildId,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_thread`](crate::http::Http::create_thread).
pub struct CreateThread {
    required {
        name: String,
    }
    optional {
        auto_archive_duration: AutoArchiveDuration,
        rate_limit_per_user: u32,
        applied_tags: Vec<ForumTagId>,
        message: CreateMessage,
        kind = "type": ChannelType,
        invitable: bool,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_voice_channel_status`](crate::http::Http::update_voice_channel_status).
pub struct UpdateVoiceChannelStatus {
    required {}
    optional {
        status: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_webhook`](crate::http::Http::create_webhook).
pub struct CreateWebhook {
    required {
        name: String,
    }
    optional {
        avatar: ImageData,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild`](crate::http::Http::update_guild).
pub struct UpdateGuild {
    required {}
    optional {
        name: String,
    }
    nullable {
        description: String,
        region: String,
        icon: ImageData,
        verification_level: VerificationLevel,
        default_message_notifications: NotificationLevel,
        explicit_content_filter: ExplicitContentFilter,
        preferred_locale: Locale,
        afk_timeout: AfkTimeout,
        afk_channel_id: ChannelId,
        system_channel_id: ChannelId,
        splash: ImageData,
        banner: ImageData,
        system_channel_flags: SystemChannelFlags,
        features: Vec<GuildFeature>,
        discovery_splash: ImageData,
        home_header: ImageData,
        rules_channel_id: ChannelId,
        safety_alerts_channel_id: ChannelId,
        public_updates_channel_id: ChannelId,
        premium_progress_bar_enabled: bool,
    }
}
}

body! {
/// Body of [`Http::create_auto_moderation_rule`](crate::http::Http::create_auto_moderation_rule).
pub struct CreateAutoModerationRule {
    required {
        name: String,
        event_type: AutoModerationEvent,
        trigger_type: u32,
    }
    optional {
        actions: Vec<AutoModerationAction>,
        enabled: bool,
        exempt_roles: Vec<RoleId>,
        exempt_channels: Vec<ChannelId>,
        trigger_metadata: TriggerMetadata,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_auto_moderation_rule`](crate::http::Http::update_auto_moderation_rule).
pub struct UpdateAutoModerationRule {
    required {}
    optional {
        name: String,
        event_type: AutoModerationEvent,
        trigger_type: u32,
    }
    nullable {
        actions: Vec<AutoModerationAction>,
        enabled: bool,
        exempt_roles: Vec<RoleId>,
        exempt_channels: Vec<ChannelId>,
        trigger_metadata: TriggerMetadata,
    }
}
}

body! {
/// Body of [`Http::create_guild_ban`](crate::http::Http::create_guild_ban).
pub struct CreateGuildBan {
    required {}
    optional {
        delete_message_seconds: u32,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::delete_guild_ban`](crate::http::Http::delete_guild_ban).
pub struct DeleteGuildBan {
    required {}
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::bulk_create_guild_bans`](crate::http::Http::bulk_create_guild_bans).
pub struct BulkCreateGuildBans {
    required {
        user_ids: Vec<UserId>,
    }
    optional {
        delete_message_seconds: u32,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_guild_channel`](crate::http::Http::create_guild_channel).
pub struct CreateGuildChannel {
    required {
        name: String,
    }
    optional {
        kind = "type": u32,
        position: i32,
        topic: String,
        bitrate: u32,
        user_limit: u32,
        nsfw: bool,
        rate_limit_per_user: u32,
        parent_id: ChannelId,
        permission_overwrites: Vec<PermissionOverwrite>,
        rtc_region: String,
        video_quality_mode: VideoQualityMode,
        default_auto_archive_duration: AutoArchiveDuration,
        default_reaction_emoji: DefaultReaction,
        default_thread_rate_limit_per_user: u32,
        default_sort_order: ForumSortOrder,
        default_forum_layout: ForumLayout,
        default_tag_setting: ThreadTagSetting,
        available_tags: Vec<ForumTag>,
    }
    nullable {}
}
}

body! {
/// One entry in the body of [`Http::bulk_update_guild_channels`](crate::http::Http::bulk_update_guild_channels).
pub struct ChannelPosition {
    required {}
    optional {}
    nullable {
        id: ChannelId,
        position: i32,
        parent_id: ChannelId,
        lock_permissions: bool,
    }
}
}

body! {
/// Body of [`Http::create_guild_emoji`](crate::http::Http::create_guild_emoji).
pub struct CreateGuildEmoji {
    required {
        name: String,
        image: ImageData,
    }
    optional {
        roles: Vec<RoleId>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_emoji`](crate::http::Http::update_guild_emoji).
pub struct UpdateGuildEmoji {
    required {}
    optional {
        name: String,
    }
    nullable {
        roles: Vec<RoleId>,
    }
}
}

body! {
/// Body of [`Http::update_guild_incident_actions`](crate::http::Http::update_guild_incident_actions).
pub struct UpdateGuildIncidentActions {
    required {}
    optional {
        invites_disabled_until: Timestamp,
        dms_disabled_until: Timestamp,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_my_guild_member`](crate::http::Http::update_my_guild_member).
pub struct UpdateMyGuildMember {
    required {}
    optional {}
    nullable {
        nick: String,
        avatar: ImageData,
        bio: String,
        banner: ImageData,
    }
}
}

body! {
/// Body of [`Http::add_guild_member`](crate::http::Http::add_guild_member).
pub struct AddGuildMember {
    required {
        access_token: String,
    }
    optional {
        nick: String,
        roles: Vec<RoleId>,
        mute: bool,
        deaf: bool,
        flags: MemberFlags,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_member`](crate::http::Http::update_guild_member).
pub struct UpdateGuildMember {
    required {}
    optional {}
    nullable {
        nick: String,
        roles: Vec<RoleId>,
        mute: bool,
        deaf: bool,
        channel_id: ChannelId,
        communication_disabled_until: Timestamp,
        flags: MemberFlags,
    }
}
}

body! {
/// Body of [`Http::update_guild_onboarding`](crate::http::Http::update_guild_onboarding).
pub struct UpdateGuildOnboarding {
    required {}
    optional {
        prompts: Vec<OnboardingPromptUpdate>,
        enabled: bool,
        default_channel_ids: Vec<ChannelId>,
        mode: OnboardingMode,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::prune_guild`](crate::http::Http::prune_guild).
pub struct PruneGuild {
    required {}
    optional {
        days: u32,
        compute_prune_count: bool,
        include_roles: Vec<RoleId>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_join_request`](crate::http::Http::update_guild_join_request).
pub struct UpdateGuildJoinRequest {
    required {}
    optional {
        action: String,
    }
    nullable {
        rejection_reason: String,
    }
}
}

body! {
/// Body of [`Http::create_guild_role`](crate::http::Http::create_guild_role).
pub struct CreateGuildRole {
    required {}
    optional {
        name: String,
        permissions: Permissions,
        color: u32,
        colors: RoleColors,
        hoist: bool,
        mentionable: bool,
        icon: ImageData,
        unicode_emoji: String,
    }
    nullable {}
}
}

body! {
/// One entry in the body of [`Http::bulk_update_guild_roles`](crate::http::Http::bulk_update_guild_roles).
pub struct RolePosition {
    required {}
    optional {}
    nullable {
        id: RoleId,
        position: i32,
    }
}
}

body! {
/// Body of [`Http::update_guild_role`](crate::http::Http::update_guild_role).
pub struct UpdateGuildRole {
    required {}
    optional {}
    nullable {
        name: String,
        permissions: Permissions,
        color: u32,
        colors: RoleColors,
        hoist: bool,
        mentionable: bool,
        icon: ImageData,
        unicode_emoji: String,
    }
}
}

body! {
/// Body of [`Http::create_guild_scheduled_event`](crate::http::Http::create_guild_scheduled_event).
pub struct CreateScheduledEvent {
    required {
        name: String,
        scheduled_start_time: Timestamp,
        privacy_level: ScheduledEventPrivacy,
        entity_type: u32,
    }
    optional {
        description: String,
        image: ImageData,
        scheduled_end_time: Timestamp,
        channel_id: ChannelId,
        recurrence_rule: RecurrenceRule,
        entity_metadata: ScheduledEventMetadata,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_scheduled_event`](crate::http::Http::update_guild_scheduled_event).
pub struct UpdateScheduledEvent {
    required {}
    optional {
        name: String,
        scheduled_start_time: Timestamp,
        privacy_level: ScheduledEventPrivacy,
    }
    nullable {
        status: ScheduledEventStatus,
        description: String,
        image: ImageData,
        scheduled_end_time: Timestamp,
        entity_type: u32,
        channel_id: ChannelId,
        recurrence_rule: RecurrenceRule,
        entity_metadata: ScheduledEventMetadata,
    }
}
}

body! {
/// Body of [`Http::create_guild_scheduled_event_exception`](crate::http::Http::create_guild_scheduled_event_exception).
pub struct CreateScheduledEventException {
    required {
        original_scheduled_start_time: Timestamp,
    }
    optional {
        scheduled_start_time: Timestamp,
        scheduled_end_time: Timestamp,
        is_canceled: bool,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_scheduled_event_exception`](crate::http::Http::update_guild_scheduled_event_exception).
pub struct UpdateScheduledEventException {
    required {}
    optional {}
    nullable {
        scheduled_start_time: Timestamp,
        scheduled_end_time: Timestamp,
        is_canceled: bool,
    }
}
}

body! {
/// Body of [`Http::create_guild_soundboard_sound`](crate::http::Http::create_guild_soundboard_sound).
pub struct CreateGuildSoundboardSound {
    required {
        name: String,
        sound: ImageData,
    }
    optional {
        volume: f64,
        emoji_id: EmojiId,
        emoji_name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_soundboard_sound`](crate::http::Http::update_guild_soundboard_sound).
pub struct UpdateGuildSoundboardSound {
    required {}
    optional {
        name: String,
    }
    nullable {
        volume: f64,
        emoji_id: EmojiId,
        emoji_name: String,
    }
}
}

body! {
/// Body of [`Http::update_guild_sticker`](crate::http::Http::update_guild_sticker).
pub struct UpdateGuildSticker {
    required {}
    optional {
        name: String,
        tags: String,
    }
    nullable {
        description: String,
    }
}
}

body! {
/// Body of [`Http::create_guild_template`](crate::http::Http::create_guild_template).
pub struct CreateGuildTemplate {
    required {
        name: String,
    }
    optional {
        description: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_guild_template`](crate::http::Http::update_guild_template).
pub struct UpdateGuildTemplate {
    required {}
    optional {
        name: String,
    }
    nullable {
        description: String,
    }
}
}

body! {
/// Body of [`Http::update_self_voice_state`](crate::http::Http::update_self_voice_state).
pub struct UpdateSelfVoiceState {
    required {}
    optional {}
    nullable {
        request_to_speak_timestamp: Timestamp,
        suppress: bool,
        channel_id: ChannelId,
    }
}
}

body! {
/// Body of [`Http::update_voice_state`](crate::http::Http::update_voice_state).
pub struct UpdateVoiceState {
    required {}
    optional {}
    nullable {
        suppress: bool,
        channel_id: ChannelId,
    }
}
}

body! {
/// Body of [`Http::update_guild_welcome_screen`](crate::http::Http::update_guild_welcome_screen).
pub struct UpdateGuildWelcomeScreen {
    required {}
    optional {}
    nullable {
        description: String,
        welcome_channels: Vec<WelcomeChannel>,
        enabled: bool,
    }
}
}

body! {
/// Body of [`Http::update_guild_widget_settings`](crate::http::Http::update_guild_widget_settings).
pub struct UpdateGuildWidgetSettings {
    required {}
    optional {}
    nullable {
        channel_id: ChannelId,
        enabled: bool,
    }
}
}

body! {
/// Body of [`Http::bulk_add_invite_target_users`](crate::http::Http::bulk_add_invite_target_users).
pub struct BulkAddInviteTargetUsers {
    required {
        user_ids: Vec<UserId>,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::bulk_delete_invite_target_users`](crate::http::Http::bulk_delete_invite_target_users).
pub struct BulkDeleteInviteTargetUsers {
    required {
        user_ids: Vec<UserId>,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`UserHttp::create_or_join_lobby`](crate::http::UserHttp::create_or_join_lobby).
pub struct CreateOrJoinLobby {
    required {
        secret: Secret,
    }
    optional {
        idle_timeout_seconds: u32,
        lobby_metadata: HashMap<String, String>,
        member_metadata: HashMap<String, String>,
        flags: u32,
        name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_lobby`](crate::http::Http::create_lobby).
pub struct CreateLobby {
    required {}
    optional {
        idle_timeout_seconds: u32,
        members: Vec<NewLobbyMember>,
        metadata: HashMap<String, String>,
        flags: u32,
        override_event_webhooks_url: String,
        name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_lobby`](crate::http::Http::update_lobby).
pub struct UpdateLobby {
    required {}
    optional {}
    nullable {
        idle_timeout_seconds: u32,
        metadata: HashMap<String, String>,
        members: Vec<NewLobbyMember>,
        flags: u32,
        override_event_webhooks_url: String,
        name: String,
    }
}
}

body! {
/// Body of [`UserHttp::update_lobby_channel_link`](crate::http::UserHttp::update_lobby_channel_link).
pub struct UpdateLobbyChannelLink {
    required {}
    optional {}
    nullable {
        channel_id: ChannelId,
    }
}
}

body! {
/// Body of [`Http::bulk_update_lobby_members`](crate::http::Http::bulk_update_lobby_members).
pub struct BulkUpdateLobbyMembers {
    required {}
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::add_lobby_member`](crate::http::Http::add_lobby_member).
pub struct AddLobbyMember {
    required {}
    optional {
        metadata: HashMap<String, String>,
        flags: LobbyMemberFlags,
        additional_name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::unmerge_provisional_account`](crate::http::Http::unmerge_provisional_account).
pub struct UnmergeProvisionalAccount {
    required {
        client_id: ApplicationId,
        external_auth_token: Secret,
        external_auth_type: ExternalAuthType,
    }
    optional {
        client_secret: Secret,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::unmerge_provisional_account_as_bot`](crate::http::Http::unmerge_provisional_account_as_bot).
pub struct UnmergeProvisionalAccountAsBot {
    required {
        external_user_id: String,
    }
    optional {}
    nullable {}
}
}

body! {
/// Body of [`Http::create_provisional_token`](crate::http::Http::create_provisional_token).
pub struct CreateProvisionalToken {
    required {
        client_id: ApplicationId,
        external_auth_token: Secret,
        external_auth_type: ExternalAuthType,
    }
    optional {
        client_secret: Secret,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_provisional_token_as_bot`](crate::http::Http::create_provisional_token_as_bot).
pub struct CreateProvisionalTokenAsBot {
    required {
        external_user_id: String,
    }
    optional {
        provisional_user_id: UserId,
        preferred_global_name: String,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_stage_instance`](crate::http::Http::create_stage_instance).
pub struct CreateStageInstance {
    required {
        topic: String,
        channel_id: ChannelId,
    }
    optional {
        privacy_level: StagePrivacy,
        guild_scheduled_event_id: ScheduledEventId,
        send_start_notification: bool,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_stage_instance`](crate::http::Http::update_stage_instance).
pub struct UpdateStageInstance {
    required {}
    optional {
        topic: String,
        privacy_level: StagePrivacy,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_my_user`](crate::http::Http::update_my_user).
pub struct UpdateMyUser {
    required {
        username: String,
    }
    optional {}
    nullable {
        avatar: ImageData,
        banner: ImageData,
    }
}
}

body! {
/// Body of [`UserHttp::update_my_role_connection`](crate::http::UserHttp::update_my_role_connection).
pub struct UpdateMyRoleConnection {
    required {}
    optional {
        platform_name: String,
        platform_username: String,
        metadata: HashMap<String, String>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::create_dm`](crate::http::Http::create_dm).
pub struct CreateDm {
    required {}
    optional {
        recipient_id: UserId,
        access_tokens: Vec<String>,
        nicks: HashMap<UserId, String>,
    }
    nullable {}
}
}

body! {
/// Body of [`Http::update_webhook`](crate::http::Http::update_webhook).
pub struct UpdateWebhook {
    required {}
    optional {
        name: String,
    }
    nullable {
        avatar: ImageData,
        channel_id: ChannelId,
    }
}
}

body! {
/// Body of [`Http::update_webhook_by_token`](crate::http::Http::update_webhook_by_token).
pub struct UpdateWebhookByToken {
    required {}
    optional {
        name: String,
    }
    nullable {
        avatar: ImageData,
    }
}
}

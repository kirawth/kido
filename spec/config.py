"""Naming and typing decisions for spec/generate.py."""

# Operations that take the token of a user. The methods go to `UserHttp` instead of `Http`.
# The spec also allows a bot token for some of them. The docs do not, and a bot has no use for them.
USER_ONLY = {
    "create_or_join_lobby", "edit_lobby_channel_link", "leave_lobby", "create_linked_lobby_guild_invite_for_self",
    "get_lobby_messages", "create_lobby_message", "get_my_oauth2_authorization", "get_openid_connect_userinfo",
    "get_current_user_application_entitlements", "get_application_user_role_connection",
    "update_application_user_role_connection", "delete_application_user_role_connection", "list_my_connections",
    "get_my_guild_member",
}

# Methods with a signature the generator cannot express. They live in http/api/by_hand.rs.
BY_HAND = {"create_interaction_response", "create_guild_sticker", "upload_application_attachment", "update_invite_target_users"}

METHOD_NAMES = {
    "applications_get_activity_instance": "get_activity_instance",
    "bulk_set_application_commands": "set_application_commands",
    "bulk_set_guild_application_commands": "set_guild_application_commands",
    "list_message_reactions_by_emoji": "list_message_reactions",
    "poll_expire": "end_poll",
    "thread_search": "search_threads",
    "guild_search": "search_guild_messages",
    "ban_user_from_guild": "create_guild_ban",
    "unban_user_from_guild": "delete_guild_ban",
    "bulk_ban_users_from_guild": "bulk_create_guild_bans",
    "get_guilds_onboarding": "get_guild_onboarding",
    "put_guilds_onboarding": "update_guild_onboarding",
    "get_guild_join_requests": "list_guild_join_requests",
    "action_guild_join_request": "update_guild_join_request",
    "guild_role_member_counts": "get_guild_role_member_counts",
    "get_guild_webhooks": "list_guild_webhooks",
    "get_entitlements": "list_entitlements",
    "get_sku_subscriptions": "list_sku_subscriptions",
    "invite_resolve": "get_invite",
    "invite_revoke": "delete_invite",
    "get_active_guild_threads": "list_active_guild_threads",
    "get_soundboard_default_sounds": "list_default_soundboard_sounds",
    "get_answer_voters": "list_poll_answer_voters",
    "bulk_remove_invite_target_users": "bulk_delete_invite_target_users",
    "remove_invite_target_user": "delete_invite_target_user",
    "get_bot_gateway": "get_gateway_bot",
    "edit_lobby": "update_lobby",
    "edit_lobby_channel_link": "update_lobby_channel_link",
    "create_linked_lobby_guild_invite_for_self": "create_my_lobby_invite",
    "create_linked_lobby_guild_invite_for_user": "create_lobby_invite",
    "get_lobby_messages": "list_lobby_messages",
    "update_lobby_message_external_moderation_metadata": "set_lobby_message_moderation_metadata",
    "update_user_message_external_moderation_metadata": "set_user_message_moderation_metadata",
    "get_my_oauth2_authorization": "get_my_authorization",
    "get_public_keys": "get_oauth2_keys",
    "get_openid_connect_userinfo": "get_openid_user",
    "partner_sdk_token": "create_provisional_token",
    "bot_partner_sdk_token": "create_provisional_token_as_bot",
    "partner_sdk_unmerge_provisional_account": "unmerge_provisional_account",
    "bot_partner_sdk_unmerge_provisional_account": "unmerge_provisional_account_as_bot",
    "get_current_user_application_entitlements": "list_my_entitlements",
    "get_application_user_role_connection": "get_my_role_connection",
    "update_application_user_role_connection": "update_my_role_connection",
    "delete_application_user_role_connection": "delete_my_role_connection",
}

DEPRECATED = {
    "deprecated_list_pins": "use `list_pins`",
    "deprecated_create_pin": "use `create_pin`",
    "deprecated_delete_pin": "use `delete_pin`",
}

# First path segment -> file name.
GROUPS = {
    "applications": "application", "channels": "channel", "guilds": "guild", "users": "user", "webhooks": "webhook",
    "invites": "invite", "gateway": "misc", "voice": "misc", "oauth2": "application", "skus": "application",
    "soundboard-default-sounds": "misc", "stage-instances": "channel", "sticker-packs": "misc", "stickers": "misc", "lobbies": "lobby", "partner-sdk": "lobby",
}

PATH_TYPES = {
    "webhook_token": "&str", "code": "&str", "instance_id": "&str", "emoji_name": "&ReactionEmoji",
    "overwrite_id": "AnyId", "pack_id": "StickerPackId", "answer_id": "u32", "exception_id": "AnyId",
    "guild_scheduled_event_exception_id": "AnyId", "rule_id": "AutoModerationRuleId", "request_id": "JoinRequestId",
    "sound_id": "SoundId",
    "user_id_1": "UserId", "user_id_2": "UserId",
}

ID_SUFFIXES = [
    ("event_exception_id", "AnyId"), ("scheduled_event_id", "ScheduledEventId"), ("event_id", "ScheduledEventId"),
    ("user_id", "UserId"), ("author_id", "UserId"), ("owner_id", "UserId"), ("creator_id", "UserId"),
    ("recipient_id", "UserId"), ("bot_id", "UserId"), ("mention", "UserId"), ("user", "UserId"), ("participant", "UserId"),
    ("application_id", "ApplicationId"), ("guild_id", "GuildId"), ("channel_id", "ChannelId"), ("parent_id", "ChannelId"), ("thread_id", "ChannelId"),
    ("channel", "ChannelId"), ("message_id", "MessageId"), ("message", "MessageId"), ("webhook_id", "WebhookId"),
    ("role_id", "RoleId"), ("role", "RoleId"), ("mention_role", "RoleId"), ("emoji_id", "EmojiId"),
    ("integration_id", "IntegrationId"), ("lobby_id", "LobbyId"), ("client_id", "ApplicationId"), ("sku_id", "SkuId"), ("sound_id", "SoundId"), ("sticker_id", "StickerId"),
    ("entitlement_id", "EntitlementId"), ("subscription_id", "SubscriptionId"), ("listing_id", "AnyId"),
    ("command_id", "CommandId"), ("team_id", "TeamId"), ("pack_id", "StickerPackId"), ("tag", "ForumTagId"),
    ("target_id", "AnyId"), ("entity_id", "AnyId"), ("asset_id", "AnyId"), ("project_id", "AnyId"), ("version", "AnyId"),
]

STRUCT_IDS = {
    "User": "UserId", "Role": "RoleId", "Guild": "GuildId", "UserGuild": "GuildId", "GuildPreview": "GuildId",
    "InviteGuild": "GuildId", "Widget": "GuildId", "WebhookSourceGuild": "GuildId", "Channel": "ChannelId",
    "ThreadMember": "ChannelId", "ChannelMention": "ChannelId", "WebhookSourceChannel": "ChannelId",
    "InviteChannel": "ChannelId", "WidgetChannel": "ChannelId", "ForumTag": "ForumTagId", "PermissionOverwrite": "AnyId",
    "Emoji": "EmojiId", "PartialEmoji": "EmojiId", "Sticker": "StickerId", "StickerItem": "StickerId", "StickerPack": "StickerPackId",
    "Message": "MessageId", "Attachment": "AttachmentId", "Application": "ApplicationId", "Team": "TeamId",
    "InteractionMetadata": "InteractionId", "MessageInteraction": "InteractionId", "InteractionCallback": "InteractionId",
    "InviteRole": "RoleId", "AuditLogEntry": "AuditLogEntryId", "AutoModerationRule": "AutoModerationRuleId",
    "ScheduledEvent": "ScheduledEventId", "StageInstance": "StageInstanceId", "Webhook": "WebhookId",
    "OnboardingPrompt": "AnyId", "OnboardingOption": "AnyId", "OnboardingPromptUpdate": "AnyId", "OnboardingOptionUpdate": "AnyId",
    "JoinRequest": "JoinRequestId", "Integration": "IntegrationId", "Entitlement": "EntitlementId",
    "Subscription": "SubscriptionId", "ApplicationCommand": "CommandId", "CommandPermissions": "AnyId", "CommandPermission": "AnyId",
    "ChannelPosition": "ChannelId", "RolePosition": "RoleId", "SetApplicationCommands": "CommandId",
    "CommandUpsert": "CommandId",
    "Lobby": "LobbyId", "LobbyMember": "UserId", "NewLobbyMember": "UserId", "LobbyMemberChange": "UserId",
    "LobbyMessage": "MessageId", "ConnectedAccountGuild": "GuildId",
}

# Fields that mean the same thing everywhere.
_IMAGES = ("avatar", "banner", "splash", "discovery_splash", "home_header", "cover_image")
FIELD_NAMES = {
    "position": "i32", "permissions": "Permissions", "allow": "Permissions", "deny": "Permissions",
    "default_member_permissions": "Permissions", "public_flags": "UserFlags", "icon": "ImageHash", "badge": "ImageHash",
    **{field: "ImageHash" for field in _IMAGES},
}

MAP_KEYS = {
    "users": "UserId", "members": "UserId", "roles": "RoleId", "channels": "ChannelId", "integration_types_config": "InstallationKind",
    "authorizing_integration_owners": "InstallationKind", "name_localizations": "Locale", "description_localizations": "Locale",
    "guild_scheduled_event_exception_counts": "AnyId", "nicks": "UserId", "": "RoleId",
}

_UPLOADS = {
    f"{owner}.{field}": "ImageData"
    for owner, fields in {
        "UpdateChannel": ["icon"], "UpdateGuild": ["icon", "splash", "banner", "discovery_splash", "home_header"],
        "UpdateMyGuildMember": ["avatar", "banner"], "CreateGuildRole": ["icon"], "UpdateGuildRole": ["icon"],
        "CreateScheduledEvent": ["image"], "UpdateScheduledEvent": ["image"], "UpdateMyUser": ["avatar", "banner"],
        "CreateWebhook": ["avatar"], "UpdateWebhook": ["avatar"], "UpdateWebhookByToken": ["avatar"],
        "CreateGuildEmoji": ["image"], "CreateApplicationEmoji": ["image"], "UpdateApplication": ["icon", "cover_image"],
        "UpdateMyApplication": ["icon", "cover_image"], "CreateGuildSoundboardSound": ["sound"],
    }.items()
    for field in fields
}

FIELD_TYPES = {
    "CreateChannelInvite.target_type": "InviteTargetType",
    "MessageReference.channel_id": "Option<ChannelId>",
    "ApplicationCommand.id": "Option<CommandId>", "ApplicationCommand.application_id": "Option<ApplicationId>", "ApplicationCommand.version": "Option<AnyId>",
    "ScheduledEventUser.guild_scheduled_event_exception_id": "AnyId", "Embed.type": "Option<String>",
    **_UPLOADS,
    "Guild.region": "Option<String>", "Channel.type": "ChannelType", "SnapshotChannel.type": "ChannelType", "Invite.type": "InviteType", "Webhook.type": "WebhookType",
    "InteractionMetadata.type": "InteractionType", "Sticker.type": "StickerType", "AutoModerationAction.type": "AutoModerationActionType",
    "AutoModerationRule.trigger_type": "AutoModerationTrigger", "ScheduledEvent.entity_type": "ScheduledEventKind",
    "User.flags": "i64", "Member.flags": "MemberFlags", "Role.flags": "RoleFlags", "Channel.flags": "ChannelFlags",
    "Message.flags": "MessageFlags", "Attachment.flags": "AttachmentFlags", "Embed.flags": "EmbedFlags",
    "Application.flags": "ApplicationFlags", "Invite.flags": "InviteFlags", "ThreadMember.flags": "u64",
    "Guild.system_channel_flags": "SystemChannelFlags", "GuildSnapshot.system_channel_flags": "SystemChannelFlags",
    "UpdateGuild.system_channel_flags": "SystemChannelFlags", "UpdateChannel.flags": "ChannelFlags",
    "UpdateGuildMember.flags": "MemberFlags", "AddGuildMember.flags": "MemberFlags", "UpdateApplication.flags": "ApplicationFlags",
    "UpdateMyApplication.flags": "ApplicationFlags", "MessageSnapshotContent.flags": "MessageFlags",
    "Message.components": "Vec<AnyComponent>", "MessageSnapshotContent.components": "Vec<AnyComponent>",
    "Embed.components": "Vec<AnyComponent>", "Message.nonce": "Nonce",
    "Message.referenced_message": "Option<Box<Message>>", "Message.thread": "Option<Box<Channel>>",
    "Message.interaction_metadata": "Option<Box<InteractionMetadata>>", "Message.application": "Option<Box<Application>>",
    "Message.resolved": "Option<Box<ResolvedData>>", "Message.interaction": "Option<Box<MessageInteraction>>",
    "Message.shared_client_theme": "Option<Box<ClientTheme>>", "Message.poll": "Option<Box<Poll>>", "Message.activity": "Option<Box<MessageActivity>>",
    "Message.role_subscription_data": "Option<Box<RoleSubscriptionData>>", "Message.purchase_notification": "Option<Box<PurchaseNotification>>",
    "Message.actor": "Option<Box<User>>", "Message.call": "Option<Box<MessageCall>>",
    "InteractionMetadata.triggering_interaction_metadata": "Option<Box<InteractionMetadata>>",
    "InteractionMetadata.authorizing_integration_owners": "HashMap<InstallationKind, AnyId>",
    "InteractionMetadata.interacted_message_id": "MessageId",
    "Attachment.application": "Option<Box<Application>>", "Invite.guild_scheduled_event": "Option<Box<ScheduledEvent>>",
    "Invite.target_application": "Option<Box<Application>>",
    "ThreadMember.id": "Option<ChannelId>", "ThreadMember.user_id": "Option<UserId>", "ThreadMember.member": "Option<Box<Member>>",
    "Member.user": "Option<User>", "Member.joined_at": "Option<Timestamp>", "InviteChannel.icon": "ImageHash",
    "RoleTags.premium_subscriber": "Present", "RoleTags.available_for_purchase": "Present", "RoleTags.guild_connections": "Present",
    "ThreadMetadata.auto_archive_duration": "u32", "SnapshotRole.id": "AnyId", "SnapshotChannel.id": "AnyId",
    "SnapshotTag.id": "AnyId", "WidgetMember.discriminator": "String", "WidgetMember.avatar": "Option<ImageHash>",
    "WidgetMember.id": "String", "Application.flags_new": "String", "MessageSnapshot.message": "MessageSnapshotContent",
    "AuditLogChange.new_value": "serde_json::Value", "AuditLogChange.old_value": "serde_json::Value",
    "JoinRequestField.response": "serde_json::Value", "JoinRequest.form_responses": "Vec<JoinRequestField>",
    "TeamMember.permissions": "Vec<String>", "PermissionsResult.permissions": "Permissions",
    "ActivityLocation.id": "String", "ScheduledEvent.entity_metadata": "Option<ScheduledEventMetadata>",
    "ScheduledEvent.image": "ImageHash", "WelcomeMessage.author_ids": "Vec<UserId>", "SoundboardSound.volume": "f64",
    "ApplicationCommand.options": "Vec<CommandOption>", "CreateGuildApplicationCommand.options": "Vec<CommandOption>",
    "InteractionCallbackResource.type": "InteractionResponseType", "EntitlementFulfillment": "u32",
    "Entitlement.parent_id": "AnyId", "Subscription.renewal_sku_ids": "Option<Vec<SkuId>>", "GuildSearch.messages": "Vec<Vec<Message>>",
    "RecurrenceRule.by_weekday": "Option<Vec<Weekday>>", "RecurrenceRule.interval": "u32",
    "RecurrenceRule.by_month_day": "Option<Vec<i32>>", "RecurrenceRule.by_year_day": "Option<Vec<i32>>",
    "CreateThread.message": "CreateMessage", "CreateThread.type": "ChannelType", "UpdateGuild.features": "Vec<GuildFeature>",
    "UpdateApplication.description": "ApplicationDescription", "UpdateMyApplication.description": "ApplicationDescription",
    "UpdateApplication.max_participants": "i32", "UpdateMyApplication.max_participants": "i32",
    "Application.max_participants": "i32", "CreateDm.nicks": "HashMap<UserId, String>",
    "GuildSnapshot.afk_timeout": "u32", "SetChannelPermissionOverwrite.type": "OverwriteKind",
    "CreateEntitlement.owner_id": "AnyId", "CreateEntitlement.owner_type": "EntitlementOwnerKind",
    "ListPinsQuery.before": "Timestamp", "PermissionOverwrite.type": "OverwriteKind",
    "PruneGuild.include_roles": "Vec<RoleId>", "ScheduledEventUser.response": "u8",
    "ListMyPrivateArchivedThreadsQuery.before": "ChannelId",
    "SearchGuildMessagesQuery.min_id": "MessageId", "SearchGuildMessagesQuery.max_id": "MessageId",
    "SearchThreadsQuery.min_id": "ChannelId", "SearchThreadsQuery.max_id": "ChannelId", "SearchThreadsQuery.tag": "Vec<ForumTagId>",
    "ListEntitlementsQuery.sku_ids": "Vec<SkuId>", "PreviewPruneGuildQuery.include_roles": "Vec<RoleId>",
    "CountGuildScheduledEventUsersQuery.guild_scheduled_event_exception_ids": "Vec<AnyId>",
    "MessageReaction.emoji": "PartialEmoji", "ConnectedAccount.id": "String", "VoiceRegion.id": "String",
    "ListGuildJoinRequestsQuery.before": "JoinRequestId", "ListGuildJoinRequestsQuery.after": "JoinRequestId",
    "Webhook.token": "Secret", "CreateOrJoinLobby.secret": "Secret", "CreateProvisionalToken.client_secret": "Secret",
    "CreateProvisionalToken.external_auth_token": "Secret", "UnmergeProvisionalAccount.client_secret": "Secret",
    "UnmergeProvisionalAccount.external_auth_token": "Secret", "ProvisionalToken.access_token": "Secret",
    "ProvisionalToken.id_token": "Secret", "ProvisionalToken.refresh_token": "Secret", "ProvisionalToken.expires_at_s": "i64",
    "Lobby.linked_channel": "Option<Box<Channel>>", "Lobby.flags": "u32", "CreateOrJoinLobby.flags": "u32", "CreateLobby.flags": "u32",
    "UpdateLobby.flags": "u32", "LobbyMember.flags": "LobbyMemberFlags", "NewLobbyMember.flags": "LobbyMemberFlags",
    "LobbyMemberChange.flags": "LobbyMemberFlags", "AddLobbyMember.flags": "LobbyMemberFlags", "LobbyMessage.flags": "MessageFlags",
    "CreateLobby.members": "Vec<NewLobbyMember>", "UpdateLobby.members": "Vec<NewLobbyMember>",
    "OpenIdUser.sub": "UserId", "ConnectedAccountIntegration.id": "String", "ListMyEntitlementsQuery.sku_ids": "Vec<SkuId>",
}
for _query, _id in {
    "ListEntitlementsQuery": "EntitlementId", "ListMessagesQuery": "MessageId", "ListGuildAuditLogEntriesQuery": "AuditLogEntryId",
    "ListGuildBansQuery": "UserId", "ListGuildScheduledEventUsersQuery": "UserId", "ListGuildScheduledEventExceptionUsersQuery": "UserId",
    "ListSkuSubscriptionsQuery": "SubscriptionId", "ListMyGuildsQuery": "GuildId", "ListMessageReactionsQuery": "UserId",
    "ListPollAnswerVotersQuery": "UserId", "ListThreadMembersQuery": "UserId", "ListGuildMembersQuery": "UserId",
}.items():
    for _field in ("before", "after", "around"):
        FIELD_TYPES[f"{_query}.{_field}"] = _id

SKIP_FIELDS = {"UpdateApplication.type", "UpdateMyApplication.type", "CreateGuildBan.delete_message_days", "ApplicationCommand.dm_permission",
               "CreateGuildApplicationCommand.dm_permission", "UpdateGuildApplicationCommand.dm_permission",
               "CreateApplicationCommand.dm_permission", "UpdateApplicationCommand.dm_permission"}
# Fields that read null and missing as empty.
PLAIN_FIELDS = {"ResolvedData.users", "ResolvedData.members", "ResolvedData.channels", "ResolvedData.roles"}

COMMA_LISTS = {"sku_ids", "include_roles", "tag"}

BODIES = {
    "create_message": "CreateMessage", "update_message": "EditMessage", "execute_webhook": "ExecuteWebhook",
    "update_webhook_message": "EditMessage", "update_original_webhook_message": "EditMessage",
    "set_application_commands": "&[ApplicationCommand]", "set_guild_application_commands": "&[ApplicationCommand]",
    "create_application_command": "&ApplicationCommand", "create_guild_application_command": "&ApplicationCommand",
    "update_application_command": "&ApplicationCommand", "update_guild_application_command": "&ApplicationCommand",
    "update_application_role_connections_metadata": "&[RoleConnectionMetadata]",
    "execute_github_compatible_webhook": "&serde_json::Value", "execute_slack_compatible_webhook": "&serde_json::Value",
    "create_lobby_message": "CreateLobbyMessage",
    "set_lobby_message_moderation_metadata": "&HashMap<String, String>",
    "set_user_message_moderation_metadata": "&HashMap<String, String>",
}
BODY_NAMES = {
    "create_guild_scheduled_event": "CreateScheduledEvent", "update_guild_scheduled_event": "UpdateScheduledEvent",
    "create_guild_scheduled_event_exception": "CreateScheduledEventException",
    "update_guild_scheduled_event_exception": "UpdateScheduledEventException",
}
# Bodies that may carry files and are checked before sending.
MESSAGE_BODIES = {"CreateMessage", "EditMessage", "ExecuteWebhook", "CreateThread"}
ARRAY_BODIES = {"bulk_update_guild_channels": "ChannelPosition", "bulk_update_guild_roles": "RolePosition", "bulk_update_lobby_members": "LobbyMemberChange"}
# Objects inside other bodies that need a builder of their own: name -> schema and documentation.
PART_BODIES = {"NewLobbyMember": ("LobbyMemberRequest", "A user to put into a lobby.")}

RESPONSES = {
    "get_guild_widget_png": ("Bytes", "bytes"), "get_invite_target_users": ("Bytes", "bytes"),
    "trigger_typing_indicator": ("()", "empty"), "execute_slack_compatible_webhook": ("()", "empty"),
    "update_guild_member": ("Member", "json"), "add_group_dm_user": ("Option<Channel>", "optional"),
    "search_threads": ("Search<ThreadSearch>", "search"), "search_guild_messages": ("Search<GuildSearch>", "search"),
}

ENUM_DEFAULTS = {"InteractionType": 1}
VARIANT_NAMES = {
    "FulfillmentStatus": {0: "Unset"},
    "Locale": {
        "ar": "Arabic", "bg": "Bulgarian", "cs": "Czech", "da": "Danish", "de": "German", "el": "Greek", "en-GB": "EnglishGb",
        "en-US": "EnglishUs", "es-419": "SpanishLatam", "es-ES": "SpanishSpain", "fi": "Finnish", "fr": "French", "he": "Hebrew",
        "hi": "Hindi", "hr": "Croatian", "hu": "Hungarian", "id": "Indonesian", "it": "Italian", "ja": "Japanese", "ko": "Korean",
        "lt": "Lithuanian", "nl": "Dutch", "no": "Norwegian", "pl": "Polish", "pt-BR": "PortugueseBrazil", "ro": "Romanian",
        "ru": "Russian", "sv-SE": "Swedish", "th": "Thai", "tr": "Turkish", "uk": "Ukrainian", "vi": "Vietnamese",
        "zh-CN": "ChineseSimplified", "zh-TW": "ChineseTraditional",
    },
}


def _enum(module, source, extra=()):
    return {"module": module, "from": source, "extra": extra}


# `extra` lists values that the docs describe and the spec leaves out.
ENUMS = {
    "PremiumType": _enum("user", "PremiumTypes"),
    "NameplatePalette": _enum("user", "NameplatePalette"),
    "Locale": _enum("user", "AvailableLocalesEnum"),
    "ChannelType": _enum("channel", "ChannelTypes", [("GUILD_MEDIA", 16)]),
    "OverwriteKind": _enum("channel", "ChannelPermissionOverwrites"),
    "VideoQualityMode": _enum("channel", "VideoQualityModes"),
    "ForumSortOrder": _enum("channel", "ThreadSortOrder"),
    "ForumLayout": _enum("channel", "ForumLayout"),
    "ThreadTagSetting": _enum("channel", "ThreadSearchTagSetting"),
    "ThreadSort": _enum("channel", "ThreadSortingMode"),
    "SortOrder": _enum("channel", "SortingOrder"),
    "StagePrivacy": _enum("channel", "StageInstancesPrivacyLevels"),
    "AutoArchiveDuration": _enum("channel", "ThreadAutoArchiveDuration"),
    "MessageType": _enum("message", "MessageType", [("PURCHASE_NOTIFICATION", 44)]),
    "MessageReferenceType": _enum("message", "MessageReferenceType", [("FORWARD", 1)]),
    "ReactionType": _enum("message", "ReactionTypes"),
    "MessageActivityType": _enum("message", "ActivityActionTypes"),
    "PollLayout": _enum("message", "PollLayoutTypes"),
    "BaseTheme": _enum("message", "MessageShareCustomUserThemeBaseTheme"),
    "PurchaseType": _enum("message", "PurchaseType"),
    "MentionKind": _enum("message", "AllowedMentionTypes"),
    "StickerType": _enum("message", "StickerTypes"),
    "StickerFormat": _enum("message", "StickerFormatTypes"),
    "MessageSort": _enum("message", "SortingMode"),
    "SearchAuthor": _enum("message", "AuthorType"),
    "SearchHas": _enum("message", "HasOption"),
    "SearchEmbedType": _enum("message", "SearchableEmbedType"),
    "GuildFeature": _enum("guild", "GuildFeatures"),
    "VerificationLevel": _enum("guild", "VerificationLevels"),
    "NotificationLevel": _enum("guild", "UserNotificationSettings"),
    "MfaLevel": _enum("guild", "GuildMFALevel"),
    "ExplicitContentFilter": _enum("guild", "GuildExplicitContentFilterTypes"),
    "PremiumTier": _enum("guild", "PremiumGuildTiers"),
    "NsfwLevel": _enum("guild", "GuildNSFWContentLevel"),
    "AfkTimeout": _enum("guild", "AfkTimeouts"),
    "OnboardingMode": _enum("guild", "GuildOnboardingMode"),
    "OnboardingPromptType": _enum("guild", "OnboardingPromptType"),
    "WidgetStyle": _enum("guild", "WidgetImageStyles"),
    "NewMemberActionType": _enum("guild", "NewMemberActionType"),
    "JoinRequestStatus": _enum("guild", "GuildJoinRequestApplicationStatus"),
    "JoinRequestFieldType": _enum("guild", "GuildMemberVerificationFormFieldType"),
    "IntegrationType": _enum("guild", "IntegrationTypes"),
    "ExpireBehavior": _enum("guild", "IntegrationExpireBehaviorTypes"),
    "ExpireGracePeriod": _enum("guild", "IntegrationExpireGracePeriodTypes"),
    "WebhookType": _enum("guild", "WebhookTypes"),
    "InviteType": _enum("guild", "InviteTypes"),
    "InviteTargetType": _enum("guild", "InviteTargetTypes"),
    "InviteJobStatus": _enum("guild", "TargetUsersJobStatusTypes"),
    "AuditLogEvent": _enum("moderation", "AuditLogActionTypes"),
    "AutoModerationTrigger": _enum("moderation", "AutomodTriggerType"),
    "AutoModerationEvent": _enum("moderation", "AutomodEventType"),
    "AutoModerationActionType": _enum("moderation", "AutomodActionType"),
    "KeywordPreset": _enum("moderation", "AutomodKeywordPresetType"),
    "ScheduledEventKind": _enum("event", "GuildScheduledEventEntityTypes"),
    "ScheduledEventStatus": _enum("event", "GuildScheduledEventStatuses"),
    "ScheduledEventPrivacy": _enum("event", "GuildScheduledEventPrivacyLevels"),
    "Frequency": _enum("event", "RecurrenceRuleFrequencies"),
    "Weekday": _enum("event", "RecurrenceRuleWeekdays"),
    "Month": _enum("event", "RecurrenceRuleMonths"),
    "InteractionType": _enum("interaction", "InteractionTypes"),
    "InteractionResponseType": _enum("interaction", "InteractionCallbackTypes", [("PREMIUM_REQUIRED", 10)]),
    "InteractionContext": _enum("interaction", "InteractionContextType"),
    "InstallationKind": _enum("interaction", "ApplicationIntegrationType"),
    "CommandType": _enum("interaction", "ApplicationCommandType"),
    "CommandHandler": _enum("interaction", "ApplicationCommandHandler"),
    "CommandOptionType": _enum("interaction", "ApplicationCommandOptionType"),
    "CommandPermissionType": _enum("interaction", "ApplicationCommandPermissionType"),
    "OAuth2Scope": _enum("application", "OAuth2Scopes"),
    "ApplicationType": _enum("application", "ApplicationTypes"),
    "ApplicationContentFilter": _enum("application", "ApplicationExplicitContentFilterTypes"),
    "EventWebhooksStatus": _enum("application", "ApplicationEventWebhooksStatus"),
    "EventWebhookType": _enum("application", "ActionTypes"),
    "TeamRole": _enum("application", "TeamMemberRoles"),
    "MembershipState": _enum("application", "TeamMembershipStates"),
    "RoleConnectionMetadataType": _enum("application", "MetadataItemTypes"),
    "ActivityLocationKind": _enum("application", "EmbeddedActivityLocationKind"),
    "EntitlementType": _enum("application", "EntitlementTypes", [
        ("PURCHASE", 1), ("PREMIUM_SUBSCRIPTION", 2), ("DEVELOPER_GIFT", 3), ("TEST_MODE_PURCHASE", 4),
        ("FREE_PURCHASE", 5), ("USER_GIFT", 6), ("PREMIUM_PURCHASE", 7)]),
    "EntitlementOwnerKind": _enum("application", "EntitlementOwnerTypes"),
    "FulfillmentStatus": _enum("application", "EntitlementTenantFulfillmentStatusResponse"),
    "SubscriptionStatus": _enum("application", "SubscriptionResponseStatusType"),
    "ConnectedService": _enum("application", "ConnectedAccountProviders"),
    "ConnectionVisibility": _enum("application", "ConnectedAccountVisibility"),
    "ExternalAuthType": _enum("lobby", "ApplicationIdentityProviderAuthType"),
}

_WEBHOOKS = ["GuildIncomingWebhookResponse", "ApplicationIncomingWebhookResponse", "ChannelFollowerWebhookResponse"]
_CHANNELS = ["GuildChannelResponse", "PrivateChannelResponse", "PrivateGroupChannelResponse", "ThreadResponse"]
_EVENTS = ["ExternalScheduledEventResponse", "StageScheduledEventResponse", "VoiceScheduledEventResponse", "ScheduledEventResponse"]
_RULES = ["KeywordRuleResponse", "DefaultKeywordRuleResponse", "MLSpamRuleResponse", "MentionSpamRuleResponse", "UserProfileRuleResponse"]


def _s(*sources, sent=False, extra=(), doc=None):
    return {"from": list(sources), "sent": sent, "extra": extra, "doc": doc}


STRUCTS = {
    "user": {
        "User": _s("UserResponse", "UserPIIResponse", doc="A Discord user. `email`, `locale` and `mfa_enabled` are only set for the bot's own user."),
        "InviteRecipient": _s("InviteChannelRecipientResponse"),
        "AvatarDecoration": _s("UserAvatarDecorationResponse"),
        "Collectibles": _s("UserCollectiblesResponse"),
        "Nameplate": _s("UserNameplateResponse"),
        "PrimaryGuild": _s("UserPrimaryGuildResponse"),
    },
    "channel": {
        "Channel": _s(*_CHANNELS, "CreatedThreadResponse", doc="Any kind of channel, including threads and DMs. `kind` says which fields apply.", extra=[
            ("Set on `THREAD_CREATE` when the thread was just created.", "newly_created", "bool")]),
        "ThreadMetadata": _s("ThreadMetadataResponse"),
        "ThreadMember": _s("ThreadMemberResponse", extra=[("Guild of the thread. Only set on gateway events.", "guild_id", "Option<GuildId>")]),
        "ForumTag": _s("ForumTagResponse", "UpdateThreadTagRequest", "CreateOrUpdateThreadTagRequest", sent=True),
        "DefaultReaction": _s("DefaultReactionEmojiResponse", "UpdateDefaultReactionEmojiRequest", sent=True),
        "PermissionOverwrite": _s("ChannelPermissionOverwriteResponse", "ChannelPermissionOverwriteRequest", sent=True),
        "ThreadList": _s("ThreadsResponse"),
        "ThreadSearch": _s("ThreadSearchResponse"),
        "FollowedChannel": _s("ChannelFollowerResponse"),
        "StageInstance": _s("StageInstanceResponse"),
        "PermissionsResult": _s("PermissionsResponse"),
    },
    "message": {
        "Message": _s("MessageResponse", "BasicMessageResponse", "SearchMessageResponse", doc="A message in a channel.", extra=[
            ("Guild it was sent in. Only set on gateway events.", "guild_id", "Option<GuildId>"),
            ("The author's member data. Only set on gateway events.", "member", "Option<Member>"),
            ("Type of the channel. Only set on gateway events.", "channel_type", "Option<ChannelType>")]),
        "MessageSnapshot": _s("MessageSnapshotResponse"),
        "MessageSnapshotContent": _s("MinimalContentMessageResponse"),
        "MessageLobbyMember": _s("MessageLobbyMemberResponse"),
        "Attachment": _s("MessageAttachmentResponse", "AttachmentResponse"),
        "ApplicationAttachment": _s("ActivitiesAttachmentResponse"),
        "MessageReaction": _s("MessageReactionResponse"),
        "ReactionCounts": _s("MessageReactionCountDetailsResponse"),
        "PartialEmoji": _s("MessageReactionEmojiResponse", "SettingsEmojiResponse", "PollEmojiCreateRequest", "ComponentEmojiResponse", "PollEmoji", sent=True, doc="An emoji by ID and name. Unicode emoji have no ID."),
        "MessageReference": _s("MessageReferenceResponse", "MessageReferenceRequest", sent=True),
        "MessageCall": _s("MessageCallResponse"),
        "MessageActivity": _s("MessageActivityResponse"),
        "StickerItem": _s("MessageStickerItemResponse"),
        "RoleSubscriptionData": _s("MessageRoleSubscriptionDataResponse"),
        "PurchaseNotification": _s("PurchaseNotificationResponse"),
        "ProductPurchase": _s("GuildProductPurchaseResponse"),
        "ChannelMention": _s("MessageMentionChannelResponse"),
        "InteractionMetadata": _s("ApplicationCommandInteractionMetadataResponse", "MessageComponentInteractionMetadataResponse", "ModalSubmitInteractionMetadataResponse"),
        "MessageInteraction": _s("MessageInteractionResponse"),
        "ResolvedData": _s("ResolvedObjectsResponse", doc="Full objects for the IDs in an interaction or message.", extra=[
            ("Messages by ID.", "messages", "HashMap<MessageId, Message>"), ("Attachments by ID.", "attachments", "HashMap<AttachmentId, Attachment>")]),
        "Embed": _s("MessageEmbedResponse", "RichEmbed", sent=True, doc="An embed. Build one with [`Embed::new`]."),
        "EmbedField": _s("MessageEmbedFieldResponse", "RichEmbedField", sent=True),
        "EmbedAuthor": _s("MessageEmbedAuthorResponse", "RichEmbedAuthor", sent=True),
        "EmbedFooter": _s("MessageEmbedFooterResponse", "RichEmbedFooter", sent=True),
        "EmbedMedia": _s("MessageEmbedImageResponse", "MessageEmbedVideoResponse", "MessageEmbedAudioResponse", "RichEmbedImage", "RichEmbedThumbnail", "RichEmbedVideo", "RichEmbedAudio", sent=True),
        "EmbedProvider": _s("MessageEmbedProviderResponse", "RichEmbedProvider", sent=True),
        "Poll": _s("PollResponse"),
        "PollMedia": _s("PollMediaResponse", "PollMediaCreateRequest", "PollMedia", sent=True),
        "PollAnswer": _s("PollAnswerResponse"),
        "PollResults": _s("PollResultsResponse"),
        "PollAnswerCount": _s("PollResultsEntryResponse"),
        "PollVoters": _s("PollAnswerDetailsResponse"),
        "ClientTheme": _s("CustomClientThemeResponse", "CustomClientThemeShareRequest", sent=True),
        "PinnedMessages": _s("PinnedMessagesResponse"),
        "PinnedMessage": _s("PinnedMessageResponse"),
        "GuildSearch": _s("GuildSearchResponse"),
        "SearchIndexing": _s("SearchIndexNotReadyResponse", doc="Discord is still building the search index. Try again after `retry_after` seconds."),
        "Sticker": _s("GuildStickerResponse", "StandardStickerResponse"),
        "StickerPack": _s("StickerPackResponse"),
        "StickerPacks": _s("StickerPackCollectionResponse"),
        "Emoji": _s("EmojiResponse"),
        "Emojis": _s("ListApplicationEmojisResponse"),
        "SoundboardSound": _s("SoundboardSoundResponse"),
        "SoundboardSounds": _s("ListGuildSoundboardSoundsResponse"),
    },
    "guild": {
        "Guild": _s("GuildResponse", "GuildWithCountsResponse", doc="A guild. The fields after `approximate_presence_count` are only set on `GUILD_CREATE`.", extra=[
            ("When the bot joined.", "joined_at", "Option<Timestamp>"),
            ("Whether offline members are left out.", "large", "bool"),
            ("Whether the guild has an outage. Only `id` is set then.", "unavailable", "bool"),
            ("Number of members.", "member_count", "Option<u32>"),
            ("Who is in a voice channel. `guild_id` is not set.", "voice_states", "Vec<VoiceState>"),
            ("Members, incomplete for large guilds.", "members", "Vec<Member>"),
            ("Channels.", "channels", "Vec<Channel>"),
            ("Active threads the bot can see.", "threads", "Vec<Channel>"),
            ("Presences of the members.", "presences", "Vec<presence::Presence>"),
            ("Running stages.", "stage_instances", "Vec<StageInstance>"),
            ("Scheduled events.", "guild_scheduled_events", "Vec<ScheduledEvent>"),
            ("Soundboard sounds.", "soundboard_sounds", "Vec<SoundboardSound>")]),
        "GuildIncidents": _s("GuildIncidentsDataResponse"),
        "Member": _s("GuildMemberResponse", "PrivateGuildMemberResponse", "BasicGuildMemberResponse", doc="A user's membership in a guild. `user` is missing on messages and in resolved data.", extra=[
            ("Guild of the member. Only set on gateway events.", "guild_id", "Option<GuildId>")]),
        "Role": _s("GuildRoleResponse"),
        "RoleColors": _s("GuildRoleColorsResponse", "RoleColors", "GuildTemplateRoleColorsResponse", sent=True),
        "RoleTags": _s("GuildRoleTagsResponse"),
        "GuildPreview": _s("GuildPreviewResponse"),
        "UserGuild": _s("MyGuildResponse", doc="A guild as listed for the current user."),
        "Ban": _s("GuildBanResponse"),
        "BulkBan": _s("BulkBanUsersResponse"),
        "Prune": _s("GuildPruneResponse"),
        "VanityUrl": _s("VanityURLResponse"),
        "VanityUrlError": _s("VanityURLErrorResponse"),
        "WelcomeScreen": _s("GuildWelcomeScreenResponse"),
        "WelcomeChannel": _s("GuildWelcomeScreenChannelResponse", "GuildWelcomeChannel", sent=True),
        "Onboarding": _s("GuildOnboardingResponse", "UserGuildOnboardingResponse"),
        "OnboardingPrompt": _s("OnboardingPromptResponse"),
        "OnboardingOption": _s("OnboardingPromptOptionResponse"),
        "OnboardingPromptUpdate": _s("UpdateOnboardingPromptRequest", sent=True),
        "OnboardingOptionUpdate": _s("OnboardingPromptOptionRequest", sent=True),
        "Widget": _s("WidgetResponse"),
        "WidgetMember": _s("WidgetMember"),
        "WidgetChannel": _s("WidgetChannel"),
        "WidgetActivity": _s("WidgetActivity"),
        "WidgetSettings": _s("WidgetSettingsResponse"),
        "HomeSettings": _s("GuildHomeSettingsResponse"),
        "WelcomeMessage": _s("WelcomeMessageResponse"),
        "NewMemberAction": _s("NewMemberActionResponse"),
        "ResourceChannel": _s("ResourceChannelResponse"),
        "JoinRequest": _s("GuildJoinRequestResponse"),
        "JoinRequests": _s("GuildJoinRequestsListResponse"),
        "JoinRequestField": _s("TextInputFormFieldResponse", "ParagraphFormFieldResponse", "TermsFormFieldResponse", "MultipleChoiceFormFieldResponse"),
        "Integration": _s("DiscordIntegrationResponse", "GuildSubscriptionIntegrationResponse", "ExternalConnectionIntegrationResponse", "PartialDiscordIntegrationResponse", "PartialExternalConnectionIntegrationResponse", "PartialGuildSubscriptionIntegrationResponse", extra=[
            ("Guild it belongs to. Only set on gateway events.", "guild_id", "Option<GuildId>")]),
        "IntegrationAccount": _s("AccountResponse"),
        "Invite": _s("GuildInviteResponse", "GroupDMInviteResponse", "FriendInviteResponse"),
        "InviteGuild": _s("InviteGuildResponse"),
        "InviteChannel": _s("InviteChannelResponse"),
        "InviteRole": _s("InviteGuildRoleResponse"),
        "InviteTargetJob": _s("TargetUsersJobStatusResponse"),
        "Template": _s("GuildTemplateResponse"),
        "GuildSnapshot": _s("GuildTemplateSnapshotResponse"),
        "SnapshotRole": _s("GuildTemplateRoleResponse"),
        "SnapshotChannel": _s("GuildTemplateChannelResponse"),
        "SnapshotTag": _s("GuildTemplateChannelTags"),
        "VoiceState": _s("VoiceStateResponse"),
        "VoiceRegion": _s("VoiceRegionResponse"),
        "Webhook": _s(*_WEBHOOKS),
        "WebhookSourceGuild": _s("WebhookSourceGuildResponse"),
        "WebhookSourceChannel": _s("WebhookSourceChannelResponse"),
    },
    "moderation": {
        "AuditLog": _s("GuildAuditLogResponse"),
        "AuditLogEntry": _s("AuditLogEntryResponse", extra=[("Guild it belongs to. Only set on gateway events.", "guild_id", "Option<GuildId>")]),
        "AuditLogChange": _s("AuditLogObjectChangeResponse"),
        "AutoModerationRule": _s(*_RULES),
        "TriggerMetadata": _s("KeywordTriggerMetadataResponse", "DefaultKeywordListTriggerMetadataResponse", "MentionSpamTriggerMetadataResponse", "MLSpamTriggerMetadataResponse", "UserProfileMetadataResponse",
                              "KeywordTriggerMetadata", "DefaultKeywordListTriggerMetadata", "MentionSpamTriggerMetadata", "MLSpamTriggerMetadata", "UserProfileMetadata", sent=True),
        "AutoModerationAction": _s("BlockMessageActionResponse", "FlagToChannelActionResponse", "UserCommunicationDisabledActionResponse", "QuarantineUserActionResponse",
                                   "BlockMessageAction", "FlagToChannelAction", "UserCommunicationDisabledAction", "QuarantineUserAction", sent=True),
        "ActionMetadata": _s("BlockMessageActionMetadataResponse", "FlagToChannelActionMetadataResponse", "UserCommunicationDisabledActionMetadataResponse", "QuarantineUserActionMetadataResponse",
                             "BlockMessageActionMetadata", "FlagToChannelActionMetadata", "UserCommunicationDisabledActionMetadata", "QuarantineUserActionMetadata", sent=True),
    },
    "event": {
        "ScheduledEvent": _s(*_EVENTS),
        "ScheduledEventException": _s("GuildScheduledEventExceptionResponse"),
        "ScheduledEventMetadata": _s("EntityMetadataExternalResponse", "EntityMetadataVoiceResponse", "EntityMetadataStageInstanceResponse", "EntityMetadataExternal", "EntityMetadataVoice", "EntityMetadataStageInstance", sent=True),
        "RecurrenceRule": _s("RecurrenceRuleResponse", "RecurrenceRule", sent=True),
        "NthWeekday": _s("ByNWeekdayResponse", "ByNWeekday", sent=True),
        "ScheduledEventUser": _s("ScheduledEventUserResponse"),
        "ScheduledEventUserCount": _s("ScheduledEventUserCountResponse"),
    },
    "interaction": {
        "ApplicationCommand": _s("ApplicationCommandResponse", sent=True, doc="An application command, as registered with Discord."),
        "CommandPermissions": _s("CommandPermissionsResponse"),
        "CommandPermission": _s("CommandPermissionResponse", "ApplicationCommandPermission", sent=True),
        "InteractionCallbackResponse": _s("InteractionCallbackResponse"),
        "InteractionCallback": _s("InteractionResponse"),
        "InteractionCallbackResource": _s("CreateMessageInteractionCallbackResponse", "UpdateMessageInteractionCallbackResponse", "LaunchActivityInteractionCallbackResponse"),
        "LaunchedActivity": _s("ActivityInstanceCallbackResponse"),
    },
    "application": {
        "Application": _s("PrivateApplicationResponse", "ApplicationResponse", "BasicApplicationResponseWithBot", "InviteApplicationResponse", "IntegrationApplicationResponse", doc="An application. Most fields are only set for the bot's own application."),
        "InstallParams": _s("ApplicationOAuth2InstallParamsResponse", "ApplicationOAuth2InstallParams", sent=True),
        "InstallConfig": _s("ApplicationIntegrationTypeConfigurationResponse", "ApplicationIntegrationTypeConfiguration", sent=True),
        "Team": _s("TeamResponse"),
        "TeamMember": _s("TeamMemberResponse"),
        "Entitlement": _s("EntitlementResponse"),
        "Subscription": _s("SubscriptionResponse"),
        "ActivityInstance": _s("EmbeddedActivityInstance"),
        "ActivityLocation": _s("GuildChannelLocation", "PrivateChannelLocation"),
        "RoleConnectionMetadata": _s("ApplicationRoleConnectionsMetadataItemResponse", "ApplicationRoleConnectionsMetadataItemRequest", sent=True),
        "GatewayInfo": _s("GatewayResponse"),
        "GatewayBotInfo": _s("GatewayBotResponse"),
        "SessionStartLimit": _s("GatewayBotSessionStartLimitResponse"),
        "Authorization": _s("OAuth2GetAuthorizationResponse", doc="What a user token may do. `user` needs the `identify` scope."),
        "OAuth2Keys": _s("OAuth2GetKeys", doc="Public keys that Discord signs OpenID Connect tokens with."),
        "OAuth2Key": _s("OAuth2Key"),
        "OpenIdUser": _s("OAuth2GetOpenIDConnectUserInfoResponse", doc="A user as OpenID Connect describes them."),
        "RoleConnection": _s("ApplicationUserRoleConnectionResponse", doc="What an application says about a user for linked roles."),
        "ConnectedAccount": _s("ConnectedAccountResponse", doc="An account on another service that a user linked."),
        "ConnectedAccountIntegration": _s("ConnectedAccountIntegrationResponse"),
        "ConnectedAccountGuild": _s("ConnectedAccountGuildResponse"),
    },
    "lobby": {
        "Lobby": _s("LobbyResponse", doc="A lobby of the Discord Social SDK."),
        "LobbyMember": _s("LobbyMemberResponse"),
        "LobbyMessage": _s("LobbyMessageResponse", doc="A message in a lobby.", extra=[
            ("When it was sent. Only set on webhook events.", "timestamp", "Option<Timestamp>"),
            ("When it was last edited. Only set on webhook events.", "edited_timestamp", "Option<Timestamp>")]),
        "LobbyInvite": _s("LobbyGuildInviteResponse", doc="An invite to the channel that is linked to a lobby."),
        "ProvisionalToken": _s("ProvisionalTokenResponse", doc="Tokens of a provisional account."),
    },
}

TYPE_NAMES = {"SnowflakeType": "AnyId"}

// Written by spec/generate.py. Edit spec/config.py instead of this file.

//! Query parameters for REST requests.

use super::body::CommaList;
use super::*;

body! {
/// Query of [`Http::list_application_commands`](crate::http::Http::list_application_commands).
pub struct ListApplicationCommandsQuery {
    required {}
    optional {
        with_localizations: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_entitlements`](crate::http::Http::list_entitlements).
pub struct ListEntitlementsQuery {
    required {}
    optional {
        user_id: UserId,
        sku_ids: CommaList<SkuId>,
        guild_id: GuildId,
        before: EntitlementId,
        after: EntitlementId,
        limit: u32,
        exclude_ended: bool,
        exclude_deleted: bool,
        only_active: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_application_commands`](crate::http::Http::list_guild_application_commands).
pub struct ListGuildApplicationCommandsQuery {
    required {}
    optional {
        with_localizations: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_messages`](crate::http::Http::list_messages).
pub struct ListMessagesQuery {
    required {}
    optional {
        around: MessageId,
        before: MessageId,
        after: MessageId,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_pins`](crate::http::Http::list_pins).
pub struct ListPinsQuery {
    required {}
    optional {
        before: Timestamp,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_message_reactions`](crate::http::Http::list_message_reactions).
pub struct ListMessageReactionsQuery {
    required {}
    optional {
        after: UserId,
        limit: u32,
        kind = "type": ReactionType,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_channel_member_permissions`](crate::http::Http::get_channel_member_permissions).
pub struct GetChannelMemberPermissionsQuery {
    required {}
    optional {
        implicit: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_channel_role_permissions`](crate::http::Http::get_channel_role_permissions).
pub struct GetChannelRolePermissionsQuery {
    required {}
    optional {
        implicit: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_poll_answer_voters`](crate::http::Http::list_poll_answer_voters).
pub struct ListPollAnswerVotersQuery {
    required {}
    optional {
        after: UserId,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_thread_members`](crate::http::Http::list_thread_members).
pub struct ListThreadMembersQuery {
    required {}
    optional {
        with_member: bool,
        limit: u32,
        after: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_thread_member`](crate::http::Http::get_thread_member).
pub struct GetThreadMemberQuery {
    required {}
    optional {
        with_member: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_private_archived_threads`](crate::http::Http::list_private_archived_threads).
pub struct ListPrivateArchivedThreadsQuery {
    required {}
    optional {
        before: Timestamp,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_public_archived_threads`](crate::http::Http::list_public_archived_threads).
pub struct ListPublicArchivedThreadsQuery {
    required {}
    optional {
        before: Timestamp,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::search_threads`](crate::http::Http::search_threads).
pub struct SearchThreadsQuery {
    required {}
    optional {
        name: String,
        slop: u32,
        min_id: ChannelId,
        max_id: ChannelId,
        tag: CommaList<ForumTagId>,
        tag_setting: ThreadTagSetting,
        archived: bool,
        sort_by: ThreadSort,
        sort_order: SortOrder,
        limit: u32,
        offset: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_my_private_archived_threads`](crate::http::Http::list_my_private_archived_threads).
pub struct ListMyPrivateArchivedThreadsQuery {
    required {}
    optional {
        before: ChannelId,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_guild`](crate::http::Http::get_guild).
pub struct GetGuildQuery {
    required {}
    optional {
        with_counts: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_audit_log_entries`](crate::http::Http::list_guild_audit_log_entries).
pub struct ListGuildAuditLogEntriesQuery {
    required {}
    optional {
        user_id: UserId,
        target_id: AnyId,
        action_type: AuditLogEvent,
        before: AuditLogEntryId,
        after: AuditLogEntryId,
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_bans`](crate::http::Http::list_guild_bans).
pub struct ListGuildBansQuery {
    required {}
    optional {
        limit: u32,
        before: UserId,
        after: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_members`](crate::http::Http::list_guild_members).
pub struct ListGuildMembersQuery {
    required {}
    optional {
        limit: u32,
        after: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::search_guild_members`](crate::http::Http::search_guild_members).
pub struct SearchGuildMembersQuery {
    required {
        query: String,
    }
    optional {
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::search_guild_messages`](crate::http::Http::search_guild_messages).
pub struct SearchGuildMessagesQuery {
    required {}
    optional {
        sort_by: MessageSort,
        sort_order: SortOrder,
        content: String,
        slop: u32,
        author_id: Vec<UserId>,
        author_type: Vec<SearchAuthor>,
        mentions: Vec<UserId>,
        mentions_role_id: Vec<RoleId>,
        replied_to_user_id: Vec<UserId>,
        replied_to_message_id: Vec<MessageId>,
        mention_everyone: bool,
        min_id: MessageId,
        max_id: MessageId,
        limit: u32,
        offset: u32,
        has: Vec<SearchHas>,
        link_hostname: Vec<String>,
        embed_provider: Vec<String>,
        embed_type: Vec<SearchEmbedType>,
        attachment_extension: Vec<String>,
        attachment_filename: Vec<String>,
        pinned: bool,
        include_nsfw: bool,
        channel_id: Vec<ChannelId>,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::preview_prune_guild`](crate::http::Http::preview_prune_guild).
pub struct PreviewPruneGuildQuery {
    required {}
    optional {
        days: u32,
        include_roles: CommaList<RoleId>,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_join_requests`](crate::http::Http::list_guild_join_requests).
pub struct ListGuildJoinRequestsQuery {
    required {}
    optional {
        status: String,
        limit: u32,
        before: JoinRequestId,
        after: JoinRequestId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_scheduled_events`](crate::http::Http::list_guild_scheduled_events).
pub struct ListGuildScheduledEventsQuery {
    required {}
    optional {
        with_user_count: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_guild_scheduled_event`](crate::http::Http::get_guild_scheduled_event).
pub struct GetGuildScheduledEventQuery {
    required {}
    optional {
        with_user_count: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_scheduled_event_users`](crate::http::Http::list_guild_scheduled_event_users).
pub struct ListGuildScheduledEventUsersQuery {
    required {}
    optional {
        with_member: bool,
        limit: u32,
        before: UserId,
        after: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::count_guild_scheduled_event_users`](crate::http::Http::count_guild_scheduled_event_users).
pub struct CountGuildScheduledEventUsersQuery {
    required {}
    optional {
        guild_scheduled_event_exception_ids: Vec<AnyId>,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_guild_scheduled_event_exception_users`](crate::http::Http::list_guild_scheduled_event_exception_users).
pub struct ListGuildScheduledEventExceptionUsersQuery {
    required {}
    optional {
        with_member: bool,
        limit: u32,
        before: UserId,
        after: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_guild_widget_png`](crate::http::Http::get_guild_widget_png).
pub struct GetGuildWidgetPngQuery {
    required {}
    optional {
        style: WidgetStyle,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_invite`](crate::http::Http::get_invite).
pub struct GetInviteQuery {
    required {}
    optional {
        with_counts: bool,
        guild_scheduled_event_id: ScheduledEventId,
        target_channel_id: ChannelId,
        target_message_id: MessageId,
    }
    nullable {}
}
}

body! {
/// Query of [`UserHttp::list_lobby_messages`](crate::http::UserHttp::list_lobby_messages).
pub struct ListLobbyMessagesQuery {
    required {}
    optional {
        limit: u32,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_sku_subscriptions`](crate::http::Http::list_sku_subscriptions).
pub struct ListSkuSubscriptionsQuery {
    required {}
    optional {
        before: SubscriptionId,
        after: SubscriptionId,
        limit: u32,
        user_id: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_sku_subscription`](crate::http::Http::get_sku_subscription).
pub struct GetSkuSubscriptionQuery {
    required {}
    optional {
        user_id: UserId,
    }
    nullable {}
}
}

body! {
/// Query of [`UserHttp::list_my_entitlements`](crate::http::UserHttp::list_my_entitlements).
pub struct ListMyEntitlementsQuery {
    required {}
    optional {
        sku_ids: CommaList<SkuId>,
        exclude_consumed: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::list_my_guilds`](crate::http::Http::list_my_guilds).
pub struct ListMyGuildsQuery {
    required {}
    optional {
        before: GuildId,
        after: GuildId,
        limit: u32,
        shard: u32,
        with_counts: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::execute_webhook`](crate::http::Http::execute_webhook).
pub struct ExecuteWebhookQuery {
    required {}
    optional {
        wait: bool,
        thread_id: ChannelId,
        with_components: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::execute_github_compatible_webhook`](crate::http::Http::execute_github_compatible_webhook).
pub struct ExecuteGithubCompatibleWebhookQuery {
    required {}
    optional {
        wait: bool,
        thread_id: ChannelId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_original_webhook_message`](crate::http::Http::get_original_webhook_message).
pub struct GetOriginalWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::delete_original_webhook_message`](crate::http::Http::delete_original_webhook_message).
pub struct DeleteOriginalWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::update_original_webhook_message`](crate::http::Http::update_original_webhook_message).
pub struct UpdateOriginalWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
        with_components: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::get_webhook_message`](crate::http::Http::get_webhook_message).
pub struct GetWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::delete_webhook_message`](crate::http::Http::delete_webhook_message).
pub struct DeleteWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::update_webhook_message`](crate::http::Http::update_webhook_message).
pub struct UpdateWebhookMessageQuery {
    required {}
    optional {
        thread_id: ChannelId,
        with_components: bool,
    }
    nullable {}
}
}

body! {
/// Query of [`Http::execute_slack_compatible_webhook`](crate::http::Http::execute_slack_compatible_webhook).
pub struct ExecuteSlackCompatibleWebhookQuery {
    required {}
    optional {
        wait: bool,
        thread_id: ChannelId,
    }
    nullable {}
}
}

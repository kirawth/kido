// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get guild template.
    ///
    /// `GET /guilds/templates/{code}`
    pub fn get_guild_template(&self, code: &str) -> Request<Template> {
        self.request(Method::GET, "/guilds/templates/{code}", &[&code]).json()
    }

    /// Get guild.
    ///
    /// `GET /guilds/{guild_id}`
    ///
    /// Optional parameters: [`GetGuildQuery`], passed with [`Request::query`].
    pub fn get_guild(&self, guild_id: GuildId) -> Request<Guild, GetGuildQuery> {
        self.request(Method::GET, "/guilds/{guild_id}", &[&guild_id]).json()
    }

    /// Update guild.
    ///
    /// `PATCH /guilds/{guild_id}`
    pub fn update_guild(&self, guild_id: GuildId, body: UpdateGuild) -> Request<Guild> {
        self.request(Method::PATCH, "/guilds/{guild_id}", &[&guild_id]).body(&body).json()
    }

    /// List guild audit log entries.
    ///
    /// `GET /guilds/{guild_id}/audit-logs`
    ///
    /// Optional parameters: [`ListGuildAuditLogEntriesQuery`], passed with [`Request::query`].
    pub fn list_guild_audit_log_entries(&self, guild_id: GuildId) -> Request<AuditLog, ListGuildAuditLogEntriesQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/audit-logs", &[&guild_id]).json()
    }

    /// List auto moderation rules.
    ///
    /// `GET /guilds/{guild_id}/auto-moderation/rules`
    pub fn list_auto_moderation_rules(&self, guild_id: GuildId) -> Request<Vec<AutoModerationRule>> {
        self.request(Method::GET, "/guilds/{guild_id}/auto-moderation/rules", &[&guild_id]).json()
    }

    /// Create auto moderation rule.
    ///
    /// `POST /guilds/{guild_id}/auto-moderation/rules`
    pub fn create_auto_moderation_rule(
        &self,
        guild_id: GuildId,
        body: CreateAutoModerationRule,
    ) -> Request<AutoModerationRule> {
        self.request(Method::POST, "/guilds/{guild_id}/auto-moderation/rules", &[&guild_id]).body(&body).json()
    }

    /// Get auto moderation rule.
    ///
    /// `GET /guilds/{guild_id}/auto-moderation/rules/{rule_id}`
    pub fn get_auto_moderation_rule(
        &self,
        guild_id: GuildId,
        rule_id: AutoModerationRuleId,
    ) -> Request<AutoModerationRule> {
        self.request(Method::GET, "/guilds/{guild_id}/auto-moderation/rules/{rule_id}", &[&guild_id, &rule_id]).json()
    }

    /// Delete auto moderation rule.
    ///
    /// `DELETE /guilds/{guild_id}/auto-moderation/rules/{rule_id}`
    pub fn delete_auto_moderation_rule(&self, guild_id: GuildId, rule_id: AutoModerationRuleId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/auto-moderation/rules/{rule_id}", &[&guild_id, &rule_id])
            .empty()
    }

    /// Update auto moderation rule.
    ///
    /// `PATCH /guilds/{guild_id}/auto-moderation/rules/{rule_id}`
    pub fn update_auto_moderation_rule(
        &self,
        guild_id: GuildId,
        rule_id: AutoModerationRuleId,
        body: UpdateAutoModerationRule,
    ) -> Request<AutoModerationRule> {
        self.request(Method::PATCH, "/guilds/{guild_id}/auto-moderation/rules/{rule_id}", &[&guild_id, &rule_id])
            .body(&body)
            .json()
    }

    /// List guild bans.
    ///
    /// `GET /guilds/{guild_id}/bans`
    ///
    /// Optional parameters: [`ListGuildBansQuery`], passed with [`Request::query`].
    pub fn list_guild_bans(&self, guild_id: GuildId) -> Request<Vec<Ban>, ListGuildBansQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/bans", &[&guild_id]).json()
    }

    /// Get guild ban.
    ///
    /// `GET /guilds/{guild_id}/bans/{user_id}`
    pub fn get_guild_ban(&self, guild_id: GuildId, user_id: UserId) -> Request<Ban> {
        self.request(Method::GET, "/guilds/{guild_id}/bans/{user_id}", &[&guild_id, &user_id]).json()
    }

    /// Create guild ban.
    ///
    /// `PUT /guilds/{guild_id}/bans/{user_id}`
    pub fn create_guild_ban(&self, guild_id: GuildId, user_id: UserId, body: CreateGuildBan) -> Request<()> {
        self.request(Method::PUT, "/guilds/{guild_id}/bans/{user_id}", &[&guild_id, &user_id]).body(&body).empty()
    }

    /// Delete guild ban.
    ///
    /// `DELETE /guilds/{guild_id}/bans/{user_id}`
    pub fn delete_guild_ban(&self, guild_id: GuildId, user_id: UserId, body: DeleteGuildBan) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/bans/{user_id}", &[&guild_id, &user_id]).body(&body).empty()
    }

    /// Bulk create guild bans.
    ///
    /// `POST /guilds/{guild_id}/bulk-ban`
    pub fn bulk_create_guild_bans(&self, guild_id: GuildId, body: BulkCreateGuildBans) -> Request<BulkBan> {
        self.request(Method::POST, "/guilds/{guild_id}/bulk-ban", &[&guild_id]).body(&body).json()
    }

    /// List guild channels.
    ///
    /// `GET /guilds/{guild_id}/channels`
    pub fn list_guild_channels(&self, guild_id: GuildId) -> Request<Vec<Channel>> {
        self.request(Method::GET, "/guilds/{guild_id}/channels", &[&guild_id]).json()
    }

    /// Create guild channel.
    ///
    /// `POST /guilds/{guild_id}/channels`
    pub fn create_guild_channel(&self, guild_id: GuildId, body: CreateGuildChannel) -> Request<Channel> {
        self.request(Method::POST, "/guilds/{guild_id}/channels", &[&guild_id]).body(&body).json()
    }

    /// Bulk update guild channels.
    ///
    /// `PATCH /guilds/{guild_id}/channels`
    pub fn bulk_update_guild_channels(&self, guild_id: GuildId, body: &[ChannelPosition]) -> Request<()> {
        self.request(Method::PATCH, "/guilds/{guild_id}/channels", &[&guild_id]).body(body).empty()
    }

    /// List guild emojis.
    ///
    /// `GET /guilds/{guild_id}/emojis`
    pub fn list_guild_emojis(&self, guild_id: GuildId) -> Request<Vec<Emoji>> {
        self.request(Method::GET, "/guilds/{guild_id}/emojis", &[&guild_id]).json()
    }

    /// Create guild emoji.
    ///
    /// `POST /guilds/{guild_id}/emojis`
    pub fn create_guild_emoji(&self, guild_id: GuildId, body: CreateGuildEmoji) -> Request<Emoji> {
        self.request(Method::POST, "/guilds/{guild_id}/emojis", &[&guild_id]).body(&body).json()
    }

    /// Get guild emoji.
    ///
    /// `GET /guilds/{guild_id}/emojis/{emoji_id}`
    pub fn get_guild_emoji(&self, guild_id: GuildId, emoji_id: EmojiId) -> Request<Emoji> {
        self.request(Method::GET, "/guilds/{guild_id}/emojis/{emoji_id}", &[&guild_id, &emoji_id]).json()
    }

    /// Delete guild emoji.
    ///
    /// `DELETE /guilds/{guild_id}/emojis/{emoji_id}`
    pub fn delete_guild_emoji(&self, guild_id: GuildId, emoji_id: EmojiId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/emojis/{emoji_id}", &[&guild_id, &emoji_id]).empty()
    }

    /// Update guild emoji.
    ///
    /// `PATCH /guilds/{guild_id}/emojis/{emoji_id}`
    pub fn update_guild_emoji(&self, guild_id: GuildId, emoji_id: EmojiId, body: UpdateGuildEmoji) -> Request<Emoji> {
        self.request(Method::PATCH, "/guilds/{guild_id}/emojis/{emoji_id}", &[&guild_id, &emoji_id]).body(&body).json()
    }

    /// Update guild incident actions.
    ///
    /// `PUT /guilds/{guild_id}/incident-actions`
    pub fn update_guild_incident_actions(
        &self,
        guild_id: GuildId,
        body: UpdateGuildIncidentActions,
    ) -> Request<GuildIncidents> {
        self.request(Method::PUT, "/guilds/{guild_id}/incident-actions", &[&guild_id]).body(&body).json()
    }

    /// List guild integrations.
    ///
    /// `GET /guilds/{guild_id}/integrations`
    pub fn list_guild_integrations(&self, guild_id: GuildId) -> Request<Vec<Integration>> {
        self.request(Method::GET, "/guilds/{guild_id}/integrations", &[&guild_id]).json()
    }

    /// Delete guild integration.
    ///
    /// `DELETE /guilds/{guild_id}/integrations/{integration_id}`
    pub fn delete_guild_integration(&self, guild_id: GuildId, integration_id: IntegrationId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/integrations/{integration_id}", &[&guild_id, &integration_id])
            .empty()
    }

    /// List guild invites.
    ///
    /// `GET /guilds/{guild_id}/invites`
    pub fn list_guild_invites(&self, guild_id: GuildId) -> Request<Vec<Invite>> {
        self.request(Method::GET, "/guilds/{guild_id}/invites", &[&guild_id]).json()
    }

    /// List guild members.
    ///
    /// `GET /guilds/{guild_id}/members`
    ///
    /// Optional parameters: [`ListGuildMembersQuery`], passed with [`Request::query`].
    pub fn list_guild_members(&self, guild_id: GuildId) -> Request<Vec<Member>, ListGuildMembersQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/members", &[&guild_id]).json()
    }

    /// Update my guild member.
    ///
    /// `PATCH /guilds/{guild_id}/members/@me`
    pub fn update_my_guild_member(&self, guild_id: GuildId, body: UpdateMyGuildMember) -> Request<Member> {
        self.request(Method::PATCH, "/guilds/{guild_id}/members/@me", &[&guild_id]).body(&body).json()
    }

    /// Search guild members.
    ///
    /// `GET /guilds/{guild_id}/members/search`
    pub fn search_guild_members(
        &self,
        guild_id: GuildId,
        query: SearchGuildMembersQuery,
    ) -> Request<Vec<Member>, SearchGuildMembersQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/members/search", &[&guild_id]).query(query).json()
    }

    /// Get guild member.
    ///
    /// `GET /guilds/{guild_id}/members/{user_id}`
    pub fn get_guild_member(&self, guild_id: GuildId, user_id: UserId) -> Request<Member> {
        self.request(Method::GET, "/guilds/{guild_id}/members/{user_id}", &[&guild_id, &user_id]).json()
    }

    /// Add guild member.
    ///
    /// `PUT /guilds/{guild_id}/members/{user_id}`
    pub fn add_guild_member(
        &self,
        guild_id: GuildId,
        user_id: UserId,
        body: AddGuildMember,
    ) -> Request<Option<Member>> {
        self.request(Method::PUT, "/guilds/{guild_id}/members/{user_id}", &[&guild_id, &user_id]).body(&body).optional()
    }

    /// Delete guild member.
    ///
    /// `DELETE /guilds/{guild_id}/members/{user_id}`
    pub fn delete_guild_member(&self, guild_id: GuildId, user_id: UserId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/members/{user_id}", &[&guild_id, &user_id]).empty()
    }

    /// Update guild member.
    ///
    /// `PATCH /guilds/{guild_id}/members/{user_id}`
    pub fn update_guild_member(&self, guild_id: GuildId, user_id: UserId, body: UpdateGuildMember) -> Request<Member> {
        self.request(Method::PATCH, "/guilds/{guild_id}/members/{user_id}", &[&guild_id, &user_id]).body(&body).json()
    }

    /// Add guild member role.
    ///
    /// `PUT /guilds/{guild_id}/members/{user_id}/roles/{role_id}`
    pub fn add_guild_member_role(&self, guild_id: GuildId, user_id: UserId, role_id: RoleId) -> Request<()> {
        self.request(
            Method::PUT,
            "/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
            &[&guild_id, &user_id, &role_id],
        )
        .empty()
    }

    /// Delete guild member role.
    ///
    /// `DELETE /guilds/{guild_id}/members/{user_id}/roles/{role_id}`
    pub fn delete_guild_member_role(&self, guild_id: GuildId, user_id: UserId, role_id: RoleId) -> Request<()> {
        self.request(
            Method::DELETE,
            "/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
            &[&guild_id, &user_id, &role_id],
        )
        .empty()
    }

    /// Search guild messages.
    ///
    /// `GET /guilds/{guild_id}/messages/search`
    ///
    /// Optional parameters: [`SearchGuildMessagesQuery`], passed with [`Request::query`].
    pub fn search_guild_messages(&self, guild_id: GuildId) -> Request<Search<GuildSearch>, SearchGuildMessagesQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/messages/search", &[&guild_id]).search()
    }

    /// Get guild new member welcome.
    ///
    /// `GET /guilds/{guild_id}/new-member-welcome`
    pub fn get_guild_new_member_welcome(&self, guild_id: GuildId) -> Request<Option<HomeSettings>> {
        self.request(Method::GET, "/guilds/{guild_id}/new-member-welcome", &[&guild_id]).optional()
    }

    /// Get guild onboarding.
    ///
    /// `GET /guilds/{guild_id}/onboarding`
    pub fn get_guild_onboarding(&self, guild_id: GuildId) -> Request<Onboarding> {
        self.request(Method::GET, "/guilds/{guild_id}/onboarding", &[&guild_id]).json()
    }

    /// Update guild onboarding.
    ///
    /// `PUT /guilds/{guild_id}/onboarding`
    pub fn update_guild_onboarding(&self, guild_id: GuildId, body: UpdateGuildOnboarding) -> Request<Onboarding> {
        self.request(Method::PUT, "/guilds/{guild_id}/onboarding", &[&guild_id]).body(&body).json()
    }

    /// Get guild member permissions.
    ///
    /// `GET /guilds/{guild_id}/permissions/member/{user_id}`
    pub fn get_guild_member_permissions(&self, guild_id: GuildId, user_id: UserId) -> Request<PermissionsResult> {
        self.request(Method::GET, "/guilds/{guild_id}/permissions/member/{user_id}", &[&guild_id, &user_id]).json()
    }

    /// Get guild role permissions.
    ///
    /// `GET /guilds/{guild_id}/permissions/role/{role_id}`
    pub fn get_guild_role_permissions(&self, guild_id: GuildId, role_id: RoleId) -> Request<PermissionsResult> {
        self.request(Method::GET, "/guilds/{guild_id}/permissions/role/{role_id}", &[&guild_id, &role_id]).json()
    }

    /// Get guild preview.
    ///
    /// `GET /guilds/{guild_id}/preview`
    pub fn get_guild_preview(&self, guild_id: GuildId) -> Request<GuildPreview> {
        self.request(Method::GET, "/guilds/{guild_id}/preview", &[&guild_id]).json()
    }

    /// Preview prune guild.
    ///
    /// `GET /guilds/{guild_id}/prune`
    ///
    /// Optional parameters: [`PreviewPruneGuildQuery`], passed with [`Request::query`].
    pub fn preview_prune_guild(&self, guild_id: GuildId) -> Request<Prune, PreviewPruneGuildQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/prune", &[&guild_id]).json()
    }

    /// Prune guild.
    ///
    /// `POST /guilds/{guild_id}/prune`
    pub fn prune_guild(&self, guild_id: GuildId, body: PruneGuild) -> Request<Prune> {
        self.request(Method::POST, "/guilds/{guild_id}/prune", &[&guild_id]).body(&body).json()
    }

    /// List guild voice regions.
    ///
    /// `GET /guilds/{guild_id}/regions`
    pub fn list_guild_voice_regions(&self, guild_id: GuildId) -> Request<Vec<VoiceRegion>> {
        self.request(Method::GET, "/guilds/{guild_id}/regions", &[&guild_id]).json()
    }

    /// List guild join requests.
    ///
    /// `GET /guilds/{guild_id}/requests`
    ///
    /// Optional parameters: [`ListGuildJoinRequestsQuery`], passed with [`Request::query`].
    pub fn list_guild_join_requests(&self, guild_id: GuildId) -> Request<JoinRequests, ListGuildJoinRequestsQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/requests", &[&guild_id]).json()
    }

    /// Update guild join request.
    ///
    /// `PATCH /guilds/{guild_id}/requests/{request_id}`
    pub fn update_guild_join_request(
        &self,
        guild_id: GuildId,
        request_id: JoinRequestId,
        body: UpdateGuildJoinRequest,
    ) -> Request<JoinRequest> {
        self.request(Method::PATCH, "/guilds/{guild_id}/requests/{request_id}", &[&guild_id, &request_id])
            .body(&body)
            .json()
    }

    /// List guild roles.
    ///
    /// `GET /guilds/{guild_id}/roles`
    pub fn list_guild_roles(&self, guild_id: GuildId) -> Request<Vec<Role>> {
        self.request(Method::GET, "/guilds/{guild_id}/roles", &[&guild_id]).json()
    }

    /// Create guild role.
    ///
    /// `POST /guilds/{guild_id}/roles`
    pub fn create_guild_role(&self, guild_id: GuildId, body: CreateGuildRole) -> Request<Role> {
        self.request(Method::POST, "/guilds/{guild_id}/roles", &[&guild_id]).body(&body).json()
    }

    /// Bulk update guild roles.
    ///
    /// `PATCH /guilds/{guild_id}/roles`
    pub fn bulk_update_guild_roles(&self, guild_id: GuildId, body: &[RolePosition]) -> Request<Vec<Role>> {
        self.request(Method::PATCH, "/guilds/{guild_id}/roles", &[&guild_id]).body(body).json()
    }

    /// Get guild role member counts.
    ///
    /// `GET /guilds/{guild_id}/roles/member-counts`
    pub fn get_guild_role_member_counts(&self, guild_id: GuildId) -> Request<HashMap<RoleId, u32>> {
        self.request(Method::GET, "/guilds/{guild_id}/roles/member-counts", &[&guild_id]).json()
    }

    /// Get guild role.
    ///
    /// `GET /guilds/{guild_id}/roles/{role_id}`
    pub fn get_guild_role(&self, guild_id: GuildId, role_id: RoleId) -> Request<Role> {
        self.request(Method::GET, "/guilds/{guild_id}/roles/{role_id}", &[&guild_id, &role_id]).json()
    }

    /// Delete guild role.
    ///
    /// `DELETE /guilds/{guild_id}/roles/{role_id}`
    pub fn delete_guild_role(&self, guild_id: GuildId, role_id: RoleId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/roles/{role_id}", &[&guild_id, &role_id]).empty()
    }

    /// Update guild role.
    ///
    /// `PATCH /guilds/{guild_id}/roles/{role_id}`
    pub fn update_guild_role(&self, guild_id: GuildId, role_id: RoleId, body: UpdateGuildRole) -> Request<Role> {
        self.request(Method::PATCH, "/guilds/{guild_id}/roles/{role_id}", &[&guild_id, &role_id]).body(&body).json()
    }

    /// List guild scheduled events.
    ///
    /// `GET /guilds/{guild_id}/scheduled-events`
    ///
    /// Optional parameters: [`ListGuildScheduledEventsQuery`], passed with [`Request::query`].
    pub fn list_guild_scheduled_events(
        &self,
        guild_id: GuildId,
    ) -> Request<Vec<ScheduledEvent>, ListGuildScheduledEventsQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/scheduled-events", &[&guild_id]).json()
    }

    /// Create guild scheduled event.
    ///
    /// `POST /guilds/{guild_id}/scheduled-events`
    pub fn create_guild_scheduled_event(
        &self,
        guild_id: GuildId,
        body: CreateScheduledEvent,
    ) -> Request<ScheduledEvent> {
        self.request(Method::POST, "/guilds/{guild_id}/scheduled-events", &[&guild_id]).body(&body).json()
    }

    /// Get guild scheduled event.
    ///
    /// `GET /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}`
    ///
    /// Optional parameters: [`GetGuildScheduledEventQuery`], passed with [`Request::query`].
    pub fn get_guild_scheduled_event(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
    ) -> Request<ScheduledEvent, GetGuildScheduledEventQuery> {
        self.request(
            Method::GET,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .json()
    }

    /// Delete guild scheduled event.
    ///
    /// `DELETE /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}`
    pub fn delete_guild_scheduled_event(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .empty()
    }

    /// Update guild scheduled event.
    ///
    /// `PATCH /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}`
    pub fn update_guild_scheduled_event(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
        body: UpdateScheduledEvent,
    ) -> Request<ScheduledEvent> {
        self.request(
            Method::PATCH,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .body(&body)
        .json()
    }

    /// Create guild scheduled event exception.
    ///
    /// `POST /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions`
    pub fn create_guild_scheduled_event_exception(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
        body: CreateScheduledEventException,
    ) -> Request<ScheduledEventException> {
        self.request(
            Method::POST,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .body(&body)
        .json()
    }

    /// Delete guild scheduled event exception.
    ///
    /// `DELETE /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}`
    pub fn delete_guild_scheduled_event_exception(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
        exception_id: AnyId,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}",
            &[&guild_id, &guild_scheduled_event_id, &exception_id],
        )
        .empty()
    }

    /// Update guild scheduled event exception.
    ///
    /// `PATCH /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}`
    pub fn update_guild_scheduled_event_exception(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
        exception_id: AnyId,
        body: UpdateScheduledEventException,
    ) -> Request<ScheduledEventException> {
        self.request(
            Method::PATCH,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}",
            &[&guild_id, &guild_scheduled_event_id, &exception_id],
        )
        .body(&body)
        .json()
    }

    /// List guild scheduled event users.
    ///
    /// `GET /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users`
    ///
    /// Optional parameters: [`ListGuildScheduledEventUsersQuery`], passed with [`Request::query`].
    pub fn list_guild_scheduled_event_users(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
    ) -> Request<Vec<ScheduledEventUser>, ListGuildScheduledEventUsersQuery> {
        self.request(
            Method::GET,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .json()
    }

    /// Count guild scheduled event users.
    ///
    /// `GET /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users/counts`
    ///
    /// Optional parameters: [`CountGuildScheduledEventUsersQuery`], passed with [`Request::query`].
    pub fn count_guild_scheduled_event_users(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
    ) -> Request<ScheduledEventUserCount, CountGuildScheduledEventUsersQuery> {
        self.request(
            Method::GET,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users/counts",
            &[&guild_id, &guild_scheduled_event_id],
        )
        .json()
    }

    /// List guild scheduled event exception users.
    ///
    /// `GET /guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/{guild_scheduled_event_exception_id}/users`
    ///
    /// Optional parameters: [`ListGuildScheduledEventExceptionUsersQuery`], passed with [`Request::query`].
    pub fn list_guild_scheduled_event_exception_users(
        &self,
        guild_id: GuildId,
        guild_scheduled_event_id: ScheduledEventId,
        guild_scheduled_event_exception_id: AnyId,
    ) -> Request<Vec<ScheduledEventUser>, ListGuildScheduledEventExceptionUsersQuery> {
        self.request(
            Method::GET,
            "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/{guild_scheduled_event_exception_id}/users",
            &[&guild_id, &guild_scheduled_event_id, &guild_scheduled_event_exception_id],
        )
        .json()
    }

    /// List guild soundboard sounds.
    ///
    /// `GET /guilds/{guild_id}/soundboard-sounds`
    pub fn list_guild_soundboard_sounds(&self, guild_id: GuildId) -> Request<SoundboardSounds> {
        self.request(Method::GET, "/guilds/{guild_id}/soundboard-sounds", &[&guild_id]).json()
    }

    /// Create guild soundboard sound.
    ///
    /// `POST /guilds/{guild_id}/soundboard-sounds`
    pub fn create_guild_soundboard_sound(
        &self,
        guild_id: GuildId,
        body: CreateGuildSoundboardSound,
    ) -> Request<SoundboardSound> {
        self.request(Method::POST, "/guilds/{guild_id}/soundboard-sounds", &[&guild_id]).body(&body).json()
    }

    /// Get guild soundboard sound.
    ///
    /// `GET /guilds/{guild_id}/soundboard-sounds/{sound_id}`
    pub fn get_guild_soundboard_sound(&self, guild_id: GuildId, sound_id: SoundId) -> Request<SoundboardSound> {
        self.request(Method::GET, "/guilds/{guild_id}/soundboard-sounds/{sound_id}", &[&guild_id, &sound_id]).json()
    }

    /// Delete guild soundboard sound.
    ///
    /// `DELETE /guilds/{guild_id}/soundboard-sounds/{sound_id}`
    pub fn delete_guild_soundboard_sound(&self, guild_id: GuildId, sound_id: SoundId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/soundboard-sounds/{sound_id}", &[&guild_id, &sound_id]).empty()
    }

    /// Update guild soundboard sound.
    ///
    /// `PATCH /guilds/{guild_id}/soundboard-sounds/{sound_id}`
    pub fn update_guild_soundboard_sound(
        &self,
        guild_id: GuildId,
        sound_id: SoundId,
        body: UpdateGuildSoundboardSound,
    ) -> Request<SoundboardSound> {
        self.request(Method::PATCH, "/guilds/{guild_id}/soundboard-sounds/{sound_id}", &[&guild_id, &sound_id])
            .body(&body)
            .json()
    }

    /// List guild stickers.
    ///
    /// `GET /guilds/{guild_id}/stickers`
    pub fn list_guild_stickers(&self, guild_id: GuildId) -> Request<Vec<Sticker>> {
        self.request(Method::GET, "/guilds/{guild_id}/stickers", &[&guild_id]).json()
    }

    /// Get guild sticker.
    ///
    /// `GET /guilds/{guild_id}/stickers/{sticker_id}`
    pub fn get_guild_sticker(&self, guild_id: GuildId, sticker_id: StickerId) -> Request<Sticker> {
        self.request(Method::GET, "/guilds/{guild_id}/stickers/{sticker_id}", &[&guild_id, &sticker_id]).json()
    }

    /// Delete guild sticker.
    ///
    /// `DELETE /guilds/{guild_id}/stickers/{sticker_id}`
    pub fn delete_guild_sticker(&self, guild_id: GuildId, sticker_id: StickerId) -> Request<()> {
        self.request(Method::DELETE, "/guilds/{guild_id}/stickers/{sticker_id}", &[&guild_id, &sticker_id]).empty()
    }

    /// Update guild sticker.
    ///
    /// `PATCH /guilds/{guild_id}/stickers/{sticker_id}`
    pub fn update_guild_sticker(
        &self,
        guild_id: GuildId,
        sticker_id: StickerId,
        body: UpdateGuildSticker,
    ) -> Request<Sticker> {
        self.request(Method::PATCH, "/guilds/{guild_id}/stickers/{sticker_id}", &[&guild_id, &sticker_id])
            .body(&body)
            .json()
    }

    /// List guild templates.
    ///
    /// `GET /guilds/{guild_id}/templates`
    pub fn list_guild_templates(&self, guild_id: GuildId) -> Request<Vec<Template>> {
        self.request(Method::GET, "/guilds/{guild_id}/templates", &[&guild_id]).json()
    }

    /// Create guild template.
    ///
    /// `POST /guilds/{guild_id}/templates`
    pub fn create_guild_template(&self, guild_id: GuildId, body: CreateGuildTemplate) -> Request<Template> {
        self.request(Method::POST, "/guilds/{guild_id}/templates", &[&guild_id]).body(&body).json()
    }

    /// Sync guild template.
    ///
    /// `PUT /guilds/{guild_id}/templates/{code}`
    pub fn sync_guild_template(&self, guild_id: GuildId, code: &str) -> Request<Template> {
        self.request(Method::PUT, "/guilds/{guild_id}/templates/{code}", &[&guild_id, &code]).json()
    }

    /// Delete guild template.
    ///
    /// `DELETE /guilds/{guild_id}/templates/{code}`
    pub fn delete_guild_template(&self, guild_id: GuildId, code: &str) -> Request<Template> {
        self.request(Method::DELETE, "/guilds/{guild_id}/templates/{code}", &[&guild_id, &code]).json()
    }

    /// Update guild template.
    ///
    /// `PATCH /guilds/{guild_id}/templates/{code}`
    pub fn update_guild_template(&self, guild_id: GuildId, code: &str, body: UpdateGuildTemplate) -> Request<Template> {
        self.request(Method::PATCH, "/guilds/{guild_id}/templates/{code}", &[&guild_id, &code]).body(&body).json()
    }

    /// List active guild threads.
    ///
    /// `GET /guilds/{guild_id}/threads/active`
    pub fn list_active_guild_threads(&self, guild_id: GuildId) -> Request<ThreadList> {
        self.request(Method::GET, "/guilds/{guild_id}/threads/active", &[&guild_id]).json()
    }

    /// Get guild vanity url.
    ///
    /// `GET /guilds/{guild_id}/vanity-url`
    pub fn get_guild_vanity_url(&self, guild_id: GuildId) -> Request<VanityUrl> {
        self.request(Method::GET, "/guilds/{guild_id}/vanity-url", &[&guild_id]).json()
    }

    /// Get self voice state.
    ///
    /// `GET /guilds/{guild_id}/voice-states/@me`
    pub fn get_self_voice_state(&self, guild_id: GuildId) -> Request<VoiceState> {
        self.request(Method::GET, "/guilds/{guild_id}/voice-states/@me", &[&guild_id]).json()
    }

    /// Update self voice state.
    ///
    /// `PATCH /guilds/{guild_id}/voice-states/@me`
    pub fn update_self_voice_state(&self, guild_id: GuildId, body: UpdateSelfVoiceState) -> Request<()> {
        self.request(Method::PATCH, "/guilds/{guild_id}/voice-states/@me", &[&guild_id]).body(&body).empty()
    }

    /// Get voice state.
    ///
    /// `GET /guilds/{guild_id}/voice-states/{user_id}`
    pub fn get_voice_state(&self, guild_id: GuildId, user_id: UserId) -> Request<VoiceState> {
        self.request(Method::GET, "/guilds/{guild_id}/voice-states/{user_id}", &[&guild_id, &user_id]).json()
    }

    /// Update voice state.
    ///
    /// `PATCH /guilds/{guild_id}/voice-states/{user_id}`
    pub fn update_voice_state(&self, guild_id: GuildId, user_id: UserId, body: UpdateVoiceState) -> Request<()> {
        self.request(Method::PATCH, "/guilds/{guild_id}/voice-states/{user_id}", &[&guild_id, &user_id])
            .body(&body)
            .empty()
    }

    /// List guild webhooks.
    ///
    /// `GET /guilds/{guild_id}/webhooks`
    pub fn list_guild_webhooks(&self, guild_id: GuildId) -> Request<Vec<Webhook>> {
        self.request(Method::GET, "/guilds/{guild_id}/webhooks", &[&guild_id]).json()
    }

    /// Get guild welcome screen.
    ///
    /// `GET /guilds/{guild_id}/welcome-screen`
    pub fn get_guild_welcome_screen(&self, guild_id: GuildId) -> Request<WelcomeScreen> {
        self.request(Method::GET, "/guilds/{guild_id}/welcome-screen", &[&guild_id]).json()
    }

    /// Update guild welcome screen.
    ///
    /// `PATCH /guilds/{guild_id}/welcome-screen`
    pub fn update_guild_welcome_screen(
        &self,
        guild_id: GuildId,
        body: UpdateGuildWelcomeScreen,
    ) -> Request<WelcomeScreen> {
        self.request(Method::PATCH, "/guilds/{guild_id}/welcome-screen", &[&guild_id]).body(&body).json()
    }

    /// Get guild widget settings.
    ///
    /// `GET /guilds/{guild_id}/widget`
    pub fn get_guild_widget_settings(&self, guild_id: GuildId) -> Request<WidgetSettings> {
        self.request(Method::GET, "/guilds/{guild_id}/widget", &[&guild_id]).json()
    }

    /// Update guild widget settings.
    ///
    /// `PATCH /guilds/{guild_id}/widget`
    pub fn update_guild_widget_settings(
        &self,
        guild_id: GuildId,
        body: UpdateGuildWidgetSettings,
    ) -> Request<WidgetSettings> {
        self.request(Method::PATCH, "/guilds/{guild_id}/widget", &[&guild_id]).body(&body).json()
    }

    /// Get guild widget.
    ///
    /// `GET /guilds/{guild_id}/widget.json`
    pub fn get_guild_widget(&self, guild_id: GuildId) -> Request<Widget> {
        self.request(Method::GET, "/guilds/{guild_id}/widget.json", &[&guild_id]).json()
    }

    /// Get guild widget png.
    ///
    /// `GET /guilds/{guild_id}/widget.png`
    ///
    /// Optional parameters: [`GetGuildWidgetPngQuery`], passed with [`Request::query`].
    pub fn get_guild_widget_png(&self, guild_id: GuildId) -> Request<Bytes, GetGuildWidgetPngQuery> {
        self.request(Method::GET, "/guilds/{guild_id}/widget.png", &[&guild_id]).bytes()
    }
}

impl UserHttp {
    /// List guild channels.
    ///
    /// `GET /guilds/{guild_id}/channels`
    pub fn list_guild_channels(&self, guild_id: GuildId) -> Request<Vec<Channel>> {
        self.0.list_guild_channels(guild_id)
    }

    /// Search guild messages.
    ///
    /// `GET /guilds/{guild_id}/messages/search`
    ///
    /// Optional parameters: [`SearchGuildMessagesQuery`], passed with [`Request::query`].
    pub fn search_guild_messages(&self, guild_id: GuildId) -> Request<Search<GuildSearch>, SearchGuildMessagesQuery> {
        self.0.search_guild_messages(guild_id)
    }
}

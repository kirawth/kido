// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get my application.
    ///
    /// `GET /applications/@me`
    pub fn get_my_application(&self) -> Request<Application> {
        self.request(Method::GET, "/applications/@me", &[]).json()
    }

    /// Update my application.
    ///
    /// `PATCH /applications/@me`
    pub fn update_my_application(&self, body: UpdateMyApplication) -> Request<Application> {
        self.request(Method::PATCH, "/applications/@me", &[]).body(&body).json()
    }

    /// Get application.
    ///
    /// `GET /applications/{application_id}`
    pub fn get_application(&self, application_id: ApplicationId) -> Request<Application> {
        self.request(Method::GET, "/applications/{application_id}", &[&application_id]).json()
    }

    /// Update application.
    ///
    /// `PATCH /applications/{application_id}`
    pub fn update_application(&self, application_id: ApplicationId, body: UpdateApplication) -> Request<Application> {
        self.request(Method::PATCH, "/applications/{application_id}", &[&application_id]).body(&body).json()
    }

    /// Get activity instance.
    ///
    /// `GET /applications/{application_id}/activity-instances/{instance_id}`
    pub fn get_activity_instance(&self, application_id: ApplicationId, instance_id: &str) -> Request<ActivityInstance> {
        self.request(
            Method::GET,
            "/applications/{application_id}/activity-instances/{instance_id}",
            &[&application_id, &instance_id],
        )
        .json()
    }

    /// List application commands.
    ///
    /// `GET /applications/{application_id}/commands`
    ///
    /// Optional parameters: [`ListApplicationCommandsQuery`], passed with [`Request::query`].
    pub fn list_application_commands(
        &self,
        application_id: ApplicationId,
    ) -> Request<Vec<ApplicationCommand>, ListApplicationCommandsQuery> {
        self.request(Method::GET, "/applications/{application_id}/commands", &[&application_id]).json()
    }

    /// Set application commands.
    ///
    /// `PUT /applications/{application_id}/commands`
    pub fn set_application_commands(
        &self,
        application_id: ApplicationId,
        body: &[ApplicationCommand],
    ) -> Request<Vec<ApplicationCommand>> {
        self.request(Method::PUT, "/applications/{application_id}/commands", &[&application_id]).body(body).json()
    }

    /// Create application command.
    ///
    /// `POST /applications/{application_id}/commands`
    pub fn create_application_command(
        &self,
        application_id: ApplicationId,
        body: &ApplicationCommand,
    ) -> Request<ApplicationCommand> {
        self.request(Method::POST, "/applications/{application_id}/commands", &[&application_id]).body(body).json()
    }

    /// Get application command.
    ///
    /// `GET /applications/{application_id}/commands/{command_id}`
    pub fn get_application_command(
        &self,
        application_id: ApplicationId,
        command_id: CommandId,
    ) -> Request<ApplicationCommand> {
        self.request(
            Method::GET,
            "/applications/{application_id}/commands/{command_id}",
            &[&application_id, &command_id],
        )
        .json()
    }

    /// Delete application command.
    ///
    /// `DELETE /applications/{application_id}/commands/{command_id}`
    pub fn delete_application_command(&self, application_id: ApplicationId, command_id: CommandId) -> Request<()> {
        self.request(
            Method::DELETE,
            "/applications/{application_id}/commands/{command_id}",
            &[&application_id, &command_id],
        )
        .empty()
    }

    /// Update application command.
    ///
    /// `PATCH /applications/{application_id}/commands/{command_id}`
    pub fn update_application_command(
        &self,
        application_id: ApplicationId,
        command_id: CommandId,
        body: &ApplicationCommand,
    ) -> Request<ApplicationCommand> {
        self.request(
            Method::PATCH,
            "/applications/{application_id}/commands/{command_id}",
            &[&application_id, &command_id],
        )
        .body(body)
        .json()
    }

    /// List application emojis.
    ///
    /// `GET /applications/{application_id}/emojis`
    pub fn list_application_emojis(&self, application_id: ApplicationId) -> Request<Emojis> {
        self.request(Method::GET, "/applications/{application_id}/emojis", &[&application_id]).json()
    }

    /// Create application emoji.
    ///
    /// `POST /applications/{application_id}/emojis`
    pub fn create_application_emoji(
        &self,
        application_id: ApplicationId,
        body: CreateApplicationEmoji,
    ) -> Request<Emoji> {
        self.request(Method::POST, "/applications/{application_id}/emojis", &[&application_id]).body(&body).json()
    }

    /// Get application emoji.
    ///
    /// `GET /applications/{application_id}/emojis/{emoji_id}`
    pub fn get_application_emoji(&self, application_id: ApplicationId, emoji_id: EmojiId) -> Request<Emoji> {
        self.request(Method::GET, "/applications/{application_id}/emojis/{emoji_id}", &[&application_id, &emoji_id])
            .json()
    }

    /// Delete application emoji.
    ///
    /// `DELETE /applications/{application_id}/emojis/{emoji_id}`
    pub fn delete_application_emoji(&self, application_id: ApplicationId, emoji_id: EmojiId) -> Request<()> {
        self.request(Method::DELETE, "/applications/{application_id}/emojis/{emoji_id}", &[&application_id, &emoji_id])
            .empty()
    }

    /// Update application emoji.
    ///
    /// `PATCH /applications/{application_id}/emojis/{emoji_id}`
    pub fn update_application_emoji(
        &self,
        application_id: ApplicationId,
        emoji_id: EmojiId,
        body: UpdateApplicationEmoji,
    ) -> Request<Emoji> {
        self.request(Method::PATCH, "/applications/{application_id}/emojis/{emoji_id}", &[&application_id, &emoji_id])
            .body(&body)
            .json()
    }

    /// List entitlements.
    ///
    /// `GET /applications/{application_id}/entitlements`
    ///
    /// Optional parameters: [`ListEntitlementsQuery`], passed with [`Request::query`].
    pub fn list_entitlements(&self, application_id: ApplicationId) -> Request<Vec<Entitlement>, ListEntitlementsQuery> {
        self.request(Method::GET, "/applications/{application_id}/entitlements", &[&application_id]).json()
    }

    /// Create entitlement.
    ///
    /// `POST /applications/{application_id}/entitlements`
    pub fn create_entitlement(&self, application_id: ApplicationId, body: CreateEntitlement) -> Request<Entitlement> {
        self.request(Method::POST, "/applications/{application_id}/entitlements", &[&application_id]).body(&body).json()
    }

    /// Get entitlement.
    ///
    /// `GET /applications/{application_id}/entitlements/{entitlement_id}`
    pub fn get_entitlement(
        &self,
        application_id: ApplicationId,
        entitlement_id: EntitlementId,
    ) -> Request<Entitlement> {
        self.request(
            Method::GET,
            "/applications/{application_id}/entitlements/{entitlement_id}",
            &[&application_id, &entitlement_id],
        )
        .json()
    }

    /// Delete entitlement.
    ///
    /// `DELETE /applications/{application_id}/entitlements/{entitlement_id}`
    pub fn delete_entitlement(&self, application_id: ApplicationId, entitlement_id: EntitlementId) -> Request<()> {
        self.request(
            Method::DELETE,
            "/applications/{application_id}/entitlements/{entitlement_id}",
            &[&application_id, &entitlement_id],
        )
        .empty()
    }

    /// Consume entitlement.
    ///
    /// `POST /applications/{application_id}/entitlements/{entitlement_id}/consume`
    pub fn consume_entitlement(&self, application_id: ApplicationId, entitlement_id: EntitlementId) -> Request<()> {
        self.request(
            Method::POST,
            "/applications/{application_id}/entitlements/{entitlement_id}/consume",
            &[&application_id, &entitlement_id],
        )
        .empty()
    }

    /// List guild application commands.
    ///
    /// `GET /applications/{application_id}/guilds/{guild_id}/commands`
    ///
    /// Optional parameters: [`ListGuildApplicationCommandsQuery`], passed with [`Request::query`].
    pub fn list_guild_application_commands(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
    ) -> Request<Vec<ApplicationCommand>, ListGuildApplicationCommandsQuery> {
        self.request(
            Method::GET,
            "/applications/{application_id}/guilds/{guild_id}/commands",
            &[&application_id, &guild_id],
        )
        .json()
    }

    /// Set guild application commands.
    ///
    /// `PUT /applications/{application_id}/guilds/{guild_id}/commands`
    pub fn set_guild_application_commands(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        body: &[ApplicationCommand],
    ) -> Request<Vec<ApplicationCommand>> {
        self.request(
            Method::PUT,
            "/applications/{application_id}/guilds/{guild_id}/commands",
            &[&application_id, &guild_id],
        )
        .body(body)
        .json()
    }

    /// Create guild application command.
    ///
    /// `POST /applications/{application_id}/guilds/{guild_id}/commands`
    pub fn create_guild_application_command(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        body: &ApplicationCommand,
    ) -> Request<ApplicationCommand> {
        self.request(
            Method::POST,
            "/applications/{application_id}/guilds/{guild_id}/commands",
            &[&application_id, &guild_id],
        )
        .body(body)
        .json()
    }

    /// List guild application command permissions.
    ///
    /// `GET /applications/{application_id}/guilds/{guild_id}/commands/permissions`
    pub fn list_guild_application_command_permissions(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
    ) -> Request<Vec<CommandPermissions>> {
        self.request(
            Method::GET,
            "/applications/{application_id}/guilds/{guild_id}/commands/permissions",
            &[&application_id, &guild_id],
        )
        .json()
    }

    /// Get guild application command.
    ///
    /// `GET /applications/{application_id}/guilds/{guild_id}/commands/{command_id}`
    pub fn get_guild_application_command(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        command_id: CommandId,
    ) -> Request<ApplicationCommand> {
        self.request(
            Method::GET,
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
            &[&application_id, &guild_id, &command_id],
        )
        .json()
    }

    /// Delete guild application command.
    ///
    /// `DELETE /applications/{application_id}/guilds/{guild_id}/commands/{command_id}`
    pub fn delete_guild_application_command(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        command_id: CommandId,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
            &[&application_id, &guild_id, &command_id],
        )
        .empty()
    }

    /// Update guild application command.
    ///
    /// `PATCH /applications/{application_id}/guilds/{guild_id}/commands/{command_id}`
    pub fn update_guild_application_command(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        command_id: CommandId,
        body: &ApplicationCommand,
    ) -> Request<ApplicationCommand> {
        self.request(
            Method::PATCH,
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
            &[&application_id, &guild_id, &command_id],
        )
        .body(body)
        .json()
    }

    /// Get guild application command permissions.
    ///
    /// `GET /applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions`
    pub fn get_guild_application_command_permissions(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        command_id: CommandId,
    ) -> Request<CommandPermissions> {
        self.request(
            Method::GET,
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions",
            &[&application_id, &guild_id, &command_id],
        )
        .json()
    }

    /// Set guild application command permissions.
    ///
    /// `PUT /applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions`
    pub fn set_guild_application_command_permissions(
        &self,
        application_id: ApplicationId,
        guild_id: GuildId,
        command_id: CommandId,
        body: SetGuildApplicationCommandPermissions,
    ) -> Request<CommandPermissions> {
        self.request(
            Method::PUT,
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions",
            &[&application_id, &guild_id, &command_id],
        )
        .body(&body)
        .json()
    }

    /// Get application role connections metadata.
    ///
    /// `GET /applications/{application_id}/role-connections/metadata`
    pub fn get_application_role_connections_metadata(
        &self,
        application_id: ApplicationId,
    ) -> Request<Vec<RoleConnectionMetadata>> {
        self.request(Method::GET, "/applications/{application_id}/role-connections/metadata", &[&application_id]).json()
    }

    /// Update application role connections metadata.
    ///
    /// `PUT /applications/{application_id}/role-connections/metadata`
    pub fn update_application_role_connections_metadata(
        &self,
        application_id: ApplicationId,
        body: &[RoleConnectionMetadata],
    ) -> Request<Vec<RoleConnectionMetadata>> {
        self.request(Method::PUT, "/applications/{application_id}/role-connections/metadata", &[&application_id])
            .body(body)
            .json()
    }

    /// Get my oauth2 application.
    ///
    /// `GET /oauth2/applications/@me`
    pub fn get_my_oauth2_application(&self) -> Request<Application> {
        self.request(Method::GET, "/oauth2/applications/@me", &[]).json()
    }

    /// List sku subscriptions.
    ///
    /// `GET /skus/{sku_id}/subscriptions`
    ///
    /// Optional parameters: [`ListSkuSubscriptionsQuery`], passed with [`Request::query`].
    pub fn list_sku_subscriptions(&self, sku_id: SkuId) -> Request<Vec<Subscription>, ListSkuSubscriptionsQuery> {
        self.request(Method::GET, "/skus/{sku_id}/subscriptions", &[&sku_id]).json()
    }

    /// Get sku subscription.
    ///
    /// `GET /skus/{sku_id}/subscriptions/{subscription_id}`
    ///
    /// Optional parameters: [`GetSkuSubscriptionQuery`], passed with [`Request::query`].
    pub fn get_sku_subscription(
        &self,
        sku_id: SkuId,
        subscription_id: SubscriptionId,
    ) -> Request<Subscription, GetSkuSubscriptionQuery> {
        self.request(Method::GET, "/skus/{sku_id}/subscriptions/{subscription_id}", &[&sku_id, &subscription_id]).json()
    }
}

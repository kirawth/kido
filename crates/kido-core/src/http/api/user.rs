// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get my user.
    ///
    /// `GET /users/@me`
    pub fn get_my_user(&self) -> Request<User> {
        self.request(Method::GET, "/users/@me", &[]).json()
    }

    /// Update my user.
    ///
    /// `PATCH /users/@me`
    pub fn update_my_user(&self, body: UpdateMyUser) -> Request<User> {
        self.request(Method::PATCH, "/users/@me", &[]).body(&body).json()
    }

    /// Create dm.
    ///
    /// `POST /users/@me/channels`
    pub fn create_dm(&self, body: CreateDm) -> Request<Channel> {
        self.request(Method::POST, "/users/@me/channels", &[]).body(&body).json()
    }

    /// List my guilds.
    ///
    /// `GET /users/@me/guilds`
    ///
    /// Optional parameters: [`ListMyGuildsQuery`], passed with [`Request::query`].
    pub fn list_my_guilds(&self) -> Request<Vec<UserGuild>, ListMyGuildsQuery> {
        self.request(Method::GET, "/users/@me/guilds", &[]).json()
    }

    /// Leave guild.
    ///
    /// `DELETE /users/@me/guilds/{guild_id}`
    pub fn leave_guild(&self, guild_id: GuildId) -> Request<()> {
        self.request(Method::DELETE, "/users/@me/guilds/{guild_id}", &[&guild_id]).empty()
    }

    /// Get user.
    ///
    /// `GET /users/{user_id}`
    pub fn get_user(&self, user_id: UserId) -> Request<User> {
        self.request(Method::GET, "/users/{user_id}", &[&user_id]).json()
    }
}

impl UserHttp {
    /// Get my user.
    ///
    /// `GET /users/@me`
    ///
    /// Needs the `identify` scope.
    pub fn get_my_user(&self) -> Request<User> {
        self.0.get_my_user()
    }

    /// List my entitlements.
    ///
    /// `GET /users/@me/applications/{application_id}/entitlements`
    ///
    /// Optional parameters: [`ListMyEntitlementsQuery`], passed with [`Request::query`].
    pub fn list_my_entitlements(
        &self,
        application_id: ApplicationId,
    ) -> Request<Vec<Entitlement>, ListMyEntitlementsQuery> {
        self.0.request(Method::GET, "/users/@me/applications/{application_id}/entitlements", &[&application_id]).json()
    }

    /// Get my role connection.
    ///
    /// `GET /users/@me/applications/{application_id}/role-connection`
    ///
    /// Needs the `role_connections.write` scope.
    pub fn get_my_role_connection(&self, application_id: ApplicationId) -> Request<RoleConnection> {
        self.0
            .request(Method::GET, "/users/@me/applications/{application_id}/role-connection", &[&application_id])
            .json()
    }

    /// Update my role connection.
    ///
    /// `PUT /users/@me/applications/{application_id}/role-connection`
    ///
    /// Needs the `role_connections.write` scope.
    pub fn update_my_role_connection(
        &self,
        application_id: ApplicationId,
        body: UpdateMyRoleConnection,
    ) -> Request<RoleConnection> {
        self.0
            .request(Method::PUT, "/users/@me/applications/{application_id}/role-connection", &[&application_id])
            .body(&body)
            .json()
    }

    /// Delete my role connection.
    ///
    /// `DELETE /users/@me/applications/{application_id}/role-connection`
    ///
    /// Needs the `role_connections.write` scope.
    pub fn delete_my_role_connection(&self, application_id: ApplicationId) -> Request<()> {
        self.0
            .request(Method::DELETE, "/users/@me/applications/{application_id}/role-connection", &[&application_id])
            .empty()
    }

    /// List my connections.
    ///
    /// `GET /users/@me/connections`
    ///
    /// Needs the `connections` scope.
    pub fn list_my_connections(&self) -> Request<Vec<ConnectedAccount>> {
        self.0.request(Method::GET, "/users/@me/connections", &[]).json()
    }

    /// List my guilds.
    ///
    /// `GET /users/@me/guilds`
    ///
    /// Optional parameters: [`ListMyGuildsQuery`], passed with [`Request::query`].
    ///
    /// Needs the `guilds` scope.
    pub fn list_my_guilds(&self) -> Request<Vec<UserGuild>, ListMyGuildsQuery> {
        self.0.list_my_guilds()
    }

    /// Get my guild member.
    ///
    /// `GET /users/@me/guilds/{guild_id}/member`
    ///
    /// Needs the `guilds.members.read` scope.
    pub fn get_my_guild_member(&self, guild_id: GuildId) -> Request<Member> {
        self.0.request(Method::GET, "/users/@me/guilds/{guild_id}/member", &[&guild_id]).json()
    }
}

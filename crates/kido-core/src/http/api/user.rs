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

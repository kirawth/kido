// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Create lobby.
    ///
    /// `POST /lobbies`
    pub fn create_lobby(&self, body: CreateLobby) -> Request<Lobby> {
        self.request(Method::POST, "/lobbies", &[]).body(&body).json()
    }

    /// Get lobby.
    ///
    /// `GET /lobbies/{lobby_id}`
    pub fn get_lobby(&self, lobby_id: LobbyId) -> Request<Lobby> {
        self.request(Method::GET, "/lobbies/{lobby_id}", &[&lobby_id]).json()
    }

    /// Delete lobby.
    ///
    /// `DELETE /lobbies/{lobby_id}`
    pub fn delete_lobby(&self, lobby_id: LobbyId) -> Request<()> {
        self.request(Method::DELETE, "/lobbies/{lobby_id}", &[&lobby_id]).empty()
    }

    /// Update lobby.
    ///
    /// `PATCH /lobbies/{lobby_id}`
    pub fn update_lobby(&self, lobby_id: LobbyId, body: UpdateLobby) -> Request<Lobby> {
        self.request(Method::PATCH, "/lobbies/{lobby_id}", &[&lobby_id]).body(&body).json()
    }

    /// Bulk update lobby members.
    ///
    /// `POST /lobbies/{lobby_id}/members/bulk`
    pub fn bulk_update_lobby_members(
        &self,
        lobby_id: LobbyId,
        body: BulkUpdateLobbyMembers,
    ) -> Request<Vec<LobbyMember>> {
        self.request(Method::POST, "/lobbies/{lobby_id}/members/bulk", &[&lobby_id]).body(&body).json()
    }

    /// Add lobby member.
    ///
    /// `PUT /lobbies/{lobby_id}/members/{user_id}`
    pub fn add_lobby_member(&self, lobby_id: LobbyId, user_id: UserId, body: AddLobbyMember) -> Request<LobbyMember> {
        self.request(Method::PUT, "/lobbies/{lobby_id}/members/{user_id}", &[&lobby_id, &user_id]).body(&body).json()
    }

    /// Delete lobby member.
    ///
    /// `DELETE /lobbies/{lobby_id}/members/{user_id}`
    pub fn delete_lobby_member(&self, lobby_id: LobbyId, user_id: UserId) -> Request<()> {
        self.request(Method::DELETE, "/lobbies/{lobby_id}/members/{user_id}", &[&lobby_id, &user_id]).empty()
    }

    /// Create lobby invite.
    ///
    /// `POST /lobbies/{lobby_id}/members/{user_id}/invites`
    pub fn create_lobby_invite(&self, lobby_id: LobbyId, user_id: UserId) -> Request<LobbyInvite> {
        self.request(Method::POST, "/lobbies/{lobby_id}/members/{user_id}/invites", &[&lobby_id, &user_id]).json()
    }

    /// Set lobby message moderation metadata.
    ///
    /// `PUT /lobbies/{lobby_id}/messages/{message_id}/moderation-metadata`
    pub fn set_lobby_message_moderation_metadata(
        &self,
        lobby_id: LobbyId,
        message_id: MessageId,
        body: &HashMap<String, String>,
    ) -> Request<()> {
        self.request(
            Method::PUT,
            "/lobbies/{lobby_id}/messages/{message_id}/moderation-metadata",
            &[&lobby_id, &message_id],
        )
        .body(body)
        .empty()
    }

    /// Set user message moderation metadata.
    ///
    /// `PUT /partner-sdk/dms/{user_id_1}/{user_id_2}/messages/{message_id}/moderation-metadata`
    pub fn set_user_message_moderation_metadata(
        &self,
        user_id_1: UserId,
        user_id_2: UserId,
        message_id: MessageId,
        body: &HashMap<String, String>,
    ) -> Request<()> {
        self.request(
            Method::PUT,
            "/partner-sdk/dms/{user_id_1}/{user_id_2}/messages/{message_id}/moderation-metadata",
            &[&user_id_1, &user_id_2, &message_id],
        )
        .body(body)
        .empty()
    }

    /// Unmerge provisional account.
    ///
    /// `POST /partner-sdk/provisional-accounts/unmerge`
    pub fn unmerge_provisional_account(&self, body: UnmergeProvisionalAccount) -> Request<()> {
        self.request(Method::POST, "/partner-sdk/provisional-accounts/unmerge", &[]).body(&body).empty()
    }

    /// Unmerge provisional account as bot.
    ///
    /// `POST /partner-sdk/provisional-accounts/unmerge/bot`
    pub fn unmerge_provisional_account_as_bot(&self, body: UnmergeProvisionalAccountAsBot) -> Request<()> {
        self.request(Method::POST, "/partner-sdk/provisional-accounts/unmerge/bot", &[]).body(&body).empty()
    }

    /// Create provisional token.
    ///
    /// `POST /partner-sdk/token`
    pub fn create_provisional_token(&self, body: CreateProvisionalToken) -> Request<ProvisionalToken> {
        self.request(Method::POST, "/partner-sdk/token", &[]).body(&body).json()
    }

    /// Create provisional token as bot.
    ///
    /// `POST /partner-sdk/token/bot`
    pub fn create_provisional_token_as_bot(&self, body: CreateProvisionalTokenAsBot) -> Request<ProvisionalToken> {
        self.request(Method::POST, "/partner-sdk/token/bot", &[]).body(&body).json()
    }
}

impl UserHttp {
    /// Create or join lobby.
    ///
    /// `PUT /lobbies`
    pub fn create_or_join_lobby(&self, body: CreateOrJoinLobby) -> Request<Lobby> {
        self.0.request(Method::PUT, "/lobbies", &[]).body(&body).json()
    }

    /// Update lobby channel link.
    ///
    /// `PATCH /lobbies/{lobby_id}/channel-linking`
    pub fn update_lobby_channel_link(&self, lobby_id: LobbyId, body: UpdateLobbyChannelLink) -> Request<Lobby> {
        self.0.request(Method::PATCH, "/lobbies/{lobby_id}/channel-linking", &[&lobby_id]).body(&body).json()
    }

    /// Leave lobby.
    ///
    /// `DELETE /lobbies/{lobby_id}/members/@me`
    pub fn leave_lobby(&self, lobby_id: LobbyId) -> Request<()> {
        self.0.request(Method::DELETE, "/lobbies/{lobby_id}/members/@me", &[&lobby_id]).empty()
    }

    /// Create my lobby invite.
    ///
    /// `POST /lobbies/{lobby_id}/members/@me/invites`
    pub fn create_my_lobby_invite(&self, lobby_id: LobbyId) -> Request<LobbyInvite> {
        self.0.request(Method::POST, "/lobbies/{lobby_id}/members/@me/invites", &[&lobby_id]).json()
    }

    /// List lobby messages.
    ///
    /// `GET /lobbies/{lobby_id}/messages`
    ///
    /// Optional parameters: [`ListLobbyMessagesQuery`], passed with [`Request::query`].
    pub fn list_lobby_messages(&self, lobby_id: LobbyId) -> Request<Vec<LobbyMessage>, ListLobbyMessagesQuery> {
        self.0.request(Method::GET, "/lobbies/{lobby_id}/messages", &[&lobby_id]).json()
    }

    /// Create lobby message.
    ///
    /// `POST /lobbies/{lobby_id}/messages`
    pub fn create_lobby_message(&self, lobby_id: LobbyId, body: CreateLobbyMessage) -> Request<LobbyMessage> {
        self.0.request(Method::POST, "/lobbies/{lobby_id}/messages", &[&lobby_id]).body(&body).json()
    }
}

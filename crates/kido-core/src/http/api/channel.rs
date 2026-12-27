// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

impl Http {
    /// Get channel.
    ///
    /// `GET /channels/{channel_id}`
    pub fn get_channel(&self, channel_id: ChannelId) -> Request<Channel> {
        self.request(Method::GET, "/channels/{channel_id}", &[&channel_id]).json()
    }

    /// Delete channel.
    ///
    /// `DELETE /channels/{channel_id}`
    pub fn delete_channel(&self, channel_id: ChannelId) -> Request<Channel> {
        self.request(Method::DELETE, "/channels/{channel_id}", &[&channel_id]).json()
    }

    /// Update channel.
    ///
    /// `PATCH /channels/{channel_id}`
    pub fn update_channel(&self, channel_id: ChannelId, body: UpdateChannel) -> Request<Channel> {
        self.request(Method::PATCH, "/channels/{channel_id}", &[&channel_id]).body(&body).json()
    }

    /// Follow channel.
    ///
    /// `POST /channels/{channel_id}/followers`
    pub fn follow_channel(&self, channel_id: ChannelId, body: FollowChannel) -> Request<FollowedChannel> {
        self.request(Method::POST, "/channels/{channel_id}/followers", &[&channel_id]).body(&body).json()
    }

    /// List channel invites.
    ///
    /// `GET /channels/{channel_id}/invites`
    pub fn list_channel_invites(&self, channel_id: ChannelId) -> Request<Vec<Invite>> {
        self.request(Method::GET, "/channels/{channel_id}/invites", &[&channel_id]).json()
    }

    /// Create channel invite.
    ///
    /// `POST /channels/{channel_id}/invites`
    pub fn create_channel_invite(&self, channel_id: ChannelId, body: CreateChannelInvite) -> Request<Option<Invite>> {
        self.request(Method::POST, "/channels/{channel_id}/invites", &[&channel_id]).body(&body).optional()
    }

    /// List messages.
    ///
    /// `GET /channels/{channel_id}/messages`
    ///
    /// Optional parameters: [`ListMessagesQuery`], passed with [`Request::query`].
    pub fn list_messages(&self, channel_id: ChannelId) -> Request<Vec<Message>, ListMessagesQuery> {
        self.request(Method::GET, "/channels/{channel_id}/messages", &[&channel_id]).json()
    }

    /// Create message.
    ///
    /// `POST /channels/{channel_id}/messages`
    pub fn create_message(&self, channel_id: ChannelId, body: impl Into<CreateMessage>) -> Request<Message> {
        self.request(Method::POST, "/channels/{channel_id}/messages", &[&channel_id]).message(body.into()).json()
    }

    /// Bulk delete messages.
    ///
    /// `POST /channels/{channel_id}/messages/bulk-delete`
    pub fn bulk_delete_messages(&self, channel_id: ChannelId, body: BulkDeleteMessages) -> Request<()> {
        self.request(Method::POST, "/channels/{channel_id}/messages/bulk-delete", &[&channel_id]).body(&body).empty()
    }

    /// List pins.
    ///
    /// `GET /channels/{channel_id}/messages/pins`
    ///
    /// Optional parameters: [`ListPinsQuery`], passed with [`Request::query`].
    pub fn list_pins(&self, channel_id: ChannelId) -> Request<PinnedMessages, ListPinsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/messages/pins", &[&channel_id]).json()
    }

    /// Create pin.
    ///
    /// `PUT /channels/{channel_id}/messages/pins/{message_id}`
    pub fn create_pin(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/messages/pins/{message_id}", &[&channel_id, &message_id])
            .empty()
    }

    /// Delete pin.
    ///
    /// `DELETE /channels/{channel_id}/messages/pins/{message_id}`
    pub fn delete_pin(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/messages/pins/{message_id}", &[&channel_id, &message_id])
            .empty()
    }

    /// Get message.
    ///
    /// `GET /channels/{channel_id}/messages/{message_id}`
    pub fn get_message(&self, channel_id: ChannelId, message_id: MessageId) -> Request<Message> {
        self.request(Method::GET, "/channels/{channel_id}/messages/{message_id}", &[&channel_id, &message_id]).json()
    }

    /// Delete message.
    ///
    /// `DELETE /channels/{channel_id}/messages/{message_id}`
    pub fn delete_message(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/messages/{message_id}", &[&channel_id, &message_id])
            .empty()
    }

    /// Update message.
    ///
    /// `PATCH /channels/{channel_id}/messages/{message_id}`
    pub fn update_message(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        body: impl Into<EditMessage>,
    ) -> Request<Message> {
        self.request(Method::PATCH, "/channels/{channel_id}/messages/{message_id}", &[&channel_id, &message_id])
            .message(body.into())
            .json()
    }

    /// Crosspost message.
    ///
    /// `POST /channels/{channel_id}/messages/{message_id}/crosspost`
    pub fn crosspost_message(&self, channel_id: ChannelId, message_id: MessageId) -> Request<Message> {
        self.request(
            Method::POST,
            "/channels/{channel_id}/messages/{message_id}/crosspost",
            &[&channel_id, &message_id],
        )
        .json()
    }

    /// Delete all message reactions.
    ///
    /// `DELETE /channels/{channel_id}/messages/{message_id}/reactions`
    pub fn delete_all_message_reactions(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(
            Method::DELETE,
            "/channels/{channel_id}/messages/{message_id}/reactions",
            &[&channel_id, &message_id],
        )
        .empty()
    }

    /// List message reactions.
    ///
    /// `GET /channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}`
    ///
    /// Optional parameters: [`ListMessageReactionsQuery`], passed with [`Request::query`].
    pub fn list_message_reactions(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        emoji_name: &ReactionEmoji,
    ) -> Request<Vec<User>, ListMessageReactionsQuery> {
        self.request(
            Method::GET,
            "/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}",
            &[&channel_id, &message_id, &emoji_name],
        )
        .json()
    }

    /// Delete all message reactions by emoji.
    ///
    /// `DELETE /channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}`
    pub fn delete_all_message_reactions_by_emoji(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        emoji_name: &ReactionEmoji,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}",
            &[&channel_id, &message_id, &emoji_name],
        )
        .empty()
    }

    /// Add my message reaction.
    ///
    /// `PUT /channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me`
    pub fn add_my_message_reaction(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        emoji_name: &ReactionEmoji,
    ) -> Request<()> {
        self.request(
            Method::PUT,
            "/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me",
            &[&channel_id, &message_id, &emoji_name],
        )
        .empty()
    }

    /// Delete my message reaction.
    ///
    /// `DELETE /channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me`
    pub fn delete_my_message_reaction(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        emoji_name: &ReactionEmoji,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me",
            &[&channel_id, &message_id, &emoji_name],
        )
        .empty()
    }

    /// Delete user message reaction.
    ///
    /// `DELETE /channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/{user_id}`
    pub fn delete_user_message_reaction(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        emoji_name: &ReactionEmoji,
        user_id: UserId,
    ) -> Request<()> {
        self.request(
            Method::DELETE,
            "/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/{user_id}",
            &[&channel_id, &message_id, &emoji_name, &user_id],
        )
        .empty()
    }

    /// Create thread from message.
    ///
    /// `POST /channels/{channel_id}/messages/{message_id}/threads`
    pub fn create_thread_from_message(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        body: CreateThreadFromMessage,
    ) -> Request<Channel> {
        self.request(Method::POST, "/channels/{channel_id}/messages/{message_id}/threads", &[&channel_id, &message_id])
            .body(&body)
            .json()
    }

    /// Get channel member permissions.
    ///
    /// `GET /channels/{channel_id}/permissions/member/{user_id}`
    ///
    /// Optional parameters: [`GetChannelMemberPermissionsQuery`], passed with [`Request::query`].
    pub fn get_channel_member_permissions(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Request<PermissionsResult, GetChannelMemberPermissionsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/permissions/member/{user_id}", &[&channel_id, &user_id])
            .json()
    }

    /// Get channel role permissions.
    ///
    /// `GET /channels/{channel_id}/permissions/role/{role_id}`
    ///
    /// Optional parameters: [`GetChannelRolePermissionsQuery`], passed with [`Request::query`].
    pub fn get_channel_role_permissions(
        &self,
        channel_id: ChannelId,
        role_id: RoleId,
    ) -> Request<PermissionsResult, GetChannelRolePermissionsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/permissions/role/{role_id}", &[&channel_id, &role_id]).json()
    }

    /// Set channel permission overwrite.
    ///
    /// `PUT /channels/{channel_id}/permissions/{overwrite_id}`
    pub fn set_channel_permission_overwrite(
        &self,
        channel_id: ChannelId,
        overwrite_id: AnyId,
        body: SetChannelPermissionOverwrite,
    ) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/permissions/{overwrite_id}", &[&channel_id, &overwrite_id])
            .body(&body)
            .empty()
    }

    /// Delete channel permission overwrite.
    ///
    /// `DELETE /channels/{channel_id}/permissions/{overwrite_id}`
    pub fn delete_channel_permission_overwrite(&self, channel_id: ChannelId, overwrite_id: AnyId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/permissions/{overwrite_id}", &[&channel_id, &overwrite_id])
            .empty()
    }

    /// Deprecated list pins.
    ///
    /// `GET /channels/{channel_id}/pins`
    #[deprecated(note = "use `list_pins`")]
    pub fn deprecated_list_pins(&self, channel_id: ChannelId) -> Request<Vec<Message>> {
        self.request(Method::GET, "/channels/{channel_id}/pins", &[&channel_id]).json()
    }

    /// Deprecated create pin.
    ///
    /// `PUT /channels/{channel_id}/pins/{message_id}`
    #[deprecated(note = "use `create_pin`")]
    pub fn deprecated_create_pin(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/pins/{message_id}", &[&channel_id, &message_id]).empty()
    }

    /// Deprecated delete pin.
    ///
    /// `DELETE /channels/{channel_id}/pins/{message_id}`
    #[deprecated(note = "use `delete_pin`")]
    pub fn deprecated_delete_pin(&self, channel_id: ChannelId, message_id: MessageId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/pins/{message_id}", &[&channel_id, &message_id]).empty()
    }

    /// List poll answer voters.
    ///
    /// `GET /channels/{channel_id}/polls/{message_id}/answers/{answer_id}`
    ///
    /// Optional parameters: [`ListPollAnswerVotersQuery`], passed with [`Request::query`].
    pub fn list_poll_answer_voters(
        &self,
        channel_id: ChannelId,
        message_id: MessageId,
        answer_id: u32,
    ) -> Request<PollVoters, ListPollAnswerVotersQuery> {
        self.request(
            Method::GET,
            "/channels/{channel_id}/polls/{message_id}/answers/{answer_id}",
            &[&channel_id, &message_id, &answer_id],
        )
        .json()
    }

    /// End poll.
    ///
    /// `POST /channels/{channel_id}/polls/{message_id}/expire`
    pub fn end_poll(&self, channel_id: ChannelId, message_id: MessageId) -> Request<Message> {
        self.request(Method::POST, "/channels/{channel_id}/polls/{message_id}/expire", &[&channel_id, &message_id])
            .json()
    }

    /// Add group dm user.
    ///
    /// `PUT /channels/{channel_id}/recipients/{user_id}`
    pub fn add_group_dm_user(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
        body: AddGroupDmUser,
    ) -> Request<Option<Channel>> {
        self.request(Method::PUT, "/channels/{channel_id}/recipients/{user_id}", &[&channel_id, &user_id])
            .body(&body)
            .optional()
    }

    /// Delete group dm user.
    ///
    /// `DELETE /channels/{channel_id}/recipients/{user_id}`
    pub fn delete_group_dm_user(&self, channel_id: ChannelId, user_id: UserId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/recipients/{user_id}", &[&channel_id, &user_id]).empty()
    }

    /// Send soundboard sound.
    ///
    /// `POST /channels/{channel_id}/send-soundboard-sound`
    pub fn send_soundboard_sound(&self, channel_id: ChannelId, body: SendSoundboardSound) -> Request<()> {
        self.request(Method::POST, "/channels/{channel_id}/send-soundboard-sound", &[&channel_id]).body(&body).empty()
    }

    /// List thread members.
    ///
    /// `GET /channels/{channel_id}/thread-members`
    ///
    /// Optional parameters: [`ListThreadMembersQuery`], passed with [`Request::query`].
    pub fn list_thread_members(&self, channel_id: ChannelId) -> Request<Vec<ThreadMember>, ListThreadMembersQuery> {
        self.request(Method::GET, "/channels/{channel_id}/thread-members", &[&channel_id]).json()
    }

    /// Join thread.
    ///
    /// `PUT /channels/{channel_id}/thread-members/@me`
    pub fn join_thread(&self, channel_id: ChannelId) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/thread-members/@me", &[&channel_id]).empty()
    }

    /// Leave thread.
    ///
    /// `DELETE /channels/{channel_id}/thread-members/@me`
    pub fn leave_thread(&self, channel_id: ChannelId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/thread-members/@me", &[&channel_id]).empty()
    }

    /// Get thread member.
    ///
    /// `GET /channels/{channel_id}/thread-members/{user_id}`
    ///
    /// Optional parameters: [`GetThreadMemberQuery`], passed with [`Request::query`].
    pub fn get_thread_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Request<ThreadMember, GetThreadMemberQuery> {
        self.request(Method::GET, "/channels/{channel_id}/thread-members/{user_id}", &[&channel_id, &user_id]).json()
    }

    /// Add thread member.
    ///
    /// `PUT /channels/{channel_id}/thread-members/{user_id}`
    pub fn add_thread_member(&self, channel_id: ChannelId, user_id: UserId) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/thread-members/{user_id}", &[&channel_id, &user_id]).empty()
    }

    /// Delete thread member.
    ///
    /// `DELETE /channels/{channel_id}/thread-members/{user_id}`
    pub fn delete_thread_member(&self, channel_id: ChannelId, user_id: UserId) -> Request<()> {
        self.request(Method::DELETE, "/channels/{channel_id}/thread-members/{user_id}", &[&channel_id, &user_id])
            .empty()
    }

    /// Create thread.
    ///
    /// `POST /channels/{channel_id}/threads`
    pub fn create_thread(&self, channel_id: ChannelId, body: CreateThread) -> Request<Channel> {
        self.request(Method::POST, "/channels/{channel_id}/threads", &[&channel_id]).message(body).json()
    }

    /// List private archived threads.
    ///
    /// `GET /channels/{channel_id}/threads/archived/private`
    ///
    /// Optional parameters: [`ListPrivateArchivedThreadsQuery`], passed with [`Request::query`].
    pub fn list_private_archived_threads(
        &self,
        channel_id: ChannelId,
    ) -> Request<ThreadList, ListPrivateArchivedThreadsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/threads/archived/private", &[&channel_id]).json()
    }

    /// List public archived threads.
    ///
    /// `GET /channels/{channel_id}/threads/archived/public`
    ///
    /// Optional parameters: [`ListPublicArchivedThreadsQuery`], passed with [`Request::query`].
    pub fn list_public_archived_threads(
        &self,
        channel_id: ChannelId,
    ) -> Request<ThreadList, ListPublicArchivedThreadsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/threads/archived/public", &[&channel_id]).json()
    }

    /// Search threads.
    ///
    /// `GET /channels/{channel_id}/threads/search`
    ///
    /// Optional parameters: [`SearchThreadsQuery`], passed with [`Request::query`].
    pub fn search_threads(&self, channel_id: ChannelId) -> Request<Search<ThreadSearch>, SearchThreadsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/threads/search", &[&channel_id]).search()
    }

    /// Trigger typing indicator.
    ///
    /// `POST /channels/{channel_id}/typing`
    pub fn trigger_typing_indicator(&self, channel_id: ChannelId) -> Request<()> {
        self.request(Method::POST, "/channels/{channel_id}/typing", &[&channel_id]).empty()
    }

    /// List my private archived threads.
    ///
    /// `GET /channels/{channel_id}/users/@me/threads/archived/private`
    ///
    /// Optional parameters: [`ListMyPrivateArchivedThreadsQuery`], passed with [`Request::query`].
    pub fn list_my_private_archived_threads(
        &self,
        channel_id: ChannelId,
    ) -> Request<ThreadList, ListMyPrivateArchivedThreadsQuery> {
        self.request(Method::GET, "/channels/{channel_id}/users/@me/threads/archived/private", &[&channel_id]).json()
    }

    /// Update voice channel status.
    ///
    /// `PUT /channels/{channel_id}/voice-status`
    pub fn update_voice_channel_status(&self, channel_id: ChannelId, body: UpdateVoiceChannelStatus) -> Request<()> {
        self.request(Method::PUT, "/channels/{channel_id}/voice-status", &[&channel_id]).body(&body).empty()
    }

    /// List channel webhooks.
    ///
    /// `GET /channels/{channel_id}/webhooks`
    pub fn list_channel_webhooks(&self, channel_id: ChannelId) -> Request<Vec<Webhook>> {
        self.request(Method::GET, "/channels/{channel_id}/webhooks", &[&channel_id]).json()
    }

    /// Create webhook.
    ///
    /// `POST /channels/{channel_id}/webhooks`
    pub fn create_webhook(&self, channel_id: ChannelId, body: CreateWebhook) -> Request<Webhook> {
        self.request(Method::POST, "/channels/{channel_id}/webhooks", &[&channel_id]).body(&body).json()
    }

    /// Create stage instance.
    ///
    /// `POST /stage-instances`
    pub fn create_stage_instance(&self, body: CreateStageInstance) -> Request<StageInstance> {
        self.request(Method::POST, "/stage-instances", &[]).body(&body).json()
    }

    /// Get stage instance.
    ///
    /// `GET /stage-instances/{channel_id}`
    pub fn get_stage_instance(&self, channel_id: ChannelId) -> Request<StageInstance> {
        self.request(Method::GET, "/stage-instances/{channel_id}", &[&channel_id]).json()
    }

    /// Delete stage instance.
    ///
    /// `DELETE /stage-instances/{channel_id}`
    pub fn delete_stage_instance(&self, channel_id: ChannelId) -> Request<()> {
        self.request(Method::DELETE, "/stage-instances/{channel_id}", &[&channel_id]).empty()
    }

    /// Update stage instance.
    ///
    /// `PATCH /stage-instances/{channel_id}`
    pub fn update_stage_instance(&self, channel_id: ChannelId, body: UpdateStageInstance) -> Request<StageInstance> {
        self.request(Method::PATCH, "/stage-instances/{channel_id}", &[&channel_id]).body(&body).json()
    }
}

impl UserHttp {
    /// List messages.
    ///
    /// `GET /channels/{channel_id}/messages`
    ///
    /// Optional parameters: [`ListMessagesQuery`], passed with [`Request::query`].
    pub fn list_messages(&self, channel_id: ChannelId) -> Request<Vec<Message>, ListMessagesQuery> {
        self.0.list_messages(channel_id)
    }
}

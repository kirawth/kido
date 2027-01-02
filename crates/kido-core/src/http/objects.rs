//! Short ways to do something with an object, such as `member.ban(&ctx)`.
//!
//! They take anything that has the REST client: a context, a [`Client`](crate::client::Client) or [`Http`].

use std::sync::Arc;
use std::time::Duration;

use super::{Http, HttpError, Request};
use crate::model::body::*;
use crate::model::*;
use crate::text;

impl AsRef<Http> for Http {
    fn as_ref(&self) -> &Http {
        self
    }
}

impl ChannelId {
    /// Sends a message to the channel.
    pub fn send(self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Request<Message> {
        http.as_ref().create_message(self, message)
    }
}

impl Channel {
    /// Sends a message to the channel.
    pub fn send(&self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Request<Message> {
        self.id.send(http, message)
    }

    /// Deletes the channel, or closes a direct message.
    pub fn delete(&self, http: impl AsRef<Http>) -> Request<Channel> {
        http.as_ref().delete_channel(self.id)
    }
}

impl UserId {
    /// Sends the user a direct message. Discord refuses it if they do not accept messages from the bot.
    pub async fn dm(self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Result<Message, HttpError> {
        let message = message.into();
        let http = http.as_ref();
        let channel = http.create_dm(CreateDm::new().recipient_id(self)).await?;
        http.create_message(channel.id, message).await
    }
}

impl User {
    /// Sends the user a direct message. Discord refuses it if they do not accept messages from the bot.
    pub async fn dm(&self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Result<Message, HttpError> {
        self.id.dm(http, message).await
    }
}

impl Message {
    /// The address of the message. Discord only says on gateway events which guild it is in, so the address of
    /// another message from a guild is not right. Use [`text::message_link`] for those.
    pub fn link(&self) -> String {
        text::message_link(self.guild_id, self.channel_id, self.id)
    }

    /// The author as a member, complete with the guild and the user. `None` if the message is not from a
    /// gateway event or not from a guild.
    pub fn author_member(&self) -> Option<Member> {
        let member = self.member.clone()?;
        Some(Member { guild_id: self.guild_id, user: Some(Arc::new(self.author.clone())), ..member })
    }

    /// Replies to the message.
    pub fn reply(&self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Request<Message> {
        self.channel_id.send(http, message.into().reply_to(self.id))
    }

    /// Changes the message, which has to be from the bot.
    pub fn edit(&self, http: impl AsRef<Http>, message: impl Into<EditMessage>) -> Request<Message> {
        http.as_ref().update_message(self.channel_id, self.id, message)
    }

    /// Deletes the message.
    pub fn delete(&self, http: impl AsRef<Http>) -> Request<()> {
        http.as_ref().delete_message(self.channel_id, self.id)
    }

    /// Adds a reaction of the bot.
    pub fn react(&self, http: impl AsRef<Http>, emoji: impl Into<ReactionEmoji>) -> Request<()> {
        http.as_ref().add_my_message_reaction(self.channel_id, self.id, &emoji.into())
    }

    /// Pins the message in its channel.
    pub fn pin(&self, http: impl AsRef<Http>) -> Request<()> {
        http.as_ref().create_pin(self.channel_id, self.id)
    }

    /// Unpins the message.
    pub fn unpin(&self, http: impl AsRef<Http>) -> Request<()> {
        http.as_ref().delete_pin(self.channel_id, self.id)
    }
}

/// The requests need to know the guild and the user. Members from options, context menus, select menus, the cache
/// and events about members have both. [`Message::author_member`] adds them to the author of a message. Members
/// that come straight from [`Http`] do not know their guild, and `Message::member` knows neither. The
/// request then fails with [`HttpError::InvalidRoute`], without being sent.
impl Member {
    /// Bans the member and keeps their messages. [`Http::create_guild_ban`] can delete the latest ones.
    pub fn ban(&self, http: impl AsRef<Http>) -> Request<()> {
        self.request(http, |http, guild, user| http.create_guild_ban(guild, user, CreateGuildBan::new()))
    }

    /// Removes the member from the guild. They can join again.
    pub fn kick(&self, http: impl AsRef<Http>) -> Request<()> {
        self.request(http, Http::delete_guild_member)
    }

    /// Keeps the member from writing, reacting and talking for some time, up to 28 days. Zero ends it.
    pub fn timeout(&self, http: impl AsRef<Http>, duration: Duration) -> Request<Member> {
        let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        let end = Timestamp::from_millis(Timestamp::now().as_millis().saturating_add(millis));
        let end = (!duration.is_zero()).then_some(end);
        let body = UpdateGuildMember::new().communication_disabled_until(end);
        self.request(http, |http, guild, user| http.update_guild_member(guild, user, body))
    }

    /// Gives the member a role.
    pub fn add_role(&self, http: impl AsRef<Http>, role: RoleId) -> Request<()> {
        self.request(http, |http, guild, user| http.add_guild_member_role(guild, user, role))
    }

    /// Takes a role away from the member.
    pub fn remove_role(&self, http: impl AsRef<Http>, role: RoleId) -> Request<()> {
        self.request(http, |http, guild, user| http.delete_guild_member_role(guild, user, role))
    }

    /// Sends the member a direct message. Discord refuses it if they do not accept messages from the bot.
    pub async fn dm(&self, http: impl AsRef<Http>, message: impl Into<CreateMessage>) -> Result<Message, HttpError> {
        let user = self.user.as_ref().ok_or_else(|| HttpError::InvalidRoute(INCOMPLETE.to_owned()))?;
        user.dm(http, message).await
    }

    fn request<T>(
        &self,
        http: impl AsRef<Http>,
        request: impl FnOnce(&Http, GuildId, UserId) -> Request<T>,
    ) -> Request<T> {
        let user = self.user.as_ref().map(|user| user.id);
        let request = request(http.as_ref(), self.guild_id.unwrap_or_default(), user.unwrap_or_default());
        if self.guild_id.is_some() && user.is_some() { request } else { request.failed(INCOMPLETE) }
    }
}

const INCOMPLETE: &str = "the member does not know its guild or user, see `Member::ban`";

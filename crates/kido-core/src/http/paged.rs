//! Long lists that Discord only sends in parts.

use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_util::stream::{self, BoxStream};
use futures_util::{Stream, StreamExt, TryStreamExt};

use super::{Http, HttpError};
use crate::model::query::*;
use crate::model::*;

/// A long list, such as the bans of a guild. The next part is only asked for when it is needed.
///
/// ```no_run
/// # use kido_core::{http::{Http, HttpError}, model::GuildId};
/// # async fn example(http: &Http, guild: GuildId) -> Result<(), HttpError> {
/// let mut bans = http.all_guild_bans(guild);
/// while let Some(ban) = bans.next().await? {
///     println!("{}", ban.user.username);
/// }
/// # Ok(())
/// # }
/// ```
///
/// It is also a [`Stream`] of results.
#[must_use = "nothing is asked for before `next` or `all`"]
pub struct Paged<T>(BoxStream<'static, Result<T, HttpError>>);

impl<T> fmt::Debug for Paged<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paged").finish_non_exhaustive()
    }
}

impl<T: Send + 'static> Paged<T> {
    /// `load` gets the last item of the part before. A part with fewer items than `size` is the last one.
    fn new<L, Fut>(size: usize, load: L) -> Self
    where
        T: Clone,
        L: Fn(Option<T>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Vec<T>, HttpError>> + Send + 'static,
    {
        let parts = stream::try_unfold(Some(None), move |before| {
            let part = before.map(&load);
            async move {
                let Some(part) = part else { return Ok::<_, HttpError>(None) };
                let part = part.await?;
                let next = (part.len() >= size).then(|| part.last().cloned());
                Ok(Some((stream::iter(part.into_iter().map(Ok)), next)))
            }
        });
        Self(parts.try_flatten().boxed())
    }

    /// The next item, or `None` after the last one.
    pub async fn next(&mut self) -> Result<Option<T>, HttpError> {
        self.0.try_next().await
    }

    /// Ends after this many items.
    pub fn most(self, items: usize) -> Self {
        Self(self.0.take(items).boxed())
    }

    /// Everything that is left. For a large guild, this can take many requests and much memory.
    pub async fn all(self) -> Result<Vec<T>, HttpError> {
        self.0.try_collect().await
    }
}

impl<T> Stream for Paged<T> {
    type Item = Result<T, HttpError>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_next_unpin(context)
    }
}

/// Lists without an end. Each method asks for as many items at once as Discord allows.
impl Http {
    /// Every ban of a guild.
    pub fn all_guild_bans(&self, guild: GuildId) -> Paged<Ban> {
        let http = self.clone();
        Paged::new(1000, move |last: Option<Ban>| {
            let mut query = ListGuildBansQuery::new().limit(1000_u32);
            // Without this, Discord may begin somewhere else.
            query.after = Some(last.map_or(UserId::new(0), |ban| ban.user.id));
            let request = http.list_guild_bans(guild).query(query);
            async move { request.await }
        })
    }

    /// Every member of a guild. The bot needs the intent for members in the Developer Portal. On the gateway,
    /// [`Client::members`](crate::client::Client::members) is faster.
    pub fn all_guild_members(&self, guild: GuildId) -> Paged<Member> {
        let http = self.clone();
        Paged::new(1000, move |last: Option<Member>| {
            let mut query = ListGuildMembersQuery::new().limit(1000_u32);
            query.after = last.and_then(|member| Some(member.user?.id));
            let request = http.list_guild_members(guild).query(query);
            async move { request.await }
        })
    }

    /// Every message of a channel, the newest first.
    pub fn all_messages(&self, channel: ChannelId) -> Paged<Message> {
        let http = self.clone();
        Paged::new(100, move |last: Option<Message>| {
            let mut query = ListMessagesQuery::new().limit(100_u32);
            query.before = last.map(|message| message.id);
            let request = http.list_messages(channel).query(query);
            async move { request.await }
        })
    }

    /// The audit log of a guild, the newest entry first. With an action, only entries of that kind.
    pub fn all_audit_log_entries(&self, guild: GuildId, action: Option<AuditLogEvent>) -> Paged<AuditLogEntry> {
        let http = self.clone();
        Paged::new(100, move |last: Option<AuditLogEntry>| {
            let mut query = ListGuildAuditLogEntriesQuery::new().limit(100_u32);
            (query.before, query.action_type) = (last.map(|entry| entry.id), action);
            let request = http.list_guild_audit_log_entries(guild).query(query);
            async move { Ok(request.await?.audit_log_entries) }
        })
    }

    /// Everybody who reacted to a message with an emoji.
    pub fn all_reactions(
        &self,
        channel: ChannelId,
        message: MessageId,
        emoji: impl Into<ReactionEmoji>,
    ) -> Paged<User> {
        let (http, emoji) = (self.clone(), emoji.into());
        Paged::new(100, move |last: Option<User>| {
            let mut query = ListMessageReactionsQuery::new().limit(100_u32);
            query.after = last.map(|user| user.id);
            let request = http.list_message_reactions(channel, message, &emoji).query(query);
            async move { request.await }
        })
    }

    /// Everybody who chose an answer of a poll.
    pub fn all_poll_answer_voters(&self, channel: ChannelId, message: MessageId, answer: u32) -> Paged<User> {
        let http = self.clone();
        Paged::new(100, move |last: Option<User>| {
            let mut query = ListPollAnswerVotersQuery::new().limit(100_u32);
            query.after = last.map(|user| user.id);
            let request = http.list_poll_answer_voters(channel, message, answer).query(query);
            async move { Ok(request.await?.users) }
        })
    }

    /// Everybody who is interested in a scheduled event.
    pub fn all_guild_scheduled_event_users(
        &self,
        guild: GuildId,
        event: ScheduledEventId,
    ) -> Paged<ScheduledEventUser> {
        let http = self.clone();
        Paged::new(100, move |last: Option<ScheduledEventUser>| {
            let mut query = ListGuildScheduledEventUsersQuery::new().limit(100_u32);
            query.after = last.map(|user| user.user_id);
            let request = http.list_guild_scheduled_event_users(guild, event).query(query);
            async move { request.await }
        })
    }

    /// Every entitlement of the application. The query can pick some of them.
    pub fn all_entitlements(&self, application: ApplicationId, query: ListEntitlementsQuery) -> Paged<Entitlement> {
        let http = self.clone();
        Paged::new(100, move |last: Option<Entitlement>| {
            let mut query = query.clone().limit(100_u32);
            query.after = last.map(|entitlement| entitlement.id).or(query.after).or(Some(EntitlementId::new(0)));
            let request = http.list_entitlements(application).query(query);
            async move { request.await }
        })
    }

    /// Every public thread of a channel that is archived, the last one archived first.
    pub fn all_archived_threads(&self, channel: ChannelId) -> Paged<Channel> {
        let http = self.clone();
        Paged::new(100, move |last: Option<Channel>| {
            let mut query = ListPublicArchivedThreadsQuery::new().limit(100_u32);
            query.before = last.and_then(|thread| thread.thread_metadata?.archive_timestamp);
            let request = http.list_public_archived_threads(channel).query(query);
            async move { Ok(request.await?.threads) }
        })
    }
}

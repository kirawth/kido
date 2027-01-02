//! Asking for the members of a guild.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::Client;
use crate::Result;
use crate::gateway::{RequestMembers, ShardStatus};
use crate::handler::State;
use crate::model::event::GuildMembersChunk;
use crate::model::{GuildId, Intents, Member, UserId};

/// How long the next part may take before something else is tried.
const PATIENCE: Duration = Duration::from_secs(10);

/// The members of a guild, from [`Client::members`].
#[derive(Debug)]
#[must_use = "nothing is asked for before `all` and the others"]
pub struct Members<'a, S> {
    client: &'a Client<S>,
    guild: GuildId,
}

impl<S: State> Client<S> {
    /// Asks for members of a guild.
    ///
    /// ```no_run
    /// # use kido_core::{Result, client::Client, model::GuildId};
    /// # async fn example(client: Client, guild: GuildId) -> Result {
    /// let members = client.members(guild).all().await?;
    /// let bots = members.iter().filter(|member| member.user.as_ref().is_some_and(|user| user.bot));
    /// println!("{} of {} are bots", bots.count(), members.len());
    /// # Ok(())
    /// # }
    /// ```
    pub fn members(&self, guild: impl Into<GuildId>) -> Members<'_, S> {
        Members { client: self, guild: guild.into() }
    }
}

impl<S: State> Members<'_, S> {
    /// Every member. The bot needs [`Intents::GUILD_MEMBERS`].
    ///
    /// They come through the gateway. If this process does not run the shard of the guild, or Discord does not
    /// send them, they are asked for with requests, 1000 at a time.
    pub async fn all(self) -> Result<Vec<Member>> {
        let intents = self.client.shared().intents;
        if intents.contains(Intents::GUILD_MEMBERS)
            && let Some(members) = self.request(RequestMembers::all(self.guild)).await?
        {
            return Ok(members);
        }
        Ok(self.client.http().all_guild_members(self.guild).all().await?)
    }

    /// Up to 100 members whose name starts with a text. This needs no intent.
    pub async fn named(self, start: impl Into<String>, limit: u32) -> Result<Vec<Member>> {
        let start = start.into();
        let limit = limit.clamp(1, 100);
        if let Some(members) = self.request(RequestMembers::by_name(self.guild, start.clone(), limit)).await? {
            return Ok(members);
        }
        let query = crate::model::query::SearchGuildMembersQuery::new(start).limit(limit);
        Ok(self.client.http().search_guild_members(self.guild, query).await?)
    }

    /// The members with these IDs. Users who are not in the guild are left out.
    pub async fn with_ids(self, users: impl IntoIterator<Item = UserId>) -> Result<Vec<Member>> {
        let (users, mut found): (Vec<_>, _) = (users.into_iter().collect(), Vec::new());
        for users in users.chunks(100) {
            if let Some(members) = self.request(RequestMembers::by_id(self.guild, users.to_vec())).await? {
                found.extend(members);
                continue;
            }
            for &user in users {
                match self.client.http().get_guild_member(self.guild, user).await {
                    Ok(member) => found.push(Member { guild_id: Some(self.guild), ..member }),
                    Err(error) if error.discord().is_some_and(|error| error.status == 404) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(found)
    }

    /// Asks through the gateway. `None` if that is not possible or the answer stops to come.
    async fn request(&self, request: RequestMembers) -> Result<Option<Vec<Member>>> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let shards = self.client.shards();
        // The answer comes to the process with the shard.
        if shards.get(shards.of_guild(self.guild)).is_none_or(|shard| shard.status != ShardStatus::Connected) {
            return Ok(None);
        }
        let nonce = format!("kido-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let mine = {
            let nonce = nonce.clone();
            move |chunk: &GuildMembersChunk| chunk.nonce.as_ref() == Some(&nonce)
        };
        let mut chunks = self.client.collect_many::<GuildMembersChunk>(Duration::MAX, mine).idle(PATIENCE);
        if shards.request_members(request.nonce(nonce)).await.is_err() {
            return Ok(None);
        }
        let mut members = Vec::new();
        while let Some(chunk) = chunks.next().await {
            let guild_id = Some(self.guild);
            members.extend(chunk.members.iter().map(|member| Member { guild_id, ..member.clone() }));
            if chunk.chunk_index + 1 >= chunk.chunk_count {
                return Ok(Some(members));
            }
        }
        tracing::warn!(guild = %self.guild, "Discord did not send all members");
        Ok(None)
    }
}

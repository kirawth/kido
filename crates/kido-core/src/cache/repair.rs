use std::collections::HashMap;
use std::sync::Arc;

use super::{InviteKey, Key, Projection, Resource};
use crate::client::Client;
use crate::handler::State;
use crate::http::{Http, HttpError};
use crate::model::*;
use crate::{BoxFuture, Result};

/// A resource that Discord can be asked for, for [`Client::refresh_cache`].
pub trait Loadable: Resource {
    /// Where the entries are, and all of them.
    #[doc(hidden)]
    fn load(http: &Http, guild: GuildId) -> BoxFuture<'_, Result<Vec<(Key, Self)>, HttpError>>;
}

macro_rules! loadable {
    ($($resource:ident: |$http:ident, $guild:ident| $load:expr, |$item:ident| $key:expr;)*) => {$(
        impl Loadable for $resource {
            fn load($http: &Http, $guild: GuildId) -> BoxFuture<'_, Result<Vec<(Key, Self)>, HttpError>> {
                Box::pin(async move {
                    let items: Vec<Self> = $load;
                    Ok(items.into_iter().filter_map(|$item| Some((($guild, $key).into(), $item))).collect())
                })
            }
        }
    )*};
}

loadable! {
    Channel: |http, guild| {
        let mut channels = http.list_guild_channels(guild).await?;
        channels.extend(http.list_active_guild_threads(guild).await?.threads);
        channels
    }, |channel| channel.id;
    Role: |http, guild| http.list_guild_roles(guild).await?, |role| role.id;
    Emoji: |http, guild| http.list_guild_emojis(guild).await?, |emoji| emoji.id;
    Sticker: |http, guild| http.list_guild_stickers(guild).await?, |sticker| sticker.id;
    SoundboardSound: |http, guild| http.list_guild_soundboard_sounds(guild).await?.items, |sound| sound.sound_id;
    Member: |http, guild| http.all_guild_members(guild).all().await?, |member| member.user.as_ref()?.id;
    Ban: |http, guild| http.all_guild_bans(guild).all().await?, |ban| ban.user.id;
    Invite: |http, guild| http.list_guild_invites(guild).await?, |invite| InviteKey::from(&*invite.code);
    AutoModerationRule: |http, guild| http.list_auto_moderation_rules(guild).await?, |rule| rule.id;
    ScheduledEvent: |http, guild| http.list_guild_scheduled_events(guild).await?, |event| event.id;
}

/// What [`Client::refresh_cache`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Repaired {
    /// Entries that were missing.
    pub added: usize,
    /// Entries that were different. Discord describes some things differently in an answer and in an event, so this
    /// may count entries that were fine.
    pub changed: usize,
    /// Entries that Discord no longer has.
    pub removed: usize,
}

impl<S: State> Client<S> {
    /// Loads everything of a kind in a guild from Discord, compares it with the cache and corrects what differs.
    ///
    /// The cache keeps itself up to date, so this is for what the gateway does not send when the bot starts, such
    /// as [`Ban`], [`Invite`] and [`AutoModerationRule`], and for a cache that outlived the bot.
    ///
    /// ```
    /// # use kido_core::{Result, client::Client, model::{Ban, GuildId}};
    /// # async fn example(client: Client, guild: GuildId) -> Result {
    /// let repaired = client.refresh_cache::<Ban>(guild).await?;
    /// println!("{} bans were missing", repaired.added);
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// If Discord refuses, for example because the bot may not see the bans, or if this type is not kept.
    pub async fn refresh_cache<P: Projection>(&self, guild: impl Into<GuildId>) -> Result<Repaired>
    where
        P::Of: Loadable,
    {
        let (guild, name) = (guild.into(), std::any::type_name::<P>());
        let store = self.cache().store::<P>().ok_or_else(|| format!("the cache does not keep `{name}`"))?;
        let scope = guild.get();
        let as_json = |entries: Vec<(u64, Arc<P>)>| -> HashMap<u64, serde_json::Value> {
            entries.into_iter().filter_map(|(id, entry)| Some((id, crate::model::to_value(&*entry).ok()?))).collect()
        };
        let before = as_json(store.list(scope).await);
        let loaded = P::Of::load(self.http(), guild).await?;
        let now = as_json(store.list(scope).await);
        // What changed while Discord answered is newer than the answer.
        let untouched = |id: u64| before.get(&id) == now.get(&id);

        let mut repaired = Repaired::default();
        let mut removed = before.keys().copied().filter(|&id| untouched(id)).collect::<std::collections::HashSet<_>>();
        let mut entries = Vec::new();
        for (key, resource) in loaded {
            removed.remove(&key.id);
            let entry = P::keep(&resource, key);
            let old = before.get(&key.id);
            if !untouched(key.id) || old.is_some_and(|old| crate::model::to_value(&*entry).is_ok_and(|new| new == *old))
            {
                continue;
            }
            if old.is_some() {
                repaired.changed += 1
            } else {
                repaired.added += 1
            }
            entries.push((key, entry));
        }
        repaired.removed = removed.len();
        store.set(entries).await;
        store.remove(removed.into_iter().map(|id| Key { scope, id }).collect()).await;
        Ok(repaired)
    }
}

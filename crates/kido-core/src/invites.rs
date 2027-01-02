//! Which invite somebody used to join.
//!
//! Discord does not say it. The plugin [`InviteTracker`] remembers how often each invite was used, looks again when
//! somebody joins, and emits [`InviteUsed`]:
//!
//! ```
//! use std::sync::Arc;
//!
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::invites::{InviteTracker, InviteUsed, Via};
//!
//! async fn joined(_: Client, event: Arc<InviteUsed>) -> Result {
//!     if let Via::Invite(invite) = &event.via {
//!         println!("{:?} came with {}", event.member.user, invite.code);
//!     }
//!     Ok(())
//! }
//!
//! let bot = Client::builder("token").plugin(InviteTracker).app_event(joined);
//! ```
//!
//! The bot needs the permission to manage the guild, and [`Intents::GUILD_MEMBERS`](crate::model::Intents).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::Semaphore;

use crate::Result;
use crate::app_event::AppEvent;
use crate::client::{Client, ClientBuilder};
use crate::handler::State;
use crate::http::HttpError;
use crate::model::event::*;
use crate::model::*;
use crate::plugin::Plugin;

/// How many guilds are asked at the same time when the bot starts.
const AT_ONCE: usize = 5;

/// Finds out which invite somebody used. See [`invites`](self).
#[derive(Clone, Copy, Debug)]
#[allow(clippy::exhaustive_structs, reason = "it has no settings")]
pub struct InviteTracker;

/// Somebody joined a guild, from [`InviteTracker`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct InviteUsed {
    /// The guild.
    pub guild: GuildId,
    /// Who joined.
    pub member: Member,
    /// How they came.
    pub via: Via,
}

impl AppEvent for InviteUsed {
    const NAME: &'static str = "invite_used";
}

/// How somebody came into a guild.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Via {
    /// With an invite. [`inviter`](Invite::inviter) is who made it.
    Invite(Box<Invite>),
    /// With the address of the guild's own, such as `discord.gg/rust`.
    Vanity(String),
    /// A bot, which somebody added.
    Bot,
    /// It cannot be said: several people joined at the same moment, the guild can be found without an invite, or
    /// the bot may not see the invites.
    Unknown,
}

/// What is known about the invites of a guild.
#[derive(Clone, Debug, Default)]
struct Known {
    invites: HashMap<String, Invite>,
    vanity: Option<(String, u32)>,
}

struct Tracker {
    guilds: Mutex<HashMap<GuildId, Known>>,
    slots: Semaphore,
}

impl Tracker {
    fn guilds(&self) -> MutexGuard<'_, HashMap<GuildId, Known>> {
        self.guilds.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: State> Plugin<S> for InviteTracker {
    fn install(self, client: ClientBuilder<S>) -> ClientBuilder<S> {
        client
            .extension(Tracker { guilds: Mutex::default(), slots: Semaphore::new(AT_ONCE) })
            .event(started)
            .event(created)
            .event(deleted)
            .event(left)
            .event_ordered(|member: &GuildMemberAdd| member.guild_id, joined)
    }
}

async fn look<S: State>(client: &Client<S>, guild: GuildId) -> Result<Known, HttpError> {
    let invites = client.http().list_guild_invites(guild).await?;
    // Most guilds have none, which is an error.
    let vanity = client.http().get_guild_vanity_url(guild).await.ok();
    Ok(Known {
        invites: invites.into_iter().map(|invite| (invite.code.clone(), invite)).collect(),
        vanity: vanity.and_then(|vanity| Some((vanity.code?, vanity.uses))),
    })
}

async fn started<S: State>(client: Client<S>, guild: Arc<GuildCreate>) -> Result {
    let Some(tracker) = client.extension::<Tracker>() else { return Ok(()) };
    if guild.unavailable {
        return Ok(());
    }
    let Ok(_slot) = tracker.slots.acquire().await else { return Ok(()) };
    match look(&client, guild.id).await {
        Ok(known) => {
            tracker.guilds().insert(guild.id, known);
        }
        Err(error) => tracing::debug!(guild = %guild.id, %error, "cannot see the invites of a guild"),
    }
    Ok(())
}

async fn created<S: State>(client: Client<S>, event: Arc<InviteCreate>) -> Result {
    if let (Some(tracker), Some(guild)) = (client.extension::<Tracker>(), event.guild_id) {
        tracker.guilds().entry(guild).or_default().invites.insert(event.code.clone(), event.to_invite());
    }
    Ok(())
}

impl InviteCreate {
    /// The invite, as far as the event tells.
    pub(crate) fn to_invite(&self) -> Invite {
        Invite {
            code: self.code.clone(),
            inviter: self.inviter.clone(),
            guild_id: self.guild_id,
            max_age: Some(self.max_age),
            max_uses: Some(self.max_uses),
            uses: Some(self.uses),
            temporary: self.temporary,
            created_at: Some(self.created_at),
            expires_at: self.expires_at,
            ..Invite::default()
        }
    }
}

/// Discord deletes an invite with its last use, before or after it says that somebody joined. So only those are
/// forgotten that could be used again.
async fn deleted<S: State>(client: Client<S>, event: Arc<InviteDelete>) -> Result {
    if let (Some(tracker), Some(guild)) = (client.extension::<Tracker>(), event.guild_id)
        && let Some(known) = tracker.guilds().get_mut(&guild)
        && known.invites.get(&event.code).is_some_and(|invite| !is_last_use(invite))
    {
        known.invites.remove(&event.code);
    }
    Ok(())
}

async fn left<S: State>(client: Client<S>, guild: Arc<GuildDelete>) -> Result {
    if let Some(tracker) = client.extension::<Tracker>()
        && !guild.unavailable
    {
        tracker.guilds().remove(&guild.id);
    }
    Ok(())
}

async fn joined<S: State>(client: Client<S>, member: Arc<GuildMemberAdd>) -> Result {
    let (Some(tracker), Some(guild)) = (client.extension::<Tracker>(), member.guild_id) else { return Ok(()) };
    let via = if member.user.as_ref().is_some_and(|user| user.bot) {
        Via::Bot
    } else {
        match look(&client, guild).await {
            Ok(now) => {
                let before = tracker.guilds().insert(guild, now.clone());
                before.map_or(Via::Unknown, |before| compare(&before, &now))
            }
            Err(error) => {
                tracing::debug!(%guild, %error, "cannot see the invites of a guild");
                Via::Unknown
            }
        }
    };
    client.emit(InviteUsed { guild, member: member.0.clone(), via });
    Ok(())
}

/// Whether the invite is gone after one more use.
fn is_last_use(invite: &Invite) -> bool {
    invite.max_uses.is_some_and(|most| most > 0 && invite.uses.unwrap_or_default() + 1 >= most)
}

/// Finds what was used once more.
fn compare(before: &Known, now: &Known) -> Via {
    let uses = |known: &Known, code: &str| known.invites.get(code).map(|invite| invite.uses.unwrap_or_default());
    let mut used: Vec<&Invite> = Vec::new();
    used.extend(now.invites.values().filter(|invite| uses(now, &invite.code) > uses(before, &invite.code).or(Some(0))));
    if used.is_empty() {
        let gone = before.invites.values().filter(|invite| !now.invites.contains_key(&invite.code));
        used.extend(gone.filter(|invite| is_last_use(invite)));
    }
    let vanity = match (&before.vanity, &now.vanity) {
        (Some((_, before)), Some((code, now))) if now > before => Some(code),
        _ => None,
    };
    match (used.as_slice(), vanity) {
        ([invite], None) => Via::Invite(Box::new(Invite::clone(invite))),
        ([], Some(code)) => Via::Vanity(code.clone()),
        _ => Via::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invite_with_one_more_use_was_it() {
        let known = |invites: &[(&str, u32, u32)], vanity: u32| Known {
            invites: invites
                .iter()
                .map(|(code, uses, most)| {
                    let (uses, max_uses) = (Some(*uses), Some(*most));
                    ((*code).to_owned(), Invite { code: (*code).to_owned(), uses, max_uses, ..Invite::default() })
                })
                .collect(),
            vanity: Some(("own".into(), vanity)),
        };
        let used = |before: &Known, now: &Known| match compare(before, now) {
            Via::Invite(invite) => invite.code,
            Via::Vanity(code) => format!("vanity {code}"),
            _ => "unknown".into(),
        };
        let before = known(&[("a", 1, 0), ("b", 4, 5)], 7);
        assert_eq!(used(&before, &known(&[("a", 2, 0), ("b", 4, 5)], 7)), "a");
        assert_eq!(used(&before, &known(&[("a", 1, 0)], 7)), "b", "it is deleted with its last use");
        assert_eq!(used(&before, &known(&[("a", 1, 0), ("b", 4, 5)], 8)), "vanity own");
        assert_eq!(used(&before, &known(&[("a", 2, 0), ("b", 4, 5)], 8)), "unknown");
        assert_eq!(used(&before, &known(&[("a", 1, 0), ("b", 4, 5), ("c", 1, 0)], 7)), "c");
        assert_eq!(used(&before, &known(&[("b", 4, 5)], 7)), "unknown", "somebody deleted it");
    }
}

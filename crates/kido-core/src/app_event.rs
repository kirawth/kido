//! Events of your own, and events that Kido makes out of several of Discord's.
//!
//! Handlers for both are added with [`ClientBuilder::app_event`](crate::client::ClientBuilder::app_event).
//!
//! ```
//! use kido_core::app_event::AppEvent;
//! use kido_core::model::UserId;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct LevelUp {
//!     user: UserId,
//!     level: u32,
//! }
//!
//! impl AppEvent for LevelUp {
//!     const NAME: &'static str = "level_up";
//! }
//! ```
//!
//! [`Client::emit`](crate::client::Client::emit) then reaches every handler for it in this process, and
//! [`Client::emit_everywhere`](crate::client::Client::emit_everywhere) those in the other processes as well.

use std::any::TypeId;
use std::collections::HashSet;
use std::sync::Arc;

use crate::gateway::{AnyEvent, Decode, decoder};
use crate::model::event::{EventKind, GuildCreate, GuildDelete, Ready};
use crate::model::{Guild, GuildId, Intents};

/// Something that happened in the bot itself.
pub trait AppEvent: Send + Sync + 'static {
    /// Name for the log and for other processes. Every event needs its own.
    const NAME: &'static str;

    /// What the gateway has to send for it. Empty for your own events.
    #[doc(hidden)]
    fn needs() -> (Intents, Vec<(EventKind, Decode)>) {
        (Intents::empty(), Vec::new())
    }
}

/// An event on its way to its handlers.
pub(crate) struct Emitted {
    pub kind: TypeId,
    pub name: &'static str,
    pub event: AnyEvent,
}

impl Emitted {
    pub fn new<E: AppEvent>(event: E) -> Self {
        Self { kind: TypeId::of::<E>(), name: E::NAME, event: Arc::new(event) }
    }
}

macro_rules! guild_events {
    ($($name:ident = $text:literal;)*) => {$(
        impl AppEvent for $name {
            const NAME: &'static str = $text;

            fn needs() -> (Intents, Vec<(EventKind, Decode)>) {
                (Intents::GUILDS, vec![decoder::<Ready>(), decoder::<GuildCreate>(), decoder::<GuildDelete>()])
            }
        }
    )*};
}

guild_events! {
    GuildJoined = "guild_joined";
    GuildLeft = "guild_left";
    GuildOutage = "guild_outage";
    GuildRecovered = "guild_recovered";
    GuildsLoaded = "guilds_loaded";
}

/// The bot was added to a guild while it was running.
///
/// [`GuildCreate`] also comes for every guild when the bot starts. Guilds it was added to while it was offline are
/// among those.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GuildJoined {
    /// The guild, with its channels and roles.
    pub guild: Guild,
}

/// The bot was removed from a guild, or the guild was deleted.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct GuildLeft {
    /// The guild.
    pub guild: GuildId,
}

/// A guild cannot be used for now, because of a problem at Discord. The bot is still in it.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct GuildOutage {
    /// The guild.
    pub guild: GuildId,
}

/// A guild can be used again after a [`GuildOutage`].
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct GuildRecovered {
    /// The guild.
    pub guild: GuildId,
}

/// Discord has sent the guilds of a shard after it connected, so the cache has them.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GuildsLoaded {
    /// The shard.
    pub shard: u32,
    /// Whether this was the last shard of this process to get there.
    pub all: bool,
    /// Guilds of this shard that did not come, most likely because of an outage.
    pub missing: Vec<GuildId>,
}

/// Tells for one shard what a guild event means.
#[derive(Default)]
pub(crate) struct GuildWatch {
    /// Guilds that Discord announced and has not sent yet.
    starting: HashSet<GuildId>,
    /// Guilds with an outage.
    down: HashSet<GuildId>,
    loading: bool,
}

impl GuildWatch {
    /// For a shard that goes on, with the guilds that have an outage.
    pub fn with_down(down: HashSet<GuildId>) -> Self {
        Self { down, ..Self::default() }
    }

    /// Whether the shard still waits for guilds.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Stops to wait for the guilds that are missing.
    pub fn give_up(&mut self) -> Vec<GuildId> {
        self.loading = false;
        let missing: Vec<_> = self.starting.drain().collect();
        self.down.extend(&missing);
        missing
    }

    /// What an event means, and whether the last guild has come with it.
    pub fn read(&mut self, kind: EventKind, event: &AnyEvent) -> (Option<Emitted>, bool) {
        let meaning = match kind {
            EventKind::Ready => {
                let Some(ready) = event.downcast_ref::<Ready>() else { return (None, false) };
                self.starting = ready.guilds.iter().map(|guild| guild.id).collect();
                self.down.clear();
                self.loading = true;
                None
            }
            EventKind::GuildCreate => {
                let Some(guild) = event.downcast_ref::<GuildCreate>() else { return (None, false) };
                if guild.unavailable {
                    self.starting.remove(&guild.id);
                    self.down.insert(guild.id);
                    None
                } else if self.starting.remove(&guild.id) {
                    None
                } else if self.down.remove(&guild.id) {
                    Some(Emitted::new(GuildRecovered { guild: guild.id }))
                } else {
                    Some(Emitted::new(GuildJoined { guild: guild.0.clone() }))
                }
            }
            EventKind::GuildDelete => {
                let Some(gone) = event.downcast_ref::<GuildDelete>() else { return (None, false) };
                self.starting.remove(&gone.id);
                if gone.unavailable {
                    self.down.insert(gone.id).then(|| Emitted::new(GuildOutage { guild: gone.id }))
                } else {
                    self.down.remove(&gone.id);
                    Some(Emitted::new(GuildLeft { guild: gone.id }))
                }
            }
            _ => return (None, false),
        };
        let loaded = self.loading && self.starting.is_empty();
        self.loading &= !loaded;
        (meaning, loaded)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::model::event::Event;

    fn event<E: Event>(data: Value) -> (EventKind, AnyEvent) {
        (E::KIND, Arc::new(serde_json::from_value::<E>(data).unwrap()))
    }

    #[test]
    fn guild_events_get_their_meaning() {
        let mut watch = GuildWatch::default();
        let mut read = |(kind, event): (EventKind, AnyEvent)| {
            let (meaning, loaded) = watch.read(kind, &event);
            (meaning.map(|meaning| meaning.name), loaded)
        };
        let guild = |id: &str| event::<GuildCreate>(json!({ "id": id, "name": "a" }));
        let gone = |id: &str, unavailable: bool| event::<GuildDelete>(json!({ "id": id, "unavailable": unavailable }));
        let ready = json!({ "guilds": [{ "id": "1", "unavailable": true }, { "id": "2", "unavailable": true }] });
        assert_eq!(read(event::<Ready>(ready)), (None, false));
        assert_eq!(read(guild("1")), (None, false));
        // A guild that is added in the meantime is new.
        assert_eq!(read(guild("3")), (Some("guild_joined"), false));
        assert_eq!(read(guild("2")), (None, true));
        assert_eq!(read(gone("2", true)), (Some("guild_outage"), false));
        assert_eq!(read(gone("2", true)), (None, false));
        assert_eq!(read(guild("2")), (Some("guild_recovered"), false));
        assert_eq!(read(gone("2", false)), (Some("guild_left"), false));
        assert_eq!(read(guild("2")), (Some("guild_joined"), false));
        assert_eq!(read(event::<Ready>(json!({ "guilds": [] }))), (None, true));
    }
}

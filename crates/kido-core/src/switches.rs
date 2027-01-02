//! Switching commands off while the bot runs: everywhere, in a guild or in a channel.
//!
//! [`ClientBuilder::command_switch`](crate::client::ClientBuilder::command_switch) is enough if the bot already
//! knows what is off, such as from its own database. [`Switches`] is a plugin that remembers it:
//!
//! ```
//! use kido_core::client::Client;
//! use kido_core::model::GuildId;
//! use kido_core::switches::{Place, Switches};
//!
//! # async fn example() -> kido_core::Result {
//! let switches = Switches::in_memory();
//! let bot = Client::builder("token").plugin(switches.clone());
//!
//! switches.turn_off("play", Place::Guild(GuildId::new(123))).await?;
//! # drop(bot);
//! # Ok(())
//! # }
//! ```

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::time::timeout;

use crate::client::ClientBuilder;
use crate::context::BaseContext;
use crate::handler::State;
use crate::model::{ChannelId, GuildId};
use crate::plugin::Plugin;
use crate::{BoxFuture, Result};

/// Where a command is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Place {
    /// Wherever the bot is.
    Everywhere,
    /// In one guild.
    Guild(GuildId),
    /// In one channel.
    Channel(ChannelId),
}

/// Remembers which commands are off, such as in memory or in Redis through `kido-redis`.
pub trait SwitchStore: Send + Sync + 'static {
    /// Whether any of these commands is off in any of these places.
    fn any_off(&self, places: &[Place], commands: &[&str]) -> impl Future<Output = Result<bool>> + Send;
    /// Switches a command off or on.
    fn set(&self, place: Place, command: &str, off: bool) -> impl Future<Output = Result> + Send;
    /// The commands that are off in a place, in no particular order.
    fn off_in(&self, place: Place) -> impl Future<Output = Result<Vec<String>>> + Send;
}

/// A [`SwitchStore`] behind a pointer.
trait AnyStore: Send + Sync {
    fn any_off<'a>(&'a self, places: &'a [Place], commands: &'a [&'a str]) -> BoxFuture<'a, Result<bool>>;
    fn set<'a>(&'a self, place: Place, command: &'a str, off: bool) -> BoxFuture<'a, Result>;
    fn off_in(&self, place: Place) -> BoxFuture<'_, Result<Vec<String>>>;
}

impl<T: SwitchStore> AnyStore for T {
    fn any_off<'a>(&'a self, places: &'a [Place], commands: &'a [&'a str]) -> BoxFuture<'a, Result<bool>> {
        Box::pin(SwitchStore::any_off(self, places, commands))
    }

    fn set<'a>(&'a self, place: Place, command: &'a str, off: bool) -> BoxFuture<'a, Result> {
        Box::pin(SwitchStore::set(self, place, command, off))
    }

    fn off_in(&self, place: Place) -> BoxFuture<'_, Result<Vec<String>>> {
        Box::pin(SwitchStore::off_in(self, place))
    }
}

/// A plugin that switches commands off and on. Clones share the same switches.
///
/// Commands are called by their full name, such as `ticket close`. Switching `ticket` off also switches off
/// everything in it. Buttons and forms go on working.
///
/// Take care that the command that switches others on cannot be switched off itself.
#[derive(Clone)]
pub struct Switches(Arc<dyn AnyStore>);

impl fmt::Debug for Switches {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Switches").finish_non_exhaustive()
    }
}

impl Switches {
    /// Remembers what is off in a store, such as Redis.
    pub fn new(store: impl SwitchStore) -> Self {
        Self(Arc::new(store))
    }

    /// Forgets what is off when the bot stops.
    pub fn in_memory() -> Self {
        Self::new(InMemorySwitches::default())
    }

    /// Switches a command off.
    pub async fn turn_off(&self, command: &str, place: Place) -> Result {
        self.0.set(place, command, true).await
    }

    /// Switches a command on again. It can still be off in another place that includes this one.
    pub async fn turn_on(&self, command: &str, place: Place) -> Result {
        self.0.set(place, command, false).await
    }

    /// The commands that were switched off in exactly this place, sorted by name.
    pub async fn off_in(&self, place: Place) -> Result<Vec<String>> {
        let mut commands = self.0.off_in(place).await?;
        commands.sort();
        Ok(commands)
    }

    /// Whether a command is on here. If the store does not answer, it is.
    async fn is_on<S>(&self, ctx: &BaseContext<S>) -> bool {
        /// A user waits for the answer.
        const PATIENCE: Duration = Duration::from_secs(1);

        let guild = ctx.guild_id().map(Place::Guild);
        let places: Vec<_> = [Place::Everywhere, Place::Channel(ctx.channel_id())].into_iter().chain(guild).collect();
        // `ticket close` is also off if `ticket` is.
        let name = ctx.name();
        let groups = name.match_indices(' ').filter_map(|(end, _)| name.get(..end));
        let commands: Vec<_> = groups.chain([name]).collect();
        let answer = timeout(PATIENCE, self.0.any_off(&places, &commands)).await;
        match answer.unwrap_or_else(|_| Err("no answer in time".into())) {
            Ok(off) => !off,
            Err(error) => {
                tracing::warn!(%error, "could not find out whether a command is off, so it is on");
                true
            }
        }
    }
}

impl<S: State> Plugin<S> for Switches {
    fn install(self, builder: ClientBuilder<S>) -> ClientBuilder<S> {
        let switches = self.clone();
        let builder = builder.command_switch(move |ctx| {
            let switches = switches.clone();
            async move { Ok(switches.is_on(&ctx).await) }
        });
        // For commands that change them.
        builder.extension(self)
    }
}

/// Remembers in memory which commands are off.
#[derive(Debug, Default)]
struct InMemorySwitches(Mutex<HashMap<Place, HashSet<String>>>);

impl SwitchStore for InMemorySwitches {
    async fn any_off(&self, places: &[Place], commands: &[&str]) -> Result<bool> {
        let off = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(places.iter().filter_map(|place| off.get(place)).any(|off| commands.iter().any(|name| off.contains(*name))))
    }

    async fn set(&self, place: Place, command: &str, is_off: bool) -> Result {
        let mut off = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let commands = off.entry(place).or_default();
        if is_off {
            commands.insert(command.to_owned());
        } else {
            commands.remove(command);
            if commands.is_empty() {
                off.remove(&place);
            }
        }
        Ok(())
    }

    async fn off_in(&self, place: Place) -> Result<Vec<String>> {
        let off = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(off.get(&place).into_iter().flatten().cloned().collect())
    }
}

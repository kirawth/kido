//! Voice channels.
//!
//! ```no_run
//! use kido_core::client::Client;
//! use kido_core::model::{ChannelId, GuildId};
//!
//! # async fn example(guild: GuildId, channel: ChannelId) -> kido_core::Result {
//! let bot = Client::builder(std::env::var("DISCORD_TOKEN")?).voice().start().await?;
//! let call = bot.client().voice().join(guild, channel).await?;
//! println!("in a call with {:?}", call.users());
//! call.leave().await;
//! # Ok(())
//! # }
//! ```
//!
//! Calls are encrypted from end to end with [DAVE](https://daveprotocol.com), which Discord requires. Kido
//! reconnects on its own, and follows when somebody moves the bot to another channel.

mod call;
mod channel;
mod dave;
mod driver;
mod filters;
mod keep;
mod listen;
mod player;
mod protocol;
mod public;
mod queue;
mod record;
mod source;
mod speech;
mod udp;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use tokio::task::JoinSet;

pub use self::call::{Call, CallEvent, CallEvents};
use self::driver::Driver;
pub use self::filters::Filters;
pub use self::keep::CallRestored;
pub use self::listen::{Heard, Listener, UserAudio};
pub use self::player::{Stats, Track, TrackState};
pub use self::queue::Repeat;
pub use self::record::Recording;
pub use self::source::{Source, SourceError};
pub use self::speech::{Speaker, Speech, Transcriber, Transcript, Transcripts};
use crate::client::{Client, ClientBuilder};
use crate::gateway::{GatewayError, RawEvent, ShardStatus, Shards};
use crate::handler::State;
use crate::http::Http;
use crate::model::{ChannelId, GuildId, Intents, Secret, UserId};

/// How long calls get to end when the bot stops.
const GOODBYE: Duration = Duration::from_secs(5);

/// Why a call could not begin, or why it ended.
#[derive(Clone, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VoiceError {
    /// The bot was built without [`ClientBuilder::voice`].
    #[error("voice is not switched on. Call `.voice()` on the client builder")]
    NotEnabled,
    /// In a cluster, only the process with the guild's shard can join its channels.
    #[error("another process of the cluster runs the shard of this guild")]
    WrongProcess,
    /// The main gateway connection cannot be used.
    #[error(transparent)]
    Gateway(#[from] GatewayError),
    /// Discord did not let the bot in. It never says why.
    #[error(
        "Discord did not let the bot into the voice channel. It may not exist or be full, or the bot may lack the \
         View Channel or Connect permission"
    )]
    NoAnswer,
    /// The voice server closed the connection with a code that makes trying again pointless.
    #[error("Discord closed the voice connection with code {0}")]
    Refused(u16),
    /// The voice server cannot be reached, or keeps failing.
    #[error("the voice connection failed: {0}")]
    Connection(String),
    /// Somebody disconnected the bot, or the channel is gone.
    #[error("the bot was disconnected from the voice channel")]
    Disconnected,
    /// The bot left.
    #[error("the bot left the voice channel")]
    Left,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bot's calls, from [`Client::voice`].
#[derive(Clone, Default)]
pub struct Voice(Arc<Inner>);

#[derive(Default)]
struct Inner {
    /// Known once the bot runs.
    bot: OnceLock<Bot>,
    calls: Mutex<HashMap<GuildId, Call>>,
    drivers: Mutex<JoinSet<()>>,
}

struct Bot {
    shards: Shards,
    user: UserId,
    http: Http,
}

impl fmt::Debug for Voice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Voice").field("calls", &self.calls()).finish()
    }
}

impl Voice {
    /// Joins a voice or stage channel. If the bot is already in one of this guild, it moves.
    ///
    /// The bot is deafened, so that everybody can see that it does not listen.
    pub async fn join(&self, guild: impl Into<GuildId>, channel: impl Into<ChannelId>) -> Result<Call, VoiceError> {
        let (guild, channel) = (guild.into(), channel.into());
        let Bot { shards, user, http } = self.0.bot.get().ok_or(VoiceError::NotEnabled)?;
        match shards.get(shards.of_guild(guild)).map(|shard| shard.status) {
            None => return Err(GatewayError::NotRunning.into()),
            Some(ShardStatus::Elsewhere) => return Err(VoiceError::WrongProcess),
            Some(_) => {}
        }
        if let Some(call) = self.call(guild) {
            call.join(channel).await?;
            return Ok(call);
        }
        let (call, is_new) = {
            let mut calls = lock(&self.0.calls);
            match calls.get(&guild).filter(|call| !call.has_ended()) {
                // Somebody else was faster since the look above.
                Some(call) => (call.clone(), false),
                None => {
                    let call = Call::new(guild, channel, http.clone());
                    let mut drivers = lock(&self.0.drivers);
                    while drivers.try_join_next().is_some() {}
                    drivers.spawn(Driver::new(call.clone(), shards.clone(), *user).run());
                    calls.insert(guild, call.clone());
                    (call, true)
                }
            }
        };
        let joined = call.join(channel).await;
        if joined.is_err() && is_new {
            // It must not succeed after all, when nobody expects it anymore.
            call.0.wants.send_modify(|wants| wants.leave = true);
        }
        joined.map(|()| call)
    }

    /// The call in a guild, if the bot is in one.
    pub fn call(&self, guild: impl Into<GuildId>) -> Option<Call> {
        lock(&self.0.calls).get(&guild.into()).filter(|call| !call.has_ended()).cloned()
    }

    /// Every call that the bot is in.
    pub fn calls(&self) -> Vec<Call> {
        lock(&self.0.calls).values().filter(|call| !call.has_ended()).cloned().collect()
    }

    /// Leaves every call.
    pub async fn leave_all(&self) {
        let calls = self.calls();
        calls.iter().for_each(|call| call.0.wants.send_modify(|wants| wants.leave = true));
        for call in calls {
            call.ended().await;
        }
    }

    fn observe(&self, event: &RawEvent<'_>) {
        #[derive(Deserialize)]
        struct State {
            guild_id: Option<GuildId>,
            channel_id: Option<ChannelId>,
            user_id: UserId,
            session_id: Secret,
        }
        #[derive(Deserialize)]
        struct Server {
            guild_id: GuildId,
            endpoint: Option<String>,
            token: Secret,
        }
        if !matches!(event.name, "READY" | "VOICE_STATE_UPDATE" | "VOICE_SERVER_UPDATE") {
            return;
        }
        let Some(Bot { shards, user, .. }) = self.0.bot.get() else { return };
        let calls = self.calls();
        let call = |guild| calls.iter().find(|call| call.guild() == guild);
        match event.name {
            _ if calls.is_empty() => {}
            "READY" => {
                for call in calls.iter().filter(|call| Some(shards.of_guild(call.guild())) == event.shard) {
                    call.0.signals.send_modify(|signals| signals.restarts += 1);
                }
            }
            "VOICE_STATE_UPDATE" => {
                let Ok(state) = serde_json::from_str::<State>(event.data) else { return };
                if let Some(call) = state.guild_id.and_then(call).filter(|_| state.user_id == *user) {
                    call.0.signals.send_modify(|signals| {
                        signals.channel = state.channel_id;
                        signals.session = Some(state.session_id);
                    });
                }
            }
            _ => {
                let Ok(server) = serde_json::from_str::<Server>(event.data) else { return };
                if let Some(call) = call(server.guild_id) {
                    call.0.signals.send_modify(|signals| {
                        signals.server = server.endpoint.map(|endpoint| (endpoint, server.token));
                        signals.servers += 1;
                    });
                }
            }
        }
    }
}

impl<S> Client<S> {
    /// The bot's voice calls. Joining needs [`ClientBuilder::voice`].
    pub fn voice(&self) -> Voice {
        self.extension::<Voice>().cloned().unwrap_or_default()
    }
}

impl<S: State> ClientBuilder<S> {
    /// Lets the bot join voice channels through [`Client::voice`]. This adds the intent
    /// [`Intents::GUILD_VOICE_STATES`].
    pub fn voice(self) -> Self {
        let voice = Voice::default();
        let (observer, starting, stopping) = (voice.clone(), voice.clone(), voice.clone());
        self.intents(Intents::GUILD_VOICE_STATES)
            .extension(voice)
            .observe_events(move |event| observer.observe(event))
            .on_start(async move |client: Client<S>| {
                let _ = starting.0.bot.set(Bot {
                    shards: client.shards().clone(),
                    user: client.user_id(),
                    http: client.http().clone(),
                });
                Ok(())
            })
            .on_stop(async move |_| {
                if tokio::time::timeout(GOODBYE, stopping.leave_all()).await.is_err() {
                    tracing::warn!("some voice calls did not end in time");
                }
                Ok(())
            })
    }
}

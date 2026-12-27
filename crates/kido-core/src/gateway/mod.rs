//! The gateway: the connections that deliver events.
//!
//! A bot has one or more shards, each with its own connection and a share of the guilds. [`Shards`]
//! shows their state and sends commands. Connecting, heartbeats, resuming and reconnecting happen
//! on their own.
//!
//! Each shard hands its events to the bot through a queue with a fixed size. When handlers fall so
//! far behind that the queue is full, the shard stops reading and only keeps the connection alive,
//! so memory stays bounded.

mod command;
mod envelope;
mod identify;
mod inflate;
mod session;
mod shard;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

pub use command::{GatewayCommand, RequestMembers, UpdateVoiceState};

use crate::model::event::{Event, EventKind, MessageCreate};
use crate::model::presence::UpdatePresence;
use crate::model::{GatewayBotInfo, GuildId, Intents, parse};
use identify::IdentifyQueue;
use session::{Identity, Machine};

/// Events that may wait for handlers, per shard.
pub(crate) const EVENT_QUEUE: usize = 1024;
/// Commands that may wait for a shard. Senders wait when it is full.
const COMMAND_QUEUE: usize = 32;
/// Time between groups of shards that start together.
const START_SPACING: Duration = Duration::from_secs(5);

/// Why a shard stopped for good.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GatewayError {
    /// Close code 4004.
    #[error("Discord rejects the bot token. Check it, or reset it in the Developer Portal")]
    InvalidToken,
    /// Close code 4010.
    #[error("Discord rejects shard {shard} of {total}. Use the recommended number of shards")]
    InvalidShard {
        /// The shard.
        shard: u32,
        /// The number of shards.
        total: u32,
    },
    /// Close code 4011.
    #[error("the bot is in too many guilds for this number of shards. Use the recommended number of shards")]
    ShardingRequired,
    /// Close code 4012.
    #[error("Discord no longer supports this gateway version. Update Kido")]
    InvalidVersion,
    /// Close code 4013.
    #[error("Discord does not know some of the intents: {0:?}")]
    InvalidIntents(Intents),
    /// Close code 4014.
    #[error(
        "privileged intents are not switched on: {}. Open the application in the Developer Portal, go to Bot, \
         and switch them on under Privileged Gateway Intents", names(*.0)
    )]
    DisallowedIntents(Intents),
    /// The shard is not running.
    #[error("the shard is not running")]
    NotRunning,
}

fn names(intents: Intents) -> String {
    intents.iter_names().map(|(name, _)| name).collect::<Vec<_>>().join(", ")
}

/// A decoded event. Handlers share it.
pub(crate) type AnyEvent = Arc<dyn Any + Send + Sync>;
pub(crate) type Decode = fn(&str) -> Result<AnyEvent, serde_json::Error>;
type RawObserver = Box<dyn Fn(&RawEvent<'_>) + Send + Sync>;

/// An event as Discord sent it.
#[derive(Debug)]
#[non_exhaustive]
pub struct RawEvent<'a> {
    /// The shard that received it. `None` for events that came over HTTP.
    pub shard: Option<u32>,
    /// Discord's name for it, such as `MESSAGE_CREATE`.
    pub name: &'a str,
    /// Its data as JSON.
    pub data: &'a str,
}

/// Which events are wanted. The others are not even parsed.
#[derive(Default)]
pub(crate) struct Wanted {
    decoders: Vec<Option<Decode>>,
    pub observers: Vec<RawObserver>,
    /// How many collectors wait for messages. They need messages parsed even without a handler.
    pub message_collectors: Arc<AtomicUsize>,
}

impl Wanted {
    pub fn add<E: Event>(&mut self) {
        self.add_decoder(decoder::<E>());
    }

    pub fn add_decoder(&mut self, (kind, decode): (EventKind, Decode)) {
        let index = kind as usize;
        if self.decoders.len() <= index {
            self.decoders.resize(index + 1, None);
        }
        if let Some(slot) = self.decoders.get_mut(index) {
            *slot = Some(decode);
        }
    }

    pub fn decoder(&self, kind: EventKind) -> Option<Decode> {
        let collecting = || {
            let waiting = kind == EventKind::MessageCreate && self.message_collectors.load(Ordering::Relaxed) > 0;
            waiting.then_some(decode::<MessageCreate> as Decode)
        };
        self.decoders.get(kind as usize).copied().flatten().or_else(collecting)
    }
}

/// How to parse an event.
pub(crate) fn decoder<E: Event>() -> (EventKind, Decode) {
    (E::KIND, decode::<E>)
}

fn decode<E: Event>(data: &str) -> Result<AnyEvent, serde_json::Error> {
    let event: E = parse(data)?;
    Ok(Arc::new(event))
}

/// An event on its way to the bot.
pub(crate) struct Incoming {
    pub kind: EventKind,
    pub event: AnyEvent,
}

/// What a shard is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
#[non_exhaustive]
pub enum ShardStatus {
    /// Waiting for its turn, or between two connections.
    Waiting = 0,
    /// Opening a connection or a session.
    Connecting = 1,
    /// Receiving events that were missed.
    Resuming = 2,
    /// Receiving events.
    Connected = 3,
    /// Not running anymore.
    Stopped = 4,
}

/// A look at one shard.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ShardInfo {
    /// Number of the shard, starting at 0.
    pub id: u32,
    /// What it is doing.
    pub status: ShardStatus,
    /// Time between the last heartbeat and its answer. `None` before the first one.
    pub latency: Option<Duration>,
    /// Sessions started, counting the first.
    pub identifies: u32,
    /// Sessions continued after a lost connection.
    pub resumes: u32,
    /// Connections that were dropped because Discord stopped answering heartbeats.
    pub missed_heartbeats: u32,
}

#[derive(Default)]
struct Stats {
    status: AtomicU8,
    latency_micros: AtomicU64,
    identifies: AtomicU32,
    resumes: AtomicU32,
    missed_heartbeats: AtomicU32,
}

struct Handle {
    stats: Arc<Stats>,
    commands: mpsc::Sender<GatewayCommand>,
}

/// The bot's shards. Clones refer to the same ones.
#[derive(Clone)]
pub struct Shards(Arc<[Handle]>);

impl fmt::Debug for Shards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

pub(crate) struct Settings {
    pub token: Box<str>,
    pub intents: Intents,
    pub presence: Option<UpdatePresence>,
    /// How many shards to start. `None` for the number Discord recommends.
    pub shards: Option<u32>,
}

/// Shards that were started, with the events of each one.
pub(crate) struct Started {
    pub shards: Shards,
    pub events: Vec<mpsc::Receiver<Incoming>>,
    pub tasks: JoinSet<Result<(), GatewayError>>,
}

/// Starts every shard. They stop when `stop` turns true.
pub(crate) fn start(
    info: &GatewayBotInfo,
    settings: Settings,
    wanted: Arc<Wanted>,
    stop: &watch::Receiver<bool>,
) -> Started {
    let total = settings.shards.unwrap_or(info.shards).max(1);
    let queue = Arc::new(IdentifyQueue::new(&info.session_start_limit));
    let url: Arc<str> = info.url.trim_end_matches('/').into();
    let tls = shard::tls();
    let (mut handles, mut events, mut tasks) = (Vec::new(), Vec::new(), JoinSet::new());
    for shard in 0..total {
        let (command_sender, commands) = mpsc::channel(COMMAND_QUEUE);
        let (event_sender, event_receiver) = mpsc::channel(EVENT_QUEUE);
        let stats = Arc::new(Stats::default());
        handles.push(Handle { stats: stats.clone(), commands: command_sender });
        events.push(event_receiver);
        let identity = Identity {
            token: settings.token.clone(),
            intents: settings.intents,
            shard,
            total,
            presence: settings.presence.clone(),
        };
        let runner = shard::Runner {
            id: shard,
            machine: Machine::new(identity),
            url: url.clone(),
            tls: tls.clone(),
            queue: queue.clone(),
            wanted: wanted.clone(),
            stats,
            events: event_sender,
            commands,
            stop: stop.clone(),
        };
        let group = shard / info.session_start_limit.max_concurrency.max(1);
        tasks.spawn(runner.run(START_SPACING * group));
    }
    Started { shards: Shards(handles.into()), events, tasks }
}

impl Shards {
    /// For bots without a gateway connection.
    pub(crate) fn none() -> Self {
        Self(Arc::new([]))
    }

    /// Number of shards.
    pub fn len(&self) -> u32 {
        self.0.len() as u32
    }

    /// Whether the bot runs without a gateway connection.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// A look at every shard.
    pub fn iter(&self) -> impl Iterator<Item = ShardInfo> + '_ {
        (0..).zip(self.0.iter()).map(|(id, handle)| handle.info(id))
    }

    /// A look at one shard.
    pub fn get(&self, id: u32) -> Option<ShardInfo> {
        self.0.get(id as usize).map(|handle| handle.info(id))
    }

    /// The shard that receives a guild's events.
    pub fn of_guild(&self, guild: GuildId) -> u32 {
        guild.shard(self.len())
    }

    /// Sends a command through one shard. Commands wait while the shard is connecting or has used up
    /// the 120 payloads per minute that Discord allows.
    pub async fn send(&self, shard: u32, command: GatewayCommand) -> Result<(), GatewayError> {
        let handle = self.0.get(shard as usize).ok_or(GatewayError::NotRunning)?;
        handle.commands.send(command).await.map_err(|_| GatewayError::NotRunning)
    }

    /// Changes the bot's presence on every shard.
    pub async fn update_presence(&self, presence: UpdatePresence) -> Result<(), GatewayError> {
        for shard in 0..self.len() {
            self.send(shard, GatewayCommand::UpdatePresence(presence.clone())).await?;
        }
        Ok(())
    }

    /// Asks for members of a guild.
    pub async fn request_members(&self, request: RequestMembers) -> Result<(), GatewayError> {
        self.send(self.of_guild(request.guild_id), GatewayCommand::RequestMembers(request)).await
    }

    /// Asks for the soundboard sounds of a guild.
    pub async fn request_soundboard_sounds(&self, guild: GuildId) -> Result<(), GatewayError> {
        self.send(self.of_guild(guild), GatewayCommand::RequestSoundboardSounds(vec![guild])).await
    }

    /// Asks for the status texts and start times of a guild's voice channels.
    pub async fn request_channel_info(&self, guild: GuildId) -> Result<(), GatewayError> {
        self.send(self.of_guild(guild), GatewayCommand::RequestChannelInfo(guild)).await
    }

    /// Joins, moves between or leaves voice channels.
    pub async fn update_voice_state(&self, state: UpdateVoiceState) -> Result<(), GatewayError> {
        self.send(self.of_guild(state.guild_id), GatewayCommand::UpdateVoiceState(state)).await
    }
}

impl Handle {
    fn info(&self, id: u32) -> ShardInfo {
        let stats = &self.stats;
        let status = match stats.status.load(Ordering::Relaxed) {
            1 => ShardStatus::Connecting,
            2 => ShardStatus::Resuming,
            3 => ShardStatus::Connected,
            4 => ShardStatus::Stopped,
            _ => ShardStatus::Waiting,
        };
        let latency = stats.latency_micros.load(Ordering::Relaxed);
        ShardInfo {
            id,
            status,
            latency: (latency > 0).then(|| Duration::from_micros(latency)),
            identifies: stats.identifies.load(Ordering::Relaxed),
            resumes: stats.resumes.load(Ordering::Relaxed),
            missed_heartbeats: stats.missed_heartbeats.load(Ordering::Relaxed),
        }
    }
}

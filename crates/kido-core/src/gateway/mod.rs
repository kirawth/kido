//! The gateway: the connections that deliver events.
//!
//! A bot has one or more shards, each with its own connection and a share of the guilds. [`Shards`]
//! shows their state and sends commands. Connecting, heartbeats, resuming and reconnecting happen
//! on their own.
//!
//! Each shard hands its events to the bot through a queue with a fixed size. When handlers fall so
//! far behind that the queue is full, the shard stops reading and only keeps the connection alive,
//! so memory stays bounded.

mod census;
mod command;
mod director;
mod envelope;
mod identify;
mod inflate;
mod keeper;
mod session;
mod shard;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;

pub use command::{GatewayCommand, RequestMembers, UpdateVoiceState};
#[cfg(feature = "voice")]
pub(crate) use shard::tls;

pub use director::ReshardError;
pub(crate) use director::{Keep, Order};

use crate::cluster::{About, Cluster, Peers, Seal};
use crate::model::event::{Event, EventKind};
use crate::model::presence::UpdatePresence;
use crate::model::{GatewayBotInfo, GuildId, Intents, Timestamp, parse};
use census::{Census, Count};
use director::{Director, Draft, Mode, Plan, Set};
use identify::IdentifyQueue;
use keeper::{Keeper, Slot};
use serde::{Deserialize, Serialize};

/// Events that may wait for handlers, per shard.
pub(crate) const EVENT_QUEUE: usize = 1024;
/// Commands that may wait for a shard. Senders wait when it is full.
const COMMAND_QUEUE: usize = 32;
/// Time between groups of shards that start together.
const START_SPACING: Duration = Duration::from_secs(5);

/// Why a shard stopped for good.
#[derive(Clone, Debug, thiserror::Error)]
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
    /// What collectors wait for. Those events are parsed even without a handler.
    pub collecting: Arc<Collecting>,
}

/// How many collectors wait for each kind of event.
pub(crate) struct Collecting(Box<[(AtomicUsize, OnceLock<Decode>)]>);

impl Default for Collecting {
    fn default() -> Self {
        Self(EventKind::ALL.iter().map(|_| Default::default()).collect())
    }
}

impl Collecting {
    pub fn add<E: Event>(&self) {
        if let Some((count, decoder)) = self.0.get(E::KIND as usize) {
            decoder.get_or_init(|| decode::<E>);
            count.fetch_add(1, Ordering::Release);
        }
    }

    pub fn remove(&self, kind: EventKind) {
        if let Some((count, _)) = self.0.get(kind as usize) {
            count.fetch_sub(1, Ordering::Release);
        }
    }

    pub fn has(&self, kind: EventKind) -> bool {
        self.0.get(kind as usize).is_some_and(|(count, _)| count.load(Ordering::Acquire) > 0)
    }

    fn decoder(&self, kind: EventKind) -> Option<Decode> {
        self.has(kind).then(|| self.0.get(kind as usize)?.1.get().copied())?
    }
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
        self.decoders.get(kind as usize).copied().flatten().or_else(|| self.collecting.decoder(kind))
    }

    /// Shows an event to everybody who wants to see them as they come.
    pub fn observe(&self, shard: u32, name: &str, data: &str) {
        for observe in &self.observers {
            observe(&RawEvent { shard: Some(shard), name, data });
        }
    }

    /// Decodes an event if anything wants it. One that cannot be read is logged and skipped.
    pub fn decode(&self, shard: u32, name: &str, data: &str) -> Option<Incoming> {
        let kind = EventKind::from_name(name)?;
        match self.decoder(kind)?(data) {
            Ok(event) => Some(Incoming { kind, event }),
            Err(error) => {
                tracing::warn!(shard, name, %error, "skipped an event that could not be read");
                None
            }
        }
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Run by another process of the [`cluster`](crate::cluster), or by none yet.
    Elsewhere = 5,
}

/// A look at one shard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Guilds of the shard. Zero until it is connected.
    #[serde(default)]
    pub guilds: u32,
    /// Members of those guilds, as of when Discord sent them.
    #[serde(default)]
    pub members: u64,
}

#[derive(Default)]
struct Stats {
    status: AtomicU8,
    latency_micros: AtomicU64,
    identifies: AtomicU32,
    resumes: AtomicU32,
    missed_heartbeats: AtomicU32,
    census: Mutex<Census>,
}

struct Handle {
    stats: Arc<Stats>,
    commands: mpsc::Sender<GatewayCommand>,
}

/// The bot's shards. Clones refer to the same ones.
#[derive(Clone)]
pub struct Shards {
    /// Replaced when their number changes.
    handles: Arc<RwLock<Arc<[Handle]>>>,
    /// Set in a cluster.
    peers: Option<Peers>,
    /// Takes orders to change their number. `None` in a cluster and without a gateway.
    orders: Option<mpsc::Sender<Order>>,
    /// What all of them were told last.
    presence: Arc<Mutex<Option<UpdatePresence>>>,
}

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
    pub cluster: Option<(Cluster, Peers, Seal)>,
    /// Where to keep sessions over a restart.
    pub keep: Option<Keep>,
}

/// Shards that were started, with the events of each one.
pub(crate) struct Started {
    pub shards: Shards,
    pub queues: Vec<Queue>,
    /// The queues of all shards again, each time their number has changed.
    pub sets: mpsc::UnboundedReceiver<Vec<Queue>>,
    pub tasks: JoinSet<Result<(), GatewayError>>,
}

/// The events of one shard on their way to the handlers.
pub(crate) struct Queue {
    /// `None` for what comes over HTTP.
    pub shard: Option<u32>,
    /// What comes before the others.
    pub first: Vec<Incoming>,
    pub events: mpsc::Receiver<Incoming>,
    /// Guilds of the shard with an outage.
    pub down: HashSet<GuildId>,
    /// Dropped when the last event is with the handlers.
    pub end: Option<mpsc::Sender<()>>,
}

impl From<mpsc::Receiver<Incoming>> for Queue {
    fn from(events: mpsc::Receiver<Incoming>) -> Self {
        Self { shard: None, first: Vec::new(), events, down: HashSet::new(), end: None }
    }
}

/// Starts every shard. They stop when `stop` turns true.
pub(crate) fn start(
    info: &GatewayBotInfo,
    settings: Settings,
    wanted: Arc<Wanted>,
    stop: &watch::Receiver<bool>,
) -> Started {
    let hub = settings.cluster.as_ref().map(|(cluster, ..)| cluster.hub.clone());
    let plan = Plan {
        token: settings.token,
        intents: settings.intents,
        presence: settings.presence,
        url: info.url.trim_end_matches('/').into(),
        tls: shard::tls(),
        queue: Arc::new(IdentifyQueue::new(&info.session_start_limit, hub)),
        wanted,
    };
    let sessions = settings.keep.as_ref().and_then(|keep| keep.read(settings.shards, plan.intents));
    let total = sessions.as_ref().map(|sessions| sessions.len() as u32).or(settings.shards);
    let total = total.unwrap_or(info.shards).max(1);
    let (stop_set, stopped) = watch::channel(false);
    let Draft { mut runners, handles, events } = plan.draft(total, &stopped, Mode::Live);
    let (end, drained) = mpsc::channel(1);
    let queue = |(shard, events)| Queue { shard: Some(shard), end: Some(end.clone()), ..Queue::from(events) };
    let queues = (0..).zip(events).map(queue).collect();
    let (orders, received) = mpsc::channel(1);
    let (sets, new_sets) = mpsc::unbounded_channel();
    let shards = Shards {
        handles: Arc::new(RwLock::new(handles)),
        peers: settings.cluster.as_ref().map(|(_, peers, _)| peers.clone()),
        orders: settings.cluster.is_none().then_some(orders),
        presence: Arc::default(),
    };
    let mut tasks = JoinSet::new();
    match settings.cluster {
        None => {
            if settings.keep.is_some() {
                let sessions = sessions.unwrap_or_default().into_iter().map(Some).chain(std::iter::repeat(None));
                for (runner, session) in runners.iter_mut().zip(sessions) {
                    runner.progress = Some(Arc::default());
                    if let Some((session, count)) = session.flatten() {
                        runner.continue_from(Some(session), count);
                    }
                }
            }
            let director = Director {
                set: Set::start(runners, stop_set, plan.queue.at_once()),
                plan,
                shards: shards.clone(),
                orders: received,
                sets,
                keep: settings.keep,
                drained,
                leaving: JoinSet::new(),
            };
            tasks.spawn(director.run(stop.clone()));
        }
        Some((cluster, peers, seal)) => {
            let slot = |mut runner: shard::Runner| {
                let (stop, stopped) = watch::channel(false);
                let progress = Arc::new(Mutex::new(None));
                (runner.stop, runner.progress) = (stopped, Some(progress.clone()));
                Slot { runner: Some(runner), stop, progress, before: None, lost: false }
            };
            (0..total as usize).for_each(|shard| shards.set_status(shard, ShardStatus::Elsewhere));
            let keeper = Keeper {
                hub: cluster.hub,
                peers,
                seal,
                shards: shards.clone(),
                slots: runners.into_iter().map(slot).collect(),
                intents: settings.intents,
                lease: cluster.lease,
                about: about(total, cluster.most),
                alone: false,
                short: false,
                wished: Vec::new(),
            };
            tasks.spawn(keeper.run(stop.clone()));
        }
    }
    Started { shards, queues, sets: new_sets, tasks }
}

/// What a process says about itself when it starts.
pub(crate) fn about(total_shards: u32, max_shards: u32) -> About {
    About {
        id: String::new(),
        shards: Vec::new(),
        started_at: Timestamp::now(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        total_shards,
        max_shards,
        extra: 0,
        memory: None,
    }
}

/// Bytes of memory that this process uses. Only Linux says so without `unsafe` code.
fn memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let used = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
    Some(used.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()? * 1024)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shards {
    /// For bots without a gateway connection.
    pub(crate) fn none() -> Self {
        Self { handles: Arc::new(RwLock::new(Arc::new([]))), peers: None, orders: None, presence: Arc::default() }
    }

    fn handles(&self) -> Arc<[Handle]> {
        self.handles.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Changes their number. Waits until the new ones have taken over.
    pub(crate) async fn change_number(&self, total: u32) -> Result<(), ReshardError> {
        let orders = match &self.orders {
            Some(orders) => orders,
            None if self.peers.is_some() => return Err(ReshardError::Cluster),
            None => return Err(ReshardError::NoGateway),
        };
        let (done, result) = oneshot::channel();
        orders.send(Order { total, done }).await.map_err(|_| ReshardError::Stopped)?;
        result.await.unwrap_or(Err(ReshardError::Stopped))
    }

    fn count(&self, shard: usize) -> Count {
        self.handles().get(shard).map(|handle| lock(&handle.stats.census).count).unwrap_or_default()
    }

    fn set_status(&self, shard: usize, status: ShardStatus) {
        if let Some(handle) = self.handles().get(shard) {
            handle.stats.status.store(status as u8, Ordering::Relaxed);
        }
    }

    /// Number of shards.
    pub fn len(&self) -> u32 {
        self.handles().len() as u32
    }

    /// Whether the bot runs without a gateway connection.
    pub fn is_empty(&self) -> bool {
        self.handles().is_empty()
    }

    /// A look at every shard.
    pub fn iter(&self) -> impl Iterator<Item = ShardInfo> + '_ {
        let handles = self.handles();
        (0..self.len()).map_while(move |id| handles.get(id as usize).map(|handle| handle.info(id)))
    }

    /// What this process says about itself.
    pub(crate) fn about(&self, most: u32) -> About {
        let here = self.iter().filter(|shard| shard.status != ShardStatus::Elsewhere);
        About { shards: here.collect(), memory: memory(), ..about(self.len(), most) }
    }

    /// A look at one shard.
    pub fn get(&self, id: u32) -> Option<ShardInfo> {
        self.handles().get(id as usize).map(|handle| handle.info(id))
    }

    /// The shard that receives a guild's events.
    pub fn of_guild(&self, guild: GuildId) -> u32 {
        guild.shard(self.len())
    }

    /// Sends a command through one shard. Commands wait while the shard is connecting or has used up
    /// the 120 payloads per minute that Discord allows.
    ///
    /// In a cluster, a command for a shard of another process is passed on to it. Nothing tells whether it
    /// arrived.
    pub async fn send(&self, shard: u32, command: GatewayCommand) -> Result<(), GatewayError> {
        if let Some(peers) = &self.peers
            && self.get(shard).is_some_and(|shard| shard.status == ShardStatus::Elsewhere)
        {
            return peers.command(shard, command).await.map_err(|_| GatewayError::NotRunning);
        }
        self.send_here(shard, command).await
    }

    /// Sends a command if this process runs the shard.
    pub(crate) async fn send_here(&self, shard: u32, command: GatewayCommand) -> Result<(), GatewayError> {
        if self.get(shard).is_none_or(|shard| matches!(shard.status, ShardStatus::Elsewhere | ShardStatus::Stopped)) {
            return Err(GatewayError::NotRunning);
        }
        let handles = self.handles();
        let handle = handles.get(shard as usize).ok_or(GatewayError::NotRunning)?;
        handle.commands.send(command).await.map_err(|_| GatewayError::NotRunning)
    }

    /// Changes the bot's presence on every shard.
    pub async fn update_presence(&self, presence: UpdatePresence) -> Result<(), GatewayError> {
        *lock(&self.presence) = Some(presence.clone());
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
            5 => ShardStatus::Elsewhere,
            _ => ShardStatus::Waiting,
        };
        let latency = stats.latency_micros.load(Ordering::Relaxed);
        let count = lock(&stats.census).count;
        ShardInfo {
            id,
            status,
            latency: (latency > 0).then(|| Duration::from_micros(latency)),
            identifies: stats.identifies.load(Ordering::Relaxed),
            resumes: stats.resumes.load(Ordering::Relaxed),
            missed_heartbeats: stats.missed_heartbeats.load(Ordering::Relaxed),
            guilds: count.guilds,
            members: count.members,
        }
    }
}

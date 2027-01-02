//! Plays music in [Kido](https://docs.rs/kido) bots through [Lavalink](https://lavalink.dev) 4.
//!
//! ```no_run
//! use kido_core::client::Client;
//! use kido_core::model::{ChannelId, GuildId};
//! use kido_lavalink::{Lavalink, Node};
//!
//! # async fn example(guild: GuildId, channel: ChannelId) -> kido_core::Result {
//! let music = Lavalink::new([Node::new("http://localhost:2333", "youshallnotpass")]);
//! let bot = Client::builder(std::env::var("DISCORD_TOKEN")?).plugin(music.clone()).start().await?;
//!
//! let player = music.join(guild, channel).await?;
//! let found = music.search("never gonna give you up").await?;
//! if let Some(track) = found.tracks.into_iter().next() {
//!     player.play(track).await?;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Every [`Player`] has a queue of its own. When a server goes down, its players go on at another one. With
//! [`LavalinkBuilder::remember`], they also go on after the bot was restarted.

mod filters;
mod node;
mod player;
mod rest;
mod store;
mod track;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kido_core::client::{Client, ClientBuilder};
use kido_core::gateway::{GatewayError, RawEvent, Shards, UpdateVoiceState};
use kido_core::handler::State;
use kido_core::model::{ChannelId, GuildId, Intents, Secret, UserId};
use kido_core::plugin::Plugin;
use kido_core::storage::Storage;
use serde::Deserialize;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;
use tokio::time::Instant;

pub use self::filters::Filters;
use self::node::Connection;
pub use self::node::{Node, NodeStats, NodeStatus};
pub use self::player::{Player, Repeat};
use self::store::{Memory, Store};
pub use self::track::{Found, Lyrics, LyricsLine, Track, TrackInfo};

/// How long [`Lavalink::join`] waits for Discord.
const PATIENCE: Duration = Duration::from_secs(10);
const EVENT_QUEUE: usize = 256;

/// Why something did not work.
#[derive(Clone, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LavalinkError {
    /// No server is connected.
    #[error("no Lavalink server is connected")]
    NoNode,
    /// The server cannot be reached.
    #[error("the Lavalink server {node} cannot be reached: {reason}")]
    Connection {
        /// Its name.
        node: String,
        /// What went wrong.
        reason: String,
    },
    /// The server said no.
    #[error("the Lavalink server answered with {status}: {message}")]
    Refused {
        /// The HTTP status.
        status: u16,
        /// What it says.
        message: String,
    },
    /// The server cannot load what was asked for.
    #[error("this cannot be loaded: {0}")]
    Load(String),
    /// The plugin was not added to the bot, or the bot has not started.
    #[error("Lavalink is not part of a running bot. Call `.plugin(lavalink)` on the client builder")]
    NotRunning,
    /// The gateway cannot be used.
    #[error(transparent)]
    Gateway(#[from] GatewayError),
    /// Discord did not let the bot in. It never says why.
    #[error("Discord did not let the bot into the voice channel. It may be full, or a permission is missing")]
    NoAnswer,
}

/// Something that happened to a player. From [`Lavalink::events`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Event {
    /// The player.
    pub player: Player,
    /// What happened.
    pub kind: EventKind,
}

/// What happened to a player.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum EventKind {
    /// A track begins.
    TrackStarted(Track),
    /// A track is over, because it was played to the end, skipped or stopped.
    TrackEnded(Track),
    /// A track cannot be played, or stopped in the middle. The next one begins.
    TrackFailed {
        /// The track.
        track: Track,
        /// What the server says.
        reason: String,
    },
    /// Nothing is left to play.
    QueueEnded,
    /// The server went down, and the player goes on at this one.
    Moved {
        /// Name of the new server.
        node: String,
    },
    /// The bot has left the channel.
    Ended,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bot's Lavalink servers and players. Add it with [`ClientBuilder::plugin`]. Clones are the same.
#[derive(Clone)]
pub struct Lavalink(Arc<Inner>);

struct Inner {
    nodes: Vec<Arc<Connection>>,
    players: Mutex<HashMap<GuildId, Player>>,
    events: broadcast::Sender<Event>,
    bot: OnceLock<Bot>,
    search: String,
    store: Arc<dyn Store>,
    /// Guilds whose player has ended, until that is written down.
    gone: Mutex<Vec<GuildId>>,
    /// What the gateway says, until somebody reads it.
    signals: mpsc::UnboundedSender<Signal>,
    waiting: Mutex<Option<mpsc::UnboundedReceiver<Signal>>>,
}

struct Bot {
    shards: Shards,
    user: UserId,
    /// Whether other processes belong to the same bot.
    has_peers: bool,
}

enum Signal {
    /// A shard is connected. In a new session, the bot is in no voice channel.
    Connected {
        shard: u32,
        is_new: bool,
        at: Instant,
    },
    State {
        guild: GuildId,
        channel: Option<ChannelId>,
        session: Secret,
    },
    Server {
        guild: GuildId,
        endpoint: Option<String>,
        token: Secret,
    },
}

impl fmt::Debug for Lavalink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lavalink").field("nodes", &self.nodes()).field("players", &self.players().len()).finish()
    }
}

/// Settings for a [`Lavalink`]. From [`Lavalink::builder`].
#[must_use]
pub struct LavalinkBuilder {
    nodes: Vec<Node>,
    search: String,
    store: Arc<dyn Store>,
}

impl fmt::Debug for LavalinkBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LavalinkBuilder")
            .field("nodes", &self.nodes)
            .field("search", &self.search)
            .finish_non_exhaustive()
    }
}

impl LavalinkBuilder {
    /// Where [`Lavalink::search`] looks, as a prefix that the server knows. The default is `ytsearch`. Others are
    /// `ytmsearch`, `scsearch`, and what plugins add.
    pub fn search_with(mut self, prefix: impl Into<String>) -> Self {
        self.search = prefix.into();
        self
    }

    /// Keeps players and their queues here, so that they go on when the bot was restarted. Meanwhile, the server plays on
    /// for up to [`Node::wait`].
    ///
    /// This can be the storage that the bot has for other things.
    pub fn remember(mut self, storage: impl Storage) -> Self {
        self.store = Arc::new(storage);
        self
    }

    /// Creates it. Add it to the bot with [`ClientBuilder::plugin`].
    pub fn build(self) -> Lavalink {
        let (signals, waiting) = mpsc::unbounded_channel();
        Lavalink(Arc::new(Inner {
            nodes: self.nodes.into_iter().map(|node| Arc::new(Connection::new(node))).collect(),
            players: Mutex::default(),
            events: broadcast::Sender::new(EVENT_QUEUE),
            bot: OnceLock::new(),
            search: self.search,
            store: self.store,
            gone: Mutex::default(),
            signals,
            waiting: Mutex::new(Some(waiting)),
        }))
    }
}

impl Lavalink {
    /// Uses these servers.
    pub fn new(nodes: impl IntoIterator<Item = Node>) -> Self {
        Self::builder(nodes).build()
    }

    /// The same with more settings.
    pub fn builder(nodes: impl IntoIterator<Item = Node>) -> LavalinkBuilder {
        LavalinkBuilder { nodes: nodes.into_iter().collect(), search: "ytsearch".into(), store: Arc::new(Memory) }
    }

    /// Joins a voice channel, or moves there. The player begins at the server with the least to do.
    pub async fn join(
        &self,
        guild: impl Into<GuildId>,
        channel: impl Into<ChannelId>,
    ) -> Result<Player, LavalinkError> {
        let (guild, channel) = (guild.into(), channel.into());
        let (player, is_new) = {
            let node = self.best_node(None).ok_or(LavalinkError::NoNode)?;
            let mut players = lock(&self.0.players);
            match players.get(&guild) {
                Some(player) => (player.clone(), false),
                None => {
                    let player = Player::new(self, guild, channel, node);
                    players.insert(guild, player.clone());
                    (player, true)
                }
            }
        };
        let joined = player.join(channel).await;
        if joined.is_err() && is_new {
            let _ = player.leave().await;
        }
        joined.map(|()| player)
    }

    /// The player of a guild, if there is one.
    pub fn player(&self, guild: impl Into<GuildId>) -> Option<Player> {
        lock(&self.0.players).get(&guild.into()).cloned()
    }

    /// Every player.
    pub fn players(&self) -> Vec<Player> {
        lock(&self.0.players).values().cloned().collect()
    }

    /// How the servers are doing.
    pub fn nodes(&self) -> Vec<NodeStatus> {
        self.0.nodes.iter().map(|node| node.status()).collect()
    }

    /// Loads an address, or searches for anything else.
    ///
    /// The server decides what it can load. Only its own settings keep it out of your network, so read what
    /// [its documentation](https://lavalink.dev/configuration/) says about the source `http`.
    pub async fn search(&self, text: &str) -> Result<Found, LavalinkError> {
        let text = text.trim();
        let is_address = text.starts_with("https://") || text.starts_with("http://");
        if is_address { self.load(text).await } else { self.load(&format!("{}:{text}", self.0.search)).await }
    }

    /// Loads exactly this, such as `scsearch:a song`, an address, or what a plugin understands.
    pub async fn load(&self, identifier: &str) -> Result<Found, LavalinkError> {
        self.best_node(None).ok_or(LavalinkError::NoNode)?.load(identifier).await
    }

    /// Follows what happens to all players from now on. Whoever reads far too slowly misses the oldest.
    pub fn events(&self) -> Events {
        Events(self.0.events.subscribe())
    }

    /// The connected server with the least to do, and not this one.
    fn best_node(&self, except: Option<&Connection>) -> Option<Arc<Connection>> {
        let others = self.0.nodes.iter().filter(|node| except.is_none_or(|except| !std::ptr::eq(except, &***node)));
        others.filter(|node| node.is_up()).min_by(|one, two| one.load_factor().total_cmp(&two.load_factor())).cloned()
    }

    fn emit(&self, player: &Player, kind: EventKind) {
        let _ = self.0.events.send(Event { player: player.clone(), kind });
    }

    async fn update_voice_state(&self, state: UpdateVoiceState) -> Result<(), LavalinkError> {
        let bot = self.0.bot.get().ok_or(LavalinkError::NotRunning)?;
        Ok(bot.shards.update_voice_state(state).await?)
    }

    /// Passes on what matters to players.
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
        let signal = match event.name {
            "READY" | "RESUMED" => {
                event.shard.map(|shard| Signal::Connected { shard, is_new: event.name == "READY", at: Instant::now() })
            }
            "VOICE_STATE_UPDATE" => match (serde_json::from_str::<State>(event.data), self.0.bot.get()) {
                (Ok(State { guild_id: Some(guild), channel_id, user_id, session_id }), Some(bot))
                    if user_id == bot.user =>
                {
                    Some(Signal::State { guild, channel: channel_id, session: session_id })
                }
                _ => None,
            },
            "VOICE_SERVER_UPDATE" => serde_json::from_str::<Server>(event.data)
                .ok()
                .map(|Server { guild_id: guild, endpoint, token }| Signal::Server { guild, endpoint, token }),
            _ => None,
        };
        if let Some(signal) = signal {
            let _ = self.0.signals.send(signal);
        }
    }

    /// Hands the gateway's news to the players, until the bot stops.
    async fn follow(self, mut signals: mpsc::UnboundedReceiver<Signal>) -> kido_core::Result {
        // Shards whose players are back from before the restart.
        let mut known = HashSet::new();
        // A server that answers slowly must not hold up the players of others.
        let mut work = JoinSet::new();
        loop {
            let signal = tokio::select! {
                signal = signals.recv() => signal,
                Some(_) = work.join_next() => continue,
            };
            match signal {
                Some(Signal::Connected { shard, is_new, at }) => {
                    if known.insert(shard) {
                        store::restore_players(&self, shard).await;
                    }
                    let Some(bot) = self.0.bot.get() else { continue };
                    let players =
                        self.players().into_iter().filter(|player| bot.shards.of_guild(player.guild()) == shard);
                    for player in players.filter(|player| player.needs_voice(is_new, at)) {
                        player.join_again().await;
                    }
                }
                Some(Signal::State { guild, channel, session }) => {
                    if let Some(player) = self.player(guild) {
                        player.hear_state(channel, session);
                        work.spawn(async move { player.catch_up().await });
                    }
                }
                Some(Signal::Server { guild, endpoint, token }) => {
                    if let Some(player) = self.player(guild) {
                        player.hear_server(endpoint, token);
                        work.spawn(async move { player.catch_up().await });
                    }
                }
                None => return Ok(()),
            }
        }
    }
}

impl<S: State> Plugin<S> for Lavalink {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let (observer, stopping) = (self.clone(), self.clone());
        bot.intents(Intents::GUILD_VOICE_STATES)
            .extension(self.clone())
            .observe_events(move |event| observer.observe(event))
            .on_start(async move |client: Client<S>| {
                let (shards, user) = (client.shards().clone(), client.user_id());
                let _ = self.0.bot.set(Bot { shards, user, has_peers: client.peers().is_some() });
                store::restore_sessions(&self).await;
                let signals = lock(&self.0.waiting).take();
                if let Some(signals) = signals {
                    client.spawn("lavalink", self.clone().follow(signals));
                }
                for node in &self.0.nodes {
                    client.spawn("lavalink", node::run(node.clone(), self.clone()));
                }
                if self.0.store.is_on() {
                    client.spawn("lavalink", store::keep(self));
                }
                Ok(())
            })
            .on_stop(async move |_| {
                store::finish(&stopping).await;
                Ok(())
            })
    }
}

/// Follows what happens to players. From [`Lavalink::events`].
#[derive(Debug)]
pub struct Events(broadcast::Receiver<Event>);

impl Events {
    /// The next event. `None` when the last [`Lavalink`] is gone.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            match self.0.recv().await {
                Ok(event) => return Some(event),
                Err(broadcast::error::RecvError::Lagged(missed)) => tracing::warn!(missed, "missed events of players"),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

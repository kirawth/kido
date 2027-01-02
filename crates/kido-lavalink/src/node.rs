use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use hyper::Method;
use kido_core::model::{GuildId, Secret};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode};
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

use crate::player::{Player, Server};
use crate::rest::{Rest, tls};
use crate::track::Track;
use crate::{Lavalink, LavalinkError, lock};

/// How often a quiet connection is tested, and how long it may stay without an answer.
const PING: Duration = Duration::from_secs(15);
const SILENCE: Duration = Duration::from_secs(40);
const CONNECT: Duration = Duration::from_secs(10);
const LONGEST_DELAY: Duration = Duration::from_secs(30);
/// How many more players a server may get for each percent of load.
const MUCH_LOAD: f64 = 10.0;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A Lavalink server. For [`Lavalink::new`].
#[derive(Clone, Debug)]
#[must_use]
pub struct Node {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) password: Secret,
    pub(crate) wait: Duration,
}

impl Node {
    /// A server at an address such as `http://localhost:2333`. The password is in its `application.yml`.
    pub fn new(url: impl Into<String>, password: impl Into<String>) -> Self {
        let url = url.into().trim_end_matches('/').to_owned();
        let name = url.split_once("://").map_or(url.as_str(), |(_, host)| host).to_owned();
        Self { name, url, password: password.into().into(), wait: Duration::from_secs(60) }
    }

    /// What it is called in [`NodeStatus`], in events and in the log. By default, that is its address.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// How long the server goes on playing when it loses the bot, one minute by default. The bot has to be back by then,
    /// or the music has a gap.
    pub fn wait(mut self, time: Duration) -> Self {
        self.wait = time;
        self
    }
}

/// How a server is doing. From [`Lavalink::nodes`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct NodeStatus {
    /// Its name.
    pub name: String,
    /// Whether the bot is connected to it.
    pub is_connected: bool,
    /// What it last said about itself, once a minute.
    pub stats: Option<NodeStats>,
}

/// What a server says about itself.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct NodeStats {
    /// Its players, also those of other bots.
    pub players: u32,
    /// Those that play something.
    pub playing_players: u32,
    /// How long it has been running.
    #[serde(with = "crate::track::millis")]
    pub uptime: Duration,
    /// Its memory.
    pub memory: Memory,
    /// Its processor.
    pub cpu: Cpu,
}

/// Memory of a server, in bytes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Memory {
    /// What it uses.
    pub used: u64,
}

/// Processor of a server.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Cpu {
    /// Number of cores.
    pub cores: u32,
    /// How busy the whole machine is, from 0 to 1.
    pub system_load: f64,
    /// The share of Lavalink.
    pub lavalink_load: f64,
}

/// The connection to a server.
pub(crate) struct Connection {
    pub node: Node,
    pub rest: Rest,
    state: Mutex<State>,
    /// It could not be reached again, so its players go elsewhere.
    is_lost: AtomicBool,
}

#[derive(Default)]
struct State {
    /// What belongs to this bot at the server has this name.
    session: Option<String>,
    is_up: bool,
    stats: Option<NodeStats>,
    /// Players that this bot has there.
    players: u32,
    /// Players that were ended or moved while it was away.
    forgotten: Vec<GuildId>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Incoming {
    Ready {
        resumed: bool,
        session_id: String,
    },
    PlayerUpdate {
        guild_id: GuildId,
        state: Progress,
    },
    Stats(NodeStats),
    Event(Box<PlayerEvent>),
    #[serde(other)]
    Unknown,
}

/// Where a player is.
#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Progress {
    #[serde(with = "crate::track::millis")]
    pub position: Duration,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub ping: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayerEvent {
    #[serde(rename = "type")]
    pub kind: String,
    guild_id: GuildId,
    #[serde(default)]
    pub track: Option<Track>,
    /// Why a track ended or a connection closed.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub exception: Option<Exception>,
    #[serde(default)]
    pub code: Option<u16>,
}

#[derive(Deserialize)]
pub(crate) struct Exception {
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub cause: Option<String>,
}

impl Exception {
    pub fn text(self) -> String {
        self.message.or(self.cause).unwrap_or_else(|| "no reason was given".into())
    }
}

impl Connection {
    pub fn new(node: Node) -> Self {
        Self { rest: Rest::new(&node), node, state: Mutex::default(), is_lost: AtomicBool::new(false) }
    }

    pub fn is_up(&self) -> bool {
        lock(&self.state).is_up
    }

    pub fn is_lost(&self) -> bool {
        self.is_lost.load(Ordering::Relaxed)
    }

    pub fn session(&self) -> Option<String> {
        lock(&self.state).session.clone()
    }

    /// Goes on with what the bot had there before it was restarted.
    pub fn set_session(&self, session: String) {
        lock(&self.state).session = Some(session);
    }

    pub fn status(&self) -> NodeStatus {
        let state = lock(&self.state);
        NodeStatus { name: self.node.name.clone(), is_connected: state.is_up, stats: state.stats.clone() }
    }

    /// Counts the bot's own players, because the server says only once a minute how many there are.
    pub fn count(&self, difference: i32) {
        let mut state = lock(&self.state);
        state.players = state.players.saturating_add_signed(difference);
    }

    /// How much it has to do. Small is better.
    pub fn load_factor(&self) -> f64 {
        let state = lock(&self.state);
        let (others, load) = state.stats.as_ref().map_or((0, 0.0), |stats| {
            (stats.playing_players.saturating_sub(state.players), stats.cpu.system_load.clamp(0.0, 1.0))
        });
        f64::from(others + state.players) + load * 100.0 * MUCH_LOAD
    }

    /// The address of a player.
    pub fn player_path(&self, guild: GuildId) -> Option<String> {
        Some(format!("/v4/sessions/{}/players/{guild}", self.session()?))
    }

    async fn open(&self, lavalink: &Lavalink, connector: &Connector) -> Result<Socket, String> {
        let user = lavalink.0.bot.get().map(|bot| bot.user.to_string()).unwrap_or_default();
        let address = format!("{}/v4/websocket", self.node.url.replacen("http", "ws", 1));
        let mut request = address.into_client_request().map_err(|error| error.to_string())?;
        let headers = request.headers_mut();
        let value =
            |text: &str| HeaderValue::from_str(text).map_err(|_| "the password has characters that cannot be sent");
        headers.insert("Authorization", value(self.node.password.expose())?);
        headers.insert("User-Id", value(&user)?);
        headers.insert("Client-Name", HeaderValue::from_static(concat!("kido-lavalink/", env!("CARGO_PKG_VERSION"))));
        if let Some(session) = self.session() {
            headers.insert("Session-Id", value(&session)?);
        }
        let connect = connect_async_tls_with_config(request, None, true, Some(connector.clone()));
        match timeout(CONNECT, connect).await {
            Ok(Ok((socket, _))) => Ok(socket),
            Ok(Err(SocketError::Http(response))) if response.status() == StatusCode::UNAUTHORIZED => {
                Err("the password is wrong".into())
            }
            Ok(Err(SocketError::Http(response))) => Err(format!(
                "it answered with {}. Lavalink 4 is needed, and the address has no path",
                response.status().as_u16()
            )),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("it does not answer".into()),
        }
    }
}

/// Stays connected to a server until the bot stops.
pub(crate) async fn run(node: Arc<Connection>, lavalink: Lavalink) -> kido_core::Result {
    let connector = Connector::Rustls(Arc::new(tls()));
    let name = node.node.name.as_str();
    let mut failures = 0_u32;
    loop {
        match node.open(&lavalink, &connector).await {
            Ok(socket) => {
                let was_ready = listen(&node, &lavalink, socket).await;
                lock(&node.state).is_up = false;
                players_of(&lavalink, &node).for_each(|player| player.freeze());
                tracing::warn!(node = name, "lost the connection to Lavalink");
                failures = if was_ready { 0 } else { failures.saturating_add(1) };
            }
            Err(reason) => {
                failures = failures.saturating_add(1);
                tracing::warn!(node = name, reason, "cannot connect to Lavalink");
            }
        }
        if failures > 0 && !node.is_lost.swap(true, Ordering::Relaxed) {
            tracing::info!(node = name, "its players go to another server, if there is one");
        }
        if failures > 0 {
            rescue(&lavalink, &node).await;
            let delay = Duration::from_secs(1 << (failures - 1).min(5)).min(LONGEST_DELAY);
            sleep(delay.mul_f64(0.5 + fastrand::f64() / 2.0)).await;
        }
    }
}

fn players_of(lavalink: &Lavalink, node: &Arc<Connection>) -> impl Iterator<Item = Player> {
    lavalink.players().into_iter().filter(move |player| Arc::ptr_eq(&player.server(), node))
}

/// Moves the players of a server that is gone.
async fn rescue(lavalink: &Lavalink, node: &Arc<Connection>) {
    let mut moves = JoinSet::new();
    for player in players_of(lavalink, node) {
        // Asked for each one, so that they spread over the others.
        let Some(other) = lavalink.best_node(Some(node)) else { return };
        moves.spawn(async move { player.change_server(other).await });
    }
    moves.join_all().await;
}

/// Handles everything the server says, until the connection is gone. Returns whether it ever was ready.
async fn listen(node: &Arc<Connection>, lavalink: &Lavalink, mut socket: Socket) -> bool {
    let mut pings = interval(PING);
    let mut heard = Instant::now();
    let mut was_ready = false;
    // Requests to the server, which must not keep others from being heard.
    let mut work = JoinSet::new();
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            Some(_) = work.join_next() => continue,
            _ = pings.tick() => {
                if heard.elapsed() > SILENCE || socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    return was_ready;
                }
                continue;
            }
        };
        heard = Instant::now();
        let text = match message {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(_)) | Err(_)) | None => return was_ready,
            Some(Ok(_)) => continue,
        };
        let incoming = match serde_json::from_str(&text) {
            Ok(incoming) => incoming,
            Err(error) => {
                tracing::warn!(node = node.node.name, %error, "Lavalink sent something unknown");
                continue;
            }
        };
        match incoming {
            Incoming::Ready { resumed, session_id } => {
                was_ready = true;
                // Players that are made from now on tell the server about themselves.
                let players = lavalink.players();
                if !resumed {
                    players.iter().filter(|player| Arc::ptr_eq(&player.server(), node)).for_each(Player::repeat_all);
                }
                let (node, lavalink) = (node.clone(), lavalink.clone());
                {
                    let mut state = lock(&node.state);
                    state.session = Some(session_id);
                    state.is_up = true;
                }
                node.is_lost.store(false, Ordering::Relaxed);
                work.spawn(async move { begin(&node, &lavalink, players, resumed).await });
            }
            Incoming::PlayerUpdate { guild_id, state } => {
                if let Some(player) = player_at(lavalink, node, guild_id) {
                    player.hear_progress(state);
                }
            }
            Incoming::Stats(stats) => lock(&node.state).stats = Some(stats),
            Incoming::Event(event) => {
                if let Some(player) = player_at(lavalink, node, event.guild_id) {
                    player.hear_event(*event);
                    work.spawn(async move { player.catch_up().await });
                }
            }
            Incoming::Unknown => {}
        }
    }
}

/// The player, if it is at this server. Others may still say something about one that was moved.
fn player_at(lavalink: &Lavalink, node: &Arc<Connection>, guild: GuildId) -> Option<Player> {
    lavalink.player(guild).filter(|player| Arc::ptr_eq(&player.server(), node))
}

/// Brings a server that has just connected up to date.
async fn begin(node: &Arc<Connection>, lavalink: &Lavalink, players: Vec<Player>, resumed: bool) {
    let name = node.node.name.as_str();
    tracing::info!(node = name, resumed, "connected to Lavalink");
    if let Some(session) = node.session() {
        let keep = json!({ "resuming": true, "timeout": node.node.wait.as_secs().max(1) });
        if let Err(error) = node.rest.send(Method::PATCH, &format!("/v4/sessions/{session}"), Some(keep)).await {
            tracing::warn!(node = name, %error, "the server will not wait for the bot after a restart");
        }
        lavalink.save_session(node, session).await;
    }
    let forgotten = std::mem::take(&mut lock(&node.state).forgotten);
    for guild in forgotten.into_iter().filter(|_| resumed) {
        if player_at(lavalink, node, guild).is_none() {
            node.forget(guild).await;
        }
    }
    let mut work = JoinSet::new();
    for player in players {
        let (node, server) = (node.clone(), player.server());
        if Arc::ptr_eq(&server, &node) {
            work.spawn(async move { if resumed { player.compare().await } else { player.catch_up().await } });
        } else if server.is_lost() && !server.is_up() {
            work.spawn(async move { player.change_server(node).await });
        }
    }
    work.join_all().await;
}

impl Connection {
    /// Lets the server forget everything of this bot, which has stopped and closed its connection.
    pub async fn let_go(&self, lavalink: &Lavalink) {
        let Some(session) = self.session().filter(|_| self.is_up()) else { return };
        let work = async {
            // It takes requests only from who is connected.
            let mut socket = self.open(lavalink, &Connector::Rustls(Arc::new(tls()))).await.ok()?;
            socket.next().await?.ok()?;
            let path = format!("/v4/sessions/{session}");
            self.rest.send(Method::PATCH, &path, Some(json!({ "resuming": false }))).await.ok()
        };
        if !matches!(timeout(CONNECT, work).await, Ok(Some(_))) {
            tracing::warn!(node = self.node.name, "Lavalink plays on until it notices that the bot is gone");
        }
    }

    /// Ends a player there, now or when the server is back.
    pub async fn forget(&self, guild: GuildId) {
        if let Some(path) = self.player_path(guild).filter(|_| self.is_up()) {
            match self.rest.send(Method::DELETE, &path, None).await {
                Ok(_) | Err(LavalinkError::Refused { .. }) => return,
                Err(error) => tracing::warn!(node = self.node.name, %error, "cannot end a Lavalink player"),
            }
        }
        lock(&self.state).forgotten.push(guild);
    }

    /// What the server knows about a player. `None` if nothing.
    pub async fn look(&self, guild: GuildId) -> Result<Option<Server>, LavalinkError> {
        let Some(path) = self.player_path(guild) else { return Ok(None) };
        match self.rest.send(Method::GET, &path, None).await {
            Ok(answer) => Ok(serde_json::from_value(answer).ok()),
            Err(LavalinkError::Refused { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn load(&self, identifier: &str) -> Result<crate::Found, LavalinkError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Loaded {
            load_type: String,
            #[serde(default)]
            data: Value,
        }
        #[derive(Deserialize)]
        struct Tracks {
            info: Playlist,
            tracks: Vec<Track>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Playlist {
            name: String,
            #[serde(default)]
            selected_track: i64,
        }
        let path = format!("/v4/loadtracks?identifier={}", crate::rest::encode(identifier));
        let answer = self.rest.send(Method::GET, &path, None).await?;
        let unknown = |error: serde_json::Error| LavalinkError::Load(error.to_string());
        let Loaded { load_type, data } = serde_json::from_value(answer).map_err(unknown)?;
        let (mut found, read) = (crate::Found::default(), serde_json::from_value::<Vec<Track>>);
        match load_type.as_str() {
            "track" => found.tracks = read(json!([data])).map_err(unknown)?,
            "search" => found.tracks = read(data).map_err(unknown)?,
            "playlist" => {
                let Tracks { info, tracks } = serde_json::from_value(data).map_err(unknown)?;
                found =
                    crate::Found { tracks, playlist: Some(info.name), selected: info.selected_track.try_into().ok() };
            }
            "error" => {
                let exception: Exception = serde_json::from_value(data).map_err(unknown)?;
                return Err(LavalinkError::Load(exception.text()));
            }
            // `empty`
            _ => {}
        }
        Ok(found)
    }
}

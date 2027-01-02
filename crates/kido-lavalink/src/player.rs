use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::Method;
use kido_core::gateway::UpdateVoiceState;
use kido_core::model::{ChannelId, GuildId, Secret, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};
use tokio::time::{Instant, timeout};

use crate::filters::Filters;
use crate::node::{Connection, PlayerEvent, Progress};
use crate::track::{Lyrics, Track};
use crate::{EventKind, Lavalink, LavalinkError, PATIENCE, lock};

/// Tracks that [`Player::previous`] can go back to.
const HISTORY: usize = 50;
/// A lost voice connection is not replaced more often than this.
const REJOIN: Duration = Duration::from_secs(30);
/// Discord closes a voice connection with this when somebody has disconnected the bot, and tells the bot as well.
const DISCONNECTED: u16 = 4014;

/// What happens with a track that has played to its end. For [`Player::set_repeat`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Repeat {
    /// It is over, and the next one begins.
    #[default]
    Off,
    /// It begins again.
    One,
    /// It goes to the end of the queue.
    All,
}

/// Plays music in one guild. From [`Lavalink::join`] and [`Lavalink::player`]. Clones are the same.
///
/// While no server is connected, everything still works, and is heard once one is back.
#[derive(Clone)]
pub struct Player(Arc<Inner>);

struct Inner {
    lavalink: Lavalink,
    guild: GuildId,
    state: Mutex<State>,
    /// Held while the server is told something, so that it hears everything in order.
    order: AsyncMutex<()>,
    /// Changes when Discord says something about the voice connection.
    heard: watch::Sender<()>,
}

/// What the server does not know yet.
mod news {
    pub const TRACK: u8 = 1;
    pub const POSITION: u8 = 1 << 1;
    pub const PAUSE: u8 = 1 << 2;
    pub const VOLUME: u8 = 1 << 3;
    pub const FILTERS: u8 = 1 << 4;
    pub const VOICE: u8 = 1 << 5;
    pub const ALL: u8 = u8::MAX;
}

struct State {
    node: Arc<Connection>,
    /// Where the bot should be.
    channel: ChannelId,
    /// Where it is.
    is_in: Option<ChannelId>,
    is_joining: bool,
    /// When it last told Discord where it wants to be.
    asked: Option<Instant>,
    /// When it last replaced a voice connection.
    rejoined: Option<Instant>,
    session: Option<Secret>,
    voice: Option<VoiceServer>,
    current: Option<Track>,
    /// Counts the tracks that have begun. The server knows it too, because it does not send back `encoded` unchanged.
    turn: u64,
    queue: VecDeque<Track>,
    /// The latest is at the end.
    history: VecDeque<Track>,
    repeat: Repeat,
    is_paused: bool,
    volume: u16,
    filters: Filters,
    /// Where the track was, and when that was. Without a time, it does not move.
    position: Duration,
    measured: Option<Instant>,
    is_connected: bool,
    ping: Option<Duration>,
    /// Bits of `news`.
    news: u8,
    /// Since it was written down.
    has_changed: bool,
    has_ended: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct VoiceServer {
    endpoint: String,
    token: Secret,
}

/// What is left of a player after a restart.
#[derive(Serialize, Deserialize)]
pub(crate) struct Saved {
    pub at: Timestamp,
    node: String,
    channel: ChannelId,
    session: Option<Secret>,
    voice: Option<VoiceServer>,
    current: Option<Track>,
    turn: u64,
    queue: VecDeque<Track>,
    history: VecDeque<Track>,
    repeat: Repeat,
    is_paused: bool,
    volume: u16,
    filters: Map<String, Value>,
    #[serde(with = "crate::track::millis")]
    position: Duration,
}

/// What a server knows about a player.
#[derive(Deserialize)]
pub(crate) struct Server {
    track: Option<Turn>,
    state: Progress,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    #[serde(default)]
    user_data: Value,
}

enum Why {
    End,
    Skip,
    Failure,
}

fn turn_of(user_data: &Value) -> Option<u64> {
    user_data.get("turn")?.as_u64()
}

impl State {
    fn new(node: Arc<Connection>, channel: ChannelId) -> Self {
        Self {
            node,
            channel,
            is_in: None,
            is_joining: false,
            asked: None,
            rejoined: None,
            session: None,
            voice: None,
            current: None,
            turn: 0,
            queue: VecDeque::new(),
            history: VecDeque::new(),
            repeat: Repeat::Off,
            is_paused: false,
            volume: 100,
            filters: Filters::new(),
            position: Duration::ZERO,
            measured: None,
            is_connected: false,
            ping: None,
            news: 0,
            has_changed: true,
            has_ended: false,
        }
    }

    fn is_there(&self) -> bool {
        self.is_in == Some(self.channel) && self.session.is_some() && self.voice.is_some()
    }

    /// Lets [`Player::catch_up`] ask for a new connection, if this one is not new itself.
    fn lose_voice(&mut self) {
        let is_recent = self.rejoined.is_some_and(|rejoined| rejoined.elapsed() < REJOIN);
        if self.is_there() && !is_recent {
            (self.voice, self.is_in) = (None, None);
        }
    }

    fn position(&self) -> Duration {
        let moved = self.measured.filter(|_| !self.is_paused).map(|measured| measured.elapsed()).unwrap_or_default();
        let position = self.position + moved;
        match &self.current {
            Some(track) if !track.info.is_stream => position.min(track.info.length),
            Some(_) => position,
            None => Duration::ZERO,
        }
    }

    /// Lets the position stand still.
    fn freeze(&mut self) {
        self.position = self.position();
        self.measured = None;
        self.is_connected = false;
    }

    fn begin(&mut self, track: Option<Track>) {
        self.current = track;
        self.turn += 1;
        self.position = Duration::ZERO;
        self.measured = None;
        self.news |= news::TRACK;
        self.news &= !news::POSITION;
        if self.is_paused {
            self.is_paused = false;
            self.news |= news::PAUSE;
        }
    }

    /// Goes on with the next track. Returns whether there is one.
    fn step(&mut self, why: Why) -> bool {
        let Some(track) = self.current.take() else { return false };
        if matches!((&why, self.repeat), (Why::End, Repeat::One)) {
            self.begin(Some(track));
            return true;
        }
        if !matches!(why, Why::Failure) {
            if self.repeat == Repeat::All {
                self.queue.push_back(track.clone());
            }
            self.remember(track);
        }
        let next = self.queue.pop_front();
        self.begin(next);
        self.current.is_some()
    }

    fn remember(&mut self, track: Track) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(track);
    }

    /// Leaves out the tracks before this one.
    fn drop_before(&mut self, place: usize) {
        let skipped: Vec<_> = self.queue.drain(..place.min(self.queue.len())).collect();
        if self.repeat == Repeat::All {
            self.queue.extend(skipped);
        }
    }

    /// What the server has to know, in its own words.
    fn message(&self, news: u8) -> Value {
        let mut message = Map::new();
        let mut set = |bit, name: &str, value: Value| {
            if news & bit != 0 {
                message.insert(name.into(), value);
            }
        };
        let position = self.position().as_millis() as u64;
        match &self.current {
            Some(track) => {
                // Lavalink wants an object.
                set(
                    news::TRACK,
                    "track",
                    json!({ "encoded": track.encoded, "userData": { "turn": self.turn, "kido": track.user_data } }),
                );
                if track.info.is_seekable && position > 0 {
                    set(news::TRACK, "position", position.into());
                }
                set(news::POSITION, "position", position.into());
            }
            None => set(news::TRACK, "track", json!({ "encoded": null })),
        }
        set(news::PAUSE, "paused", self.is_paused.into());
        set(news::VOLUME, "volume", self.volume.into());
        set(news::FILTERS, "filters", Value::Object(self.filters.0.clone()));
        if let (Some(session), Some(VoiceServer { endpoint, token })) = (&self.session, &self.voice) {
            let channel = self.is_in.unwrap_or(self.channel).to_string();
            let voice = json!({
                "token": token.expose(),
                "endpoint": endpoint,
                "sessionId": session.expose(),
                "channelId": channel,
            });
            set(news::VOICE, "voice", voice);
        }
        Value::Object(message)
    }
}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = lock(&self.0.state);
        f.debug_struct("Player")
            .field("guild", &self.0.guild)
            .field("channel", &state.channel)
            .field("node", &state.node.node.name)
            .field("current", &state.current.as_ref().map(|track| &track.info.title))
            .field("queue", &state.queue.len())
            .finish()
    }
}

impl Player {
    pub(crate) fn new(lavalink: &Lavalink, guild: GuildId, channel: ChannelId, node: Arc<Connection>) -> Self {
        Self::with(lavalink, guild, State::new(node, channel))
    }

    fn with(lavalink: &Lavalink, guild: GuildId, state: State) -> Self {
        state.node.count(1);
        Self(Arc::new(Inner {
            lavalink: lavalink.clone(),
            guild,
            state: Mutex::new(state),
            order: AsyncMutex::default(),
            heard: watch::Sender::new(()),
        }))
    }

    /// Brings back a player that was there before the restart.
    pub(crate) fn restore(lavalink: &Lavalink, guild: GuildId, saved: Saved) -> Option<Self> {
        let nodes = &lavalink.0.nodes;
        let same = nodes.iter().find(|node| node.node.name == saved.node && !node.is_lost()).cloned();
        let node = same.or_else(|| lavalink.best_node(None)).or_else(|| nodes.first().cloned())?;
        let player = Self::with(
            lavalink,
            guild,
            State {
                is_in: saved.session.is_some().then_some(saved.channel),
                session: saved.session,
                voice: saved.voice,
                current: saved.current,
                turn: saved.turn,
                queue: saved.queue,
                history: saved.history,
                repeat: saved.repeat,
                is_paused: saved.is_paused,
                volume: saved.volume,
                filters: Filters(saved.filters),
                position: saved.position,
                ..State::new(node, saved.channel)
            },
        );
        lock(&lavalink.0.players).insert(guild, player.clone());
        Some(player)
    }

    pub(crate) fn saved(&self) -> Saved {
        let state = lock(&self.0.state);
        Saved {
            at: Timestamp::now(),
            node: state.node.node.name.clone(),
            channel: state.channel,
            session: state.session.clone(),
            voice: state.voice.clone(),
            current: state.current.clone(),
            turn: state.turn,
            queue: state.queue.clone(),
            history: state.history.clone(),
            repeat: state.repeat,
            is_paused: state.is_paused,
            volume: state.volume,
            filters: state.filters.0.clone(),
            position: state.position(),
        }
    }

    pub(crate) fn take_changed(&self) -> bool {
        std::mem::take(&mut lock(&self.0.state).has_changed)
    }

    pub(crate) fn server(&self) -> Arc<Connection> {
        lock(&self.0.state).node.clone()
    }

    pub(crate) fn freeze(&self) {
        lock(&self.0.state).freeze();
    }

    /// Its guild.
    pub fn guild(&self) -> GuildId {
        self.0.guild
    }

    /// The channel it plays in.
    pub fn channel(&self) -> ChannelId {
        lock(&self.0.state).channel
    }

    /// Name of the server it uses.
    pub fn node(&self) -> String {
        lock(&self.0.state).node.node.name.clone()
    }

    /// Whether it is over, because the bot has left the channel.
    pub fn has_ended(&self) -> bool {
        lock(&self.0.state).has_ended
    }

    /// Whether the server is connected to the channel.
    pub fn is_connected(&self) -> bool {
        lock(&self.0.state).is_connected
    }

    /// Time between the server and Discord, there and back. `None` until it is known.
    pub fn latency(&self) -> Option<Duration> {
        lock(&self.0.state).ping
    }

    /// What is playing.
    pub fn current(&self) -> Option<Track> {
        lock(&self.0.state).current.clone()
    }

    /// Where it is in the track.
    pub fn position(&self) -> Duration {
        lock(&self.0.state).position()
    }

    /// What comes after the current track.
    pub fn queue(&self) -> Vec<Track> {
        lock(&self.0.state).queue.iter().cloned().collect()
    }

    /// The last 50 tracks that have played, the latest first.
    pub fn history(&self) -> Vec<Track> {
        lock(&self.0.state).history.iter().rev().cloned().collect()
    }

    /// Changes it, and tells the server.
    async fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> Result<T, LavalinkError> {
        let result = {
            let mut state = lock(&self.0.state);
            state.has_changed = true;
            change(&mut state)
        };
        self.sync().await?;
        Ok(result)
    }

    /// Adds a track to the end of the queue. It begins at once if nothing else plays.
    pub async fn play(&self, track: Track) -> Result<(), LavalinkError> {
        self.play_all([track]).await
    }

    /// Adds several tracks, such as those of a playlist.
    pub async fn play_all(&self, tracks: impl IntoIterator<Item = Track>) -> Result<(), LavalinkError> {
        self.change(|state| {
            state.queue.extend(tracks);
            if state.current.is_none() && !state.queue.is_empty() {
                let next = state.queue.pop_front();
                state.begin(next);
            }
        })
        .await
    }

    /// Adds a track to the front of the queue.
    pub async fn play_next(&self, track: Track) -> Result<(), LavalinkError> {
        self.change(|state| {
            if state.current.is_none() {
                state.begin(Some(track));
            } else {
                state.queue.push_front(track);
            }
        })
        .await
    }

    /// Goes on with the next track.
    pub async fn skip(&self) -> Result<(), LavalinkError> {
        self.skip_to(0).await
    }

    /// Goes on with a track of [`Player::queue`], of which the first is 0. Those before it are left out.
    pub async fn skip_to(&self, place: usize) -> Result<(), LavalinkError> {
        let is_empty = self
            .change(|state| {
                let had_one = state.current.is_some();
                state.drop_before(place);
                !state.step(Why::Skip) && had_one
            })
            .await?;
        if is_empty {
            self.emit(EventKind::QueueEnded);
        }
        Ok(())
    }

    /// Goes back to the track before this one. This one comes after it again. Returns whether there is one.
    pub async fn previous(&self) -> Result<bool, LavalinkError> {
        self.change(|state| {
            let Some(track) = state.history.pop_back() else { return false };
            if state.repeat == Repeat::All && state.queue.back() == Some(&track) {
                state.queue.pop_back();
            }
            if let Some(current) = state.current.take() {
                state.queue.push_front(current);
            }
            state.begin(Some(track));
            true
        })
        .await
    }

    /// Takes a track out of the queue, of which the first is 0.
    pub fn remove(&self, place: usize) -> Option<Track> {
        let mut state = lock(&self.0.state);
        state.has_changed = true;
        state.queue.remove(place)
    }

    /// Moves a track of the queue to another place.
    pub fn move_track(&self, from: usize, to: usize) {
        let mut state = lock(&self.0.state);
        if let Some(track) = state.queue.remove(from) {
            let to = to.min(state.queue.len());
            state.queue.insert(to, track);
            state.has_changed = true;
        }
    }

    /// Mixes the queue.
    pub fn shuffle(&self) {
        let mut state = lock(&self.0.state);
        fastrand::shuffle(state.queue.make_contiguous());
        state.has_changed = true;
    }

    /// Empties the queue. The current track plays on.
    pub fn clear(&self) {
        let mut state = lock(&self.0.state);
        state.queue.clear();
        state.has_changed = true;
    }

    /// Ends the current track and empties the queue. The bot stays in the channel.
    pub async fn stop(&self) -> Result<(), LavalinkError> {
        self.change(|state| {
            state.queue.clear();
            if let Some(track) = state.current.take() {
                state.remember(track);
                state.begin(None);
            }
        })
        .await
    }

    /// What happens with tracks that have played to their end.
    pub fn set_repeat(&self, repeat: Repeat) {
        let mut state = lock(&self.0.state);
        state.repeat = repeat;
        state.has_changed = true;
    }

    /// As set with [`Player::set_repeat`].
    pub fn repeat(&self) -> Repeat {
        lock(&self.0.state).repeat
    }

    /// Stops the sound until [`Player::resume`].
    pub async fn pause(&self) -> Result<(), LavalinkError> {
        self.set_paused(true).await
    }

    /// Goes on after [`Player::pause`].
    pub async fn resume(&self) -> Result<(), LavalinkError> {
        self.set_paused(false).await
    }

    async fn set_paused(&self, paused: bool) -> Result<(), LavalinkError> {
        self.change(|state| {
            if state.is_paused != paused {
                state.position = state.position();
                state.measured = state.measured.map(|_| Instant::now());
                state.is_paused = paused;
                state.news |= news::PAUSE;
            }
        })
        .await
    }

    /// Whether it was paused.
    pub fn is_paused(&self) -> bool {
        lock(&self.0.state).is_paused
    }

    /// Goes to another point in the track. Nothing happens if it cannot, such as in a live stream.
    pub async fn seek(&self, to: Duration) -> Result<(), LavalinkError> {
        self.change(|state| {
            if state.current.as_ref().is_some_and(|track| track.info.is_seekable) {
                state.position = to;
                state.measured = state.measured.map(|_| Instant::now());
                state.news |= news::POSITION;
            }
        })
        .await
    }

    /// Changes the volume. 1 is normal, and more than 1 distorts.
    pub async fn set_volume(&self, volume: f32) -> Result<(), LavalinkError> {
        self.change(|state| {
            state.volume = (volume.clamp(0.0, 10.0) * 100.0).round() as u16;
            state.news |= news::VOLUME;
        })
        .await
    }

    /// As set with [`Player::set_volume`].
    pub fn volume(&self) -> f32 {
        f32::from(lock(&self.0.state).volume) / 100.0
    }

    /// Changes how everything sounds from now on. [`Filters::new`] takes all filters away again.
    pub async fn set_filters(&self, filters: Filters) -> Result<(), LavalinkError> {
        self.change(|state| {
            state.filters = filters;
            state.news |= news::FILTERS;
        })
        .await
    }

    /// As set with [`Player::set_filters`].
    pub fn filters(&self) -> Filters {
        lock(&self.0.state).filters.clone()
    }

    /// The words of the current track, if somebody has them. The server needs the plugin
    /// [LavaLyrics](https://github.com/topi314/LavaLyrics) and a source with lyrics.
    pub async fn lyrics(&self) -> Result<Option<Lyrics>, LavalinkError> {
        let (node, track) = {
            let state = lock(&self.0.state);
            (state.node.clone(), state.current.clone())
        };
        let Some(track) = track else { return Ok(None) };
        let path = format!("/v4/lyrics?track={}", crate::rest::encode(&track.encoded));
        let answer = node.rest.send(Method::GET, &path, None).await?;
        serde_json::from_value(answer).map_err(|error| LavalinkError::Load(error.to_string()))
    }

    /// Goes on at another server, which has this name. Returns whether there is one.
    pub async fn move_to(&self, node: &str) -> bool {
        let found = self.0.lavalink.0.nodes.iter().find(|other| other.node.name == node && other.is_up()).cloned();
        let Some(other) = found else { return false };
        if !Arc::ptr_eq(&other, &self.server()) {
            self.change_server(other).await;
        }
        true
    }

    /// Leaves the channel. The player is over then.
    pub async fn leave(&self) -> Result<(), LavalinkError> {
        self.end();
        self.destroy().await;
        self.say_where(None).await
    }

    fn emit(&self, kind: EventKind) {
        self.0.lavalink.emit(self, kind);
    }

    /// Ends the player here. The server does not know yet.
    pub(crate) fn end(&self) {
        {
            let mut state = lock(&self.0.state);
            if std::mem::replace(&mut state.has_ended, true) {
                return;
            }
            state.freeze();
            state.node.count(-1);
        }
        let all = &self.0.lavalink.0;
        let mut players = lock(&all.players);
        if players.get(&self.0.guild).is_some_and(|player| Arc::ptr_eq(&player.0, &self.0)) {
            players.remove(&self.0.guild);
        }
        drop(players);
        lock(&all.gone).push(self.0.guild);
        self.emit(EventKind::Ended);
    }

    pub(crate) async fn destroy(&self) {
        let _order = self.0.order.lock().await;
        self.server().forget(self.0.guild).await;
    }

    async fn say_where(&self, channel: Option<ChannelId>) -> Result<(), LavalinkError> {
        lock(&self.0.state).asked = Some(Instant::now());
        // A bot that hears nothing saves the server work.
        let mut state = UpdateVoiceState::leave(self.0.guild);
        (state.channel_id, state.self_deaf) = (channel, true);
        self.0.lavalink.update_voice_state(state).await
    }

    /// Goes to a channel and waits until the bot is there.
    pub(crate) async fn join(&self, channel: ChannelId) -> Result<(), LavalinkError> {
        {
            let mut state = lock(&self.0.state);
            state.channel = channel;
            if state.is_there() {
                return Ok(());
            }
            state.is_joining = true;
            state.has_changed = true;
        }
        let mut heard = self.0.heard.subscribe();
        let work = async {
            self.say_where(Some(channel)).await?;
            let arrived = heard.wait_for(|()| lock(&self.0.state).is_there());
            timeout(PATIENCE, arrived)
                .await
                .map_err(|_| LavalinkError::NoAnswer)?
                .map_err(|_| LavalinkError::NoAnswer)?;
            Ok(())
        };
        let result: Result<(), LavalinkError> = work.await;
        {
            let mut state = lock(&self.0.state);
            state.is_joining = false;
            if let (Err(_), Some(still)) = (&result, state.is_in) {
                state.channel = still;
            }
        }
        result?;
        self.sync().await
    }

    /// Asks Discord for a new voice connection.
    pub(crate) async fn join_again(&self) {
        let channel = {
            let mut state = lock(&self.0.state);
            (state.session, state.voice, state.is_in) = (None, None, None);
            state.rejoined = Some(Instant::now());
            state.channel
        };
        if let Err(error) = self.say_where(Some(channel)).await {
            tracing::warn!(guild = %self.0.guild, %error, "cannot go back into the voice channel");
        }
    }

    /// Whether to ask for a voice connection, now that the shard was connected at this time.
    pub(crate) fn needs_voice(&self, is_new: bool, at: Instant) -> bool {
        let state = lock(&self.0.state);
        // What was asked before waits until the shard is connected.
        let is_waiting = state.is_joining && state.session.is_none();
        let has_asked = is_waiting || state.asked.is_some_and(|asked| asked >= at);
        !has_asked && (is_new || !state.is_there())
    }

    /// Discord says where the bot is. [`Player::catch_up`] has to follow.
    pub(crate) fn hear_state(&self, channel: Option<ChannelId>, session: Secret) {
        let Some(channel) = channel else {
            // An older connection does not matter anymore.
            if lock(&self.0.state).session.as_ref() == Some(&session) {
                self.end();
            }
            return;
        };
        {
            let mut state = lock(&self.0.state);
            if state.is_in != Some(channel) || state.session.as_ref() != Some(&session) {
                state.news |= news::VOICE;
                state.has_changed = true;
            }
            (state.is_in, state.session) = (Some(channel), Some(session));
            if !state.is_joining {
                state.channel = channel;
            }
        }
        self.0.heard.send_replace(());
    }

    /// Discord says which voice server to use. Without an address, there will be another one soon.
    /// [`Player::catch_up`] has to follow.
    pub(crate) fn hear_server(&self, endpoint: Option<String>, token: Secret) {
        {
            let mut state = lock(&self.0.state);
            state.voice = endpoint.map(|endpoint| VoiceServer { endpoint, token });
            state.news |= news::VOICE;
            state.has_changed = true;
        }
        self.0.heard.send_replace(());
    }

    pub(crate) fn hear_progress(&self, progress: Progress) {
        let mut state = lock(&self.0.state);
        state.is_connected = progress.connected;
        state.ping = u64::try_from(progress.ping).ok().map(Duration::from_millis);
        // What is on its way to the server is newer.
        if state.current.is_some() && state.news & (news::TRACK | news::POSITION) == 0 {
            state.position = progress.position;
            state.measured = progress.connected.then(Instant::now);
        }
    }

    /// The server says that something has happened. [`Player::catch_up`] has to follow.
    pub(crate) fn hear_event(&self, event: PlayerEvent) {
        let Some(mut track) = event.track else {
            if event.kind == "WebSocketClosedEvent" {
                tracing::info!(guild = %self.0.guild, code = event.code, "Discord closed a voice connection");
                let mut state = lock(&self.0.state);
                state.is_connected = false;
                if event.code != Some(DISCONNECTED) {
                    state.lose_voice();
                }
            }
            return;
        };
        let mut state = lock(&self.0.state);
        let is_current = turn_of(&track.user_data) == Some(state.turn) && state.news & news::TRACK == 0;
        track.user_data = track.user_data.get_mut("kido").map(Value::take).unwrap_or_default();
        if let Some(current) = state.current.clone().filter(|_| is_current) {
            track = current;
        }
        let why = match (event.kind.as_str(), event.reason.as_deref()) {
            ("TrackEndEvent", Some("finished")) => Some(Why::End),
            ("TrackEndEvent", Some("loadFailed")) | ("TrackStuckEvent", _) => Some(Why::Failure),
            _ => None,
        };
        let has_next = why.filter(|_| is_current && state.current.is_some()).map(|why| {
            state.has_changed = true;
            state.step(why)
        });
        if event.kind == "TrackStartEvent" && is_current && state.measured.is_none() {
            state.measured = Some(Instant::now());
        }
        drop(state);
        match event.kind.as_str() {
            "TrackStartEvent" => self.emit(EventKind::TrackStarted(track)),
            // An exception came before.
            "TrackEndEvent" if event.reason.as_deref() != Some("loadFailed") => self.emit(EventKind::TrackEnded(track)),
            "TrackExceptionEvent" => {
                let reason = event.exception.map_or_else(|| "no reason was given".into(), |exception| exception.text());
                self.emit(EventKind::TrackFailed { track, reason });
            }
            "TrackStuckEvent" => {
                self.emit(EventKind::TrackFailed { track, reason: "no more sound came from it".into() });
            }
            _ => {}
        }
        if has_next == Some(false) {
            self.emit(EventKind::QueueEnded);
        }
    }

    /// Tells the server what it does not know yet.
    pub(crate) async fn catch_up(&self) {
        if self.has_ended() {
            return self.destroy().await;
        }
        if let Err(error) = self.sync().await {
            tracing::warn!(guild = %self.0.guild, %error, "cannot change a Lavalink player");
        }
    }

    /// The server has to hear everything again. [`Player::catch_up`] has to follow.
    pub(crate) fn repeat_all(&self) {
        lock(&self.0.state).news = news::ALL;
    }

    /// Finds out what has happened at a server that has gone on without the bot.
    pub(crate) async fn compare(&self) {
        let order = self.0.order.lock().await;
        let (node, turn) = {
            let state = lock(&self.0.state);
            (state.node.clone(), state.turn)
        };
        let answer = node.look(self.0.guild).await;
        let has_next = {
            let mut state = lock(&self.0.state);
            match answer {
                Ok(Some(_)) if state.turn != turn || state.news & news::TRACK != 0 => None,
                Ok(Some(Server { track: Some(Turn { user_data }), state: progress })) => {
                    // The bot may have crashed before it wrote down the last ones.
                    let ahead = turn_of(&user_data).and_then(|there| there.checked_sub(turn));
                    for _ in 0..ahead.filter(|ahead| *ahead <= HISTORY as u64).unwrap_or_default() {
                        state.step(Why::End);
                    }
                    if ahead.is_some() && ahead == Some(state.turn - turn) && state.current.is_some() {
                        state.news &= !news::TRACK;
                        state.position = progress.position;
                        state.measured = Some(Instant::now());
                        state.is_connected = progress.connected;
                    } else {
                        state.news |= news::TRACK;
                    }
                    None
                }
                // It was over before the bot was back.
                Ok(Some(Server { track: None, .. })) => state.current.is_some().then(|| state.step(Why::End)),
                Ok(None) => {
                    state.news = news::ALL;
                    None
                }
                Err(error) => {
                    tracing::warn!(guild = %self.0.guild, %error, "cannot read a Lavalink player");
                    None
                }
            }
        };
        drop(order);
        if has_next == Some(false) {
            self.emit(EventKind::QueueEnded);
        }
        self.catch_up().await;
    }

    /// Goes on at another server.
    pub(crate) async fn change_server(&self, new: Arc<Connection>) {
        let order = self.0.order.lock().await;
        let old = {
            let mut state = lock(&self.0.state);
            if state.has_ended {
                return;
            }
            state.freeze();
            state.news = news::ALL;
            state.has_changed = true;
            new.count(1);
            std::mem::replace(&mut state.node, new.clone())
        };
        old.count(-1);
        old.forget(self.0.guild).await;
        drop(order);
        self.catch_up().await;
        self.emit(EventKind::Moved { node: new.node.name.clone() });
    }

    /// Sends what the server does not know yet. Without a server, that happens when one is there.
    async fn sync(&self) -> Result<(), LavalinkError> {
        let result = self.send().await;
        let has_lost_voice = {
            let mut state = lock(&self.0.state);
            let has_lost = !state.has_ended && !state.is_joining && state.session.is_some() && state.is_in.is_none();
            has_lost.then(|| state.session = None).is_some()
        };
        if has_lost_voice {
            // Discord only makes a new connection for a bot that is not in the channel.
            let _ = self.say_where(None).await;
            self.join_again().await;
        }
        result
    }

    async fn send(&self) -> Result<(), LavalinkError> {
        let _order = self.0.order.lock().await;
        let mut result = Ok(());
        loop {
            let (path, news, message) = {
                let mut state = lock(&self.0.state);
                if state.has_ended || state.news == 0 || !state.node.is_up() {
                    return result;
                }
                let Some(path) = state.node.player_path(self.0.guild) else { return result };
                let news = std::mem::take(&mut state.news);
                (path, news, state.message(news))
            };
            if message.as_object().is_none_or(Map::is_empty) {
                continue;
            }
            let node = self.server();
            let Err(error) = node.rest.send(Method::PATCH, &path, Some(message)).await else { return result };
            let mut state = lock(&self.0.state);
            let is_mistake = matches!(error, LavalinkError::Refused { status: 400, .. });
            if news & news::VOICE != 0 && matches!(error, LavalinkError::Refused { status: 500.., .. }) {
                // It cannot reach Discord's voice server. The rest does not depend on that.
                state.news |= news & !news::VOICE;
                state.lose_voice();
            } else if !is_mistake {
                // The server hears it with the next change, or when it is back.
                state.news |= news;
                return Err(error);
            } else if news & news::FILTERS != 0 {
                state.filters = Filters::new();
                state.news |= news & !news::FILTERS;
            } else if news & news::TRACK != 0 {
                let failed = state.current.clone();
                let has_next = state.step(Why::Failure);
                state.news |= news & !news::TRACK;
                drop(state);
                if let Some(track) = failed {
                    self.emit(EventKind::TrackFailed { track, reason: error.to_string() });
                }
                if !has_next {
                    self.emit(EventKind::QueueEnded);
                }
            }
            result = Err(error);
        }
    }
}

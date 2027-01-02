use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use tokio::time::timeout;

use super::dave::Keys;
use super::listen::Ears;
use super::player::{Player, Track};
use super::udp::Sealer;
use super::{VoiceError, lock};
use crate::http::Http;
use crate::model::{ChannelId, GuildId, Secret, UserId};

/// How long [`Call::join`] waits in all.
const PATIENCE: Duration = Duration::from_secs(30);
const EVENT_QUEUE: usize = 64;

/// The bot in a voice channel. Clones are the same call.
///
/// The call goes on when every handle is dropped. [`Call::leave`] ends it, and so does the end of the bot.
#[derive(Clone)]
pub struct Call(pub(super) Arc<Shared>);

/// What the parts of a call share: its handles, the connection, and whatever sends and receives sound.
pub(super) struct Shared {
    pub guild: GuildId,
    pub http: Http,
    pub wants: watch::Sender<Wants>,
    pub signals: watch::Sender<Signals>,
    pub status: watch::Sender<Status>,
    pub events: broadcast::Sender<CallEvent>,
    pub keys: Arc<Keys>,
    /// Where to send sound, while there is a connection.
    pub output: Mutex<Option<Output>>,
    pub player: Arc<Player>,
    pub alone: watch::Sender<Alone>,
    /// Where sound of others goes, while somebody listens.
    pub ears: Mutex<Option<Ears>>,
    pub users: Mutex<Users>,
    pub code: Mutex<Option<String>>,
    /// In microseconds, 0 before the first measurement.
    pub latency: AtomicU64,
}

/// What the bot wants from Discord.
#[derive(Clone, Debug)]
pub(super) struct Wants {
    pub channel: ChannelId,
    /// Goes up each time that somebody asks for a channel.
    pub asked: u32,
    pub speaking: bool,
    pub listening: bool,
    pub leave: bool,
}

/// Whether nobody else is in the channel, and what to do about it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Alone {
    pub since: Option<Instant>,
    pub leave_after: Option<Duration>,
}

/// What the main gateway says about this call.
#[derive(Clone, Debug, Default)]
pub(super) struct Signals {
    pub channel: Option<ChannelId>,
    pub session: Option<Secret>,
    /// Address and token of the voice server.
    pub server: Option<(String, Secret)>,
    /// Goes up with each voice server.
    pub servers: u32,
    /// Goes up when the bot has a new session on the main gateway, which ends its calls.
    pub restarts: u32,
}

#[derive(Clone, Debug)]
pub(super) enum Status {
    Connecting,
    Connected(ChannelId),
    Ended(VoiceError),
}

pub(super) struct Output {
    pub socket: UdpSocket,
    pub sealer: Sealer,
    /// Discord knows that sound is coming.
    pub announced: bool,
    pub since: Instant,
}

/// Who is in the call besides the bot.
#[derive(Default)]
pub(super) struct Users {
    pub present: BTreeSet<UserId>,
    /// Whose sound has which source number.
    pub sources: HashMap<u32, UserId>,
}

impl Shared {
    /// Somebody came or left.
    pub fn count(&self) {
        let is_alone = lock(&self.users).present.is_empty();
        self.player.change(|queue| queue.is_alone = is_alone);
        self.alone.send_modify(|alone| alone.since = is_alone.then(|| alone.since.unwrap_or_else(Instant::now)));
    }

    /// Waits until the bot has been alone for too long.
    pub async fn lonely(&self) {
        let mut alone = self.alone.subscribe();
        loop {
            let Alone { since, leave_after } = *alone.borrow_and_update();
            let until = since.zip(leave_after).and_then(|(since, after)| since.checked_add(after));
            tokio::select! {
                changed = alone.changed() => if changed.is_err() { return },
                () = async {
                    match until {
                        Some(until) => tokio::time::sleep_until(until.into()).await,
                        None => std::future::pending().await,
                    }
                } => return,
            }
        }
    }
}

/// Something that happened in a call.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum CallEvent {
    /// The bot is in a channel, for the first time or after a move.
    Connected(ChannelId),
    /// The connection was lost. Kido is making a new one.
    Reconnecting,
    /// Somebody is in the channel. Comes for everybody who was there before the bot too.
    Joined(UserId),
    /// Somebody left the channel.
    Left(UserId),
    /// It is the turn of a track.
    TrackStarted(Track),
    /// A track is over. [`Track::ended`] knows if there was an error.
    TrackEnded(Track),
    /// The call is over. No event comes after this one.
    Ended(VoiceError),
}

/// Follows what happens in a call. From [`Call::events`].
#[derive(Debug)]
pub struct CallEvents(Option<broadcast::Receiver<CallEvent>>);

impl CallEvents {
    /// The next event, or `None` after the end of the call. Whoever reads far too slowly misses the oldest.
    pub async fn next(&mut self) -> Option<CallEvent> {
        loop {
            match self.0.as_mut()?.recv().await {
                Ok(event) => {
                    if matches!(event, CallEvent::Ended(_)) {
                        self.0 = None;
                    }
                    return Some(event);
                }
                Err(broadcast::error::RecvError::Lagged(missed)) => tracing::warn!(missed, "missed events of a call"),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call").field("guild", &self.guild()).field("channel", &self.channel()).finish_non_exhaustive()
    }
}

impl Call {
    pub(super) fn new(guild: GuildId, channel: ChannelId, http: Http) -> Self {
        let wants = Wants { channel, asked: 0, speaking: false, listening: false, leave: false };
        Self(Arc::new(Shared {
            guild,
            http,
            wants: watch::Sender::new(wants),
            signals: watch::Sender::default(),
            status: watch::Sender::new(Status::Connecting),
            events: broadcast::Sender::new(EVENT_QUEUE),
            keys: Arc::default(),
            output: Mutex::default(),
            player: Player::new(Handle::current()),
            alone: watch::Sender::default(),
            ears: Mutex::default(),
            users: Mutex::default(),
            code: Mutex::default(),
            latency: AtomicU64::new(0),
        }))
    }

    /// The guild.
    pub fn guild(&self) -> GuildId {
        self.0.guild
    }

    /// The channel that the bot is in. `None` while there is no connection.
    pub fn channel(&self) -> Option<ChannelId> {
        match *self.0.status.borrow() {
            Status::Connected(channel) => Some(channel),
            _ => None,
        }
    }

    /// Whether the call is over.
    pub fn has_ended(&self) -> bool {
        matches!(*self.0.status.borrow(), Status::Ended(_))
    }

    /// Who is in the channel besides the bot.
    pub fn users(&self) -> Vec<UserId> {
        lock(&self.0.users).present.iter().copied().collect()
    }

    /// How long Discord's voice server takes to answer.
    pub fn latency(&self) -> Option<Duration> {
        let micros = self.0.latency.load(Ordering::Relaxed);
        (micros > 0).then(|| Duration::from_micros(micros))
    }

    /// Thirty digits that Discord also shows to users, under the lock in the voice channel. If they are the same,
    /// nobody in between can listen. They change whenever somebody joins or leaves.
    ///
    /// `None` while the bot is alone, and in calls without end-to-end encryption.
    pub fn verification_code(&self) -> Option<String> {
        lock(&self.0.code).clone()
    }

    /// Follows what happens from now on.
    pub fn events(&self) -> CallEvents {
        let events = self.0.events.subscribe();
        // The last event of a call that has ended came before.
        CallEvents((!self.has_ended()).then_some(events))
    }

    /// Goes to another channel of the same guild. What is playing goes on there.
    pub async fn join(&self, channel: impl Into<ChannelId>) -> Result<(), VoiceError> {
        let channel = channel.into();
        if self.channel() == Some(channel) {
            return Ok(());
        }
        self.0.wants.send_modify(|wants| {
            wants.channel = channel;
            wants.asked += 1;
        });
        self.arrival(channel).await
    }

    pub(super) async fn arrival(&self, wanted: ChannelId) -> Result<(), VoiceError> {
        let mut status = self.0.status.subscribe();
        let arrived = status.wait_for(|status| match status {
            Status::Connecting => false,
            Status::Connected(channel) => *channel == wanted,
            Status::Ended(_) => true,
        });
        match timeout(PATIENCE, arrived).await {
            Ok(Ok(status)) => match &*status {
                Status::Ended(error) => Err(error.clone()),
                _ => Ok(()),
            },
            _ => Err(VoiceError::NoAnswer),
        }
    }

    /// Leaves the channel and ends the call.
    pub async fn leave(&self) {
        self.0.wants.send_modify(|wants| wants.leave = true);
        self.ended().await;
    }

    /// Waits for the end of the call and says why it came.
    pub async fn ended(&self) -> VoiceError {
        let mut status = self.0.status.subscribe();
        match status.wait_for(|status| matches!(status, Status::Ended(_))).await.as_deref() {
            Ok(Status::Ended(error)) => error.clone(),
            // The sender lives as long as this handle.
            _ => VoiceError::Left,
        }
    }
}

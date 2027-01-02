//! Keeps one call connected, from joining to leaving.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout, timeout_at};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

use super::call::{Call, CallEvent, Output, Shared, Signals, Status, Wants};
use super::listen::Packet;
use super::protocol::{self, Incoming, Outgoing};
use super::udp::{self, Mode, Opener, Sealer};
use super::{VoiceError, dave, lock};
use crate::gateway::{self, ShardStatus, Shards, UpdateVoiceState};
use crate::model::{ChannelId, Secret, UserId};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long Discord may take for an answer.
const ANSWER: Duration = Duration::from_secs(10);
/// How long a new voice server may take to be announced after the old one hung up.
const GRACE: Duration = Duration::from_secs(5);
/// How long a voice connection may take from the first message until sound can flow.
const SETUP: Duration = Duration::from_secs(15);
/// A session that lasted this long was fine, whatever ended it.
const HEALTHY: Duration = Duration::from_secs(60);
/// New sessions in a row before giving up.
const MOST_SESSIONS: u32 = 5;
/// Attempts to continue a session before starting a new one.
const MOST_RESUMES: u32 = 3;
/// Routers forget a UDP connection that is silent for long.
const KEEP_ALIVE: Duration = Duration::from_secs(5);
/// No message of the voice gateway comes close to this.
const LARGEST_MESSAGE: usize = 1 << 20;

/// What it takes to connect to a voice server.
struct Credentials {
    channel: ChannelId,
    session: Secret,
    endpoint: String,
    token: Secret,
    /// Of the signals that this came from.
    server: u32,
    restarts: u32,
}

/// Why a voice session ended.
enum End {
    /// Discord has another voice server for this call.
    Moved,
    /// Discord hung up. It may announce a new server next.
    HungUp,
    /// The bot is no longer in a channel.
    Disconnected,
    /// Only a new session can help.
    Lost(String),
    /// Nothing can help.
    Refused(u16),
}

/// Why one connection of a session ended.
enum Closed {
    End(End),
    /// The session may still be there.
    Resume(String),
}

/// What stays the same while a session is resumed.
struct Session {
    dave: dave::Session,
    /// Number of the last message that arrived.
    last: Option<u16>,
    setup: Setup,
    /// What Discord was told.
    speaking: bool,
    listening: Option<bool>,
    /// Receives sound. Ends with the session.
    receiver: JoinSet<()>,
}

/// How far a session has come.
enum Setup {
    New,
    /// Has a connection for sound, and waits for the key.
    Chosen {
        socket: UdpSocket,
        mode: Mode,
        ssrc: u32,
    },
    Done {
        ssrc: u32,
    },
}

pub(super) struct Driver {
    shared: Arc<Shared>,
    shards: Shards,
    user: UserId,
    tls: Connector,
    wants: watch::Receiver<Wants>,
    signals: watch::Receiver<Signals>,
    /// The last wish for a channel that was passed on.
    asked: u32,
    /// Where the bot is, or should be.
    channel: ChannelId,
    listening: bool,
    /// Whether a connection was ever made.
    arrived: bool,
}

impl Driver {
    pub fn new(call: Call, shards: Shards, user: UserId) -> Self {
        let shared = call.0;
        let (wants, signals) = (shared.wants.subscribe(), shared.signals.subscribe());
        let channel = wants.borrow().channel;
        let tls = gateway::tls();
        Self { shared, shards, user, tls, wants, signals, asked: 0, channel, listening: false, arrived: false }
    }

    pub async fn run(mut self) {
        let (mut wants, shared) = (self.wants.clone(), self.shared.clone());
        let error = tokio::select! {
            biased;
            _ = wants.wait_for(|wants| wants.leave) => VoiceError::Left,
            () = shared.lonely() => VoiceError::Left,
            error = self.drive() => error,
        };
        if !matches!(error, VoiceError::Disconnected) {
            // The bot may be shutting down, which ends the call as well.
            let _ = timeout(GRACE, self.shards.update_voice_state(UpdateVoiceState::leave(self.shared.guild))).await;
        }
        tracing::debug!(guild = %self.shared.guild, "a voice call ended: {error}");
        self.end(error);
    }

    /// Ends everything that belongs to the call.
    fn end(&self, error: VoiceError) {
        *lock(&self.shared.output) = None;
        *lock(&self.shared.ears) = None;
        self.shared.player.close();
        self.shared.status.send_replace(Status::Ended(error.clone()));
        let _ = self.shared.events.send(CallEvent::Ended(error));
    }

    async fn drive(&mut self) -> VoiceError {
        let (mut used, mut failures, mut patience) = (0, 0, ANSWER);
        // New sessions on the main gateway, each of which takes the bot out of the channel.
        let mut restarts = self.signals.borrow().restarts;
        if let Err(error) = self.ask().await {
            return error.into();
        }
        loop {
            let end = match self.credentials(used, restarts, patience).await {
                Some(credentials) => {
                    used = credentials.server;
                    restarts = credentials.restarts;
                    let began = Instant::now();
                    let end = self.session(&credentials).await;
                    if began.elapsed() >= HEALTHY {
                        failures = 0;
                    }
                    end
                }
                None if !self.arrived => return VoiceError::NoAnswer,
                None if self.signals.borrow().restarts != restarts => {
                    End::Lost("the bot has a new session on the main gateway".into())
                }
                None if patience == GRACE && self.is_connected() => End::Disconnected,
                None => End::Lost("Discord did not name a voice server".into()),
            };
            *lock(&self.shared.output) = None;
            *lock(&self.shared.code) = None;
            if self.shared.status.send_replace(Status::Connecting).is_connected() && !matches!(end, End::Disconnected) {
                let _ = self.shared.events.send(CallEvent::Reconnecting);
            }
            patience = ANSWER;
            match end {
                End::Moved => {}
                End::HungUp => patience = GRACE,
                End::Disconnected => return VoiceError::Disconnected,
                End::Refused(code) => return VoiceError::Refused(code),
                End::Lost(reason) => {
                    failures += 1;
                    if failures >= if self.arrived { MOST_SESSIONS } else { 2 } {
                        return VoiceError::Connection(reason);
                    }
                    let delay = Duration::from_secs(1 << failures).mul_f64(0.5 + fastrand::f64() / 2.0);
                    tracing::warn!(guild = %self.shared.guild, ?delay, "joining a voice channel again: {reason}");
                    sleep(delay).await;
                    if let Err(error) = self.rejoin().await {
                        return error.into();
                    }
                    (used, restarts) = {
                        let signals = self.signals.borrow();
                        (signals.servers, signals.restarts)
                    };
                    if let Err(error) = self.ask().await {
                        return error.into();
                    }
                }
            }
        }
    }

    /// Whether the main gateway would tell if something happened.
    fn is_connected(&self) -> bool {
        let shard = self.shards.get(self.shards.of_guild(self.shared.guild));
        shard.is_some_and(|shard| shard.status == ShardStatus::Connected)
    }

    /// Asks Discord to put the bot where it is wanted.
    async fn ask(&mut self) -> Result<(), gateway::GatewayError> {
        let wants = self.wants.borrow().clone();
        if wants.asked != self.asked {
            (self.asked, self.channel) = (wants.asked, wants.channel);
        }
        self.listening = wants.listening;
        let mut state = UpdateVoiceState::join(self.shared.guild, self.channel);
        state.self_deaf = !wants.listening;
        self.shards.update_voice_state(state).await
    }

    /// Leaves on the main gateway, because Discord only starts a new session for somebody who joins.
    async fn rejoin(&mut self) -> Result<(), gateway::GatewayError> {
        // Discord may have refused the last wish, so this is where the bot was.
        self.channel = self.signals.borrow().channel.unwrap_or(self.channel);
        self.shards.update_voice_state(UpdateVoiceState::leave(self.shared.guild)).await?;
        let _ = timeout(GRACE, self.signals.wait_for(|signals| signals.channel.is_none())).await;
        Ok(())
    }

    /// Waits for a voice server that comes after the last one. `None` if there is none, or if the bot has a new
    /// session on the main gateway.
    async fn credentials(&mut self, used: u32, restarts: u32, patience: Duration) -> Option<Credentials> {
        let deadline = Instant::now() + patience;
        loop {
            {
                let signals = self.signals.borrow_and_update();
                if signals.restarts != restarts && self.arrived {
                    return None;
                }
                if let Signals {
                    channel: Some(channel), session: Some(session), server: Some((endpoint, token)), ..
                } = &*signals
                    && signals.servers > used
                {
                    self.channel = *channel;
                    return Some(Credentials {
                        channel: *channel,
                        session: session.clone(),
                        endpoint: endpoint.clone(),
                        token: token.clone(),
                        server: signals.servers,
                        restarts: signals.restarts,
                    });
                }
            }
            tokio::select! {
                changed = self.signals.changed() => changed.ok()?,
                changed = self.wants.changed() => {
                    changed.ok()?;
                    if self.wants.borrow_and_update().asked != self.asked {
                        self.ask().await.ok()?;
                    }
                }
                () = sleep_until(deadline) => return None,
            }
        }
    }

    async fn session(&mut self, credentials: &Credentials) -> End {
        *lock(&self.shared.users) = Default::default();
        let dave = match dave::Session::new(credentials.channel, self.user, self.shared.keys.clone()) {
            Ok(dave) => dave,
            Err(error) => return End::Lost(error.to_string()),
        };
        let mut session =
            Session { dave, last: None, setup: Setup::New, speaking: false, listening: None, receiver: JoinSet::new() };
        let (mut resumes, mut resume) = (0, false);
        loop {
            let began = Instant::now();
            let reason = match self.connection(credentials, &mut session, resume).await {
                Closed::End(end) => return end,
                Closed::Resume(reason) => reason,
            };
            if began.elapsed() >= HEALTHY {
                resumes = 0;
            }
            resumes += 1;
            if !matches!(session.setup, Setup::Done { .. }) || resumes > MOST_RESUMES {
                return End::Lost(reason);
            }
            tracing::info!(guild = %self.shared.guild, "resuming a voice connection: {reason}");
            sleep(Duration::from_millis(500) * (resumes - 1)).await;
            resume = true;
        }
    }

    /// Notices what the main gateway said since the session began.
    fn overtaken(&self, credentials: &Credentials) -> Option<End> {
        let signals = self.signals.borrow();
        if signals.restarts != credentials.restarts {
            Some(End::Lost("the bot has a new session on the main gateway".into()))
        } else if signals.channel.is_none() {
            Some(End::Disconnected)
        } else if signals.servers != credentials.server || signals.channel != Some(credentials.channel) {
            Some(End::Moved)
        } else {
            None
        }
    }

    async fn connection(&mut self, credentials: &Credentials, session: &mut Session, resume: bool) -> Closed {
        let tls = self.tls.clone();
        let opening = open(&credentials.endpoint, &tls);
        tokio::pin!(opening);
        let opened = loop {
            tokio::select! {
                opened = &mut opening => break opened,
                // No need to wait for a server that is not the right one anymore.
                _ = self.signals.changed() => {
                    if let Some(end) = self.overtaken(credentials) {
                        return Closed::End(end);
                    }
                }
            }
        };
        let mut socket = match opened {
            Ok(socket) => socket,
            Err(error) => return Closed::Resume(error.to_string()),
        };
        let mut heartbeat = Heartbeat { every: None, next: Instant::now() + ANSWER, sent: None };
        let setup = Instant::now() + SETUP;
        let mut settled = false;
        loop {
            if let Some(end) = self.overtaken(credentials) {
                return Closed::End(end);
            }
            if settled && let Err(error) = self.tell(&mut socket, session).await {
                return error;
            }
            let message = tokio::select! {
                biased;
                // The sender of both lives in `self.shared`.
                _ = self.signals.changed() => continue,
                _ = self.wants.changed() => continue,
                () = sleep_until(setup), if !settled => return Closed::Resume("the voice server went silent".into()),
                () = sleep_until(heartbeat.next) => {
                    let Some(every) = heartbeat.every.filter(|_| heartbeat.sent.is_none()) else {
                        return Closed::Resume("the voice server stopped answering".into());
                    };
                    let now = Instant::now();
                    (heartbeat.next, heartbeat.sent) = (now + every, Some(now));
                    if let Err(error) = send(&mut socket, protocol::heartbeat(fastrand::u64(..1 << 53), session.last)).await {
                        return error;
                    }
                    continue;
                }
                message = socket.next() => message,
            };
            let read = match message {
                Some(Ok(Message::Text(text))) => protocol::read_text(&text),
                Some(Ok(Message::Binary(bytes))) => protocol::read_binary(&bytes),
                Some(Ok(Message::Close(frame))) => return closed(frame.map(|frame| frame.code.into())),
                Some(Ok(_)) => continue,
                Some(Err(error)) => return Closed::Resume(error.to_string()),
                None => return Closed::Resume("the connection ended".into()),
            };
            let (number, message) = match read {
                Ok(read) => read,
                Err(error) => {
                    tracing::warn!(guild = %self.shared.guild, "{error}");
                    continue;
                }
            };
            session.last = number.or(session.last);
            let answers = match message {
                Incoming::Hello { interval } => {
                    (heartbeat.every, heartbeat.next) = (Some(interval), Instant::now() + interval);
                    let Credentials { session: id, token, .. } = credentials;
                    vec![match resume {
                        true => protocol::resume(self.shared.guild, id.expose(), token, session.last),
                        false => protocol::identify(self.shared.guild, self.user, id.expose(), token),
                    }]
                }
                Incoming::HeartbeatAck => {
                    if let Some(sent) = heartbeat.sent.take() {
                        self.shared.latency.store((sent.elapsed().as_micros() as u64).max(1), Ordering::Relaxed);
                    }
                    continue;
                }
                Incoming::Resumed => {
                    settled = true;
                    // Whatever was said in the meantime may have been lost.
                    (session.speaking, session.listening) = (false, None);
                    continue;
                }
                Incoming::Ready { ssrc, ip, port, modes } if matches!(session.setup, Setup::New) => {
                    let Some(mode) = Mode::choose(&modes) else {
                        return Closed::End(End::Lost("Discord offers no encryption that Kido knows".into()));
                    };
                    let (sound, address) = match udp::connect(SocketAddr::new(ip, port), ssrc).await {
                        Ok(connected) => connected,
                        Err(error) => return Closed::End(End::Lost(error.to_string())),
                    };
                    session.setup = Setup::Chosen { socket: sound, mode, ssrc };
                    vec![protocol::select_protocol(address.ip(), address.port(), mode)]
                }
                Incoming::Session { mode, key, dave_version } => {
                    let setup = std::mem::replace(&mut session.setup, Setup::New);
                    let Setup::Chosen { socket: sound, mode, ssrc } = setup.only_with(&mode) else {
                        return Closed::End(End::Lost("Discord started the call in an unexpected way".into()));
                    };
                    let (sealer, opener) = (Sealer::new(mode, &key, ssrc), Opener::new(mode, &key));
                    let sender = match split(sound) {
                        Ok((sender, receiver)) => {
                            session.receiver.spawn(receive(receiver, opener, self.shared.clone()));
                            sender
                        }
                        Err(error) => return Closed::End(End::Lost(error.to_string())),
                    };
                    session.setup = Setup::Done { ssrc };
                    let answers = match session.dave.start(dave_version) {
                        Ok(answers) => answers,
                        Err(error) => return Closed::End(End::Lost(error.to_string())),
                    };
                    if dave_version == 0 {
                        tracing::warn!(guild = %self.shared.guild, "this call has no end-to-end encryption");
                    }
                    *lock(&self.shared.output) =
                        Some(Output { socket: sender, sealer, announced: false, since: std::time::Instant::now() });
                    settled = true;
                    self.arrived = true;
                    self.shared.count();
                    self.shared.status.send_replace(Status::Connected(credentials.channel));
                    let _ = self.shared.events.send(CallEvent::Connected(credentials.channel));
                    answers
                }
                Incoming::Speaking { user, ssrc } => {
                    lock(&self.shared.users).sources.insert(ssrc, user);
                    continue;
                }
                Incoming::Joined(users) => {
                    for user in users.into_iter().filter(|user| *user != self.user) {
                        session.dave.joined(user);
                        if lock(&self.shared.users).present.insert(user) {
                            let _ = self.shared.events.send(CallEvent::Joined(user));
                        }
                    }
                    self.shared.count();
                    continue;
                }
                Incoming::Left(user) => {
                    session.dave.left(user);
                    let was_there = {
                        let mut users = lock(&self.shared.users);
                        users.sources.retain(|_, source| *source != user);
                        users.present.remove(&user)
                    };
                    if let Some(ears) = &mut *lock(&self.shared.ears) {
                        ears.left(user);
                    }
                    if was_there {
                        self.shared.count();
                        let _ = self.shared.events.send(CallEvent::Left(user));
                    }
                    continue;
                }
                Incoming::Dave(message) => {
                    let answers = match session.dave.handle(message) {
                        Ok(answers) => answers,
                        Err(error) => return Closed::End(End::Lost(error.to_string())),
                    };
                    let code = session.dave.code();
                    *lock(&self.shared.code) = code;
                    answers
                }
                Incoming::Ready { .. } | Incoming::Other => continue,
            };
            for answer in answers {
                if let Err(error) = send(&mut socket, answer).await {
                    return error;
                }
            }
        }
    }

    /// Passes on what the bot wants, if Discord does not know yet.
    async fn tell(&mut self, socket: &mut Socket, session: &mut Session) -> Result<(), Closed> {
        let wants = self.wants.borrow_and_update().clone();
        if wants.asked != self.asked || wants.listening != self.listening {
            self.ask().await.map_err(|error| Closed::End(End::Lost(error.to_string())))?;
        }
        if session.listening != Some(wants.listening) {
            send(socket, protocol::want_sound(wants.listening)).await?;
            session.listening = Some(wants.listening);
        }
        let Setup::Done { ssrc } = session.setup else { return Ok(()) };
        if session.speaking != wants.speaking {
            send(socket, protocol::speaking(ssrc, wants.speaking)).await?;
            session.speaking = wants.speaking;
            if let Some(output) = &mut *lock(&self.shared.output) {
                output.announced = wants.speaking;
            }
        }
        Ok(())
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // The runtime ended before the bot was stopped.
        if !matches!(*self.shared.status.borrow(), Status::Ended(_)) {
            self.end(VoiceError::Left);
        }
    }
}

impl Status {
    fn is_connected(&self) -> bool {
        matches!(self, Self::Connected(_))
    }
}

impl Setup {
    /// Anything but the encryption that was chosen counts as nothing.
    fn only_with(self, name: &str) -> Self {
        match self {
            Self::Chosen { mode, .. } if mode.name() != name => Self::New,
            setup => setup,
        }
    }
}

struct Heartbeat {
    /// Unknown until the server says hello.
    every: Option<Duration>,
    next: Instant,
    /// When the last unanswered one was sent.
    sent: Option<Instant>,
}

async fn open(endpoint: &str, tls: &Connector) -> Result<Socket, SocketError> {
    let scheme = if endpoint.contains("://") { "" } else { "wss://" };
    let url = format!("{scheme}{endpoint}/?v=8");
    let config =
        WebSocketConfig::default().max_message_size(Some(LARGEST_MESSAGE)).max_frame_size(Some(LARGEST_MESSAGE));
    let connect = connect_async_tls_with_config(url, Some(config), true, Some(tls.clone()));
    let timed_out = || SocketError::Io(std::io::ErrorKind::TimedOut.into());
    Ok(timeout(ANSWER, connect).await.unwrap_or_else(|_| Err(timed_out()))?.0)
}

async fn send(socket: &mut Socket, message: Outgoing) -> Result<(), Closed> {
    let message = match message {
        Outgoing::Text(value) => Message::text(value.to_string()),
        Outgoing::Binary(bytes) => Message::binary(bytes),
    };
    match timeout_at(Instant::now() + ANSWER, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(Closed::Resume(error.to_string())),
        Err(_) => Err(Closed::Resume("nothing can be sent".into())),
    }
}

/// Discord's close codes for voice connections.
fn closed(code: Option<u16>) -> Closed {
    match code {
        Some(4014 | 4022) => Closed::End(End::HungUp),
        Some(code @ (4012 | 4016 | 4017 | 4020 | 4021)) => Closed::End(End::Refused(code)),
        Some(code @ (4001..=4006 | 4009 | 4011)) => {
            Closed::End(End::Lost(format!("Discord closed it with code {code}")))
        }
        Some(code) => Closed::Resume(format!("Discord closed it with code {code}")),
        None => Closed::Resume("Discord closed it".into()),
    }
}

/// Sound is sent from a thread of its own, which has no use for an asynchronous socket.
fn split(socket: UdpSocket) -> std::io::Result<(std::net::UdpSocket, UdpSocket)> {
    let socket = socket.into_std()?;
    Ok((socket.try_clone()?, UdpSocket::from_std(socket)?))
}

/// Passes on what somebody says, if anybody listens.
fn hear(shared: &Shared, packet: udp::Packet<'_>) {
    if lock(&shared.ears).is_none() {
        return;
    }
    let Some(user) = lock(&shared.users).sources.get(&packet.ssrc).copied() else { return };
    let Some(opus) = shared.keys.decrypt(user, packet.payload) else {
        tracing::trace!("a packet of sound cannot be decrypted");
        return;
    };
    if let Some(ears) = &mut *lock(&shared.ears) {
        let udp::Packet { ssrc, sequence, timestamp, .. } = packet;
        ears.hear(user, Packet { ssrc, sequence, timestamp, opus });
    }
}

/// Receives sound and keeps the connection open.
async fn receive(socket: UdpSocket, opener: Opener, shared: Arc<Shared>) {
    let mut packet = [0; udp::LARGEST];
    let mut ticks = interval(KEEP_ALIVE);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut count = 0u64;
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                // The WebSocket notices if the network is gone.
                let _ = socket.send(&count.to_be_bytes()).await;
                count += 1;
            }
            received = udp::receive(&socket, &mut packet) => match received {
                Ok(length) => {
                    if let Some(packet) = packet.get_mut(..length).and_then(|packet| opener.open(packet)) {
                        hear(&shared, packet);
                    }
                }
                Err(error) => {
                    tracing::debug!("could not receive sound: {error}");
                    // It is not known to get better at once.
                    sleep(Duration::from_millis(100)).await;
                }
            },
        }
    }
}

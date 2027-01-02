use std::collections::VecDeque;
use std::future::pending;
use std::pin::{Pin, pin};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, Sleep, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

use super::census::Count;
use super::director::Feed;
use super::envelope::Envelope;
use super::identify::IdentifyQueue;
use super::inflate::Inflater;
use super::session::{Machine, Phase, Session, Step};
use super::{GatewayCommand, GatewayError, Incoming, ShardStatus, Stats, Wanted};
use crate::model::event::EventKind;

/// Longest time to open a connection, and to wait for hello on it.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest time to wait for the other side when closing.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Discord disconnects a client after 120 payloads in 60 seconds. The rest is kept for heartbeats.
const MAX_COMMANDS: usize = 110;
const COMMAND_WINDOW: Duration = Duration::from_secs(60);
/// A connection that lasted this long was healthy, so the next one may start at once.
const HEALTHY: Duration = Duration::from_secs(60);
/// The same for a session that can be resumed, which costs none of the day's session starts.
const HEALTHY_SESSION: Duration = Duration::from_secs(10);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Longest time to wait for a new session or for room for the last event before a shard is handed over.
const HAND_OVER: Duration = Duration::from_secs(5);

/// Tells Discord to keep the session, unlike 1000 and 1001.
const KEEP_SESSION: u16 = 4000;
const NORMAL: u16 = 1000;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(crate) fn tls() -> Connector {
    #[allow(deprecated, reason = "same choice as for REST requests")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect::<rustls::RootCertStore>())
        .with_no_client_auth();
    Connector::Rustls(Arc::new(config))
}

pub(super) struct Runner {
    pub id: u32,
    pub machine: Machine,
    pub url: Arc<str>,
    pub tls: Connector,
    pub queue: Arc<IdentifyQueue>,
    pub wanted: Arc<Wanted>,
    pub stats: Arc<Stats>,
    pub events: mpsc::Sender<Incoming>,
    pub commands: mpsc::Receiver<GatewayCommand>,
    pub stop: watch::Receiver<bool>,
    /// In a cluster: where to note how far the session has come. Such a session is kept for others when the
    /// shard stops.
    pub progress: Option<Arc<Mutex<Option<Session>>>>,
    /// Whether the bot gets the events of this shard.
    pub feed: Arc<Feed>,
}

/// Why a connection ended.
enum End {
    Stop,
    /// Close with this code and connect again.
    Leave(u16),
    /// The connection is already gone.
    Lost,
}

impl Runner {
    /// Goes on with the session of an earlier run or of another process.
    pub fn continue_from(&mut self, session: Option<Session>, count: Count) {
        super::lock(&self.stats.census).continue_from(count);
        if let Some(progress) = &self.progress {
            *super::lock(progress) = session.clone();
        }
        self.machine.continue_from(session);
    }

    pub async fn run(&mut self, delay: Duration) -> Result<(), GatewayError> {
        let result = self.connections(delay).await;
        self.set_status(ShardStatus::Stopped);
        if let Err(error) = &result {
            tracing::error!(shard = self.id, %error, "shard stopped");
        }
        result
    }

    async fn connections(&mut self, mut delay: Duration) -> Result<(), GatewayError> {
        let mut failures = 0;
        let mut stop = self.stop.clone();
        loop {
            self.set_status(ShardStatus::Waiting);
            tokio::select! {
                () = stopped(&mut stop) => return Ok(()),
                () = sleep(delay) => {}
            }
            self.set_status(ShardStatus::Connecting);
            let opened = tokio::select! {
                () = stopped(&mut stop) => return Ok(()),
                opened = self.open() => opened,
            };
            let started = Instant::now();
            match opened {
                Ok(mut socket) => {
                    let end = self.drive(&mut socket).await?;
                    match end {
                        End::Stop => {
                            let is_replaced = self.feed.is_noting();
                            if is_replaced {
                                // Nothing comes anymore. Whoever takes over does not wait until Discord says goodbye.
                                self.events = mpsc::channel(1).0;
                            }
                            let keeps = self.progress.is_some() && !is_replaced;
                            let code = if keeps { KEEP_SESSION } else { NORMAL };
                            close(&mut socket, code).await;
                            return Ok(());
                        }
                        End::Leave(code) => close(&mut socket, code).await,
                        End::Lost => {}
                    }
                }
                Err(error) => tracing::warn!(shard = self.id, %error, "could not connect"),
            }
            self.machine.failed();
            self.note_progress();
            let resume = self.machine.resume_url().is_some();
            failures = if was_healthy(started.elapsed(), resume) { 0 } else { failures + 1 };
            delay = backoff(failures);
            tracing::info!(shard = self.id, ?delay, resume, "reconnecting");
        }
    }

    async fn open(&mut self) -> Result<Socket, SocketError> {
        let url = self.machine.resume_url().unwrap_or(&self.url).trim_end_matches('/');
        let url = format!("{url}/?v=10&encoding=json{}", Inflater::QUERY);
        // Discord sends large guilds in one message.
        let config = WebSocketConfig::default().max_message_size(None).max_frame_size(None);
        let connect = connect_async_tls_with_config(url, Some(config), true, Some(self.tls.clone()));
        let timed_out = || SocketError::Io(std::io::ErrorKind::TimedOut.into());
        let (socket, _) = timeout(CONNECT_TIMEOUT, connect).await.unwrap_or_else(|_| Err(timed_out()))?;
        self.machine.opened();
        Ok(socket)
    }

    fn set_status(&self, status: ShardStatus) {
        self.stats.status.store(status as u8, Ordering::Relaxed);
    }

    async fn drive(&mut self, socket: &mut Socket) -> Result<End, GatewayError> {
        let (mut stop, events) = (self.stop.clone(), self.events.clone());
        let mut inflater = Inflater::new();
        let mut heartbeat = Heartbeat { timer: pin!(sleep(CONNECT_TIMEOUT)), interval: None, sent: None };
        let mut budget = Budget::default();
        // A turn to identify. Heartbeats go on while waiting for it.
        let mut turn: Option<Pin<Box<dyn Future<Output = ()> + Send>>> = None;
        // When the identify was sent.
        let mut identified: Option<Instant> = None;
        // An event that did not fit into the queue. Nothing more is read until it does.
        let mut waiting: Option<Incoming> = None;
        loop {
            // A session that has just been asked for would be wasted, so another process should get it.
            let patience = identified.filter(|_| self.progress.is_some() && self.machine.phase == Phase::Identifying);
            tokio::select! {
                biased;
                () = async {
                    stopped(&mut stop).await;
                    if let Some(identified) = patience {
                        sleep_until(identified + HAND_OVER).await;
                    }
                } => {
                    // Whoever continues the session gets only what comes after this event.
                    if let Some(event) = waiting
                        && (self.progress.is_some() || self.feed.is_noting())
                        && timeout(HAND_OVER, events.send(event)).await.is_ok()
                    {
                        self.note_progress();
                    }
                    return Ok(End::Stop);
                }
                () = heartbeat.timer.as_mut() => {
                    let Some(interval) = heartbeat.interval else {
                        tracing::warn!(shard = self.id, "Discord did not say hello");
                        return Ok(End::Leave(KEEP_SESSION));
                    };
                    let Some(payload) = self.machine.heartbeat_due(waiting.is_some()) else {
                        tracing::warn!(shard = self.id, "Discord stopped answering heartbeats");
                        self.stats.missed_heartbeats.fetch_add(1, Ordering::Relaxed);
                        return Ok(End::Leave(KEEP_SESSION));
                    };
                    heartbeat.next(interval);
                    if !self.write(socket, payload).await {
                        return Ok(End::Lost);
                    }
                }
                () = async { match &mut turn { Some(turn) => turn.await, None => pending().await } } => {
                    turn = None;
                    identified = Some(Instant::now());
                    self.stats.identifies.fetch_add(1, Ordering::Relaxed);
                    if !self.write(socket, self.machine.identify()).await {
                        return Ok(End::Lost);
                    }
                }
                permit = events.reserve(), if waiting.is_some() => {
                    let (Ok(permit), Some(event)) = (permit, waiting.take()) else { return Ok(End::Stop) };
                    permit.send(event);
                    self.note_progress();
                }
                Some(command) = budget.next(&mut self.commands), if self.machine.phase == Phase::Connected => {
                    if !self.write(socket, command.to_json()).await {
                        return Ok(End::Lost);
                    }
                    if let GatewayCommand::UpdatePresence(presence) = command {
                        self.machine.set_presence(presence);
                    }
                }
                message = socket.next(), if waiting.is_none() => {
                    let text = match &message {
                        Some(Ok(Message::Text(text))) => Ok(Some(text.as_str())),
                        Some(Ok(Message::Binary(bytes))) => inflater.push(bytes),
                        Some(Ok(Message::Close(frame))) => {
                            let code = frame.as_ref().map(|frame| u16::from(frame.code));
                            tracing::info!(shard = self.id, ?code, "Discord closed the connection");
                            self.machine.closed(code)?;
                            return Ok(End::Lost);
                        }
                        Some(Ok(_)) => continue,
                        Some(Err(error)) => {
                            tracing::warn!(shard = self.id, %error, "lost the connection");
                            return Ok(End::Lost);
                        }
                        None => return Ok(End::Lost),
                    };
                    let step = match text {
                        Ok(Some(text)) => self.receive(text, &mut waiting),
                        Ok(None) => continue,
                        Err(error) => {
                            // The rest of the stream cannot be read either.
                            tracing::warn!(shard = self.id, %error, "could not decompress a payload");
                            return Ok(End::Leave(KEEP_SESSION));
                        }
                    };
                    match step {
                        Step::Nothing | Step::Event => {}
                        Step::Acknowledged => {
                            if let Some(sent) = heartbeat.sent.take() {
                                self.stats.latency_micros.store(sent.elapsed().as_micros() as u64, Ordering::Relaxed);
                            }
                        }
                        Step::Reconnect => return Ok(End::Leave(KEEP_SESSION)),
                        Step::Heartbeat(payload) => {
                            if !self.write(socket, payload).await {
                                return Ok(End::Lost);
                            }
                        }
                        Step::Greet { interval, resume } => {
                            heartbeat.start(interval);
                            match resume {
                                None => {
                                    let (queue, shard) = (self.queue.clone(), self.id);
                                    turn = Some(Box::pin(async move { queue.wait(shard).await }));
                                }
                                Some(payload) => {
                                    self.set_status(ShardStatus::Resuming);
                                    if !self.write(socket, payload).await {
                                        return Ok(End::Lost);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Handles one payload. A payload that cannot be read is logged and skipped.
    fn receive(&mut self, text: &str, waiting: &mut Option<Incoming>) -> Step {
        let payload = match Envelope::parse(text) {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(shard = self.id, %error, "skipped a payload that is not valid");
                return Step::Nothing;
            }
        };
        let before = self.machine.phase;
        let step = match self.machine.receive(&payload) {
            Ok(step) => step,
            Err(error) => {
                tracing::warn!(shard = self.id, opcode = payload.opcode, %error, "could not read a gateway payload");
                return Step::Reconnect;
            }
        };
        if self.machine.phase == Phase::Connected && before != Phase::Connected {
            self.set_status(ShardStatus::Connected);
            if before == Phase::Resuming {
                self.stats.resumes.fetch_add(1, Ordering::Relaxed);
            }
            tracing::info!(shard = self.id, resumed = before == Phase::Resuming, "connected");
        }
        if let (Step::Event, Some(name)) = (&step, &payload.name) {
            if let Some(kind @ (EventKind::Ready | EventKind::GuildCreate | EventKind::GuildDelete)) =
                EventKind::from_name(name)
            {
                super::lock(&self.stats.census).read(kind, payload.data);
            }
            if !self.feed.take(name, payload.data) {
                self.wanted.observe(self.id, name, payload.data);
                *waiting = self.pass_on(name, payload.data);
            }
        }
        if waiting.is_none() {
            self.note_progress();
        }
        step
    }

    /// Tells the cluster which events are with the handlers. The others can still be repeated.
    fn note_progress(&self) {
        let Some(progress) = &self.progress else { return };
        let mut progress = super::lock(progress);
        match (&mut *progress, self.machine.session()) {
            (Some(noted), Some(now)) if noted.id == now.id => noted.sequence = now.sequence,
            (noted, now) => *noted = now.cloned(),
        }
    }

    /// Decodes an event if anything wants it. Returns it if the queue is full.
    fn pass_on(&self, name: &str, data: &str) -> Option<Incoming> {
        match self.events.try_send(self.wanted.decode(self.id, name, data)?) {
            Ok(()) => None,
            // A closed queue is noticed when the event is sent again.
            Err(TrySendError::Full(event) | TrySendError::Closed(event)) => {
                tracing::debug!(shard = self.id, "the event queue is full, pausing");
                Some(event)
            }
        }
    }

    async fn write(&self, socket: &mut Socket, payload: String) -> bool {
        match timeout(CONNECT_TIMEOUT, socket.send(Message::text(payload))).await {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                tracing::warn!(shard = self.id, %error, "lost the connection while sending");
                false
            }
            Err(_) => {
                tracing::warn!(shard = self.id, "lost the connection: nothing can be sent");
                false
            }
        }
    }
}

struct Heartbeat<'a> {
    /// Before hello, this runs out when Discord stays silent.
    timer: Pin<&'a mut Sleep>,
    interval: Option<Duration>,
    /// When the last unanswered heartbeat was sent.
    sent: Option<Instant>,
}

impl Heartbeat<'_> {
    /// The first heartbeat comes at a random point, so bots do not all send it at once.
    fn start(&mut self, interval: Duration) {
        self.interval = Some(interval);
        self.timer.as_mut().reset(Instant::now() + interval.mul_f64(fastrand::f64()));
    }

    fn next(&mut self, interval: Duration) {
        let now = Instant::now();
        self.sent = Some(now);
        self.timer.as_mut().reset(now + interval);
    }
}

/// Counts commands against the limit per connection.
#[derive(Default)]
pub(super) struct Budget(VecDeque<Instant>);

impl Budget {
    /// The next command, once there is room for it.
    pub async fn next(&mut self, commands: &mut mpsc::Receiver<GatewayCommand>) -> Option<GatewayCommand> {
        if let Some(&oldest) = self.0.front().filter(|_| self.0.len() >= MAX_COMMANDS) {
            sleep_until(oldest + COMMAND_WINDOW).await;
            self.0.pop_front();
        }
        let command = commands.recv().await?;
        self.0.push_back(Instant::now());
        Some(command)
    }
}

/// Resolves when the bot should stop, or when nobody can tell it to anymore.
pub(super) async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|&stop| stop).await;
}

async fn close(socket: &mut Socket, code: u16) {
    let frame = CloseFrame { code: code.into(), reason: "".into() };
    // Whatever goes wrong here, the connection is given up anyway.
    let _ = timeout(CLOSE_TIMEOUT, async {
        socket.close(Some(frame)).await?;
        while socket.next().await.transpose()?.is_some() {}
        Ok::<_, SocketError>(())
    })
    .await;
}

fn was_healthy(lasted: Duration, can_resume: bool) -> bool {
    lasted >= if can_resume { HEALTHY_SESSION } else { HEALTHY }
}

/// Nothing after a healthy connection, then 1, 2, 4 … 60 seconds, each shortened by up to half.
fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let longest = Duration::from_secs(1 << (failures - 1).min(6)).min(MAX_BACKOFF);
    longest.mul_f64(0.5 + fastrand::f64() / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_only_while_connections_keep_failing() {
        let seconds = Duration::from_secs;
        assert!(was_healthy(seconds(20), true), "resuming is free, so a short session is no reason to wait");
        assert!(!was_healthy(seconds(20), false), "a new session counts against the day's limit");
        assert!(was_healthy(seconds(60), false));
        assert!(!was_healthy(seconds(1), true), "a session that dies at once must not be resumed in a tight loop");
        assert_eq!(backoff(0), Duration::ZERO);
        assert!((seconds(4)..=seconds(8)).contains(&backoff(4)));
        assert!((seconds(30)..=seconds(60)).contains(&backoff(u32::MAX)));
    }
}

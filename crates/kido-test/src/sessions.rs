use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::{Connection, FakeDiscord};

/// Two identifies with the same key have to be this far apart.
const IDENTIFY_SPACING: Duration = Duration::from_secs(5);

/// A gateway that runs by itself: it keeps sessions, replays what a client missed and writes down what
/// clients do. It stops when dropped.
pub struct Sessions {
    log: Arc<Log>,
    _server: JoinSet<()>,
}

/// Events that something causes.
type Cause = Box<dyn Fn(&Value) -> Vec<(String, Value)> + Send + Sync>;

/// What a server with a world of its own adds to the sessions.
pub(crate) struct Play {
    /// Events for a new session, from its identify.
    pub greet: Cause,
    /// Events in answer to what a client sent.
    pub command: Cause,
}

impl Default for Play {
    fn default() -> Self {
        Self { greet: Box::new(|_| Vec::new()), command: Box::new(|_| Vec::new()) }
    }
}

struct Log {
    play: Play,
    shards: Mutex<BTreeMap<u64, Session>>,
    record: Mutex<Record>,
    /// Changes when there is something to send.
    changed: watch::Sender<u64>,
}

#[derive(Default)]
struct Session {
    id: String,
    events: Vec<(String, Value)>,
    /// Counts connections. Only the newest one gets events.
    connection: u64,
    ready: bool,
}

/// What clients did.
#[derive(Clone, Default)]
pub struct Record {
    /// Shard and time of every identify.
    pub identifies: Vec<(u64, Instant)>,
    /// Shard of every resume.
    pub resumes: Vec<u64>,
    /// What Discord would not have accepted.
    pub mistakes: Vec<String>,
    /// Payloads other than heartbeats, identifies and resumes, with the shard.
    pub commands: Vec<(u64, Value)>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

impl FakeDiscord {
    /// Accepts every connection from now on. `concurrency` is the number of identifies per 5 seconds.
    pub async fn run_sessions(self: &Arc<Self>, concurrency: u64) -> Sessions {
        self.run_play(concurrency, Play::default()).await
    }

    pub(crate) async fn run_play(self: &Arc<Self>, concurrency: u64, play: Play) -> Sessions {
        let log =
            Arc::new(Log { play, shards: Mutex::default(), record: Mutex::default(), changed: watch::Sender::new(0) });
        let (discord, shared) = (self.clone(), log.clone());
        let mut server = JoinSet::new();
        server.spawn(async move {
            let mut clients = JoinSet::new();
            while let Some(connection) = discord.gateway.next_connection().await {
                clients.spawn(client(connection, discord.gateway.url().to_owned(), shared.clone(), concurrency));
            }
        });
        Sessions { log, _server: server }
    }
}

impl Sessions {
    /// Sends an event to a shard, now or when it comes back.
    pub fn dispatch(&self, shard: u64, name: &str, data: Value) {
        assert!(self.try_dispatch(shard, name, data), "no session");
    }

    /// Like [`Sessions::dispatch`]. Returns false if the shard never connected.
    pub(crate) fn try_dispatch(&self, shard: u64, name: &str, data: Value) -> bool {
        let known = match lock(&self.log.shards).get_mut(&shard) {
            Some(session) => {
                session.events.push((name.to_owned(), data));
                true
            }
            None => false,
        };
        self.log.changed.send_modify(|count| *count += 1);
        known
    }

    /// Closes all connections. Clients can resume their sessions.
    pub(crate) fn disconnect(&self) {
        for session in lock(&self.log.shards).values_mut() {
            session.connection += 1;
            session.ready = false;
        }
        self.log.changed.send_modify(|count| *count += 1);
    }

    /// How many shards have a connected client.
    pub fn connected(&self) -> usize {
        lock(&self.log.shards).values().filter(|session| session.ready).count()
    }

    /// What clients did so far.
    pub fn record(&self) -> Record {
        lock(&self.log.record).clone()
    }
}

async fn client(mut connection: Connection, url: String, log: Arc<Log>, concurrency: u64) {
    connection.hello(Duration::from_secs(2)).await;
    let mut changed = log.changed.subscribe();
    let Ok(first) = connection.next().await else { return };
    let (shard, number) = match first["op"].as_u64() {
        Some(2) => {
            let shard = first["d"]["shard"][0].as_u64().unwrap();
            identified(&log, shard, concurrency);
            let (id, number, guilds) = {
                let mut shards = lock(&log.shards);
                let session = shards.entry(shard).or_default();
                let number = session.connection + 1;
                let (id, events) = (format!("{shard}-{number}"), (log.play.greet)(&first));
                let guilds: Vec<_> = events
                    .iter()
                    .filter(|(name, _)| name == "GUILD_CREATE")
                    .map(|(_, guild)| guild["id"].clone())
                    .collect();
                *session = Session { id, events, connection: number, ready: true };
                (session.id.clone(), number, guilds)
            };
            connection.ready_with(&id, &url, &first["d"]["shard"], &guilds).await;
            (shard, number)
        }
        Some(6) => {
            let resumed = {
                let mut shards = lock(&log.shards);
                let found = shards.iter_mut().find(|(_, session)| first["d"]["session_id"] == *session.id);
                found.map(|(&shard, session)| {
                    session.connection += 1;
                    session.ready = true;
                    (shard, session.connection)
                })
            };
            let Some((shard, number)) = resumed else {
                lock(&log.record).mistakes.push(format!("resumed a session that is gone: {first}"));
                connection.send(json!({ "op": 9, "d": false })).await;
                return;
            };
            connection.sequence = first["d"]["seq"].as_u64().unwrap();
            lock(&log.record).resumes.push(shard);
            send_new(&mut connection, &log, shard, number).await;
            connection.send(json!({ "op": 0, "t": "RESUMED", "s": connection.sequence, "d": {} })).await;
            (shard, number)
        }
        _ => {
            lock(&log.record).mistakes.push(format!("started with {first}"));
            return;
        }
    };
    // An older connection of the same session hears about this one.
    log.changed.send_modify(|count| *count += 1);
    loop {
        if !send_new(&mut connection, &log, shard, number).await {
            connection.close(4000).await;
            return;
        }
        tokio::select! {
            _ = changed.changed() => {}
            payload = connection.next_raw() => match payload {
                Ok(payload) if payload["op"] == 1 => connection.send(json!({ "op": 11 })).await,
                Ok(payload) => {
                    let answer = (log.play.command)(&payload);
                    if let Some(session) = lock(&log.shards).get_mut(&shard) {
                        session.events.extend(answer);
                    }
                    lock(&log.record).commands.push((shard, payload));
                }
                Err(code) => {
                    let mut shards = lock(&log.shards);
                    let session = shards.get_mut(&shard).unwrap();
                    if session.connection == number {
                        session.ready = false;
                        if matches!(code, Some(1000 | 1001)) {
                            session.id.clear();
                        }
                    }
                    return;
                }
            }
        }
    }
}

fn identified(log: &Log, shard: u64, concurrency: u64) {
    let now = Instant::now();
    let mut record = lock(&log.record);
    let key = shard % concurrency;
    let last = record.identifies.iter().filter(|(other, _)| other % concurrency == key).map(|(_, at)| *at).max();
    if let Some(last) = last
        && now - last < IDENTIFY_SPACING
    {
        record.mistakes.push(format!("shard {shard} identified {:?} after another one", now - last));
    }
    record.identifies.push((shard, now));
}

/// Sends events the client does not have. Returns false if a newer connection took over.
async fn send_new(connection: &mut Connection, log: &Log, shard: u64, number: u64) -> bool {
    loop {
        let next = {
            let shards = lock(&log.shards);
            let session = &shards[&shard];
            if session.connection != number {
                return false;
            }
            // The first event of a session is READY.
            session.events.get(connection.sequence as usize - 1).cloned()
        };
        let Some((name, data)) = next else { return true };
        connection.dispatch(&name, data).await;
    }
}

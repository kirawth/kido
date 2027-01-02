//! The connection to Redis. One task owns it and sends everything that waits as one pipeline, so
//! commands take effect in the order they were given. Messages come over connections of their own.

use std::collections::HashSet;
use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use futures_util::StreamExt;
use redis::aio::{ConnectionLike, MultiplexedConnection};
use redis::{AsyncConnectionConfig, Client, Cmd, ErrorKind, Pipeline, RedisError, RedisResult, Value, cmd};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{interval, sleep, timeout};

use crate::store::Scope;

/// Requests that may wait. Whoever adds one more waits as well.
const QUEUE: usize = 1024;
/// Requests that are sent together.
const BATCH: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Redis answers in much less than a millisecond, so after this it is as good as gone.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// How often to check a connection that only listens.
const PING: Duration = Duration::from_secs(5);

/// Commands that belong together.
pub(crate) struct Request {
    commands: Vec<Cmd>,
    then: Then,
}

enum Then {
    /// Hand over the results.
    Answer(oneshot::Sender<Vec<Value>>),
    /// If it fails, clear these before anything else, because their entries are out of date.
    Repair(Vec<Scope>),
}

#[derive(Clone)]
pub(crate) struct Link {
    client: Client,
    requests: mpsc::Sender<Request>,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link")
    }
}

impl Link {
    /// Starts the task. It ends when the last link is dropped.
    pub async fn connect(address: &str) -> Result<Self, RedisError> {
        let client = Client::open(address)?;
        let connection = match connect(&client, Duration::ZERO).await {
            Ok(connection) => Some(connection),
            Err(error) if error.kind() == ErrorKind::InvalidClientConfig => return Err(error),
            Err(error) => {
                tracing::warn!(%error, "cannot connect to Redis, the cache stays empty until it is there");
                None
            }
        };
        let (sender, requests) = mpsc::channel(QUEUE);
        tokio::spawn(
            Worker { client: client.clone(), repairs: HashSet::new(), refusing: false }.run(connection, requests),
        );
        Ok(Self { client, requests: sender })
    }

    /// Runs commands and returns their results. `None` if Redis is not there.
    pub async fn ask(&self, commands: Vec<Cmd>) -> Option<Vec<Value>> {
        let (sender, answer) = oneshot::channel();
        self.requests.send(Request { commands, then: Then::Answer(sender) }).await.ok()?;
        answer.await.ok()
    }

    /// Hands over commands that change something, without waiting until they ran.
    pub async fn tell(&self, commands: Vec<Cmd>, changed: Vec<Scope>) {
        // The task only ends after all links are gone.
        let _ = self.requests.send(Request { commands, then: Then::Repair(changed) }).await;
    }

    /// Passes on what is published in a channel until nobody wants it anymore. Messages that come while the
    /// connection is down are lost.
    pub async fn listen(&self, channel: &str, messages: mpsc::Sender<String>) {
        let mut attempts = 0;
        loop {
            let (error, listened) = self.listen_once(channel, &messages).await;
            if messages.is_closed() {
                return;
            }
            attempts = if listened { 0 } else { attempts + 1 };
            tracing::debug!(%error, attempts, "lost the messages of other processes");
            sleep(backoff(attempts)).await;
        }
    }

    /// Returns why it ended, and whether it was connected.
    async fn listen_once(&self, channel: &str, messages: &mpsc::Sender<String>) -> (RedisError, bool) {
        let late = || RedisError::from(std::io::Error::from(std::io::ErrorKind::TimedOut));
        let open = async {
            let mut connection = self.client.get_async_pubsub().await?;
            connection.subscribe(channel).await?;
            Ok(connection)
        };
        let connection = match timeout(CONNECT_TIMEOUT, open).await.unwrap_or_else(|_| Err(late())) {
            Ok(connection) => connection,
            Err(error) => return (error, false),
        };
        let gone = || RedisError::from(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
        let (mut sink, mut incoming) = connection.split();
        let mut ping = interval(PING);
        loop {
            tokio::select! {
                message = incoming.next() => {
                    let Some(message) = message else { return (gone(), true) };
                    let Ok(message) = message.get_payload() else { continue };
                    if messages.send(message).await.is_err() {
                        return (gone(), true);
                    }
                }
                () = messages.closed() => return (gone(), true),
                _ = ping.tick() => match timeout(RESPONSE_TIMEOUT, sink.ping::<Value>()).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => return (error, true),
                    Err(_) => return (late(), true),
                }
            }
        }
    }
}

type Connecting = Pin<Box<dyn Future<Output = RedisResult<MultiplexedConnection>> + Send>>;

async fn connect(client: &Client, delay: Duration) -> RedisResult<MultiplexedConnection> {
    sleep(delay).await;
    let config = AsyncConnectionConfig::new()
        .set_connection_timeout(Some(CONNECT_TIMEOUT))
        .set_response_timeout(Some(RESPONSE_TIMEOUT));
    let mut connection = client.get_multiplexed_async_connection_with_config(&config).await?;
    check(&mut connection).await?;
    Ok(connection)
}

/// Refuses servers that would fail later with errors that nobody understands.
async fn check(connection: &mut MultiplexedConnection) -> RedisResult<()> {
    // Whoever may not ask for it finds out later.
    let info: String = cmd("INFO").arg("server").query_async(connection).await.unwrap_or_default();
    let mode = info.lines().find_map(|line| line.trim().strip_prefix("redis_mode:"));
    let problem = match mode {
        Some("cluster") => {
            "this is a Redis Cluster, which Kido does not support. Use one Redis server, with a replica if it must not \
             fail"
        }
        Some("sentinel") => {
            "this is a Redis Sentinel, which holds no data. Use the address of the main server, or of a proxy that \
             always leads to it"
        }
        _ => return Ok(()),
    };
    Err((ErrorKind::InvalidClientConfig, problem).into())
}

struct Worker {
    client: Client,
    /// Where changes were missed.
    repairs: HashSet<Scope>,
    /// Redis answers, but with errors, for example because its memory is full.
    refusing: bool,
}

impl Worker {
    async fn run(mut self, mut connection: Option<MultiplexedConnection>, mut requests: mpsc::Receiver<Request>) {
        let mut attempts = 0;
        let mut connecting = self.reconnect(attempts);
        let mut batch = Vec::with_capacity(BATCH);
        loop {
            tokio::select! {
                count = requests.recv_many(&mut batch, BATCH) => {
                    if count == 0 {
                        return;
                    }
                    let Some(open) = &mut connection else {
                        self.fail(&mut batch);
                        continue;
                    };
                    if let Err(error) = self.send(open, &mut batch).await {
                        tracing::warn!(%error, "lost Redis, the cache is empty until it is back");
                        self.fail(&mut batch);
                        connection = None;
                        connecting = self.reconnect(attempts);
                        attempts += 1;
                    } else {
                        attempts = 0;
                    }
                }
                result = &mut connecting, if connection.is_none() => match result {
                    Ok(new) => {
                        tracing::info!("connected to Redis again");
                        connection = Some(new);
                    }
                    Err(error) => {
                        if error.kind() == ErrorKind::InvalidClientConfig {
                            tracing::error!(%error, "cannot use this Redis");
                        }
                        tracing::debug!(%error, attempts, "cannot connect to Redis");
                        attempts += 1;
                        connecting = self.reconnect(attempts);
                    }
                }
            }
        }
    }

    /// Runs a batch as one pipeline. The batch is empty afterwards unless the connection is lost.
    async fn send(&mut self, connection: &mut MultiplexedConnection, batch: &mut Vec<Request>) -> RedisResult<()> {
        let mut pipeline = Pipeline::new();
        for command in self.repairs.iter().flat_map(Scope::clear) {
            pipeline.add_command(command);
        }
        let repairs = pipeline.len();
        for command in batch.iter().flat_map(|request| &request.commands) {
            pipeline.add_command(command.clone());
        }
        let results = match pipeline.len() {
            0 => Vec::new(),
            count => connection.req_packed_commands(&pipeline, 0, count).await?,
        };
        let mut results = results.into_iter();
        let mut refusal = results.by_ref().take(repairs).filter_map(refused).last();
        if refusal.is_none() {
            self.repairs.clear();
        }
        for Request { commands, then } in batch.drain(..) {
            let results: Vec<Value> = results.by_ref().take(commands.len()).collect();
            match then {
                // Whoever asked may have stopped waiting.
                Then::Answer(answer) => drop(answer.send(results)),
                Then::Repair(changed) => {
                    if let Some(error) = results.into_iter().find_map(refused) {
                        self.repairs.extend(changed);
                        refusal = Some(error);
                    }
                }
            }
        }
        if let Some(error) = refusal.as_ref().filter(|_| !self.refusing) {
            tracing::warn!(%error, "Redis refuses to change the cache");
        }
        self.refusing = refusal.is_some();
        Ok(())
    }

    fn reconnect(&self, attempts: u32) -> Connecting {
        let (client, delay) = (self.client.clone(), backoff(attempts));
        Box::pin(async move { connect(&client, delay).await })
    }

    /// Without Redis, questions have no answer and changes are remembered as missed.
    fn fail(&mut self, batch: &mut Vec<Request>) {
        for request in batch.drain(..) {
            if let Then::Repair(repair) = request.then {
                self.repairs.extend(repair);
            }
        }
    }
}

fn backoff(attempts: u32) -> Duration {
    let longest = Duration::from_millis(250).saturating_mul(1 << attempts.min(10)).min(MAX_BACKOFF);
    longest.mul_f64(0.5 + fastrand::f64() / 2.0)
}

fn refused(result: Value) -> Option<RedisError> {
    match result {
        Value::ServerError(error) => Some(error.into()),
        _ => None,
    }
}

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ring::rand::{SecureRandom, SystemRandom};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::{AnyHub, HubError, Seal};
use crate::gateway::{GatewayCommand, ShardInfo};
use crate::model::Timestamp;

/// Something that one process asks others. Each has a handler for it from
/// [`ClientBuilder::on_ask`](crate::client::ClientBuilder::on_ask).
///
/// ```
/// use kido_core::cluster::Question;
/// use kido_core::model::GuildId;
/// use serde::{Deserialize, Serialize};
///
/// /// How many songs wait in a server.
/// #[derive(Serialize, Deserialize)]
/// struct SongsLeft {
///     guild: GuildId,
/// }
///
/// impl Question for SongsLeft {
///     const NAME: &'static str = "songs_left";
///     type Answer = usize;
/// }
/// ```
pub trait Question: Serialize + DeserializeOwned + Send + 'static {
    /// Name by which the processes know it. Every question needs its own.
    const NAME: &'static str;
    /// What comes back.
    type Answer: Serialize + DeserializeOwned + Send + 'static;
}

/// Why there is no answer to a [`Question`].
#[derive(Clone, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AskError {
    /// The process has no handler for it, for example because it runs an older version of the bot.
    #[error("the process has no handler for this question")]
    NoHandler,
    /// Nothing came back in time.
    #[error("the process did not answer in time")]
    NoAnswer,
    /// There is no such process, or none that runs the shard at the moment.
    #[error("no process runs this")]
    NoProcess,
    /// The handler failed with this error.
    #[error("the process answered with an error: {0}")]
    Failed(String),
    /// The processes cannot reach each other.
    #[error(transparent)]
    Hub(#[from] HubError),
}

/// Messages older than this are not from now but sent again by somebody. Clocks may differ a little.
const MAX_AGE: Duration = Duration::from_secs(30);
/// Messages that may wait while the bot handles one.
const QUEUE: usize = 256;
const MESSAGES: &str = "messages";
const PROCESSES: &str = "processes";

/// One process of a cluster.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Process {
    /// Its ID, new on each start.
    #[serde(skip)]
    pub id: String,
    /// The shards it runs.
    pub shards: Vec<ShardInfo>,
    /// When it started.
    pub started_at: Timestamp,
    /// The version of Kido.
    pub version: String,
    /// The number of shards it knows of. Processes with different numbers each run their own set.
    pub total_shards: u32,
    /// The most shards it would run.
    pub max_shards: u32,
    /// How many shards more or less than its equal part it was given with [`Peers::move_shard`].
    #[serde(default)]
    pub extra: i32,
    /// Bytes of memory that it uses. Only known on Linux.
    #[serde(default)]
    pub memory: Option<u64>,
}

/// What a process tells about itself.
pub(crate) type About = Process;

#[derive(Serialize, Deserialize)]
struct Letter {
    from: String,
    number: u64,
    at: i64,
    body: Body,
}

#[derive(Serialize, Deserialize)]
enum Body {
    /// For the process that runs the shard.
    Command { shard: u32, command: Box<GatewayCommand> },
    Ask {
        topic: String,
        data: Value,
        /// The only process that should answer.
        to: Option<String>,
    },
    /// Somebody wants another process to run a shard.
    Move { shard: u32, to: String },
    /// Like a question without an answer.
    Tell { topic: String, data: Value },
    Answer {
        to: String,
        number: u64,
        /// `None` without a handler.
        result: Option<Result<Value, String>>,
    },
}

/// What the bot has to do because of a message.
pub(crate) enum Task {
    Command { shard: u32, command: Box<GatewayCommand> },
    Ask { topic: String, data: Value, reply: Option<ReplyTo> },
}

/// Where an answer goes.
pub(crate) struct ReplyTo {
    to: String,
    number: u64,
}

type Answers = mpsc::UnboundedSender<(String, Result<Value, AskError>)>;

/// The processes of a cluster. Clones are the same.
#[derive(Clone)]
pub struct Peers(Arc<Inner>);

struct Inner {
    hub: Arc<dyn AnyHub>,
    seal: Seal,
    id: String,
    number: AtomicU64,
    /// Questions that wait for answers.
    waiting: Mutex<HashMap<u64, Answers>>,
    /// What this process last said about itself, and how long that counts.
    about: Mutex<(String, Duration)>,
    /// Shards that should go to a process, until the keeper reads them.
    moves: Mutex<Vec<(u32, String)>>,
}

impl fmt::Debug for Peers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Peers").field("id", &self.0.id).finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Peers {
    pub(crate) fn new(hub: Arc<dyn AnyHub>, seal: Seal) -> Self {
        let mut id = [0; 8];
        // Only has to be different from the others, so a weaker source will do.
        if SystemRandom::new().fill(&mut id).is_err() {
            id = fastrand::u64(..).to_be_bytes();
        }
        let id = format!("{:016x}", u64::from_be_bytes(id));
        let (number, waiting, about) = (AtomicU64::new(1), Mutex::default(), Mutex::default());
        Self(Arc::new(Inner { hub, seal, id, number, waiting, about, moves: Mutex::default() }))
    }

    pub(crate) fn hub(&self) -> Arc<dyn AnyHub> {
        self.0.hub.clone()
    }

    /// ID of this process.
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// Every process, including this one.
    pub async fn list(&self) -> Result<Vec<Process>, HubError> {
        let (about, lives) = lock(&self.0.about).clone();
        self.exchange(about, lives).await
    }

    /// Announces this process and returns all of them.
    pub(crate) async fn announce(&self, about: &About, lives: Duration) -> Result<Vec<Process>, HubError> {
        let text = serde_json::to_string(about).map_err(|error| HubError(error.to_string()))?;
        let text = self.0.seal.close(PROCESSES, &text);
        *lock(&self.0.about) = (text.clone(), lives);
        self.exchange(text, lives).await
    }

    async fn exchange(&self, about: String, lives: Duration) -> Result<Vec<Process>, HubError> {
        let all = self.0.hub.announce(self.0.id.clone(), about, lives).await?;
        let read = |(id, text): (String, String)| {
            // One with another token is another bot under the same prefix. Its shards are none of ours.
            let process: Process = serde_json::from_str(&self.0.seal.open(PROCESSES, &text)?).ok()?;
            Some(Process { id, ..process })
        };
        Ok(all.into_iter().filter_map(read).collect())
    }

    /// Asks every process, including this one, and waits until all have answered or the time is over. The result has
    /// the ID of each process with its answer.
    ///
    /// The answers come from [`ClientBuilder::on_ask`](crate::client::ClientBuilder::on_ask).
    pub async fn ask<Q: Question>(
        &self,
        question: &Q,
        wait: Duration,
    ) -> Result<Vec<(String, Result<Q::Answer, AskError>)>, HubError> {
        let answers = self.question(Q::NAME, to_json(question)?, None, wait).await?;
        Ok(answers.into_iter().map(|(id, answer)| (id, answer.and_then(read))).collect())
    }

    /// Asks one process. [`Process::id`] is its ID.
    pub async fn ask_one<Q: Question>(
        &self,
        process: &str,
        question: &Q,
        wait: Duration,
    ) -> Result<Q::Answer, AskError> {
        let answers = self.question(Q::NAME, to_json(question)?, Some(process.to_owned()), wait).await?;
        answers.into_iter().next().map_or(Err(AskError::NoProcess), |(_, answer)| answer).and_then(read)
    }

    /// Without `to`, all are asked.
    async fn question(
        &self,
        topic: &str,
        data: Value,
        to: Option<String>,
        wait: Duration,
    ) -> Result<Vec<(String, Result<Value, AskError>)>, HubError> {
        let until = Instant::now() + wait;
        let mut missing: Vec<_> = self.list().await?.into_iter().map(|process| process.id).collect();
        missing.retain(|id| to.as_ref().is_none_or(|to| to == id));
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        let (sender, mut received) = mpsc::unbounded_channel();
        lock(&self.0.waiting).insert(number, sender);
        let _forget = Forget(&self.0, number);
        self.send(number, Body::Ask { topic: topic.to_owned(), data, to }).await?;
        let mut answers = Vec::new();
        while !missing.is_empty()
            && let Ok(Some((from, answer))) = timeout_at(until, received.recv()).await
        {
            if let Some(index) = missing.iter().position(|id| *id == from) {
                missing.swap_remove(index);
                answers.push((from, answer));
            }
        }
        answers.extend(missing.into_iter().map(|id| (id, Err(AskError::NoAnswer))));
        answers.sort_by(|(a, _), (b, _)| a.cmp(b));
        Ok(answers)
    }

    /// Lets another process run a shard, which goes on there with the same session, so no event is lost.
    ///
    /// Shards are spread evenly by their number. This is for when some have much more to do than others: the process
    /// keeps one more than its equal part from now on, and the one that had the shard keeps one less, as long as both
    /// run.
    pub async fn move_shard(&self, shard: u32, process: &str) -> Result<(), AskError> {
        let all = self.list().await?;
        let has = |process: &Process| process.shards.iter().any(|running| running.id == shard);
        let to = all.iter().find(|other| other.id == process).ok_or(AskError::NoProcess)?;
        if has(to) {
            return Ok(());
        }
        if !all.iter().any(has) {
            return Err(AskError::NoProcess);
        }
        if to.shards.len() >= to.max_shards as usize {
            return Err(AskError::Failed(format!("the process runs no more than {} shards", to.max_shards)));
        }
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        Ok(self.send(number, Body::Move { shard, to: process.to_owned() }).await?)
    }

    /// The moves that somebody has asked for since the last time.
    pub(crate) fn take_moves(&self) -> Vec<(u32, String)> {
        std::mem::take(&mut lock(&self.0.moves))
    }

    async fn send(&self, number: u64, body: Body) -> Result<(), HubError> {
        let letter = Letter { from: self.0.id.clone(), number, at: Timestamp::now().as_millis(), body };
        let text = serde_json::to_string(&letter).map_err(|error| HubError(error.to_string()))?;
        self.0.hub.publish(self.0.seal.close(MESSAGES, &text)).await
    }

    /// Passes a command on to the process that runs the shard.
    pub(crate) async fn command(&self, shard: u32, command: GatewayCommand) -> Result<(), HubError> {
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        self.send(number, Body::Command { shard, command: Box::new(command) }).await
    }

    /// Tells all other processes something.
    pub(crate) async fn tell(&self, topic: &str, data: Value) -> Result<(), HubError> {
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        self.send(number, Body::Tell { topic: topic.to_owned(), data }).await
    }

    /// Answers a question. `None` means that nothing here can.
    pub(crate) async fn answer(&self, reply: ReplyTo, result: Option<Result<Value, String>>) {
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = self.send(number, Body::Answer { to: reply.to, number: reply.number, result }).await {
            tracing::warn!(%error, "could not answer another process");
        }
    }
}

fn to_json(question: &impl Serialize) -> Result<Value, HubError> {
    crate::model::to_value(question).map_err(|error| HubError(error.to_string()))
}

pub(crate) fn read<A: DeserializeOwned>(answer: Value) -> Result<A, AskError> {
    serde_json::from_value(answer).map_err(|error| AskError::Failed(format!("the answer cannot be read: {error}")))
}

/// Takes a question out of the list when nobody waits for its answers anymore.
struct Forget<'a>(&'a Inner, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        lock(&self.0.waiting).remove(&self.1);
    }
}

/// Receives messages from other processes.
pub(crate) struct Listener {
    peers: Peers,
    /// Numbers of recent messages by process, so that none counts twice.
    seen: HashMap<(String, u64), Instant>,
    /// Nobody can tell whether a message from before this was handled already.
    since: i64,
}

impl Listener {
    pub fn new(peers: Peers) -> Self {
        Self { peers, seen: HashMap::new(), since: Timestamp::now().as_millis() }
    }

    /// Hands tasks to the bot until it is dropped.
    pub async fn run(mut self, tasks: mpsc::Sender<Task>) {
        let (sender, mut messages) = mpsc::channel::<String>(QUEUE);
        let hub = self.peers.0.hub.clone();
        let read = async {
            while let Some(message) = messages.recv().await {
                if let Some(task) = self.read(&message)
                    && tasks.send(task).await.is_err()
                {
                    return;
                }
            }
        };
        tokio::select! {
            () = hub.listen(sender) => {}
            () = read => {}
        }
    }

    fn read(&mut self, message: &str) -> Option<Task> {
        let text = self.peers.0.seal.open(MESSAGES, message)?;
        let letter: Letter =
            serde_json::from_str(&text).inspect_err(|error| tracing::debug!(%error, "skipped a message")).ok()?;
        let age = Timestamp::now().as_millis().abs_diff(letter.at);
        if age > MAX_AGE.as_millis() as u64 {
            tracing::warn!("skipped an old message of another process, or the clocks differ by more than 30 seconds");
            return None;
        }
        if letter.at < self.since {
            return None;
        }
        let now = Instant::now();
        self.seen.retain(|_, at| now - *at < 2 * MAX_AGE);
        if self.seen.insert((letter.from.clone(), letter.number), now).is_some() {
            return None;
        }
        match letter.body {
            Body::Command { shard, command } => Some(Task::Command { shard, command }),
            Body::Ask { to: Some(to), .. } if to != self.peers.0.id => None,
            Body::Move { shard, to } => {
                lock(&self.peers.0.moves).push((shard, to));
                None
            }
            Body::Ask { topic, data, .. } => {
                Some(Task::Ask { topic, data, reply: Some(ReplyTo { to: letter.from, number: letter.number }) })
            }
            Body::Tell { topic, data } => {
                (letter.from != self.peers.0.id).then_some(Task::Ask { topic, data, reply: None })
            }
            Body::Answer { to, number, result } => {
                if to == self.peers.0.id
                    && let Some(waiting) = lock(&self.peers.0.waiting).get(&number)
                {
                    // The question may have been given up a moment ago.
                    let result = result.ok_or(AskError::NoHandler).and_then(|result| result.map_err(AskError::Failed));
                    let _ = waiting.send((letter.from, result));
                }
                None
            }
        }
    }
}

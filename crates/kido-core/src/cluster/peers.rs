use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::{AnyHub, HubError, Seal};
use crate::gateway::{GatewayCommand, ShardInfo};
use crate::model::Timestamp;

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
    Command {
        shard: u32,
        command: Box<GatewayCommand>,
    },
    Ask {
        topic: String,
        data: Value,
    },
    /// Like a question without an answer.
    Tell {
        topic: String,
        data: Value,
    },
    Answer {
        to: String,
        number: u64,
        result: Result<Value, String>,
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

type Answers = mpsc::UnboundedSender<(String, Result<Value, String>)>;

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
        Self(Arc::new(Inner { hub, seal, id, number, waiting, about }))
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
            let process: Process = serde_json::from_str(self.0.seal.open(PROCESSES, &text)?).ok()?;
            Some(Process { id, ..process })
        };
        Ok(all.into_iter().filter_map(read).collect())
    }

    /// Asks every process, including this one, and collects what their handlers from
    /// [`ClientBuilder::on_ask`](crate::client::ClientBuilder::on_ask) return, with the ID of each process.
    ///
    /// Processes without a handler for the topic do not answer, so this takes the full time if there is one.
    pub async fn ask(
        &self,
        topic: &str,
        data: impl Serialize,
        wait: Duration,
    ) -> Result<Vec<(String, Result<Value, String>)>, HubError> {
        let until = Instant::now() + wait;
        let data = crate::model::to_value(&data).map_err(|error| HubError(error.to_string()))?;
        let mut missing: Vec<_> = self.list().await?.into_iter().map(|process| process.id).collect();
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        let (sender, mut received) = mpsc::unbounded_channel();
        lock(&self.0.waiting).insert(number, sender);
        let _forget = Forget(&self.0, number);
        self.send(number, Body::Ask { topic: topic.to_owned(), data }).await?;
        let mut answers = Vec::new();
        while !missing.is_empty()
            && let Ok(Some((from, answer))) = timeout_at(until, received.recv()).await
        {
            if let Some(index) = missing.iter().position(|id| *id == from) {
                missing.swap_remove(index);
                answers.push((from, answer));
            }
        }
        answers.sort_by(|(a, _), (b, _)| a.cmp(b));
        Ok(answers)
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

    pub(crate) async fn answer(&self, reply: ReplyTo, result: Result<Value, String>) {
        let number = self.0.number.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = self.send(number, Body::Answer { to: reply.to, number: reply.number, result }).await {
            tracing::warn!(%error, "could not answer another process");
        }
    }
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
            serde_json::from_str(text).inspect_err(|error| tracing::debug!(%error, "skipped a message")).ok()?;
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
            Body::Ask { topic, data } => {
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
                    let _ = waiting.send((letter.from, result));
                }
                None
            }
        }
    }
}

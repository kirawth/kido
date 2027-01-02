//! The bot's side of a cluster: questions and commands from other processes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{interval, timeout};

use super::Client;
use super::dispatch::catch_panic;
use crate::BoxFuture;
use crate::cluster::{self, AnyHub, AskError, HubError, Listener, Peers, Process, Task};
use crate::gateway::{self, ShardStatus, Shards};
use crate::handler::State;
use crate::model::GuildId;

pub(super) type Answerer<S> = Arc<dyn Fn(Client<S>, Value) -> BoxFuture<'static, crate::Result<Value>> + Send + Sync>;
pub(super) type Questions<S> = HashMap<String, Answerer<S>>;

/// How long an agreement on the number of shards lasts after the last process stopped.
const AGREEMENT: Duration = Duration::from_secs(24 * 60 * 60);
/// How often running processes extend it. A process that starts must not get another number than they have.
const RENEWAL: Duration = Duration::from_secs(60 * 60);

/// Discord's recommendation changes as the bot grows, but processes that run together need the same number.
pub(super) async fn agree_on_shards(hub: &dyn AnyHub, recommended: u32) -> Result<u32, HubError> {
    let agreed = hub.agree("shards".into(), recommended.to_string(), AGREEMENT).await;
    agreed.and_then(|agreed| agreed.parse().map_err(|_| HubError(format!("`{agreed}` is no number"))))
}

/// Extends the agreement that this process took part in.
pub(super) async fn keep_agreement(hub: Arc<dyn AnyHub>, shards: u32, mut stop: watch::Receiver<bool>) {
    let mut renewal = interval(RENEWAL);
    loop {
        tokio::select! {
            () = async { drop(stop.wait_for(|&stop| stop).await) } => return,
            _ = renewal.tick() => {}
        }
        if let Err(error) = agree_on_shards(&*hub, shards).await {
            tracing::warn!(%error, "could not extend the agreement on the number of shards");
        }
    }
}

/// Keeps a process without shards on the list.
pub(super) async fn announce(lease: Duration, peers: Peers, mut stop: watch::Receiver<bool>) {
    let about = gateway::about(0, 0);
    let mut beat = interval(lease / 5);
    loop {
        tokio::select! {
            () = async { drop(stop.wait_for(|&stop| stop).await) } => break,
            _ = beat.tick() => {
                if let Err(error) = peers.announce(&about, lease).await {
                    tracing::warn!(%error, "could not reach the cluster");
                }
            }
        }
    }
    let _ = peers.announce(&about, Duration::ZERO).await;
}

/// Handles messages of other processes until the bot stops.
pub(super) async fn run<S: State>(client: Client<S>) {
    let Some(peers) = client.peers().cloned() else { return };
    let (sender, mut tasks) = mpsc::channel(64);
    let mut running = JoinSet::new();
    let listen = Listener::new(peers.clone()).run(sender);
    tokio::pin!(listen);
    loop {
        let task = tokio::select! {
            () = client.stopping() => break,
            () = &mut listen => break,
            Some(_) = running.join_next() => continue,
            Some(task) = tasks.recv() => task,
        };
        match task {
            Task::Command { shard, command } => {
                let shards = client.shards().clone();
                running.spawn(async move {
                    // Every process gets this, and only one runs the shard.
                    let _ = shards.send_here(shard, *command).await;
                });
            }
            Task::Ask { topic, data, reply } => {
                let (client, peers) = (client.clone(), peers.clone());
                running.spawn(async move {
                    match (reply, client.answer(&topic, data).await) {
                        (Some(reply), result) => peers.answer(reply, result).await,
                        (None, Some(Err(error))) => {
                            tracing::warn!(%error, topic, "could not handle a message of another process")
                        }
                        (None, _) => {}
                    }
                });
            }
        }
    }
}

/// Numbers of the whole bot. From [`Client::totals`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Totals {
    /// Processes that run.
    pub processes: usize,
    /// Shards that are connected.
    pub shards: usize,
    /// Guilds of those shards.
    pub guilds: u64,
    /// Members of those guilds, as of when Discord sent them. Somebody who is in several counts each time.
    pub members: u64,
    /// Bytes of memory. Only processes on Linux know theirs.
    pub memory: u64,
}

impl<S> Client<S> {
    /// Every process of the bot with its shards. Without a [`cluster`](crate::cluster), that is this one, with an empty
    /// ID.
    pub async fn processes(&self) -> Result<Vec<Process>, HubError> {
        match self.peers() {
            Some(peers) => peers.list().await,
            None => Ok(vec![self.shards().about(u32::MAX)]),
        }
    }

    /// The process that runs the shard of a guild. `None` while the shard is on its way from one to another.
    pub async fn process_of(&self, guild: impl Into<GuildId>) -> Result<Option<Process>, HubError> {
        let processes = self.processes().await?;
        let total = match self.shards().len() {
            // A process without a gateway connection goes by the others.
            0 => processes.iter().map(|process| process.total_shards).max().unwrap_or_default(),
            total => total,
        };
        if total == 0 {
            return Ok(None);
        }
        let shard = guild.into().shard(total);
        let runs = |process: &Process| {
            process.total_shards == total && process.shards.iter().any(|running| running.id == shard)
        };
        Ok(processes.into_iter().find(runs))
    }

    /// Adds up the numbers of all processes. They are about one second old.
    pub async fn totals(&self) -> Result<Totals, HubError> {
        let mut totals = Totals::default();
        for process in self.processes().await? {
            totals.processes += 1;
            totals.memory += process.memory.unwrap_or_default();
            for shard in process.shards.iter().filter(|shard| shard.status == ShardStatus::Connected) {
                totals.shards += 1;
                totals.guilds += u64::from(shard.guilds);
                totals.members += shard.members;
            }
        }
        Ok(totals)
    }

    /// Runs the handler of a question here. `None` if there is none.
    async fn answer(&self, topic: &str, data: Value) -> Option<Result<Value, String>> {
        let answer = self.shared().questions.get(topic)?(self.clone(), data);
        Some(catch_panic(answer).await.map_err(|error| error.to_string()))
    }

    /// Asks the process that runs the shard of a guild, which may be this one. So whatever belongs to a guild, such as
    /// its voice call, is reached from everywhere. Without a [`cluster`](crate::cluster), this works too.
    ///
    /// The answer comes from [`ClientBuilder::on_ask`](super::ClientBuilder::on_ask).
    pub async fn ask_guild<Q: cluster::Question>(
        &self,
        guild: impl Into<GuildId>,
        question: &Q,
        wait: Duration,
    ) -> Result<Q::Answer, AskError> {
        let guild = guild.into();
        let is_here = |shards: &Shards| {
            shards.get(shards.of_guild(guild)).is_some_and(|shard| shard.status != ShardStatus::Elsewhere)
        };
        if let Some(peers) = self.peers().filter(|_| !is_here(self.shards())) {
            let process = self.process_of(guild).await?.ok_or(AskError::NoProcess)?;
            return peers.ask_one(&process.id, question, wait).await;
        }
        let data = crate::model::to_value(question).map_err(|error| AskError::Failed(error.to_string()))?;
        let answer = timeout(wait, self.answer(Q::NAME, data)).await.map_err(|_| AskError::NoAnswer)?;
        answer.ok_or(AskError::NoHandler)?.map_err(AskError::Failed).and_then(cluster::read)
    }
}

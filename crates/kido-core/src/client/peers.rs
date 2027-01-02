//! The bot's side of a cluster: questions and commands from other processes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::interval;

use super::Client;
use super::dispatch::catch_panic;
use crate::cluster::{AnyHub, HubError, Listener, Peers, Task};
use crate::handler::State;
use crate::{BoxFuture, Result, gateway};

pub(super) type Question<S> = Arc<dyn Fn(Client<S>, Value) -> BoxFuture<'static, Result<Value>> + Send + Sync>;
pub(super) type Questions<S> = HashMap<String, Question<S>>;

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
pub(super) async fn run<S: State>(client: Client<S>, questions: Questions<S>) {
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
                let Some(answer) = questions.get(&topic) else { continue };
                let (answer, peers) = (answer(client.clone(), data), peers.clone());
                running.spawn(async move {
                    let result = catch_panic(answer).await.map_err(|error| error.to_string());
                    match (reply, result) {
                        (Some(reply), result) => peers.answer(reply, result).await,
                        (None, Err(error)) => {
                            tracing::warn!(%error, topic, "could not handle a message of another process")
                        }
                        (None, Ok(_)) => {}
                    }
                });
            }
        }
    }
}

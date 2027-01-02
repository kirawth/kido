//! Runs this process's share of the shards of a cluster.

use std::cmp::Reverse;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{MissedTickBehavior, interval};

use super::census::Count;
use super::session::Session;
use super::shard::{Runner, stopped};
use super::{GatewayError, ShardStatus, Shards};
use crate::cluster::{About, AnyHub, Entry, Lease, Peers, Process, Seal};
use crate::model::Intents;

/// Discord forgets sessions after a few minutes, so there is no use for them after this.
const KEEP_SESSION: Duration = Duration::from_secs(10 * 60);

/// A session on its way to another process.
#[derive(Serialize, Deserialize)]
struct Stored {
    session: Session,
    /// A session keeps the intents it was started with.
    intents: Intents,
    /// Discord does not say it again.
    count: Count,
}

/// A shard of the bot, which this process may or may not run.
pub(super) struct Slot {
    /// `None` while it runs.
    pub runner: Option<Runner>,
    /// Tells the running shard to stop.
    pub stop: watch::Sender<bool>,
    /// How far the session has come.
    pub progress: Arc<Mutex<Option<Session>>>,
    /// The same at the last beat.
    pub before: Option<Session>,
    /// Whether another process has it, so that nothing about it may be stored.
    pub lost: bool,
}

pub(super) struct Keeper {
    pub hub: Arc<dyn AnyHub>,
    pub peers: Peers,
    pub seal: Seal,
    pub shards: Shards,
    pub slots: Vec<Slot>,
    pub intents: Intents,
    pub lease: Duration,
    pub about: About,
    /// Whether the last try to reach the hub failed, and whether shards had no process. Logged once.
    pub alone: bool,
    pub short: bool,
    /// Shards that somebody wants this process to run.
    pub wished: Vec<usize>,
}

type Running = JoinSet<(Runner, Result<(), GatewayError>)>;

impl Keeper {
    /// Runs until `stop` turns true or a shard cannot go on. Hands every session back at the end.
    pub async fn run(mut self, mut stop: watch::Receiver<bool>) -> Result<(), GatewayError> {
        let mut running = Running::new();
        // Often enough that a killed process loses little of what it did, and a lost answer does no harm.
        let mut beat = interval((self.lease / 5).min(Duration::from_secs(1)));
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut result = Ok(());
        loop {
            tokio::select! {
                () = stopped(&mut stop) => break,
                Some(ended) = running.join_next() => {
                    result = self.ended(ended).await;
                    if result.is_err() {
                        break;
                    }
                }
                _ = beat.tick() => {
                    let beat = self.beat(&mut running).await;
                    match &beat {
                        Err(error) if !self.alone => tracing::warn!(%error, "keeping the shards as they are"),
                        Ok(()) if self.alone => tracing::info!("reached the cluster again"),
                        _ => {}
                    }
                    self.alone = beat.is_err();
                }
            }
        }
        for slot in &self.slots {
            slot.stop.send_replace(true);
        }
        while let Some(ended) = running.join_next().await {
            result = result.and(self.ended(ended).await);
        }
        if let Err(error) = self.peers.announce(&self.about, Duration::ZERO).await {
            tracing::debug!(%error, "could not say goodbye to the cluster");
        }
        result
    }

    fn lease(&self) -> Lease {
        Lease::new(self.peers.id(), self.lease, KEEP_SESSION)
    }

    /// Processes with another number of shards run a set of their own, so that a new number can be rolled
    /// out without a gap.
    fn key(&self, shard: usize) -> String {
        format!("shard:{}/{}", shard, self.slots.len())
    }

    /// The entry of a running shard. If this process is killed, the handlers of the newest events may not have
    /// finished, so it says how far the session was at the last beat. Whoever takes over gets the rest again.
    fn running_entry(&mut self, shard: usize) -> Entry {
        let session = self.slots.get_mut(shard).and_then(|slot| {
            let now = super::lock(&slot.progress).clone();
            let before = std::mem::replace(&mut slot.before, now.clone());
            before.filter(|before| now.as_ref().is_some_and(|now| now.id == before.id)).or(now)
        });
        self.entry(shard, session)
    }

    fn entry(&self, shard: usize, session: Option<Session>) -> Entry {
        let key = self.key(shard);
        let count = self.shards.count(shard);
        let stored =
            session.and_then(|session| serde_json::to_string(&Stored { session, intents: self.intents, count }).ok());
        let value = stored.map(|text| self.seal.close(&key, &text));
        Entry::new(key, value)
    }

    /// Parks a shard whose runner has stopped.
    async fn ended(
        &mut self,
        ended: Result<(Runner, Result<(), GatewayError>), tokio::task::JoinError>,
    ) -> Result<(), GatewayError> {
        // A panic in there is a bug, which the runtime reports. The lease runs out on its own.
        let Ok((runner, result)) = ended else { return Err(GatewayError::NotRunning) };
        let shard = runner.id as usize;
        // Everything up to here is with the handlers, and those still finish.
        let session = self.slots.get(shard).and_then(|slot| super::lock(&slot.progress).clone());
        let entry = self.entry(shard, session);
        let lease = self.lease();
        let Some(slot) = self.slots.get_mut(shard) else { return result };
        slot.runner = Some(runner);
        if !slot.lost
            && let Err(error) = self.hub.release(lease, vec![entry]).await
        {
            tracing::warn!(shard, %error, "could not hand the shard over, the others will wait for its lease");
        }
        self.shards.set_status(shard, ShardStatus::Elsewhere);
        result
    }

    /// Tells the others that this process is alive, and takes or gives up shards.
    async fn beat(&mut self, running: &mut Running) -> Result<(), crate::cluster::HubError> {
        self.move_shards();
        let About { shards, memory, .. } = self.shards.about(0);
        (self.about.shards, self.about.memory) = (shards, memory);
        let processes = self.peers.announce(&self.about, self.lease).await?;
        let mine: Vec<usize> =
            (0..).zip(&self.slots).filter(|(_, slot)| slot.runner.is_none()).map(|(id, _)| id).collect();
        if !mine.is_empty() {
            let entries = mine.iter().map(|&shard| self.running_entry(shard)).collect();
            for key in self.hub.renew(self.lease(), entries).await? {
                let Some(&shard) = mine.iter().find(|&&shard| self.key(shard) == key) else { continue };
                let Some(slot) = self.slots.get_mut(shard) else { continue };
                if !slot.lost {
                    tracing::warn!(shard, "another process took over this shard");
                    slot.lost = true;
                    slot.stop.send_replace(true);
                }
            }
        }

        // Shards on their way out still count, or a slow one would make this process give up another.
        let total = self.slots.len() as u32;
        let (share, enough) = share(&processes, total, self.peers.id());
        if !enough && !self.short {
            tracing::warn!(total, "the processes together run fewer shards than the bot has");
        }
        self.short = !enough;
        let share = share as usize;
        if mine.len() > share {
            let mut leaving: Vec<_> = mine.iter().rev().filter_map(|&shard| self.slots.get(shard)).collect();
            // Those that were sent away come first.
            leaving.sort_by_key(|slot| !*slot.stop.borrow());
            for slot in leaving.into_iter().take(mine.len() - share) {
                slot.stop.send_replace(true);
            }
        } else if mine.len() < share {
            self.claim(share - mine.len(), running).await?;
        }
        Ok(())
    }

    /// Lets go of shards that belong to somebody else now, and remembers those that should come here.
    fn move_shards(&mut self) {
        for (shard, to) in self.peers.take_moves() {
            let shard = shard as usize;
            let Some(slot) = self.slots.get(shard) else { continue };
            let is_mine = slot.runner.is_none() && !*slot.stop.borrow();
            if is_mine && to != self.peers.id() {
                tracing::info!(shard, to, "another process should run this shard");
                slot.stop.send_replace(true);
                self.about.extra -= 1;
            } else if !is_mine && to == self.peers.id() {
                self.wished.push(shard);
                self.about.extra += 1;
            }
        }
    }

    async fn claim(&mut self, most: usize, running: &mut Running) -> Result<(), crate::cluster::HubError> {
        let mut free: Vec<usize> =
            (0..).zip(&self.slots).filter(|(_, slot)| slot.runner.is_some()).map(|(shard, _)| shard).collect();
        free.sort_by_key(|shard| !self.wished.contains(shard));
        let free = free.into_iter().map(|shard| self.key(shard)).collect();
        for entry in self.hub.claim(self.lease(), free, most).await? {
            let Some(shard) = (0..self.slots.len()).find(|&shard| self.key(shard) == entry.key) else { continue };
            let session = entry.value.and_then(|value| {
                let stored: Stored = serde_json::from_str(&self.seal.open(&entry.key, &value)?).ok()?;
                (stored.intents == self.intents).then_some((stored.session, stored.count))
            });
            self.wished.retain(|wished| *wished != shard);
            let Some(slot) = self.slots.get_mut(shard) else { continue };
            let Some(mut runner) = slot.runner.take() else { continue };
            tracing::info!(shard, resume = session.is_some(), "took over a shard");
            // What was sent here the last time is no longer wanted.
            while runner.commands.try_recv().is_ok() {}
            let (session, count) = session.map_or_else(Default::default, |(session, count)| (Some(session), count));
            super::lock(&runner.stats.census).continue_from(count);
            *super::lock(&slot.progress) = session.clone();
            slot.before = session.clone();
            runner.machine.continue_from(session);
            slot.lost = false;
            slot.stop.send_replace(false);
            self.shards.set_status(shard, ShardStatus::Waiting);
            running.spawn(async move {
                let result = runner.run(Duration::ZERO).await;
                (runner, result)
            });
        }
        Ok(())
    }
}

/// How many of `total` shards a process should run: the same as the others, as far as they can, and more or less if
/// shards were moved. What cannot be divided stays with those that have more already. Also whether all of them together
/// are enough.
fn share(processes: &[Process], total: u32, me: &str) -> (u32, bool) {
    let mut others: Vec<_> = processes.iter().filter(|process| process.total_shards == total).collect();
    let at = |process: &Process, level: i64| (level + i64::from(process.extra)).clamp(0, process.max_shards.into());
    let covered = |level| others.iter().map(|process| at(process, level)).sum::<i64>();
    // Nobody has more extra shards than there are.
    let Some(level) = (-i64::from(total)..=2 * i64::from(total)).rev().find(|&level| covered(level) <= total.into())
    else {
        return (0, false);
    };
    let rest = i64::from(total) - covered(level);
    let mine = others.iter().find(|process| process.id == me).map_or(0, |process| at(process, level));
    others.retain(|process| at(process, level + 1) > at(process, level));
    let enough = rest == 0 || !others.is_empty();
    others.sort_by_key(|process| (Reverse(process.shards.len()), &process.id));
    let more = others.iter().zip(0..rest).any(|(process, _)| process.id == me);
    (mine as u32 + u32::from(more), enough)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Timestamp;

    #[test]
    fn shards_are_spread_evenly() {
        /// Limits and current shards of each process.
        fn share(processes: &[(u32, usize)], total: u32) -> Vec<u32> {
            let processes: Vec<_> = processes.iter().map(|&(most, runs)| (most, runs, 0)).collect();
            share_with_extra(&processes, total)
        }
        fn share_with_extra(processes: &[(u32, usize, i32)], total: u32) -> Vec<u32> {
            let info = |id| super::super::ShardInfo {
                id,
                status: ShardStatus::Connected,
                latency: None,
                identifies: 0,
                resumes: 0,
                missed_heartbeats: 0,
                guilds: 0,
                members: 0,
            };
            let process = |(id, &(max_shards, runs, extra)): (usize, &(u32, usize, i32))| Process {
                id: id.to_string(),
                shards: (0..runs as u32).map(info).collect(),
                started_at: Timestamp::now(),
                version: String::new(),
                total_shards: total,
                max_shards,
                extra,
                memory: None,
            };
            let processes: Vec<_> = processes.iter().enumerate().map(process).collect();
            processes.iter().map(|process| super::share(&processes, total, &process.id).0).collect()
        }
        const ANY: u32 = u32::MAX;
        assert_eq!(share(&[(ANY, 0)], 7), [7]);
        assert_eq!(share(&[(ANY, 0), (ANY, 7)], 7), [3, 4], "who has more keeps one more");
        assert_eq!(share(&[(ANY, 0); 3], 9), [3, 3, 3]);
        assert_eq!(share(&[(ANY, 2), (ANY, 2), (ANY, 0)], 4), [2, 1, 1], "a new process gets something");
        assert_eq!(share(&[(1, 0), (ANY, 0), (ANY, 0)], 9), [1, 4, 4], "a small process leaves more for the others");
        assert_eq!(share(&[(0, 0), (ANY, 0)], 4), [0, 4], "a process may run none");
        assert_eq!(share(&[(2, 2), (2, 0)], 9), [2, 2]);
        assert_eq!(share(&[(ANY, 1), (ANY, 0), (ANY, 1)], 2), [1, 0, 1]);

        let extra = share_with_extra;
        assert_eq!(extra(&[(ANY, 4, -1), (ANY, 4, 1)], 8), [3, 5], "a shard was moved");
        assert_eq!(extra(&[(ANY, 4, -4), (ANY, 4, 4)], 8), [0, 8]);
        assert_eq!(extra(&[(ANY, 0, 3)], 8), [8], "who gave them is gone");
        assert_eq!(extra(&[(ANY, 0, -3)], 8), [8]);
        assert_eq!(extra(&[(ANY, 0, 3), (ANY, 0, 3)], 4), [2, 2]);
        assert_eq!(extra(&[(ANY, 3, -1), (4, 3, 1), (ANY, 3, 0)], 9), [2, 4, 3]);
        assert_eq!(extra(&[(ANY, 3, -1), (3, 3, 1), (ANY, 3, 0)], 9), [3, 3, 3], "no more than its limit");
    }
}

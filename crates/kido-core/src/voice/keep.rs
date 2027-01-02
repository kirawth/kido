//! Brings calls back after a restart, or in the process that took over from the one that ran them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::{interval, timeout};

use super::player::Playing;
use super::{Call, Voice, VoiceError, lock};
use crate::app_event::AppEvent;
use crate::client::{Client, ClientBuilder};
use crate::cluster::Seal;
use crate::gateway::{ShardStatus, UpdateVoiceState};
use crate::handler::State;
use crate::model::{ChannelId, GuildId, Timestamp, UserId};
use crate::storage::Record;

const TABLE: &str = "calls";
/// A change is written after at most this time.
const TICK: Duration = Duration::from_secs(1);
/// Positions are written once in this many ticks.
const ALL: u32 = 5;
/// Nobody expects older calls to come back.
const OLDEST: Duration = Duration::from_secs(15 * 60);
/// How long Discord may take to let the bot leave.
const GRACE: Duration = Duration::from_secs(2);

/// A call is back after a restart, with its queue. Comes in the process that runs it now, if the bot has
/// [`ClientBuilder::keep_calls`].
///
/// This is the moment to follow its events again.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct CallRestored {
    /// The call.
    pub call: Call,
}

impl AppEvent for CallRestored {
    const NAME: &'static str = "call_restored";
}

/// What is left of a call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    at: Timestamp,
    channel: ChannelId,
    playing: Playing,
}

impl Saved {
    /// Whether only time has passed since.
    fn has_same_queue(&self, other: &Self) -> bool {
        self.channel == other.channel && self.playing.has_same_queue(&other.playing)
    }
}

/// A shard has a session.
struct Connected {
    shard: u32,
    /// Whether it is an old one.
    resumed: bool,
}

/// Calls that are on their way back. The sender tells them that Discord has let the bot leave.
#[derive(Default)]
struct Returning {
    /// Known once the bot runs.
    user: OnceLock<UserId>,
    calls: Mutex<HashMap<GuildId, Option<oneshot::Sender<()>>>>,
}

impl<S: State> ClientBuilder<S> {
    /// Lets calls go on after a restart: the bot joins their channels again, with the same queue, filters and
    /// settings. In a [`cluster`](crate::cluster) another process does this when the one with the call stops or
    /// crashes. The app event [`CallRestored`] tells when a call is back.
    ///
    /// Everything is in the [`storage`](Self::storage), encrypted with a key made from the token. So it needs one that
    /// outlives the bot, and in a cluster one that all processes share.
    ///
    /// Only files and addresses come back. What came from [`Source::reader`](super::Source::reader) or
    /// [`Source::pcm`](super::Source::pcm) is left out, and so is the history. A call that was over, or that ended more
    /// than 15 minutes ago, stays over.
    pub fn keep_calls(self) -> Self {
        let seal = Seal::new(self.token().trim().trim_start_matches("Bot "));
        let returning = Arc::new(Returning::default());
        let (sender, connected) = mpsc::unbounded_channel();
        let connected = Mutex::new(Some(connected));
        let (observer, last_seal, last_returning) = (returning.clone(), seal.clone(), returning.clone());
        self.observe_events(move |event| match event.name {
            "READY" | "RESUMED" => {
                let resumed = event.name == "RESUMED";
                // Nobody listens after the bot has stopped.
                let _ = event.shard.map(|shard| sender.send(Connected { shard, resumed }));
            }
            "VOICE_STATE_UPDATE" => observer.read(event.data),
            _ => {}
        })
        .on_start(async move |client: Client<S>| {
            if client.extension::<Voice>().is_none() {
                return Err("`keep_calls` needs `voice`".into());
            }
            let _ = returning.user.set(client.user_id());
            let connected = lock(&connected).take();
            if let Some(connected) = connected {
                let keeper = Keeper { client: client.clone(), seal, returning, written: HashMap::new() };
                client.spawn("calls", keeper.run(connected));
            }
            Ok(())
        })
        .on_stop_first(async move |client: Client<S>| {
            // In a cluster, another process has the calls already.
            if client.peers().is_none() {
                let (seal, returning) = (last_seal, last_returning);
                Keeper { client, seal, returning, written: HashMap::new() }.write(true).await;
            }
            Ok(())
        })
    }
}

impl Returning {
    /// Finds out from a voice state whether the bot has left.
    fn read(&self, data: &str) {
        #[derive(Deserialize)]
        struct State {
            guild_id: GuildId,
            channel_id: Option<ChannelId>,
            user_id: UserId,
        }
        let mut calls = lock(&self.calls);
        if calls.is_empty() {
            return;
        }
        if let Ok(State { guild_id, channel_id: None, user_id }) = serde_json::from_str(data)
            && self.user.get() == Some(&user_id)
            && let Some(left) = calls.get_mut(&guild_id).and_then(Option::take)
        {
            let _ = left.send(());
        }
    }
}

struct Keeper<S> {
    client: Client<S>,
    seal: Seal,
    returning: Arc<Returning>,
    /// What is in the storage.
    written: HashMap<GuildId, Saved>,
}

impl<S: State> Keeper<S> {
    async fn run(mut self, mut connected: mpsc::UnboundedReceiver<Connected>) -> crate::Result {
        let (mut ticks, mut count) = (interval(TICK), 0);
        // Shards whose calls are back.
        let mut known = HashSet::new();
        let mut work = JoinSet::new();
        loop {
            tokio::select! {
                Some(_) = work.join_next() => {}
                Some(Connected { shard, resumed }) = connected.recv() => if known.insert(shard) {
                    for (guild, saved) in self.find(shard).await {
                        let (left, has_left) = oneshot::channel();
                        lock(&self.returning.calls).insert(guild, Some(left));
                        // If it cannot come back, or ends at once, it has to be removed as well.
                        self.written.insert(guild, saved.clone());
                        let (client, returning) = (self.client.clone(), self.returning.clone());
                        work.spawn(async move {
                            if resumed {
                                leave(&client, guild, has_left).await;
                            }
                            bring_back(&client, guild, saved).await;
                            lock(&returning.calls).remove(&guild);
                        });
                    }
                },
                _ = ticks.tick() => {
                    count = (count + 1) % ALL;
                    // A shard may go to another process and come back later.
                    known.retain(|&shard| self.is_here(shard));
                    self.write(count == 0).await;
                }
            }
        }
    }

    fn is_here(&self, shard: u32) -> bool {
        self.client.shards().get(shard).is_some_and(|shard| shard.status != ShardStatus::Elsewhere)
    }

    /// Calls that a shard had.
    async fn find(&self, shard: u32) -> Vec<(GuildId, Saved)> {
        let records = match self.client.storage().list(TABLE).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(%error, "cannot read which calls the bot was in");
                return Vec::new();
            }
        };
        let mut found = Vec::new();
        for (key, record) in records {
            let Ok(guild) = key.parse::<GuildId>() else { continue };
            if self.client.shards().of_guild(guild) != shard || self.client.voice().call(guild).is_some() {
                continue;
            }
            let saved = self.seal.open(&key, &record.text).and_then(|text| serde_json::from_str::<Saved>(&text).ok());
            match saved {
                Some(saved) if Timestamp::now().as_millis() - saved.at.as_millis() < OLDEST.as_millis() as i64 => {
                    found.push((guild, saved));
                }
                _ => self.store(guild, None).await,
            }
        }
        found
    }

    /// Writes down what has changed, and with `all` also how far everything has played.
    async fn write(&mut self, all: bool) {
        let returning: HashSet<_> = lock(&self.returning.calls).keys().copied().collect();
        let calls = self.client.voice().calls();
        let here = |guild| self.is_here(self.client.shards().of_guild(guild));
        let gone = |guild: &GuildId| !returning.contains(guild) && calls.iter().all(|call| call.guild() != *guild);
        let over: Vec<_> = self.written.keys().copied().filter(gone).collect();
        let (over, moved): (Vec<_>, Vec<_>) = over.into_iter().partition(|guild| here(*guild));
        let calls: Vec<_> = calls
            .into_iter()
            .filter(|call| here(call.guild()) && !returning.contains(&call.guild()))
            .map(|call| (call.guild(), save(&call)))
            .filter(|(guild, saved)| all || self.written.get(guild).is_none_or(|old| !old.has_same_queue(saved)))
            .collect();
        for guild in over {
            self.store(guild, None).await;
            self.written.remove(&guild);
        }
        // The process that has them now writes about them.
        for guild in moved {
            self.written.remove(&guild);
        }
        for (guild, saved) in calls {
            self.store(guild, Some(&saved)).await;
            self.written.insert(guild, saved);
        }
    }

    /// Failures are logged, because music can go on without it.
    async fn store(&self, guild: GuildId, saved: Option<&Saved>) {
        let key = guild.to_string();
        let text = saved.and_then(|saved| serde_json::to_string(saved).ok());
        let new = text.map(|text| Record::new(self.seal.close(&key, &text)));
        let storage = self.client.storage();
        let write = async {
            // Only the process with the shard writes this, so it succeeds at once.
            loop {
                let old = storage.get(TABLE, &key).await?;
                if old == new || storage.swap(TABLE, &key, old.as_ref(), new.as_ref()).await? {
                    return Ok(());
                }
            }
        };
        let result: crate::Result = write.await;
        if let Err(error) = result {
            tracing::warn!(%guild, %error, "cannot write down a call, so it would not come back");
        }
    }
}

fn save(call: &Call) -> Saved {
    let wanted = call.0.wants.borrow().channel;
    Saved { at: Timestamp::now(), channel: call.channel().unwrap_or(wanted), playing: call.playing() }
}

/// For Discord the bot is still in the channel, and it starts a new session only for somebody who joins.
async fn leave<S>(client: &Client<S>, guild: GuildId, has_left: oneshot::Receiver<()>) {
    if client.shards().update_voice_state(UpdateVoiceState::leave(guild)).await.is_ok() {
        let _ = timeout(GRACE, has_left).await;
    }
}

async fn bring_back<S: State>(client: &Client<S>, guild: GuildId, saved: Saved) {
    // Somebody may have been faster, and then that call counts.
    if client.voice().call(guild).is_some() {
        return;
    }
    match client.voice().join(guild, saved.channel).await {
        Ok(call) => {
            call.play_again(saved.playing);
            tracing::info!(%guild, "a call goes on");
            client.emit(CallRestored { call });
        }
        // Yet another process has it.
        Err(VoiceError::WrongProcess) => {}
        Err(error) => tracing::warn!(%guild, %error, "a call could not go on"),
    }
}

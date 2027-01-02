//! Runs the shards of a bot with one process. It can change their number, and keep their sessions over a restart.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
use tokio_tungstenite::Connector;

use super::census::Count;
use super::identify::IdentifyQueue;
use super::session::{Identity, Machine, Session};
use super::shard::{Runner, stopped};
use super::{COMMAND_QUEUE, EVENT_QUEUE, GatewayError, Handle, Queue, START_SPACING, Shards, Stats, Wanted};
use crate::cluster::Seal;
use crate::http::HttpError;
use crate::model::event::EventKind;
use crate::model::presence::UpdatePresence;
use crate::model::{GuildId, Intents, Timestamp};

/// How long the old and the new shards both listen. Nobody gets an event this much later than others.
const OVERLAP: Duration = Duration::from_secs(5);
/// What came to a new shard earlier than this may have come to an old one before those began to take notes.
const EDGE: Duration = Duration::from_secs(2);
/// How long the next guild may take while the new shards start. Others have an outage.
const LOADING: Duration = Duration::from_secs(10);
/// How long handlers may keep the last events of the old shards waiting.
const DRAINING: Duration = Duration::from_secs(10);
/// How often the sessions are written down. After a crash, events from this time come twice.
const WRITE_DOWN: Duration = Duration::from_secs(2);
/// Discord forgets sessions after a few minutes.
const KEEP_SESSION: u64 = 10 * 60;

/// Why the number of shards could not be changed. The bot goes on with the old ones.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReshardError {
    /// In a cluster, processes with another number are started instead.
    #[error("in a cluster, start new processes with another number of shards and then stop the old ones")]
    Cluster,
    /// The bot has no connection to the gateway.
    #[error("the bot runs without the gateway, so it has no shards")]
    NoGateway,
    /// There has to be at least one shard.
    #[error("a bot needs at least one shard")]
    Zero,
    /// Every new shard uses up one of the sessions that Discord allows in a day.
    #[error("{needed} new sessions are needed, and Discord allows only {left} more today")]
    Sessions {
        /// How many the new shards need.
        needed: u32,
        /// How many are left.
        left: u32,
    },
    /// Discord could not be asked.
    #[error(transparent)]
    Http(#[from] HttpError),
    /// A new shard could not start.
    #[error(transparent)]
    Gateway(#[from] GatewayError),
    /// The bot stops.
    #[error("the bot stops")]
    Stopped,
}

/// An order to change the number of shards.
pub(crate) struct Order {
    pub total: u32,
    pub done: oneshot::Sender<Result<(), ReshardError>>,
}

/// What is the same for all shards.
pub(super) struct Plan {
    pub token: Box<str>,
    pub intents: Intents,
    pub presence: Option<UpdatePresence>,
    pub url: Arc<str>,
    pub tls: Connector,
    pub queue: Arc<IdentifyQueue>,
    pub wanted: Arc<Wanted>,
}

/// Shards that were not started yet.
pub(super) struct Draft {
    pub runners: Vec<Runner>,
    pub handles: Arc<[Handle]>,
    pub events: Vec<mpsc::Receiver<super::Incoming>>,
}

impl Plan {
    /// Makes shards that stop when `stop` turns true.
    pub fn draft(&self, total: u32, stop: &watch::Receiver<bool>, mode: Mode) -> Draft {
        let (mut runners, mut handles, mut events) = (Vec::new(), Vec::new(), Vec::new());
        for shard in 0..total {
            let (command_sender, commands) = mpsc::channel(COMMAND_QUEUE);
            let (event_sender, event_receiver) = mpsc::channel(EVENT_QUEUE);
            let stats = Arc::new(Stats::default());
            handles.push(Handle { stats: stats.clone(), commands: command_sender });
            events.push(event_receiver);
            let identity = Identity {
                token: self.token.clone(),
                intents: self.intents,
                shard,
                total,
                presence: self.presence.clone(),
            };
            runners.push(Runner {
                id: shard,
                machine: Machine::new(identity),
                url: self.url.clone(),
                tls: self.tls.clone(),
                queue: self.queue.clone(),
                wanted: self.wanted.clone(),
                stats,
                events: event_sender,
                commands,
                stop: stop.clone(),
                progress: None,
                feed: Arc::new(Feed::new(mode)),
            });
        }
        Draft { runners, handles: handles.into(), events }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Mode {
    /// Events go to the bot.
    Live = 0,
    /// The same, and the shard takes notes of them, because another one will take its place.
    Noting = 1,
    /// The bot gets the events from others for now.
    Held = 2,
    /// Events go to the bot, except for those that it has had from the old shards.
    Comparing = 3,
}

/// Where the events of a shard go while the number of shards changes.
pub(super) struct Feed {
    mode: AtomicU8,
    notes: Mutex<Notes>,
}

#[derive(Default)]
struct Notes {
    /// How often each event went to the bot.
    given: HashMap<u64, u32>,
    held: Held,
    /// What the old shards gave to the bot, and until when this one may still bring it.
    past: Option<(Arc<Mutex<Given>>, Instant)>,
}

/// How often the bot has had each event that no new shard has brought yet.
#[derive(Default)]
struct Given(HashMap<u64, u32>);

impl Given {
    fn add(&mut self, notes: HashMap<u64, u32>) {
        for (mark, count) in notes {
            *self.0.entry(mark).or_default() += count;
        }
    }

    /// Whether the bot has had this one. It counts once.
    fn take(&mut self, name: &str, data: &str) -> bool {
        let count = self.0.get_mut(&mark(name, data)).filter(|count| **count > 0);
        count.map(|count| *count -= 1).is_some()
    }
}

/// What a shard got that the bot does not listen to yet.
#[derive(Default)]
struct Held {
    ready: Option<String>,
    /// Guilds that Discord announced and has not sent yet.
    starting: HashSet<GuildId>,
    /// Guilds with an outage.
    down: HashSet<GuildId>,
    /// When the last guild came.
    moved: Option<Instant>,
    events: Vec<(Instant, String, String)>,
}

#[derive(Deserialize)]
struct Guild {
    id: GuildId,
    #[serde(default)]
    unavailable: bool,
}

#[derive(Deserialize)]
struct Announced {
    guilds: Vec<Guild>,
}

/// Tells events apart. Both sides get the same one, but maybe with its fields in another order.
fn mark(name: &str, data: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    match serde_json::from_str::<serde_json::Value>(data) {
        Ok(data) => sorted(&data).hash(&mut hasher),
        Err(_) => data.hash(&mut hasher),
    }
    hasher.finish()
}

/// The same text for the same value, also if something in the program makes `serde_json` keep the order of fields.
fn sorted(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            fields.iter().map(|(name, value)| format!("{name:?}:{},", sorted(value))).collect()
        }
        serde_json::Value::Array(values) => values.iter().map(|value| sorted(value) + ";").collect(),
        value => value.to_string(),
    }
}

impl Feed {
    pub fn new(mode: Mode) -> Self {
        Self { mode: AtomicU8::new(mode as u8), notes: Mutex::default() }
    }

    fn is(&self, mode: Mode) -> bool {
        self.mode.load(Ordering::Acquire) == mode as u8
    }

    /// Whether another shard takes the place of this one.
    pub fn is_noting(&self) -> bool {
        self.is(Mode::Noting)
    }

    /// Takes an event that the bot should not get now. Returns whether it did.
    pub fn take(&self, name: &str, data: &str) -> bool {
        if self.is(Mode::Live) {
            return false;
        }
        if self.is(Mode::Noting) {
            *super::lock(&self.notes).given.entry(mark(name, data)).or_default() += 1;
            return false;
        }
        let mut notes = super::lock(&self.notes);
        // It may have changed while this waited.
        if self.is(Mode::Held) {
            notes.held.add(name, data);
            return true;
        }
        match &notes.past {
            Some((given, until)) if Instant::now() < *until => super::lock(given).take(name, data),
            Some(_) => {
                notes.past = None;
                // Unless the shard is replaced again in this moment.
                let (comparing, live) = (Mode::Comparing as u8, Mode::Live as u8);
                let _ = self.mode.compare_exchange(comparing, live, Ordering::AcqRel, Ordering::Acquire);
                false
            }
            None => false,
        }
    }

    /// Whether the shard has everything that it needs to take over.
    fn is_ready(&self) -> bool {
        let held = &super::lock(&self.notes).held;
        held.ready.is_some() && (held.starting.is_empty() || held.moved.is_none_or(|moved| moved.elapsed() > LOADING))
    }
}

impl Held {
    fn add(&mut self, name: &str, data: &str) {
        let now = Instant::now();
        let guild = || serde_json::from_str::<Guild>(data).ok();
        match EventKind::from_name(name) {
            Some(EventKind::Ready) => {
                // A new session begins from the start.
                let announced = serde_json::from_str(data).unwrap_or(Announced { guilds: Vec::new() });
                *self = Self {
                    ready: Some(data.to_owned()),
                    starting: announced.guilds.iter().map(|guild| guild.id).collect(),
                    moved: Some(now),
                    ..Self::default()
                };
                return;
            }
            Some(EventKind::GuildCreate) => {
                let Some(guild) = guild() else { return };
                self.moved = Some(now);
                let is_first = self.starting.remove(&guild.id);
                if guild.unavailable {
                    self.down.insert(guild.id);
                } else {
                    self.down.remove(&guild.id);
                }
                // The bot knows it from the old shard.
                if is_first {
                    return;
                }
            }
            Some(EventKind::GuildDelete) => {
                let Some(guild) = guild() else { return };
                self.starting.remove(&guild.id);
                if guild.unavailable {
                    self.down.insert(guild.id);
                } else {
                    self.down.remove(&guild.id);
                }
            }
            _ => {}
        }
        // Only the last seconds can be needed.
        if self.events.len() % 1024 == 1023 {
            self.events.retain(|(at, ..)| now.duration_since(*at) < 3 * (OVERLAP + DRAINING));
        }
        self.events.push((now, name.to_owned(), data.to_owned()));
    }
}

/// Runs shards until the bot stops or one of them cannot go on.
pub(super) struct Director {
    pub plan: Plan,
    pub shards: Shards,
    pub orders: mpsc::Receiver<Order>,
    /// Takes the queues of new shards.
    pub sets: mpsc::UnboundedSender<Vec<Queue>>,
    pub keep: Option<Keep>,
    pub set: Set,
    /// Ends when everything from the shards that run now is with the handlers.
    pub drained: mpsc::Receiver<()>,
    /// Shards that close their connections.
    pub leaving: Running,
}

pub(super) type Running = JoinSet<Result<(), GatewayError>>;

/// Shards that run together.
pub(super) struct Set {
    running: Running,
    feeds: Vec<Arc<Feed>>,
    /// How far each session has come, if they are kept.
    progress: Vec<Arc<Mutex<Option<Session>>>>,
    stop: watch::Sender<bool>,
}

impl Set {
    /// Starts shards, in the order that Discord allows.
    pub fn start(runners: Vec<Runner>, stop: watch::Sender<bool>, at_once: u32) -> Self {
        let feeds = runners.iter().map(|runner| runner.feed.clone()).collect();
        let progress = runners.iter().filter_map(|runner| runner.progress.clone()).collect();
        let mut running = JoinSet::new();
        for mut runner in runners {
            let group = runner.id / at_once.max(1);
            running.spawn(async move { runner.run(START_SPACING * group).await });
        }
        Self { running, feeds, progress, stop }
    }

    /// The reason if one of them has ended although nobody told it to.
    fn failure(&mut self) -> Option<GatewayError> {
        match self.running.try_join_next()? {
            Ok(Err(error)) => Some(error),
            // One that panicked is reported by the runtime.
            Ok(Ok(())) | Err(_) => Some(GatewayError::NotRunning),
        }
    }
}

/// Why a change was given up.
enum Trouble {
    /// Only the new shards.
    New(ReshardError),
    /// An old one, which ends the bot.
    Old(GatewayError),
}

impl Director {
    pub async fn run(mut self, mut stop: watch::Receiver<bool>) -> Result<(), GatewayError> {
        let mut write_down = interval(WRITE_DOWN);
        write_down.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut result = Ok(());
        loop {
            tokio::select! {
                () = stopped(&mut stop) => break,
                Some(ended) = self.set.running.join_next() => {
                    result = ended.unwrap_or(Err(GatewayError::NotRunning));
                    break;
                }
                Some(_) = self.leaving.join_next() => {}
                _ = write_down.tick(), if self.keep.is_some() => self.write_down(false).await,
                Some(Order { total, done }) = self.orders.recv() => {
                    let changed = match self.reshard(total, &stop).await {
                        Ok(()) => Ok(()),
                        Err(Trouble::New(error)) => Err(error),
                        Err(Trouble::Old(error)) => {
                            result = Err(error);
                            Err(ReshardError::Stopped)
                        }
                    };
                    // Nobody may be waiting for the answer.
                    let _ = done.send(changed);
                    if result.is_err() {
                        break;
                    }
                }
            }
        }
        self.set.stop.send_replace(true);
        while let Some(ended) = self.set.running.join_next().await {
            result = result.and(ended.unwrap_or(Err(GatewayError::NotRunning)));
        }
        while self.leaving.join_next().await.is_some() {}
        // A session that Discord has refused is of no use.
        if result.is_ok() {
            self.write_down(true).await;
        }
        result
    }

    async fn write_down(&mut self, is_last: bool) {
        let Some(keep) = &mut self.keep else { return };
        let sessions = self.set.progress.iter().map(|progress| super::lock(progress).clone());
        let counts = (0..).map(|shard| self.shards.count(shard));
        keep.write(sessions.zip(counts).collect(), self.plan.intents, is_last).await;
    }

    /// Starts new shards beside the old ones, and lets them take over once all are connected. Until then the bot gets
    /// its events from the old ones. For some seconds both listen, so that none is lost, and the notes of the old
    /// ones tell which the bot has had.
    async fn reshard(&mut self, total: u32, stop: &watch::Receiver<bool>) -> Result<(), Trouble> {
        tracing::info!(before = self.shards.len(), total, "changing the number of shards");
        self.plan.presence = super::lock(&self.shards.presence).clone().or(self.plan.presence.take());
        let (stop_new, stopped) = watch::channel(false);
        let mut draft = self.plan.draft(total, &stopped, Mode::Held);
        if self.keep.is_some() {
            draft.runners.iter_mut().for_each(|runner| runner.progress = Some(Arc::default()));
        }
        let mut new = Set::start(draft.runners, stop_new, self.plan.queue.at_once());
        self.wait(&mut new, None, stop).await?;
        let noted_from = Instant::now();
        for feed in &self.set.feeds {
            feed.mode.store(Mode::Noting as u8, Ordering::Release);
        }
        if let Err(trouble) = self.wait(&mut new, Some(noted_from + OVERLAP), stop).await {
            for feed in &self.set.feeds {
                feed.mode.store(Mode::Live as u8, Ordering::Release);
                super::lock(&feed.notes).given.clear();
            }
            return Err(trouble);
        }

        // From here on nothing can go wrong anymore.
        let (end, drained) = mpsc::channel(1);
        let mut drained = std::mem::replace(&mut self.drained, drained);
        let old = std::mem::replace(&mut self.set, new);
        old.stop.send_replace(true);
        if timeout(DRAINING, drained.recv()).await.is_err() {
            tracing::warn!(
                "the handlers are behind, so some events of the old shards may be handled later than newer ones"
            );
        }
        self.leaving = old.running;
        let mut given = Given::default();
        for feed in &old.feeds {
            given.add(std::mem::take(&mut super::lock(&feed.notes).given));
        }
        let given = Arc::new(Mutex::new(given));
        *self.shards.handles.write().unwrap_or_else(std::sync::PoisonError::into_inner) = draft.handles;
        let mut queues = Vec::new();
        for ((shard, feed), events) in (0..).zip(&self.set.feeds).zip(draft.events) {
            // The shard waits for this lock with its next event.
            let mut notes = super::lock(&feed.notes);
            let Held { ready, starting, mut down, events: held, .. } = std::mem::take(&mut notes.held);
            down.extend(starting);
            // Who follows sessions, such as a voice call, learns about the new one.
            if let Some(ready) = ready {
                self.plan.wanted.observe(shard, EventKind::Ready.name(), &ready);
            }
            let mut first = Vec::new();
            for (at, name, data) in held {
                if super::lock(&given).take(&name, &data) {
                    continue;
                }
                if at < noted_from + EDGE {
                    continue;
                }
                if name == EventKind::GuildDelete.name()
                    && let Ok(guild) = serde_json::from_str::<Guild>(&data)
                {
                    down.remove(&guild.id);
                }
                self.plan.wanted.observe(shard, &name, &data);
                first.extend(self.plan.wanted.decode(shard, &name, &data));
            }
            tracing::debug!(shard, events = first.len(), "the new shard takes over");
            queues.push(Queue { shard: Some(shard), events, first, down, end: Some(end.clone()) });
            // A new shard may be slower than the old ones were.
            notes.past = Some((given.clone(), Instant::now() + OVERLAP));
            feed.mode.store(Mode::Comparing as u8, Ordering::Release);
        }
        // Fails only if the bot is gone.
        let _ = self.sets.send(queues);
        tracing::info!(total, "changed the number of shards");
        Ok(())
    }

    /// Waits until this time, or until every new shard is ready.
    async fn wait(
        &mut self,
        new: &mut Set,
        until: Option<Instant>,
        stop: &watch::Receiver<bool>,
    ) -> Result<(), Trouble> {
        loop {
            if *stop.borrow() {
                return Err(Trouble::New(ReshardError::Stopped));
            }
            if let Some(error) = self.set.failure() {
                return Err(Trouble::Old(error));
            }
            if let Some(error) = new.failure() {
                return Err(Trouble::New(error.into()));
            }
            let is_done = match until {
                Some(until) => until <= Instant::now(),
                None => new.feeds.iter().all(|feed| feed.is_ready()),
            };
            if is_done {
                return Ok(());
            }
            sleep(Duration::from_millis(50)).await;
        }
    }
}

/// A file with the sessions of the last run.
pub(crate) struct Keep {
    file: PathBuf,
    seal: Seal,
    /// What was written the last time.
    written: String,
}

/// What is in the file.
#[derive(Serialize, Deserialize)]
struct Written {
    at: Timestamp,
    intents: Intents,
    shards: Vec<(Option<Session>, Count)>,
}

/// What the text in the file belongs to.
const PLACE: &str = "sessions";

impl Keep {
    pub fn new(file: PathBuf, seal: Seal) -> Self {
        Self { file, seal, written: String::new() }
    }

    /// Lets shards go on where they were. Returns their number, if the sessions can still be used.
    pub(super) fn read(&self, shards: Option<u32>, intents: Intents) -> Option<Vec<Option<(Session, Count)>>> {
        let text = std::fs::read_to_string(&self.file).ok()?;
        let written: Written = serde_json::from_str(&self.seal.open(PLACE, &text)?).ok()?;
        let age = Timestamp::now().as_secs().checked_sub(written.at.as_secs())?;
        let fits = written.intents == intents && shards.is_none_or(|shards| shards as usize == written.shards.len());
        let is_fresh = u64::try_from(age).is_ok_and(|age| age < KEEP_SESSION);
        (fits && is_fresh && !written.shards.is_empty()).then(|| {
            written.shards.into_iter().map(|(session, count)| session.map(|session| (session, count))).collect()
        })
    }

    async fn write(&mut self, shards: Vec<(Option<Session>, Count)>, intents: Intents, is_last: bool) {
        let Ok(text) = serde_json::to_string(&shards) else { return };
        // A quiet bot has nothing new, but its sessions must not look old.
        if text == self.written && !is_last && fastrand::u8(..32) > 0 {
            return;
        }
        let written = Written { at: Timestamp::now(), intents, shards };
        let Ok(content) = serde_json::to_string(&written) else { return };
        let content = self.seal.close(PLACE, &content);
        let file = self.file.clone();
        // Written beside the old one first, so that a crash never leaves half a file.
        let saved = tokio::task::spawn_blocking(move || {
            let beside = file.with_extension("new");
            std::fs::write(&beside, content).and_then(|()| std::fs::rename(&beside, &file))
        });
        match saved.await {
            Ok(Ok(())) => self.written = text,
            Ok(Err(error)) => tracing::warn!(%error, "could not write the sessions down"),
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_event_has_the_same_mark() {
        assert_eq!(
            mark("A", r#"{"a":[1,{"c":2,"b":null}],"d":"x"}"#),
            mark("A", r#"{ "d":"x", "a":[1,{"b":null,"c":2}]}"#)
        );
        assert_ne!(mark("A", r#"{"a":1}"#), mark("B", r#"{"a":1}"#));
        assert_ne!(mark("A", r#"{"a":1}"#), mark("A", r#"{"a":"1"}"#));
        assert_ne!(mark("A", r#"{"a":[1,2]}"#), mark("A", r#"{"a":[2,1]}"#));
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_shard_repeats_nothing() {
        let mut given = Given::default();
        given.add(HashMap::from([(mark("A", "1"), 2), (mark("A", "2"), 1)]));
        let feed = Feed::new(Mode::Comparing);
        feed.notes.lock().unwrap().past = Some((Arc::new(Mutex::new(given)), Instant::now() + OVERLAP));
        assert_eq!([feed.take("A", "1"), feed.take("A", "1"), feed.take("A", "1")], [true, true, false]);
        assert!(!feed.take("B", "2"));
        sleep(OVERLAP).await;
        assert!(!feed.take("A", "2"), "much later it is another one");
        assert!(feed.is(Mode::Live));
    }

    #[test]
    fn a_held_shard_is_ready_with_its_last_guild() {
        let feed = Feed::new(Mode::Held);
        assert!(!feed.is_ready());
        assert!(feed.take("READY", r#"{"guilds":[{"id":"1"},{"id":"2"}]}"#));
        feed.take("GUILD_CREATE", r#"{"id":"1"}"#);
        feed.take("GUILD_DELETE", r#"{"id":"1","unavailable":true}"#);
        assert!(!feed.is_ready());
        feed.take("GUILD_CREATE", r#"{"id":"3"}"#);
        feed.take("GUILD_CREATE", r#"{"id":"2"}"#);
        assert!(feed.is_ready());
        let held = &feed.notes.lock().unwrap().held;
        let names: Vec<_> = held.events.iter().map(|(_, name, data)| (name.as_str(), data.len())).collect();
        assert_eq!(names, [("GUILD_DELETE", 29), ("GUILD_CREATE", 10)], "the bot knows the announced ones");
        assert_eq!(held.down, HashSet::from([GuildId::new(1)]));
    }
}

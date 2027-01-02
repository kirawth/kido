//! Work for later: reminders, bans that end, and jobs of every day.
//!
//! ```
//! use std::time::Duration;
//!
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::handler::State;
//! use kido_core::model::{GuildId, UserId};
//! use kido_core::schedule::{Every, Task};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct Unban {
//!     guild: GuildId,
//!     user: UserId,
//! }
//!
//! impl<S: State> Task<S> for Unban {
//!     const NAME: &'static str = "unban";
//!
//!     async fn run(self, client: Client<S>) -> Result {
//!         client.http().delete_guild_ban(self.guild, self.user, Default::default()).await?;
//!         Ok(())
//!     }
//! }
//!
//! async fn ban_for_a_week(client: &Client, guild: GuildId, user: UserId) -> Result {
//!     client.http().create_guild_ban(guild, user, Default::default()).await?;
//!     client.tasks::<Unban>().after(Duration::from_secs(7 * 24 * 60 * 60), &Unban { guild, user }).await?;
//!     Ok(())
//! }
//!
//! async fn good_morning(_: Client) -> Result {
//!     Ok(())
//! }
//!
//! let bot = Client::builder("token").task::<Unban>().every("good morning", Every::day(8, 0), good_morning);
//! ```
//!
//! Tasks are remembered in the [`storage`](crate::storage), and run as soon as possible if their time came while the
//! bot was off. With a storage that several processes share, each task runs in only one of them.
//!
//! If a process dies in the middle of a task, the task runs again after a minute. So it can happen that something is
//! done twice, and never that it is forgotten.

use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::client::Client;
use crate::handler::State;
use crate::model::Timestamp;
use crate::storage::{AnyStorage, Record};
use crate::{BoxFuture, Error, Result};

/// How long a process may be silent until another one takes its task.
const LEASE: Duration = Duration::from_secs(60);
/// How often to look for what other processes have added.
const LOOK: Duration = Duration::from_secs(30);
/// Tasks of one kind that are looked at together.
const PART: usize = 50;
/// Tasks that run at the same time in one process.
const AT_ONCE: usize = 100;
/// The table of [`ClientBuilder::every`](crate::client::ClientBuilder::every).
const EVERY: &str = "every";

/// Work for later. Add it with [`ClientBuilder::task`](crate::client::ClientBuilder::task), and plan it with
/// [`Client::tasks`].
pub trait Task<S: State>: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// A name that no other task has. Changing it leaves planned tasks behind.
    const NAME: &'static str;
    /// How often to try it if it fails. The time between is 10 seconds at first, and grows up to an hour.
    const ATTEMPTS: u32 = 5;

    /// Does it. An error goes to [`ClientBuilder::on_error`](crate::client::ClientBuilder::on_error).
    fn run(self, client: Client<S>) -> impl Future<Output = Result> + Send;
}

#[derive(Serialize, Deserialize)]
struct Planned<T> {
    data: T,
    /// How often it was tried.
    #[serde(default)]
    tried: u32,
}

/// The planned tasks of one kind, from [`Client::tasks`].
pub struct Tasks<'a, S, T> {
    client: &'a Client<S>,
    table: String,
    task: PhantomData<fn() -> T>,
}

impl<S, T> fmt::Debug for Tasks<'_, S, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tasks").field("table", &self.table).finish_non_exhaustive()
    }
}

impl<S: State> Client<S> {
    /// Plans tasks, and finds those that are planned. See [`schedule`](crate::schedule).
    pub fn tasks<T: Task<S>>(&self) -> Tasks<'_, S, T> {
        Tasks { client: self, table: table::<S, T>(), task: PhantomData }
    }
}

fn table<S: State, T: Task<S>>() -> String {
    format!("task:{}", T::NAME)
}

/// An ID that nobody has used yet.
pub(crate) fn new_id() -> String {
    format!("{:016x}", fastrand::u64(..))
}

impl<S: State, T: Task<S>> Tasks<'_, S, T> {
    /// Plans a task for some time from now. Returns its ID.
    pub async fn after(&self, time: Duration, task: &T) -> Result<String> {
        self.at(self.client.clock().now() + time, task).await
    }

    /// Plans a task for a certain time. Returns its ID.
    pub async fn at(&self, time: Timestamp, task: &T) -> Result<String> {
        let id = new_id();
        self.set(&id, time, task).await?;
        Ok(id)
    }

    /// Plans a task with an ID of your own, such as `{guild}:{user}`. If there is one with this ID, it is
    /// replaced.
    pub async fn set(&self, id: &str, time: Timestamp, task: &T) -> Result {
        let new = Record::new(serde_json::to_string(&Planned { data: task, tried: 0 })?).at(time);
        put(self.client.storage(), &self.table, id, Some(&new)).await?;
        self.client.shared().planned.notify_one();
        Ok(())
    }

    /// Takes a task out of the plan. Returns `false` if there is none with this ID. One that runs already goes on.
    pub async fn cancel(&self, id: &str) -> Result<bool> {
        put(self.client.storage(), &self.table, id, None).await
    }

    /// Finds a task and its time.
    pub async fn get(&self, id: &str) -> Result<Option<(Timestamp, T)>> {
        Ok(self.client.storage().get(&self.table, id).await?.and_then(read))
    }

    /// Every task with its ID and time, in no particular order.
    pub async fn list(&self) -> Result<Vec<(String, Timestamp, T)>> {
        let all = self.client.storage().list(&self.table).await?;
        Ok(all.into_iter().filter_map(|(id, record)| read(record).map(|(at, task)| (id, at, task))).collect())
    }
}

fn read<T: DeserializeOwned>(record: Record) -> Option<(Timestamp, T)> {
    let planned: Planned<T> = serde_json::from_str(&record.text).ok()?;
    Some((record.at?, planned.data))
}

/// Writes a record, whatever was there. Returns whether there was one.
pub(crate) async fn put(storage: &dyn AnyStorage, table: &str, key: &str, new: Option<&Record>) -> Result<bool> {
    loop {
        let old = storage.get(table, key).await?;
        if storage.swap(table, key, old.as_ref(), new).await? {
            return Ok(old.is_some());
        }
    }
}

/// A day of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(missing_docs, clippy::exhaustive_enums, reason = "there will be no others")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// When something happens again and again, for
/// [`ClientBuilder::every`](crate::client::ClientBuilder::every).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Every {
    /// Milliseconds from one time to the next.
    length: i64,
    /// The first time after the beginning of 1970. `None` counts from the start of the bot.
    start: Option<i64>,
}

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

impl Every {
    /// Again after this time, at least one second. It is counted on over a restart of the bot.
    pub fn time(time: Duration) -> Self {
        Self { length: i64::try_from(time.as_millis()).unwrap_or(i64::MAX).max(1_000), start: None }
    }

    /// Each hour at this minute.
    pub fn hour(minute: u32) -> Self {
        Self { length: 60 * MINUTE, start: Some(i64::from(minute % 60) * MINUTE) }
    }

    /// Each day at this time in UTC.
    pub fn day(hour: u32, minute: u32) -> Self {
        Self { length: DAY, start: Some(i64::from(hour % 24 * 60 + minute % 60) * MINUTE) }
    }

    /// Each week on this day, at this time in UTC.
    pub fn week(day: Weekday, hour: u32, minute: u32) -> Self {
        // 1970 began with a Thursday.
        let days = (day as i64 - Weekday::Thursday as i64).rem_euclid(7);
        Self { length: 7 * DAY, start: Self::day(hour, minute).start.map(|start| start + days * DAY) }
    }

    /// Takes the time of day as that of another timezone, given in minutes before UTC, such as 120 for UTC+2.
    /// Kido does not know when clocks change for the summer.
    #[must_use]
    pub fn offset(self, minutes: i32) -> Self {
        Self { start: self.start.map(|start| start - i64::from(minutes) * MINUTE), ..self }
    }

    /// The next time after this one.
    fn next(self, now: Timestamp) -> Timestamp {
        let now = now.as_millis();
        Timestamp::from_millis(match self.start {
            Some(start) => now + self.length - (now - start).rem_euclid(self.length),
            None => now.saturating_add(self.length),
        })
    }
}

/// A kind of work that is kept in a table, with a time for each record.
pub(crate) trait Kind<S>: Send + Sync {
    fn table(&self) -> &str;

    /// Prepares the table when the bot starts.
    fn prepare<'a>(&'a self, _: &'a Client<S>) -> BoxFuture<'a, Result> {
        Box::pin(async { Ok(()) })
    }

    /// Works on a record whose time has come.
    fn run(&self, due: Due<S>) -> BoxFuture<'static, Result>;
}

/// A record whose time has come.
pub(crate) struct Due<S> {
    pub client: Client<S>,
    pub table: String,
    pub key: String,
    record: tokio::sync::Mutex<Record>,
}

impl<S: State> Due<S> {
    fn later(&self, time: Duration) -> Timestamp {
        self.client.clock().now() + time
    }

    pub async fn text(&self) -> String {
        self.record.lock().await.text.clone()
    }

    /// Writes the record, unless somebody else has done so. Returns whether it is still ours.
    pub async fn write(&self, new: Option<Record>) -> Result<bool> {
        let mut record = self.record.lock().await;
        let done = self.client.storage().swap(&self.table, &self.key, Some(&*record), new.as_ref()).await?;
        if let Some(new) = new.filter(|_| done) {
            *record = new;
        }
        Ok(done)
    }

    /// Takes the record for some time, or keeps it, with another text if there is one.
    pub async fn hold(&self, text: Option<String>) -> Result<bool> {
        let text = match text {
            Some(text) => text,
            None => self.text().await,
        };
        self.write(Some(Record::new(text).at(self.later(LEASE)))).await
    }

    /// Does some work, and holds the record all the time. `None` if it was lost to somebody else.
    pub async fn work<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let keep = async {
            loop {
                sleep(LEASE / 3).await;
                match self.hold(None).await {
                    Ok(true) => {}
                    Ok(false) => return,
                    // It may work the next time, and if not, somebody else has it by then.
                    Err(error) => tracing::warn!(%error, table = self.table, "could not extend a task"),
                }
            }
        };
        tokio::select! {
            result = work => Some(result),
            () = keep => None,
        }
    }

    /// Plans another attempt.
    pub async fn again(&self, text: String, tried: u32) -> Result<bool> {
        let wait = Duration::from_secs(10).saturating_mul(4_u32.saturating_pow(tried.saturating_sub(1)));
        self.write(Some(Record::new(text).at(self.later(wait.min(Duration::from_secs(60 * 60)))))).await
    }
}

/// The [`Kind`] of a [`Task`].
pub(crate) struct TaskKind<T> {
    table: String,
    task: PhantomData<fn() -> T>,
}

impl<T> TaskKind<T> {
    pub fn new<S: State>() -> Self
    where
        T: Task<S>,
    {
        Self { table: table::<S, T>(), task: PhantomData }
    }
}

impl<S: State, T: Task<S>> Kind<S> for TaskKind<T> {
    fn table(&self) -> &str {
        &self.table
    }

    fn run(&self, due: Due<S>) -> BoxFuture<'static, Result> {
        Box::pin(async move {
            let text = due.text().await;
            let Ok(Planned { data, tried }) = serde_json::from_str::<Planned<T>>(&text) else {
                // An update of the bot may be rolled back, so it is not deleted.
                due.again(text, 10).await?;
                return Err(format!("a task `{}` was planned with other fields than it has now", T::NAME).into());
            };
            let tried = tried + 1;
            let text = serde_json::to_string(&Planned { data: &data, tried })?;
            if !due.hold(Some(text.clone())).await? {
                return Ok(());
            }
            let run = crate::client::catch_panic(data.run(due.client.clone()));
            let Some(result) = due.work(run).await else { return Ok(()) };
            if result.is_err() && tried < T::ATTEMPTS {
                due.again(text, tried).await?;
            } else {
                due.write(None).await?;
            }
            result
        })
    }
}

type Work<S> = Box<dyn Fn(Client<S>) -> BoxFuture<'static, Result> + Send + Sync>;

/// Something that happens again and again. Each has a record in the same table.
pub(crate) struct Recurring<S> {
    pub name: String,
    pub every: Every,
    pub work: Work<S>,
}

pub(crate) struct EveryKind<S>(pub Vec<Recurring<S>>);

impl<S: State> Kind<S> for EveryKind<S> {
    fn table(&self) -> &str {
        EVERY
    }

    fn prepare<'a>(&'a self, client: &'a Client<S>) -> BoxFuture<'a, Result> {
        Box::pin(async move {
            for Recurring { name, every, .. } in &self.0 {
                let text = serde_json::to_string(every)?;
                let old = client.storage().get(EVERY, name).await?;
                // A time that has passed is made up for, unless the plan has changed.
                if old.as_ref().is_none_or(|old| old.text != text) {
                    let new = Record::new(text).at(every.next(client.clock().now()));
                    client.storage().swap(EVERY, name, old.as_ref(), Some(&new)).await?;
                }
            }
            Ok(())
        })
    }

    fn run(&self, due: Due<S>) -> BoxFuture<'static, Result> {
        let Some(found) = self.0.iter().find(|recurring| recurring.name == due.key) else {
            return Box::pin(async move {
                // Another version of the bot may still have it.
                due.write(Some(Record::new(due.text().await))).await?;
                Ok(())
            });
        };
        let (every, work) = (found.every, (found.work)(due.client.clone()));
        Box::pin(async move {
            let next = Record::new(due.text().await).at(every.next(due.client.clock().now()));
            if due.write(Some(next)).await? { crate::client::catch_panic(work).await } else { Ok(()) }
        })
    }
}

/// What to do with errors.
pub(crate) type Report<S> = Arc<dyn Fn(Client<S>, String, Error) -> BoxFuture<'static, ()> + Send + Sync>;

/// Prepares the tables. Returns those that are ready, the others are tried again later.
pub(crate) async fn prepare<S>(client: &Client<S>, kinds: &[Arc<dyn Kind<S>>]) -> HashSet<usize> {
    let mut prepared = HashSet::new();
    for (index, kind) in kinds.iter().enumerate() {
        match kind.prepare(client).await {
            Ok(()) => drop(prepared.insert(index)),
            Err(error) => tracing::warn!(%error, table = kind.table(), "could not prepare tasks"),
        }
    }
    prepared
}

/// Runs what is due until the bot stops.
pub(crate) async fn run<S: State>(
    client: Client<S>,
    kinds: Vec<Arc<dyn Kind<S>>>,
    mut prepared: HashSet<usize>,
    report: Report<S>,
) {
    if kinds.is_empty() {
        return;
    }
    let mut running = JoinSet::new();
    // What this process is working on. With a manual clock, a task can look forgotten while it runs.
    let here = Arc::new(Mutex::new(HashSet::<(usize, String)>::new()));
    loop {
        let now = client.clock().now();
        let mut next = now + LOOK;
        for (index, kind) in kinds.iter().enumerate() {
            let looked = async {
                if !prepared.contains(&index) {
                    kind.prepare(&client).await?;
                }
                client.storage().due(kind.table(), PART).await
            };
            let found = match looked.await {
                Ok(found) => found,
                Err(error) => {
                    tracing::warn!(%error, table = kind.table(), "could not look for tasks");
                    continue;
                }
            };
            prepared.insert(index);
            for (key, record) in found {
                let Some(at) = record.at else { continue };
                if at > now || running.len() >= AT_ONCE {
                    next = next.min(at.max(now + Duration::from_secs(1)));
                    break;
                }
                let mine = (index, key.clone());
                if !here.lock().unwrap_or_else(PoisonError::into_inner).insert(mine.clone()) {
                    continue;
                }
                let name = format!("{} {key}", kind.table());
                let due = Due { client: client.clone(), table: kind.table().to_owned(), key, record: record.into() };
                let (work, client, report, here) = (kind.run(due), client.clone(), report.clone(), here.clone());
                running.spawn(async move {
                    let result = work.await;
                    here.lock().unwrap_or_else(PoisonError::into_inner).remove(&mine);
                    client.shared().planned.notify_one();
                    if let Err(error) = result {
                        report(client, name, error).await;
                    }
                });
            }
        }
        tokio::select! {
            () = client.stopping() => break,
            () = client.clock().sleep_until(next) => {}
            () = sleep(LOOK) => {}
            () = client.shared().planned.notified() => {}
        }
        while running.try_join_next().is_some() {}
    }
    let end = async { while running.join_next().await.is_some() {} };
    if timeout(crate::client::GRACE, end).await.is_err() {
        tracing::warn!("some tasks were cut off, they run again after the next start");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_next_time() {
        let next = |every: Every, now: &str| every.next(now.parse().unwrap()).to_string().replace(".000000+00:00", "");
        // A Saturday.
        let now = "2027-01-02T10:30:00Z";
        assert_eq!(next(Every::time(Duration::from_secs(90)), now), "2027-01-02T10:31:30");
        assert_eq!(next(Every::hour(15), now), "2027-01-02T11:15:00");
        assert_eq!(next(Every::hour(30), now), "2027-01-02T11:30:00");
        assert_eq!(next(Every::day(18, 5), now), "2027-01-02T18:05:00");
        assert_eq!(next(Every::day(8, 0), now), "2027-01-03T08:00:00");
        assert_eq!(next(Every::day(12, 0).offset(120), now), "2027-01-03T10:00:00");
        assert_eq!(next(Every::week(Weekday::Sunday, 0, 0), now), "2027-01-03T00:00:00");
        assert_eq!(next(Every::week(Weekday::Saturday, 10, 0), now), "2027-01-09T10:00:00");
        assert_eq!(next(Every::week(Weekday::Monday, 1, 0).offset(-300), now), "2027-01-04T06:00:00");
    }
}

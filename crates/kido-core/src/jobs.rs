//! Long work in the background, such as a role for every member or a message to a thousand people.
//!
//! A [`Job`] goes through a list. It is remembered in the [`storage`](crate::storage), so it goes on after a restart,
//! and with a shared storage it runs in only one process.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::handler::State;
//! use kido_core::jobs::Job;
//! use kido_core::model::{GuildId, RoleId, UserId};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct GiveRole {
//!     guild: GuildId,
//!     role: RoleId,
//! }
//!
//! impl<S: State> Job<S> for GiveRole {
//!     type Item = UserId;
//!
//!     const NAME: &'static str = "give_role";
//!
//!     async fn run(&self, client: &Client<S>, user: &UserId) -> Result {
//!         client.http().add_guild_member_role(self.guild, *user, self.role).await?;
//!         Ok(())
//!     }
//! }
//!
//! async fn start(client: &Client, job: GiveRole, members: Vec<UserId>) -> Result {
//!     let id = client.jobs::<GiveRole>().start(&job, &members).await?;
//!     // Later, such as after a click on "Refresh":
//!     if let Some(status) = client.jobs::<GiveRole>().status(&id).await? {
//!         println!("{} of {}", status.done, status.total);
//!     }
//!     Ok(())
//! }
//!
//! let bot = Client::builder("token").job::<GiveRole>();
//! ```

use std::fmt;
use std::marker::PhantomData;
use std::time::Duration;

use futures_util::{StreamExt, stream};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep};

use crate::app_event::AppEvent;
use crate::client::{Client, catch_panic};
use crate::handler::State;
use crate::schedule::{Due, Kind, new_id, put};
use crate::storage::Record;
use crate::{BoxFuture, Result};

/// Items that are stored together.
const PART: usize = 100;
/// How long the progress may be behind. After a crash, what was done since then is done again.
const SAVE: Duration = Duration::from_secs(2);
/// How long the status stays after the end.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// Work on each item of a list. Add it with [`ClientBuilder::job`](crate::client::ClientBuilder::job), and start it
/// with [`Client::jobs`].
pub trait Job<S: State>: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// What the list has in it.
    type Item: Serialize + DeserializeOwned + Send + Sync + 'static;

    /// A name that no other job has.
    const NAME: &'static str;
    /// Items that are worked on at the same time. Requests keep to Discord's limits by themselves.
    const AT_ONCE: usize = 1;
    /// How often to try an item if it fails.
    const ATTEMPTS: u32 = 3;

    /// Does the work for one item. After a crash, some items can come twice.
    fn run(&self, client: &Client<S>, item: &Self::Item) -> impl Future<Output = Result> + Send;
}

/// How far a job is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct JobStatus {
    /// Items that are finished, including those that failed.
    pub done: usize,
    /// Items that failed.
    pub failed: usize,
    /// All items.
    pub total: usize,
    /// Whether it still goes on.
    pub state: JobState,
}

/// Whether a job goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum JobState {
    /// It waits or runs.
    Active,
    /// It went through the whole list.
    Finished,
    /// Somebody cancelled it.
    Cancelled,
}

/// A job ended, for [`ClientBuilder::app_event`](crate::client::ClientBuilder::app_event).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct JobEnded {
    /// The name of the job.
    pub name: &'static str,
    /// Its ID from [`Jobs::start`].
    pub id: String,
    /// How it went.
    pub status: JobStatus,
}

impl AppEvent for JobEnded {
    const NAME: &'static str = "job_ended";
}

#[derive(Serialize, Deserialize)]
struct Stored<T> {
    job: T,
    status: JobStatus,
}

/// The jobs of one kind, from [`Client::jobs`].
pub struct Jobs<'a, S, J> {
    client: &'a Client<S>,
    job: PhantomData<fn() -> J>,
}

impl<S, J> fmt::Debug for Jobs<'_, S, J> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Jobs").finish_non_exhaustive()
    }
}

impl<S: State> Client<S> {
    /// Starts jobs, and finds those that run. See [`jobs`](crate::jobs).
    pub fn jobs<J: Job<S>>(&self) -> Jobs<'_, S, J> {
        Jobs { client: self, job: PhantomData }
    }
}

fn table<S: State, J: Job<S>>() -> String {
    format!("job:{}", J::NAME)
}

fn items_table<S: State, J: Job<S>>() -> String {
    format!("job-items:{}", J::NAME)
}

fn part_key(id: &str, part: usize) -> String {
    format!("{id}:{part}")
}

impl<S: State, J: Job<S>> Jobs<'_, S, J> {
    /// Starts a job in the background. Returns its ID.
    pub async fn start(&self, job: &J, items: &[J::Item]) -> Result<String> {
        let (id, storage, table) = (new_id(), self.client.storage(), items_table::<S, J>());
        for (part, items) in items.chunks(PART).enumerate() {
            let record = Record::new(serde_json::to_string(items)?);
            storage.swap(&table, &part_key(&id, part), None, Some(&record)).await?;
        }
        let status = JobStatus { done: 0, failed: 0, total: items.len(), state: JobState::Active };
        let record = Record::new(serde_json::to_string(&Stored { job, status })?).at(self.client.clock().now());
        storage.swap(&self::table::<S, J>(), &id, None, Some(&record)).await?;
        self.client.shared().planned.notify_one();
        Ok(id)
    }

    /// How far a job is, at most some seconds ago. `None` if there is no such job, or if it ended more than a day
    /// ago.
    pub async fn status(&self, id: &str) -> Result<Option<JobStatus>> {
        let Some(record) = self.client.storage().get(&table::<S, J>(), id).await? else { return Ok(None) };
        Ok(Some(serde_json::from_str::<Stored<serde::de::IgnoredAny>>(&record.text)?.status))
    }

    /// Stops a job within some seconds. Returns `false` if it has ended already.
    pub async fn cancel(&self, id: &str) -> Result<bool> {
        let (storage, table) = (self.client.storage(), table::<S, J>());
        loop {
            let Some(old) = storage.get(&table, id).await? else { return Ok(false) };
            let mut stored: Stored<J> = serde_json::from_str(&old.text)?;
            if stored.status.state != JobState::Active {
                return Ok(false);
            }
            stored.status.state = JobState::Cancelled;
            // Whoever runs it notices that the record is another one. It is due now, to be cleaned up.
            let new = Record::new(serde_json::to_string(&stored)?).at(self.client.clock().now());
            if storage.swap(&table, id, Some(&old), Some(&new)).await? {
                self.client.shared().planned.notify_one();
                return Ok(true);
            }
        }
    }

    /// Every job that runs or has ended in the last day, with its ID.
    pub async fn list(&self) -> Result<Vec<(String, J, JobStatus)>> {
        let all = self.client.storage().list(&table::<S, J>()).await?;
        let read = |(id, record): (String, Record)| {
            let Stored { job, status } = serde_json::from_str(&record.text).ok()?;
            Some((id, job, status))
        };
        Ok(all.into_iter().filter_map(read).collect())
    }
}

/// The [`Kind`] of a [`Job`].
pub(crate) struct JobKind<J> {
    table: String,
    job: PhantomData<fn() -> J>,
}

impl<J> JobKind<J> {
    pub fn new<S: State>() -> Self
    where
        J: Job<S>,
    {
        Self { table: table::<S, J>(), job: PhantomData }
    }
}

impl<S: State, J: Job<S>> Kind<S> for JobKind<J> {
    fn table(&self) -> &str {
        &self.table
    }

    fn run(&self, due: Due<S>) -> BoxFuture<'static, Result> {
        Box::pin(async move {
            let text = due.text().await;
            let Ok(mut stored) = serde_json::from_str::<Stored<J>>(&text) else {
                due.again(text, 10).await?;
                return Err(format!("a job `{}` was started with other fields than it has now", J::NAME).into());
            };
            // The list is deleted first, so without one there is only the status left.
            let ended = stored.status.state != JobState::Active;
            if ended && due.client.storage().get(&items_table::<S, J>(), &part_key(&due.key, 0)).await?.is_none() {
                due.write(None).await?;
                return Ok(());
            }
            if !due.hold(None).await? {
                return Ok(());
            }
            if !ended {
                let Some(result) = due.work(go_on(&due, &mut stored)).await else { return Ok(()) };
                if !result? {
                    return Ok(());
                }
                stored.status.state = JobState::Finished;
            }
            // The first part goes last, because it says whether there is something to clean up.
            for part in (0..stored.status.total.div_ceil(PART)).rev() {
                put(due.client.storage(), &items_table::<S, J>(), &part_key(&due.key, part), None).await?;
            }
            let kept = Record::new(serde_json::to_string(&stored)?).at(due.client.clock().now() + KEEP);
            if due.write(Some(kept)).await? {
                due.client.emit(JobEnded { name: J::NAME, id: due.key.clone(), status: stored.status });
            }
            Ok(())
        })
    }
}

/// Goes through the rest of the list. Returns `false` if somebody else has the job now, or it was cancelled.
async fn go_on<S: State, J: Job<S>>(due: &Due<S>, stored: &mut Stored<J>) -> Result<bool> {
    let mut saved = Instant::now();
    while stored.status.done < stored.status.total {
        let part = stored.status.done / PART;
        let record = due.client.storage().get(&items_table::<S, J>(), &part_key(&due.key, part)).await?;
        let record = record.ok_or("a part of the list of a job is gone")?;
        let items: Vec<J::Item> = serde_json::from_str(&record.text)?;
        let job = &stored.job;
        let rest = items.into_iter().skip(stored.status.done % PART);
        let mut results = stream::iter(rest.map(|item| try_item(job, &due.client, item))).buffered(J::AT_ONCE.max(1));
        let mut status = stored.status.clone();
        while let Some(ok) = results.next().await {
            status.done += 1;
            status.failed += usize::from(!ok);
            if saved.elapsed() >= SAVE || status.done == status.total {
                saved = Instant::now();
                if !due.hold(Some(serde_json::to_string(&Stored { job, status: status.clone() })?)).await? {
                    return Ok(false);
                }
            }
        }
        drop(results);
        if status.done == stored.status.done {
            return Err("a part of the list of a job is empty".into());
        }
        stored.status = status;
    }
    Ok(true)
}

async fn try_item<S: State, J: Job<S>>(job: &J, client: &Client<S>, item: J::Item) -> bool {
    for attempt in 1..=J::ATTEMPTS.max(1) {
        match catch_panic(job.run(client, &item)).await {
            Ok(()) => return true,
            Err(error) => tracing::debug!(%error, job = J::NAME, attempt, "an item of a job failed"),
        }
        if attempt < J::ATTEMPTS {
            sleep(Duration::from_secs(u64::from(attempt))).await;
        }
    }
    false
}

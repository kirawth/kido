use std::time::Duration;

use tokio::sync::mpsc;

use crate::BoxFuture;

/// The hub did not answer or refused. The bot goes on as well as it can and asks again later.
#[derive(Clone, Debug, thiserror::Error)]
#[error("the hub of the cluster failed: {0}")]
pub struct HubError(pub String);

/// A limit of so many uses in a stretch of time.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Window {
    /// What is limited.
    pub key: String,
    /// How often it may be used.
    pub limit: u32,
    /// How long the window lasts, counted from the first use.
    pub length: Duration,
}

impl Window {
    /// Describes a limit.
    pub fn new(key: impl Into<String>, limit: u32, length: Duration) -> Self {
        Self { key: key.into(), limit, length }
    }
}

/// An entry that one process owns at a time, with a value that outlives its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Entry {
    /// Its name.
    pub key: String,
    /// What the last owner left behind.
    pub value: Option<String>,
}

impl Entry {
    /// An entry with a value.
    pub fn new(key: impl Into<String>, value: Option<String>) -> Self {
        Self { key: key.into(), value }
    }
}

/// Who owns entries, and for how long without a word from it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Lease {
    /// The process.
    pub owner: String,
    /// Time after which others may take the entry.
    pub time: Duration,
    /// Time for which the value stays after that.
    pub keep: Duration,
}

impl Lease {
    /// Describes a lease.
    pub fn new(owner: impl Into<String>, time: Duration, keep: Duration) -> Self {
        Self { owner: owner.into(), time, keep }
    }
}

/// The place where the processes of a bot meet, such as Redis through `kido-redis`.
///
/// Each operation has to be atomic: two processes that call it at the same time must not both think that
/// they got the last use or the same entry. Check your own implementation with the tests in
/// `kido_core::cluster::conformance`, which needs the feature `conformance`.
pub trait Hub: Send + Sync + 'static {
    /// Uses every window once and returns zero, or uses none and returns how long to wait.
    ///
    /// A window that is not there yet starts with this use.
    fn take(&self, windows: Vec<Window>) -> impl Future<Output = Result<Duration, HubError>> + Send;

    /// Corrects a window: at most `remaining` uses are left, and it ends after this time.
    fn correct(
        &self,
        key: String,
        remaining: u32,
        ends_in: Duration,
    ) -> impl Future<Output = Result<(), HubError>> + Send;

    /// Takes at most `most` of these entries that nobody owns, in this order, and returns them.
    fn claim(
        &self,
        lease: Lease,
        keys: Vec<String>,
        most: usize,
    ) -> impl Future<Output = Result<Vec<Entry>, HubError>> + Send;

    /// Extends the lease of entries and stores their values. An entry whose lease ran out is taken again
    /// if it is still free. Returns the keys that belong to others now, whose values stay untouched.
    fn renew(&self, lease: Lease, entries: Vec<Entry>) -> impl Future<Output = Result<Vec<String>, HubError>> + Send;

    /// Stores the last values and gives the entries up. Those of others stay untouched.
    fn release(&self, lease: Lease, entries: Vec<Entry>) -> impl Future<Output = Result<(), HubError>> + Send;

    /// Announces a process with a text about it, and returns the ID and text of every living one, sorted by
    /// ID. It counts as living for this time. Zero takes it out.
    fn announce(
        &self,
        id: String,
        about: String,
        lives: Duration,
    ) -> impl Future<Output = Result<Vec<(String, String)>, HubError>> + Send;

    /// Settles a question. The first value wins, for as long as somebody asks within this time.
    fn agree(
        &self,
        key: String,
        value: String,
        lasts: Duration,
    ) -> impl Future<Output = Result<String, HubError>> + Send;

    /// Sends a message to every process that listens now, including this one.
    fn publish(&self, message: String) -> impl Future<Output = Result<(), HubError>> + Send;

    /// Passes on messages until it is dropped or `messages` is closed. It reconnects on its own.
    fn listen(&self, messages: mpsc::Sender<String>) -> impl Future<Output = ()> + Send;
}

type Answer<'a, T> = BoxFuture<'a, Result<T, HubError>>;

/// A [`Hub`] behind a pointer.
pub(crate) trait AnyHub: Send + Sync {
    fn take(&self, windows: Vec<Window>) -> Answer<'_, Duration>;
    fn correct(&self, key: String, remaining: u32, ends_in: Duration) -> Answer<'_, ()>;
    fn claim(&self, lease: Lease, keys: Vec<String>, most: usize) -> Answer<'_, Vec<Entry>>;
    fn renew(&self, lease: Lease, entries: Vec<Entry>) -> Answer<'_, Vec<String>>;
    fn release(&self, lease: Lease, entries: Vec<Entry>) -> Answer<'_, ()>;
    fn announce(&self, id: String, about: String, lives: Duration) -> Answer<'_, Vec<(String, String)>>;
    fn agree(&self, key: String, value: String, lasts: Duration) -> Answer<'_, String>;
    fn publish(&self, message: String) -> Answer<'_, ()>;
    fn listen(&self, messages: mpsc::Sender<String>) -> BoxFuture<'_, ()>;
}

/// A hub that is slower than this is as good as gone.
const PATIENCE: Duration = Duration::from_secs(2);

fn soon<'a, T: 'a>(answer: impl Future<Output = Result<T, HubError>> + Send + 'a) -> Answer<'a, T> {
    Box::pin(async move {
        tokio::time::timeout(PATIENCE, answer).await.unwrap_or_else(|_| Err(HubError("no answer in time".into())))
    })
}

impl<H: Hub> AnyHub for H {
    fn take(&self, windows: Vec<Window>) -> Answer<'_, Duration> {
        soon(Hub::take(self, windows))
    }

    fn correct(&self, key: String, remaining: u32, ends_in: Duration) -> Answer<'_, ()> {
        soon(Hub::correct(self, key, remaining, ends_in))
    }

    fn claim(&self, lease: Lease, keys: Vec<String>, most: usize) -> Answer<'_, Vec<Entry>> {
        soon(Hub::claim(self, lease, keys, most))
    }

    fn renew(&self, lease: Lease, entries: Vec<Entry>) -> Answer<'_, Vec<String>> {
        soon(Hub::renew(self, lease, entries))
    }

    fn release(&self, lease: Lease, entries: Vec<Entry>) -> Answer<'_, ()> {
        soon(Hub::release(self, lease, entries))
    }

    fn announce(&self, id: String, about: String, lives: Duration) -> Answer<'_, Vec<(String, String)>> {
        soon(Hub::announce(self, id, about, lives))
    }

    fn agree(&self, key: String, value: String, lasts: Duration) -> Answer<'_, String> {
        soon(Hub::agree(self, key, value, lasts))
    }

    fn publish(&self, message: String) -> Answer<'_, ()> {
        soon(Hub::publish(self, message))
    }

    fn listen(&self, messages: mpsc::Sender<String>) -> BoxFuture<'_, ()> {
        Box::pin(Hub::listen(self, messages))
    }
}

//! Waiting inside a handler for what users do next.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use crate::client::{Client, parse_component, parse_modal};
use crate::component::Component;
use crate::context::{BaseContext, ComponentContext, Context, ModalContext};
use crate::handler::State;
use crate::modal::Modal;
use crate::model::Intents;
use crate::model::event::MessageCreate;

/// Items that may wait to be collected. More are treated as if nobody was waiting.
const QUEUE: usize = 32;

type Accept<T> = Box<dyn Fn(&T) -> bool + Send + Sync>;

struct Entry<T> {
    id: u64,
    accept: Accept<T>,
    sender: mpsc::Sender<T>,
}

/// Collectors that wait for one kind of thing.
pub(crate) struct Registry<T> {
    entries: Mutex<Vec<Arc<Entry<T>>>>,
    next_id: AtomicU64,
    /// Number of entries, readable without the lock.
    pub count: Arc<AtomicUsize>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self { entries: Mutex::default(), next_id: AtomicU64::new(0), count: Arc::default() }
    }
}

impl<T: Clone> Registry<T> {
    fn change<R>(&self, change: impl FnOnce(&mut Vec<Arc<Entry<T>>>) -> R) -> R {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut entries);
        self.count.store(entries.len(), Ordering::Relaxed);
        result
    }

    fn add(&self, accept: Accept<T>) -> (u64, mpsc::Receiver<T>) {
        let (sender, receiver) = mpsc::channel(QUEUE);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.change(|entries| entries.push(Arc::new(Entry { id, accept, sender })));
        (id, receiver)
    }

    fn matching<'a>(&self, item: &'a T) -> impl Iterator<Item = Arc<Entry<T>>> + use<'a, T> {
        // Filters are user code, so they must not run while the lock is held.
        let entries =
            if self.count.load(Ordering::Relaxed) == 0 { Vec::new() } else { self.change(|entries| entries.clone()) };
        entries.into_iter().filter(|entry| {
            // They run in the task that hands out events, which a panic would end.
            catch_unwind(AssertUnwindSafe(|| (entry.accept)(item))).unwrap_or_else(|_| {
                tracing::error!("the filter of a collector panicked");
                false
            })
        })
    }

    /// Hands an item to the first collector that wants it.
    pub fn offer(&self, item: &T) -> bool {
        self.matching(item).any(|entry| entry.sender.try_send(item.clone()).is_ok())
    }

    /// Hands an item to every collector that wants it.
    pub fn offer_all(&self, item: &T) {
        for entry in self.matching(item) {
            // A full queue means the collector is not keeping up. It misses this one.
            let _ = entry.sender.try_send(item.clone());
        }
    }
}

pub(crate) struct Collectors<S> {
    pub interactions: Registry<BaseContext<S>>,
    pub messages: Registry<Arc<MessageCreate>>,
}

impl<S> Default for Collectors<S> {
    fn default() -> Self {
        Self { interactions: Registry::default(), messages: Registry::default() }
    }
}

/// Receives what users do until its time is over. Stops collecting when dropped.
///
/// Up to 32 items wait while the handler is busy with one.
#[must_use = "a collector stops when dropped"]
pub struct Collector<S: State, T, R: Clone + 'static = BaseContext<S>> {
    client: Client<S>,
    registry: fn(&Client<S>) -> &Registry<R>,
    id: u64,
    receiver: mpsc::Receiver<R>,
    read: fn(R) -> Option<T>,
    ends: Instant,
}

impl<S: State, T, R: Clone + 'static> fmt::Debug for Collector<S, T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collector").field("ends", &self.ends).finish_non_exhaustive()
    }
}

impl<S: State, T, R: Clone + 'static> Collector<S, T, R> {
    fn new(
        client: &Client<S>,
        registry: fn(&Client<S>) -> &Registry<R>,
        accept: Accept<R>,
        read: fn(R) -> Option<T>,
        time: Duration,
    ) -> Self {
        let (id, receiver) = registry(client).add(accept);
        Self { client: client.clone(), registry, id, receiver, read, ends: Instant::now() + time }
    }

    /// The next item. `None` once the time is over.
    pub async fn next(&mut self) -> Option<T> {
        loop {
            let Ok(item) = timeout_at(self.ends, self.receiver.recv()).await else {
                // From here on, clicks go to the component's own handler again.
                self.receiver.close();
                return None;
            };
            if let Some(item) = (self.read)(item?) {
                return Some(item);
            }
        }
    }
}

impl<S: State, T, R: Clone + 'static> Drop for Collector<S, T, R> {
    fn drop(&mut self) {
        (self.registry)(&self.client).change(|entries| entries.retain(|entry| entry.id != self.id));
    }
}

/// Collects messages.
pub type MessageCollector<S> = Collector<S, Arc<MessageCreate>, Arc<MessageCreate>>;

impl<S: State> Client<S> {
    /// Collects clicks on a component for some time. They no longer reach the component's own handler,
    /// so it does not have to be registered.
    ///
    /// The filter decides which ones to take. Check the user there: anyone who sees the message can click.
    pub fn collect_components<C: Component>(
        &self,
        time: Duration,
        filter: impl Fn(&C, &BaseContext<S>) -> bool + Send + Sync + 'static,
    ) -> Collector<S, (C, ComponentContext<S>)> {
        Collector::new(
            self,
            |client| &client.shared().collectors.interactions,
            Box::new(move |ctx| parse_component::<S, C>(ctx).is_some_and(|component| filter(&component, ctx))),
            |ctx| Some((parse_component(&ctx)?, Context::new(ctx, ()))),
            time,
        )
    }

    /// Collects submitted forms for some time. They no longer reach the modal's own handler, so it does
    /// not have to be registered.
    pub fn collect_modals<M: Modal>(
        &self,
        time: Duration,
        filter: impl Fn(&M, &BaseContext<S>) -> bool + Send + Sync + 'static,
    ) -> Collector<S, (M, ModalContext<S>)> {
        Collector::new(
            self,
            |client| &client.shared().collectors.interactions,
            Box::new(move |ctx| matches!(parse_modal::<S, M>(ctx), Some(Ok(form)) if filter(&form, ctx))),
            |ctx| Some((parse_modal(&ctx)?.ok()?, Context::new(ctx, ()))),
            time,
        )
    }

    /// Collects messages for some time. Event handlers and commands see them as well.
    ///
    /// The bot needs an intent for messages, and the message content intent to read them.
    pub fn collect_messages(
        &self,
        time: Duration,
        filter: impl Fn(&MessageCreate) -> bool + Send + Sync + 'static,
    ) -> MessageCollector<S> {
        if !self.shared().intents.intersects(Intents::GUILD_MESSAGES | Intents::DIRECT_MESSAGES) {
            tracing::warn!("collecting messages without an intent for them, so none will arrive");
        }
        Collector::new(
            self,
            |client| &client.shared().collectors.messages,
            Box::new(move |message| filter(message)),
            Some,
            time,
        )
    }
}

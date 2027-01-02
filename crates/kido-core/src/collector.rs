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
use crate::gateway::{AnyEvent, Collecting};
use crate::handler::State;
use crate::modal::Modal;
use crate::model::InteractionData;
use crate::model::event::{Event, EventKind, MessageCreate};
use crate::monitor::waited_for_users;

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
    count: AtomicUsize,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self { entries: Mutex::default(), next_id: AtomicU64::new(0), count: AtomicUsize::new(0) }
    }
}

impl<T: Clone> Registry<T> {
    fn change<R>(&self, change: impl FnOnce(&mut Vec<Arc<Entry<T>>>) -> R) -> R {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut entries);
        self.count.store(entries.len(), Ordering::Relaxed);
        result
    }

    fn add(&self, accept: Accept<T>, queue: usize) -> (u64, mpsc::Receiver<T>) {
        let (sender, receiver) = mpsc::channel(queue);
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

/// An event with its kind.
pub(crate) type Collected = (EventKind, AnyEvent);

pub(crate) struct Collectors<S> {
    pub interactions: Registry<BaseContext<S>>,
    pub events: Registry<Collected>,
    pub collecting: Arc<Collecting>,
}

impl<S> Default for Collectors<S> {
    fn default() -> Self {
        Self { interactions: Registry::default(), events: Registry::default(), collecting: Arc::default() }
    }
}

/// Receives what users do until its time is over. Stops collecting when dropped.
///
/// Up to 32 items wait while the handler is busy with one.
#[must_use = "a collector stops when dropped"]
pub struct Collector<S: State, T, R: Clone + 'static = BaseContext<S>> {
    client: Client<S>,
    registry: fn(&Client<S>) -> &Registry<R>,
    /// The event it waits for, unless it waits for interactions.
    kind: Option<EventKind>,
    id: u64,
    receiver: mpsc::Receiver<R>,
    read: fn(R) -> Option<T>,
    ends: Instant,
    /// How long nobody may do anything.
    idle: Option<Duration>,
    left: usize,
    ended: Option<Ended>,
}

/// Why a collector has nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Ended {
    /// Its time is over.
    Time,
    /// Nobody did anything for the time of [`Collector::idle`].
    Idle,
    /// It has collected as many as [`Collector::most`] says.
    Enough,
}

impl<S: State, T, R: Clone + 'static> fmt::Debug for Collector<S, T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collector").field("ends", &self.ends).field("ended", &self.ended).finish_non_exhaustive()
    }
}

impl<S: State, T, R: Clone + 'static> Collector<S, T, R> {
    fn new(
        client: &Client<S>,
        registry: fn(&Client<S>) -> &Registry<R>,
        accept: Accept<R>,
        read: fn(R) -> Option<T>,
        time: Duration,
        queue: usize,
    ) -> Self {
        let (id, receiver) = registry(client).add(accept, queue);
        Self {
            client: client.clone(),
            registry,
            kind: None,
            id,
            receiver,
            read,
            ends: later(time),
            idle: None,
            left: usize::MAX,
            ended: None,
        }
    }

    /// Ends after this many items.
    pub fn most(mut self, items: usize) -> Self {
        self.left = items;
        self
    }

    /// Also ends when nothing came for this long. The handler's own time between two calls of
    /// [`next`](Self::next) does not count.
    pub fn idle(mut self, time: Duration) -> Self {
        self.idle = Some(time);
        self
    }

    /// Goes on for this long from now, whatever was left.
    pub fn restart(&mut self, time: Duration) {
        self.ends = later(time);
    }

    /// Why [`next`](Self::next) returned `None`. `None` as long as it has not.
    pub fn ended(&self) -> Option<Ended> {
        self.ended
    }

    /// The next item. `None` once the collector has [`ended`](Self::ended).
    pub async fn next(&mut self) -> Option<T> {
        if self.ended.is_some() {
            return None;
        }
        if self.left == 0 {
            return self.end(Ended::Enough);
        }
        let quiet = self.idle.map(later).filter(|quiet| *quiet < self.ends);
        loop {
            let started = Instant::now();
            let received = timeout_at(quiet.unwrap_or(self.ends), self.receiver.recv()).await;
            waited_for_users(started.elapsed());
            let Ok(item) = received else {
                return self.end(if quiet.is_some() { Ended::Idle } else { Ended::Time });
            };
            if let Some(item) = (self.read)(item?) {
                self.left -= 1;
                return Some(item);
            }
        }
    }

    fn end(&mut self, why: Ended) -> Option<T> {
        // From here on, clicks go to the component's own handler again.
        self.receiver.close();
        self.ended = Some(why);
        None
    }
}

/// A time from now. Very long ones end in some years instead of failing.
fn later(time: Duration) -> Instant {
    const YEARS: Duration = Duration::from_secs(60 * 60 * 24 * 365 * 30);
    Instant::now() + time.min(YEARS)
}

impl<S: State, T, R: Clone + 'static> Drop for Collector<S, T, R> {
    fn drop(&mut self) {
        (self.registry)(&self.client).change(|entries| entries.retain(|entry| entry.id != self.id));
        if let Some(kind) = self.kind {
            self.client.shared().collectors.collecting.remove(kind);
        }
    }
}

/// Collects events, such as messages.
pub type EventCollector<S, E> = Collector<S, Arc<E>, Collected>;
/// Collects messages.
pub type MessageCollector<S> = EventCollector<S, MessageCreate>;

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
            QUEUE,
        )
    }

    /// Collects clicks on any component for some time, whatever its custom ID. They no longer reach the
    /// component's own handler.
    ///
    /// The filter decides which ones to take, such as those on one message with
    /// [`ctx.message()`](Context::message).
    pub fn collect_clicks(
        &self,
        time: Duration,
        filter: impl Fn(&ComponentContext<S>) -> bool + Send + Sync + 'static,
    ) -> Collector<S, ComponentContext<S>> {
        let is_click = |ctx: &BaseContext<S>| {
            ctx.interaction().is_some_and(|interaction| matches!(interaction.data, InteractionData::Component(_)))
        };
        Collector::new(
            self,
            |client| &client.shared().collectors.interactions,
            Box::new(move |ctx| is_click(ctx) && filter(&Context::new(ctx.clone(), ()))),
            |ctx| Some(Context::new(ctx, ())),
            time,
            QUEUE,
        )
    }

    /// Collects clicks and submitted forms.
    pub(crate) fn collect_interactions(
        &self,
        time: Duration,
        filter: impl Fn(&BaseContext<S>) -> bool + Send + Sync + 'static,
    ) -> Collector<S, BaseContext<S>> {
        Collector::new(self, |client| &client.shared().collectors.interactions, Box::new(filter), Some, time, QUEUE)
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
            QUEUE,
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
        self.collect(time, filter)
    }

    /// Collects any event for some time, such as reactions, votes or people who join a voice channel. Event
    /// handlers see them as well.
    ///
    /// The bot needs the intent of the event, from a handler for it or from
    /// [`ClientBuilder::intents`](crate::client::ClientBuilder::intents).
    pub fn collect<E: Event>(
        &self,
        time: Duration,
        filter: impl Fn(&E) -> bool + Send + Sync + 'static,
    ) -> EventCollector<S, E> {
        self.collect_with(time, filter, QUEUE)
    }

    /// Like [`collect`](Self::collect), for events that come in large numbers and must not get lost.
    pub(crate) fn collect_many<E: Event>(
        &self,
        time: Duration,
        filter: impl Fn(&E) -> bool + Send + Sync + 'static,
    ) -> EventCollector<S, E> {
        self.collect_with(time, filter, 4096)
    }

    fn collect_with<E: Event>(
        &self,
        time: Duration,
        filter: impl Fn(&E) -> bool + Send + Sync + 'static,
        queue: usize,
    ) -> EventCollector<S, E> {
        if !E::INTENTS.is_empty() && !self.shared().intents.intersects(E::INTENTS) {
            tracing::warn!("collecting {} without an intent for it, so none will arrive", E::KIND.name());
        }
        self.shared().collectors.collecting.add::<E>();
        let mut collector = Collector::new(
            self,
            |client| &client.shared().collectors.events,
            Box::new(move |(kind, event): &Collected| *kind == E::KIND && event.downcast_ref().is_some_and(&filter)),
            |(_, event)| event.downcast().ok(),
            time,
            queue,
        );
        collector.kind = Some(E::KIND);
        collector
    }
}

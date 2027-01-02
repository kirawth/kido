//! Event handlers that care about the order or the number of events.

use std::collections::HashMap;
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::sleep;

use super::Client;
use super::dispatch::EventHandler;
use crate::handler::State;
use crate::model::event::Event;
use crate::{BoxFuture, Result};

/// The events that are being handled or wait, by key. Each one waits for the one before.
type Lines<K> = Mutex<HashMap<K, (u64, oneshot::Receiver<()>)>>;

/// Lets the next one go on, also if the handler panicked.
struct Turn<K: Eq + Hash> {
    lines: Arc<Lines<K>>,
    key: K,
    number: u64,
    _done: oneshot::Sender<()>,
}

impl<K: Eq + Hash> Drop for Turn<K> {
    fn drop(&mut self) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        // The last one in the line takes it down.
        if lines.get(&self.key).is_some_and(|(number, _)| *number == self.number) {
            lines.remove(&self.key);
        }
    }
}

/// The key function runs in the task that hands out events, which a panic would end.
fn key_of<E, K>(key: &impl Fn(&E) -> K, event: &E) -> Result<K> {
    catch_unwind(AssertUnwindSafe(|| key(event))).map_err(|_| "the function for the key of an event panicked".into())
}

/// Handles events with the same key one after the other.
pub(super) fn ordered<S, E, K, F, Fut>(key: impl Fn(&E) -> K + Send + Sync + 'static, handler: F) -> EventHandler<S>
where
    S: State,
    E: Event,
    K: Eq + Hash + Clone + Send + 'static,
    F: Fn(Client<S>, Arc<E>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    let (lines, handler) = (Arc::<Lines<K>>::default(), Arc::new(handler));
    let next = Mutex::new(0);
    Arc::new(move |client, event| {
        let Ok(event) = event.downcast::<E>() else { return Box::pin(async { Ok(()) }) };
        let key = match key_of(&key, &event) {
            Ok(key) => key,
            Err(error) => return Box::pin(async { Err(error) }),
        };
        let (done, wait) = oneshot::channel();
        let number = {
            let mut next = next.lock().unwrap_or_else(PoisonError::into_inner);
            *next += 1;
            *next
        };
        let before = lines.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone(), (number, wait));
        let turn = Turn { lines: lines.clone(), key, number, _done: done };
        let handler = handler.clone();
        Box::pin(async move {
            let _turn = turn;
            if let Some((_, before)) = before {
                // An error means that it is over, which is all that matters.
                let _ = before.await;
            }
            handler(client, event).await
        })
    })
}

/// Hands over all events with the same key that came within some time at once.
pub(super) fn grouped<S, E, K, F, Fut>(
    time: Duration,
    key: impl Fn(&E) -> K + Send + Sync + 'static,
    handler: F,
) -> EventHandler<S>
where
    S: State,
    E: Event,
    K: Eq + Hash + Clone + Send + 'static,
    F: Fn(Client<S>, K, Vec<Arc<E>>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    let (groups, handler) = (Arc::<Mutex<HashMap<K, Vec<Arc<E>>>>>::default(), Arc::new(handler));
    Arc::new(move |client, event| -> BoxFuture<'static, Result> {
        let Ok(event) = event.downcast::<E>() else { return Box::pin(async { Ok(()) }) };
        let key = match key_of(&key, &event) {
            Ok(key) => key,
            Err(error) => return Box::pin(async { Err(error) }),
        };
        let first = {
            let mut groups = groups.lock().unwrap_or_else(PoisonError::into_inner);
            let group = groups.entry(key.clone()).or_default();
            group.push(event);
            group.len() == 1
        };
        if !first {
            return Box::pin(async { Ok(()) });
        }
        let (groups, handler) = (groups.clone(), handler.clone());
        Box::pin(async move {
            // What came until the bot stops is not lost.
            tokio::select! {
                () = sleep(time) => {}
                () = client.stopping() => {}
            }
            let events = groups.lock().unwrap_or_else(PoisonError::into_inner).remove(&key).unwrap_or_default();
            handler(client, key, events).await
        })
    })
}

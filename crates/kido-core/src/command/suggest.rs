//! Helpers for suggestions.

use std::any::TypeId;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::{Instant, sleep};

use super::Autocomplete;
use crate::Result;
use crate::context::AutocompleteContext;
use crate::handler::State;
use crate::model::{CommandChoice, InteractionId, UserId};

/// How many suggestions Discord shows.
const SHOWN: usize = 25;

/// The items whose name fits what the user typed, best first. At most 25.
///
/// The letters have to come in this order, but others may be in between, so `ny` finds `New York`. Capital
/// letters make no difference. Without input, the first 25 items come back as they are.
///
/// ```
/// use kido_core::command::best_matches;
///
/// let cities = ["Bergen", "New York", "Berlin", "Nuuk"];
/// assert_eq!(best_matches("ber", cities, |city| city), ["Bergen", "Berlin"]);
/// assert_eq!(best_matches("ny", cities, |city| city), ["New York"]);
/// ```
pub fn best_matches<T>(input: &str, items: impl IntoIterator<Item = T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    let input = input.trim().to_lowercase();
    let mut fitting: Vec<_> =
        items.into_iter().filter_map(|item| Some((distance(&input, &name(&item).to_lowercase())?, item))).collect();
    // Stable, so equally good ones keep their order.
    fitting.sort_by_key(|(distance, _)| *distance);
    fitting.into_iter().take(SHOWN).map(|(_, item)| item).collect()
}

/// How far a name is from the input: first the kind of match, then how much else is in the name.
fn distance(input: &str, name: &str) -> Option<(u8, usize)> {
    if input.is_empty() {
        return Some((0, 0));
    }
    let more = name.len().saturating_sub(input.len());
    if name.starts_with(input) {
        return Some((0, more));
    }
    if let Some(at) = name.find(input) {
        let word = name.get(..at).is_some_and(|before| !before.ends_with(char::is_alphanumeric));
        return Some((if word { 1 } else { 2 }, more));
    }
    let mut letters = name.chars();
    input
        .chars()
        .filter(|char| !char.is_whitespace())
        .all(|char| letters.any(|other| other == char))
        .then_some((3, more))
}

/// Asks `A` only once the user stopped typing for this many milliseconds. This is for suggestions from a
/// database or another service.
///
/// `#[option(autocomplete = Settled<Cities>)]`
///
/// Discord gives up after 3 seconds, so it should be much less than that.
#[derive(Debug)]
pub struct Settled<A, const MILLISECONDS: u64 = 250>(PhantomData<fn() -> A>);

impl<S: State, A: Autocomplete<S>, const MILLISECONDS: u64> Autocomplete<S> for Settled<A, MILLISECONDS> {
    async fn suggest(ctx: &AutocompleteContext<S>, input: &str) -> Result<Vec<CommandChoice>> {
        if ctx.settled(Duration::from_millis(MILLISECONDS)).await {
            A::suggest(ctx, input).await
        } else {
            Ok(Vec::new())
        }
    }
}

/// Remembers for this many seconds what `A` suggested for an input.
///
/// `#[option(autocomplete = Remembered<Cities>)]`
///
/// The same input then gets the same suggestions for every user in every server, so `A` must not look at who
/// asks.
#[derive(Debug)]
pub struct Remembered<A, const SECONDS: u64 = 60>(PhantomData<fn() -> A>);

impl<S: State, A: Autocomplete<S> + 'static, const SECONDS: u64> Autocomplete<S> for Remembered<A, SECONDS> {
    async fn suggest(ctx: &AutocompleteContext<S>, input: &str) -> Result<Vec<CommandChoice>> {
        let typing = &ctx.client().shared().typing;
        let key = (TypeId::of::<A>(), input.to_owned());
        if let Some(choices) = typing.remembered(&key) {
            return Ok(choices);
        }
        let choices = A::suggest(ctx, input).await?;
        typing.remember(key, choices.clone(), Duration::from_secs(SECONDS));
        Ok(choices)
    }
}

type Key = (TypeId, String);

/// What is known about users who type.
#[derive(Default)]
pub(crate) struct Typing {
    /// The last request of each user who waits in [`AutocompleteContext::settled`].
    latest: Mutex<HashMap<UserId, InteractionId>>,
    remembered: Mutex<Remembering>,
}

#[derive(Default)]
struct Remembering {
    entries: HashMap<Key, (Instant, Vec<CommandChoice>)>,
    sweep_at: usize,
}

impl Typing {
    fn remembered(&self, key: &Key) -> Option<Vec<CommandChoice>> {
        let remembering = self.remembered.lock().unwrap_or_else(PoisonError::into_inner);
        remembering.entries.get(key).filter(|(until, _)| *until > Instant::now()).map(|(_, choices)| choices.clone())
    }

    fn remember(&self, key: Key, choices: Vec<CommandChoice>, time: Duration) {
        let now = Instant::now();
        let mut remembering = self.remembered.lock().unwrap_or_else(PoisonError::into_inner);
        if remembering.entries.len() >= remembering.sweep_at {
            remembering.entries.retain(|_, (until, _)| *until > now);
            remembering.sweep_at = (remembering.entries.len() * 2).max(1024);
        }
        remembering.entries.insert(key, (now + time, choices));
    }
}

impl<S: State> AutocompleteContext<S> {
    /// Waits, and says whether the user typed nothing else in the meantime. If they did, Discord has asked
    /// again and no longer wants these suggestions. [`Settled`] does this for you.
    pub async fn settled(&self, wait: Duration) -> bool {
        let Some(id) = self.interaction().map(|interaction| interaction.id) else { return true };
        let latest = &self.client().shared().typing.latest;
        let user = self.user().id;
        latest.lock().unwrap_or_else(PoisonError::into_inner).insert(user, id);
        sleep(wait).await;
        let mut latest = latest.lock().unwrap_or_else(PoisonError::into_inner);
        let settled = latest.get(&user) == Some(&id);
        if settled {
            latest.remove(&user);
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_best_first() {
        let names = ["play next", "display", "play", "replay", "pause", "Player", "über"];
        let found = |input| best_matches(input, names, |name| name);
        assert_eq!(found("Play"), ["play", "Player", "play next", "replay", "display"]);
        assert_eq!(found("next"), ["play next"]);
        assert_eq!(found("pas"), ["pause"]);
        assert_eq!(found("pl nx"), ["play next"]);
        assert_eq!(found("ÜB"), ["über"]);
        assert_eq!(found("xyz"), [""; 0]);
        assert_eq!(found(" "), names);
        assert_eq!(best_matches("", 0..100, |_| "").len(), 25);
    }
}

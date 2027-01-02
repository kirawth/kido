//! Feeds what arrives over HTTP into the same handlers as the gateway.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hyper::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::sync::mpsc::{Sender, WeakSender};
use tokio::time::Instant;

use crate::cluster::Question;
use crate::endpoint::{self, Endpoint, PublicKey};
use crate::gateway::{Incoming, RawEvent, Wanted};
use crate::model::event::{EventKind, InteractionCreate};
use crate::model::{Interaction, InteractionData, InteractionId, parse};

/// Where requests go. The bot holds the only strong sender and drops it when it stops.
#[derive(Clone)]
pub(super) struct Intake {
    pub events: WeakSender<Incoming>,
    pub wanted: Arc<Wanted>,
    pub requests: Arc<Requests>,
}

/// Interactions that arrived over HTTP in the last minutes.
#[derive(Default)]
pub(crate) struct Requests {
    /// Whether there are other processes.
    has_peers: bool,
    recent: Mutex<Recent>,
}

#[derive(Default)]
struct Recent {
    /// For longer than a request stays valid, so that nobody can send one again.
    seen: HashSet<InteractionId>,
    order: VecDeque<(Instant, InteractionId)>,
    /// Clicks and forms as they came. Whoever waits for one may be in another process, which then gets it from here.
    clicks: VecDeque<(InteractionId, String)>,
}

impl Requests {
    /// More clicks than are ever on their way to their handlers.
    const MOST: usize = 1024;

    pub fn new(has_peers: bool) -> Self {
        Self { has_peers, recent: Mutex::default() }
    }

    fn recent(&self) -> MutexGuard<'_, Recent> {
        self.recent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes an interaction. Returns whether it is new.
    fn add(&self, interaction: &Interaction, body: &str) -> bool {
        let (mut recent, now) = (self.recent(), Instant::now());
        while let Some(&(at, old)) = recent.order.front()
            && now - at > 2 * endpoint::MAX_AGE
        {
            recent.order.pop_front();
            recent.seen.remove(&old);
        }
        if !recent.seen.insert(interaction.id) {
            return false;
        }
        recent.order.push_back((now, interaction.id));
        if self.has_peers && matches!(interaction.data, InteractionData::Component(_) | InteractionData::Modal(_)) {
            if recent.clicks.len() == Self::MOST {
                recent.clicks.pop_front();
            }
            recent.clicks.push_back((interaction.id, body.to_owned()));
        }
        true
    }

    pub fn take_click(&self, id: InteractionId) -> Option<String> {
        let clicks = &mut self.recent().clicks;
        let place = clicks.iter().position(|(other, _)| *other == id)?;
        clicks.remove(place).map(|(_, body)| body)
    }

    /// Whether another process may have got the same request.
    pub fn is_shared(&self, id: InteractionId) -> bool {
        self.has_peers && self.recent().seen.contains(&id)
    }
}

/// Asks the other processes whether one of them waits for a click.
#[derive(Serialize, Deserialize)]
pub(super) struct Click(pub String);

impl Question for Click {
    const NAME: &'static str = "kido.click";
    /// Whether it did.
    type Answer = bool;
}

impl Intake {
    pub fn new(events: &Sender<Incoming>, wanted: Arc<Wanted>, requests: Arc<Requests>) -> Self {
        Self { events: events.downgrade(), wanted, requests }
    }

    /// Hands an event to the bot. A full queue makes Discord show an error or try again.
    fn accept(&self, incoming: Incoming) -> StatusCode {
        let sent = self.events.upgrade().is_some_and(|events| events.try_send(incoming).is_ok());
        if !sent {
            tracing::warn!("refused a request from Discord, because the bot is stopping or cannot keep up");
        }
        if sent { StatusCode::ACCEPTED } else { StatusCode::SERVICE_UNAVAILABLE }
    }

    fn observe(&self, name: &str, data: &str) {
        for observe in &self.wanted.observers {
            observe(&RawEvent { shard: None, name, data });
        }
    }

    /// Interactions are answered through the REST API, like those from the gateway. Discord allows this
    /// if the request itself gets 202.
    pub fn interactions(self, key: PublicKey) -> Endpoint {
        Endpoint::new(key, move |body| {
            let interaction: Interaction = match parse(body) {
                Ok(interaction) => interaction,
                Err(error) => {
                    tracing::error!(%error, "could not read an interaction");
                    return endpoint::status(StatusCode::BAD_REQUEST);
                }
            };
            if interaction.data == InteractionData::Ping {
                return endpoint::json(r#"{"type":1}"#);
            }
            if self.events.upgrade().is_none() {
                return endpoint::status(StatusCode::SERVICE_UNAVAILABLE);
            }
            if !self.requests.add(&interaction, body) {
                tracing::warn!("refused an interaction that came twice");
                return endpoint::status(StatusCode::CONFLICT);
            }
            self.observe(EventKind::InteractionCreate.name(), body);
            let event = Arc::new(InteractionCreate(interaction));
            endpoint::status(self.accept(Incoming { kind: EventKind::InteractionCreate, event }))
        })
    }

    pub fn webhook_events(self, key: PublicKey) -> Endpoint {
        #[derive(Deserialize)]
        struct Payload<'a> {
            #[serde(borrow)]
            event: Option<Body<'a>>,
        }
        #[derive(Deserialize)]
        struct Body<'a> {
            #[serde(rename = "type")]
            name: String,
            #[serde(borrow)]
            data: Option<&'a RawValue>,
        }
        Endpoint::new(key, move |body| {
            let event = match serde_json::from_str::<Payload<'_>>(body) {
                Ok(Payload { event: Some(event) }) => event,
                // A ping has no event.
                Ok(_) => return endpoint::status(StatusCode::NO_CONTENT),
                Err(error) => {
                    tracing::error!(%error, "could not read a webhook event");
                    return endpoint::status(StatusCode::BAD_REQUEST);
                }
            };
            let data = event.data.map_or("{}", RawValue::get);
            self.observe(&event.name, data);
            // Repeating an event that nobody wants or that cannot be read would not help.
            let kind = EventKind::from_name(&event.name);
            let Some((kind, decode)) = kind.and_then(|kind| Some((kind, self.wanted.decoder(kind)?))) else {
                return endpoint::status(StatusCode::NO_CONTENT);
            };
            match decode(data) {
                Ok(event) => endpoint::status(match self.accept(Incoming { kind, event }) {
                    StatusCode::ACCEPTED => StatusCode::NO_CONTENT,
                    refused => refused,
                }),
                Err(error) => {
                    tracing::warn!(name = event.name, %error, "skipped an event that could not be read");
                    endpoint::status(StatusCode::NO_CONTENT)
                }
            }
        })
    }
}

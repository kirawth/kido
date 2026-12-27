//! Feeds what arrives over HTTP into the same handlers as the gateway.

use std::sync::Arc;

use hyper::StatusCode;
use serde::Deserialize;
use serde_json::value::RawValue;
use tokio::sync::mpsc::{Sender, WeakSender};

use crate::endpoint::{self, Endpoint, PublicKey};
use crate::gateway::{Incoming, RawEvent, Wanted};
use crate::model::event::{EventKind, InteractionCreate};
use crate::model::{Interaction, InteractionData, parse};

/// Where requests go. The bot holds the only strong sender and drops it when it stops.
#[derive(Clone)]
pub(super) struct Intake {
    pub events: WeakSender<Incoming>,
    pub wanted: Arc<Wanted>,
}

impl Intake {
    pub fn new(events: &Sender<Incoming>, wanted: Arc<Wanted>) -> Self {
        Self { events: events.downgrade(), wanted }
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

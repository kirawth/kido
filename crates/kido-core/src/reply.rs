//! Answering users.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use tokio::sync::Notify;

use crate::Result;
use crate::client::{Hidden, apply};
use crate::http::{Http, HttpError};
use crate::model::query::*;
use crate::model::*;

/// What has been answered so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
    /// Nothing. Discord waits for the first response.
    Open = 0,
    /// A response is on its way.
    Busy = 1,
    /// Discord shows "thinking". The next answer replaces that.
    Thinking = 2,
    /// The component's own message is the response.
    Updated = 3,
    /// A message was sent.
    Replied = 4,
    /// Like `Thinking`, but because the handler was slow. It did not say who may see the answer.
    Waiting = 5,
    /// The same, and since then the handler said that only the user may see it.
    WaitingAlone = 6,
}

/// Makes sure that exactly one response is sent, also when several tasks answer at once.
#[derive(Default)]
pub(crate) struct Responder {
    phase: AtomicU8,
    changed: Notify,
}

/// The right to send the first response or to replace "thinking". Given back if that fails.
pub(crate) struct Claim<'a> {
    responder: &'a Responder,
    pub from: Phase,
    to: Phase,
}

impl Claim<'_> {
    /// Call once Discord accepted the response.
    pub fn answered(mut self, phase: Phase) {
        self.to = phase;
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.responder.phase.store(self.to as u8, Ordering::Release);
        self.responder.changed.notify_waiters();
    }
}

impl Responder {
    pub fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Acquire) {
            0 => Phase::Open,
            1 => Phase::Busy,
            2 => Phase::Thinking,
            3 => Phase::Updated,
            5 => Phase::Waiting,
            6 => Phase::WaitingAlone,
            _ => Phase::Replied,
        }
    }

    /// Claims the response if the phase is one of `from`. Otherwise returns the settled phase.
    pub async fn claim(&self, from: &[Phase]) -> Result<Claim<'_>, Phase> {
        loop {
            let changed = self.changed.notified();
            let phase = self.phase();
            if phase == Phase::Busy {
                changed.await;
                continue;
            }
            if !from.contains(&phase) {
                return Err(phase);
            }
            let swap = self.phase.compare_exchange(phase as u8, Phase::Busy as u8, Ordering::AcqRel, Ordering::Acquire);
            if swap.is_ok() {
                return Ok(Claim { responder: self, from: phase, to: phase });
            }
        }
    }
}

/// A message the bot answered with.
#[derive(Clone, Debug)]
pub struct Reply {
    pub(crate) http: Http,
    pub(crate) place: Place,
}

#[derive(Clone, Debug)]
pub(crate) enum Place {
    /// The first response to an interaction.
    Original(ApplicationId, InteractionToken),
    /// A later message of an interaction.
    FollowUp(ApplicationId, InteractionToken, Box<Message>),
    /// An ordinary message.
    Channel(Box<Message>),
    /// A message with a button that shows the answer with this ID.
    Hidden(Arc<Hidden>, String, Box<Message>),
}

impl Reply {
    /// The message as Discord stored it.
    pub async fn message(&self) -> Result<Message, HttpError> {
        match &self.place {
            Place::Original(application, token) => {
                self.http.get_original_webhook_message(token.webhook(*application), token.expose()).await
            }
            Place::FollowUp(.., message) | Place::Channel(message) | Place::Hidden(.., message) => {
                Ok(Message::clone(message))
            }
        }
    }

    /// Changes the message.
    pub async fn edit(&self, message: impl Into<EditMessage>) -> Result<Message, HttpError> {
        let body = message.into();
        match &self.place {
            Place::Original(application, token) => {
                self.http.update_original_webhook_message(token.webhook(*application), token.expose(), body).await
            }
            Place::FollowUp(application, token, message) => {
                self.http.update_webhook_message(token.webhook(*application), token.expose(), message.id, body).await
            }
            Place::Channel(message) => self.http.update_message(message.channel_id, message.id, body).await,
            // The message itself stays as it is, because everybody sees it.
            Place::Hidden(hidden, id, message) => {
                hidden.change(id, |answer| apply(answer, body));
                Ok(Message::clone(message))
            }
        }
    }

    /// Switches off all buttons and menus of the message, such as when a collector has ended.
    pub async fn disable(&self) -> Result<(), HttpError> {
        if let Place::Hidden(hidden, id, _) = &self.place {
            hidden.change(id, CreateMessage::disabled);
            return Ok(());
        }
        let mut components = self.message().await?.components;
        if components.is_empty() {
            return Ok(());
        }
        components.iter_mut().for_each(AnyComponent::disable);
        let edit = components.into_iter().fold(EditMessage::new(), EditMessage::component);
        self.edit(edit).await?;
        Ok(())
    }

    /// Deletes the message.
    pub async fn delete(&self) -> Result<(), HttpError> {
        match &self.place {
            Place::Original(application, token) => {
                self.http.delete_original_webhook_message(token.webhook(*application), token.expose()).await
            }
            Place::FollowUp(application, token, message) => {
                self.http.delete_webhook_message(token.webhook(*application), token.expose(), message.id).await
            }
            Place::Channel(message) => self.http.delete_message(message.channel_id, message.id).await,
            Place::Hidden(hidden, id, message) => {
                hidden.remove(id);
                self.http.delete_message(message.channel_id, message.id).await
            }
        }
    }
}

impl InteractionToken {
    /// Interactions are answered through a webhook with the application's ID.
    pub(crate) fn webhook(&self, application: ApplicationId) -> WebhookId {
        WebhookId::new(application.get())
    }

    /// Sends a further message for an interaction.
    pub(crate) async fn follow_up(
        &self,
        http: &Http,
        application: ApplicationId,
        message: CreateMessage,
    ) -> Result<Message, HttpError> {
        let request = http.execute_webhook(self.webhook(application), self.expose(), ExecuteWebhook::new(message));
        // `wait` makes Discord return the message.
        Ok(request.query(ExecuteWebhookQuery::new().wait(true)).await?.unwrap_or_default())
    }
}

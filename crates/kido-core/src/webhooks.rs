//! Messages through a webhook, which can have another name and picture each time.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::model::ChannelId;
//! use kido_core::model::body::ExecuteWebhook;
//!
//! async fn speak(client: &Client, channel: ChannelId) -> Result {
//!     let message = ExecuteWebhook::new("Who goes there?").username("The Guard");
//!     client.webhooks().send(channel, message).await?;
//!     Ok(())
//! }
//! ```
//!
//! Kido finds the bot's webhook in the channel, or makes one, and remembers it. If somebody deletes it, it makes a new
//! one. The bot needs the permission to manage webhooks.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use crate::Result;
use crate::client::Client;
use crate::http::HttpError;
use crate::model::body::{CreateWebhook, ExecuteWebhook};
use crate::model::query::ExecuteWebhookQuery;
use crate::model::*;

/// Discord's code for a webhook that does not exist.
const UNKNOWN: u32 = 10015;

/// The webhooks that are known, by channel.
#[derive(Default)]
pub(crate) struct Known(Mutex<HashMap<ChannelId, (WebhookId, Secret)>>);

impl Known {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<ChannelId, (WebhookId, Secret)>) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The bot's webhooks, from [`Client::webhooks`].
pub struct Webhooks<'a, S> {
    client: &'a Client<S>,
}

impl<S> fmt::Debug for Webhooks<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Webhooks")
    }
}

impl<S> Client<S> {
    /// The bot's own webhook in each channel. See [`webhooks`](crate::webhooks).
    pub fn webhooks(&self) -> Webhooks<'_, S> {
        Webhooks { client: self }
    }
}

impl<S> Webhooks<'_, S> {
    /// Sends a message in a channel.
    pub async fn send(&self, channel: impl Into<ChannelId>, message: ExecuteWebhook) -> Result<Message> {
        self.run(channel.into(), None, message).await
    }

    /// Sends a message in a thread or forum post. Webhooks belong to the channel that the thread is in.
    pub async fn send_in_thread(
        &self,
        channel: impl Into<ChannelId>,
        thread: impl Into<ChannelId>,
        message: ExecuteWebhook,
    ) -> Result<Message> {
        self.run(channel.into(), Some(thread.into()), message).await
    }

    async fn run(&self, channel: ChannelId, thread: Option<ChannelId>, message: ExecuteWebhook) -> Result<Message> {
        let mut query = ExecuteWebhookQuery::new().wait(true).with_components(true);
        if let Some(thread) = thread {
            query = query.thread_id(thread);
        }
        let mut again = true;
        loop {
            let (id, token) = self.get(channel).await?;
            let sent = self.client.http().execute_webhook(id, token.expose(), message.clone()).query(query.clone());
            match sent.await {
                Ok(sent) => return Ok(sent.ok_or("Discord did not return the message")?),
                Err(HttpError::Discord(error)) if error.code == UNKNOWN && again => {
                    again = false;
                    self.client.shared().webhooks.with(|known| known.remove(&channel));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The bot's webhook in a channel. Makes one if there is none.
    pub async fn get(&self, channel: impl Into<ChannelId>) -> Result<(WebhookId, Secret)> {
        let (channel, known) = (channel.into(), &self.client.shared().webhooks);
        let find = || known.with(|known| known.get(&channel).cloned());
        if let Some(found) = find() {
            return Ok(found);
        }
        // Two messages at the same time should not make two webhooks.
        let lock = self.client.lock(&format!("webhook:{channel}")).await?;
        if let Some(found) = find() {
            return Ok(found);
        }
        let http = self.client.http();
        let mine = |webhook: Webhook| {
            let (id, token) = (webhook.id, webhook.token?);
            (webhook.application_id == Some(self.client.application_id())).then_some((id, token))
        };
        let webhook = match http.list_channel_webhooks(channel).await?.into_iter().find_map(mine) {
            Some(found) => found,
            None => {
                let webhook = http.create_webhook(channel, CreateWebhook::new("Messages")).await?;
                (webhook.id, webhook.token.ok_or("Discord did not return the token of the webhook")?)
            }
        };
        known.with(|known| known.insert(channel, webhook.clone()));
        lock.release().await;
        Ok(webhook)
    }
}

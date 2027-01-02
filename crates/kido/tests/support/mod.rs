#![allow(dead_code, reason = "each test file uses a part of this")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::time::Duration;

use kido::client::{ClientBuilder, Running};
use kido::prelude::*;
use kido_test::{Connection, FakeDiscord};
use serde_json::{Value, json};

pub const GUILD: &str = "50";
pub const CHANNEL: &str = "60";
/// The owner of the fake application.
pub const OWNER: &str = "7";
pub const MIA: &str = "8";

/// A bot connected to a fake Discord.
pub struct Bot<S> {
    pub discord: FakeDiscord,
    pub gateway: Connection,
    pub running: Running<S>,
    /// What interactions say the bot may do.
    pub app_permissions: String,
    next: u64,
}

/// Starts a bot and brings its shard online.
pub async fn start<S: State>(bot: ClientBuilder<S>) -> Bot<S> {
    start_with(FakeDiscord::start().await, bot).await
}

pub async fn start_with<S: State>(discord: FakeDiscord, bot: ClientBuilder<S>) -> Bot<S> {
    let running = bot.api_url(discord.rest.url()).start().await.unwrap();
    let gateway = discord.gateway.accept_ready().await;
    Bot { discord, gateway, running, app_permissions: u64::MAX.to_string(), next: 1000 }
}

pub fn token() -> &'static str {
    "test.token"
}

pub fn user(id: &str) -> Value {
    json!({ "id": id, "username": format!("user{id}"), "discriminator": "0", "bot": false })
}

pub fn member(id: &str) -> Value {
    json!({ "user": user(id), "permissions": "0", "roles": [], "joined_at": "2024-01-01T00:00:00+00:00", "flags": 0 })
}

impl<S: State> Bot<S> {
    /// Sends an interaction by a member and returns its ID.
    pub async fn interaction(&mut self, kind: u8, data: Value, by: Value) -> String {
        self.next += 1;
        let id = self.next.to_string();
        let mut interaction = json!({
            "id": id, "application_id": kido_test::APPLICATION_ID.to_string(), "type": kind, "token": format!("token{id}"),
            "version": 1, "guild_id": GUILD, "channel_id": CHANNEL, "locale": "en-US", "data": data, "member": by,
            "app_permissions": self.app_permissions,
        });
        if kind == 3 {
            interaction["message"] = message("70", MIA, "a message with a button");
        }
        self.gateway.dispatch("INTERACTION_CREATE", interaction).await;
        id
    }

    pub async fn command(&mut self, name: &str, options: Value) -> String {
        self.interaction(2, json!({ "id": "1", "name": name, "type": 1, "options": options }), member(MIA)).await
    }

    pub async fn click(&mut self, custom_id: &str) -> String {
        self.interaction(3, json!({ "custom_id": custom_id, "component_type": 2 }), member(MIA)).await
    }

    /// The first response to an interaction.
    pub async fn response(&self, id: &str) -> Value {
        self.discord.rest.take("POST", &format!("/interactions/{id}/token{id}/callback")).await.json()
    }

    /// The text of a first response that is a message.
    pub async fn answer(&self, id: &str) -> String {
        let response = self.response(id).await;
        assert_eq!(response["type"], 4, "{response}");
        response["data"]["content"].as_str().unwrap().to_owned()
    }

    pub async fn say(&mut self, content: &str) {
        self.next += 1;
        let mut message = message(&self.next.to_string(), MIA, content);
        message["guild_id"] = GUILD.into();
        message["member"] = json!({ "roles": [] });
        self.gateway.dispatch("MESSAGE_CREATE", message).await;
    }

    pub async fn sent_message(&self) -> Value {
        self.discord.rest.take("POST", &format!("/channels/{CHANNEL}/messages")).await.json()
    }

    pub async fn quiet(&self, method: &str, suffix: &str) {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let requests = self.discord.rest.received(method, suffix);
        assert!(requests.is_empty(), "{requests:?}");
    }

    /// Stops the bot and checks that it leaves properly.
    pub async fn stop(mut self) {
        self.running.client().stop();
        while let Ok(payload) = self.gateway.next().await {
            assert_ne!(payload["op"], 2, "the bot started another session");
        }
        drop(self.gateway);
        self.running.wait().await.unwrap();
    }
}

pub fn message(id: &str, author: &str, content: &str) -> Value {
    json!({
        "id": id, "channel_id": CHANNEL, "content": content, "author": user(author), "type": 0,
        "timestamp": "2024-01-01T00:00:00+00:00", "edited_timestamp": null, "tts": false, "mention_everyone": false,
        "mentions": [], "mention_roles": [], "attachments": [], "embeds": [], "pinned": false,
    })
}

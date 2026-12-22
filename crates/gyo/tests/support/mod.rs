//! A bot with the console, as its owner sees it.

#![allow(dead_code, reason = "each test file uses a part of this")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic, reason = "a failure here is a failed test")]

#[path = "../../../kido/tests/support/mod.rs"]
mod bot;

use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use bot::*;
use gyo::{AuditEntry, GyoBuilder, Outcome};
use kido::client::ClientBuilder;
use kido::prelude::*;
use serde_json::{Value, json};

pub const SECRET: &str = "correct-horse-battery";

pub type Log = Arc<Mutex<Vec<AuditEntry>>>;

/// A bot with the console, as its owner sees it.
pub struct Console {
    pub bot: Bot<()>,
    pub log: Log,
    pub next: u64,
}

pub fn bot(gyo: GyoBuilder) -> (ClientBuilder<()>, Log) {
    let log = Log::default();
    let writer = log.clone();
    let gyo = gyo.audit(move |entry| writer.lock().unwrap().push(entry.clone())).secret(SECRET);
    (Client::builder(token()).prefix("!").plugin(gyo.build()), log)
}

pub async fn console(gyo: GyoBuilder) -> Console {
    let (bot, log) = bot(gyo);
    Console { bot: start(bot).await, log, next: 5000 }
}

/// The custom IDs, labels and menu options of a message.
pub fn controls(message: &Value) -> Vec<&Value> {
    let rows = message["components"].as_array().into_iter().flatten();
    rows.flat_map(|row| row["components"].as_array().unwrap()).collect()
}

pub fn control(message: &Value, action: &str) -> String {
    let ids = controls(message).into_iter().filter_map(|control| control["custom_id"].as_str());
    let end = format!(":{action}");
    ids.into_iter().find(|id| id.ends_with(&end)).unwrap_or_else(|| panic!("no {action} in {message}")).to_owned()
}

pub fn text(message: &Value) -> &str {
    message["content"].as_str().unwrap()
}

impl Console {
    pub async fn write(&mut self, author: &str, content: &str) -> String {
        self.next += 1;
        let id = self.next.to_string();
        let mut message = message(&id, author, content);
        message["guild_id"] = GUILD.into();
        message["member"] = json!({ "roles": ["99"] });
        self.bot.gateway.dispatch("MESSAGE_CREATE", message).await;
        id
    }

    /// Runs something as the owner and returns the reply.
    pub async fn say(&mut self, content: &str) -> Value {
        self.write(OWNER, content).await;
        self.reply().await
    }

    pub async fn reply(&self) -> Value {
        self.bot.discord.rest.take("POST", &format!("/channels/{CHANNEL}/messages")).await.json()
    }

    /// The next change of a reply, which always has the ID 1.
    pub async fn edited(&self) -> Value {
        self.bot.discord.rest.take("PATCH", &format!("/channels/{CHANNEL}/messages/1")).await.json()
    }

    /// Waits for a change that has a text in it.
    pub async fn edited_to(&self, wanted: &str) -> Value {
        loop {
            let message = self.edited().await;
            if text(&message).contains(wanted) {
                return message;
            }
        }
    }

    /// The next reply or change of one.
    pub async fn any(&self) -> Value {
        tokio::select! {
            message = self.reply() => message,
            message = self.edited() => message,
        }
    }

    /// Waits for a reply that is no longer live.
    pub async fn ended(&self) -> Value {
        loop {
            let message = self.any().await;
            if !text(&message).contains("⏳") {
                return message;
            }
        }
    }

    pub async fn use_by(&mut self, by: &str, custom_id: &str, values: Value) -> String {
        let kind = if values.is_null() { 2 } else { 3 };
        let data = json!({ "custom_id": custom_id, "component_type": kind, "values": values });
        self.bot.interaction(3, data, member(by)).await
    }

    /// Presses a button and returns the response.
    pub async fn press(&mut self, message: &Value, action: &str) -> Value {
        let id = self.use_by(OWNER, &control(message, action), Value::Null).await;
        self.bot.response(&id).await
    }

    /// Picks an option of a menu and returns the message after that.
    pub async fn pick(&mut self, message: &Value, action: &str, option: &str) -> Value {
        let id = self.use_by(OWNER, &control(message, action), json!([option])).await;
        let response = self.bot.response(&id).await;
        assert_eq!(response["type"], 7, "{response}");
        response["data"].clone()
    }

    pub async fn submit(&mut self, custom_id: &str, fields: Value) -> String {
        let fields =
            fields.as_object().unwrap().iter().map(
                |(name, value)| json!({ "type": 18, "component": { "type": 4, "custom_id": name, "value": value } }),
            );
        let data = json!({ "custom_id": custom_id, "components": fields.collect::<Vec<_>>() });
        self.bot.interaction(5, data, member(OWNER)).await
    }

    pub fn logged(&self) -> Vec<(&'static str, Outcome)> {
        self.log.lock().unwrap().iter().map(|entry| (entry.action, entry.outcome)).collect()
    }

    pub async fn nothing_was_sent(&self) {
        tokio::time::sleep(Duration::from_millis(200)).await;
        for method in ["POST", "PATCH", "DELETE"] {
            let sent = self.bot.discord.rest.received(method, "");
            assert!(sent.is_empty(), "{sent:?}");
        }
    }
}

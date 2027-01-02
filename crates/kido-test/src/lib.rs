//! A local stand-in for Discord, for testing bots.
//!
//! [`TestDiscord`] is a server with users who type commands, click buttons and fill in forms. It remembers what
//! the bot does:
//!
//! ```ignore
//! let discord = TestDiscord::start().await;
//! let bot = Client::builder(discord.token()).api_url(discord.url()).command::<Ban>().start().await?;
//! discord.user("tom");
//!
//! let owner = discord.user("owner");
//! owner.slash("/ban user:tom").await.expect_reply("Banned tom");
//! assert!(discord.is_banned("tom"));
//! ```
//!
//! [`FakeDiscord`] is what it is built on: an HTTP server with scripted answers, and a gateway that a test drives
//! message by message. Kido's own tests use it. This crate knows nothing about Kido's types, so it cannot share
//! their mistakes, and it works with other libraries that let you change Discord's address.
//!
//! Everything here panics when something is wrong, because that is how a test fails.

#![allow(clippy::indexing_slicing, clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]
#![allow(missing_debug_implementations, reason = "tests have no use for it")]

mod gateway;
mod rest;
mod sessions;
mod voice;
mod world;

use std::time::Duration;

pub use gateway::{Connection, Gateway};
pub use rest::{Received, Reply, Rest};
pub use sessions::{Record, Sessions};
pub use voice::{Sound, VoiceConnection, VoiceServer};
pub use world::{Answer, TestDiscord, User, Window};

use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

/// How long a test waits for something before it fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// ID of the fake application and its bot user.
pub const APPLICATION_ID: u64 = 100_000_000_000_000_001;

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Signs a request over HTTP like Discord does. Returns the value of `X-Signature-Ed25519`.
pub fn sign(timestamp: &str, body: &str) -> String {
    hex(key().sign(format!("{timestamp}{body}").as_bytes()).as_ref())
}

/// A running fake Discord. It stops when dropped.
pub struct FakeDiscord {
    /// The REST side.
    pub rest: rest::Rest,
    /// The gateway side.
    pub gateway: Gateway,
}

impl FakeDiscord {
    /// Starts both servers on free ports.
    pub async fn start() -> Self {
        Self::with_shards(1, 1).await
    }

    /// Starts a server that recommends a number of shards.
    pub async fn with_shards(shards: u32, max_concurrency: u32) -> Self {
        let gateway = Gateway::start().await;
        let rest = rest::Rest::start().await;
        rest.always(
            "GET",
            "/gateway/bot",
            Reply::json(json!({
                "url": gateway.url(),
                "shards": shards,
                "session_start_limit": { "total": 1000, "remaining": 1000, "reset_after": 0, "max_concurrency": max_concurrency },
            })),
        );
        let user = json!({ "id": APPLICATION_ID.to_string(), "username": "kido", "discriminator": "0", "bot": true });
        rest.always("GET", "/users/@me", Reply::json(user));
        let fake = Self { rest, gateway };
        fake.rest.always("GET", "/applications/@me", Reply::json(fake.application()));
        fake
    }

    /// What Discord says about the application.
    fn application(&self) -> Value {
        let owner = json!({ "id": "7", "username": "owner", "discriminator": "0" });
        json!({ "id": APPLICATION_ID.to_string(), "name": "kido", "owner": owner, "verify_key": hex(key().public_key().as_ref()) })
    }
}

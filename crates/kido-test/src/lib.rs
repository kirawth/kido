//! A local stand-in for Discord: a REST server with scripted answers and a gateway that tests drive
//! message by message. It knows nothing about Kido's types, so it cannot share their mistakes.

#![allow(clippy::indexing_slicing, clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]
#![allow(missing_debug_implementations, reason = "tests have no use for it")]

mod gateway;
mod rest;
mod sessions;
mod voice;

use std::time::Duration;

pub use gateway::{Connection, Gateway};
pub use rest::{Received, Reply};
pub use sessions::{Record, Sessions};
pub use voice::{Sound, VoiceConnection, VoiceServer};

use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;

/// How long a test waits for something before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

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
        let owner = json!({ "id": "7", "username": "owner", "discriminator": "0" });
        let application = json!({ "id": APPLICATION_ID.to_string(), "name": "kido", "owner": owner, "verify_key": hex(key().public_key().as_ref()) });
        rest.always("GET", "/applications/@me", Reply::json(application));
        Self { rest, gateway }
    }
}

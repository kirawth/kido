//! Interactions and webhook events over HTTP, signed like Discord signs them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use kido::cache::{Caching, InMemory, Policy};
use kido::client::{ClientBuilder, ClientError, Running};
use kido::cluster::Cluster;
use kido::endpoint::{Endpoint, PublicKey};
use kido::prelude::*;
use kido_core::cluster::conformance::TestHub;
use kido_test::{FakeDiscord, sign};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower_service::Service;

/// Say hello
#[derive(Command)]
struct Hello {
    /// Who to greet
    name: String,
}

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.defer().await?;
        ctx.reply(format!("Hello, {}!", self.name)).await?;
        Ok(())
    }
}

async fn start<S: State>(bot: ClientBuilder<S>) -> (FakeDiscord, Running<S>) {
    let discord = FakeDiscord::start().await;
    let running = bot.gateway(false).api_url(discord.rest.url()).start().await.unwrap();
    (discord, running)
}

fn now(offset: i64) -> String {
    (Timestamp::now().as_secs() + offset).to_string()
}

async fn send(endpoint: &Endpoint, timestamp: &str, signature: &str, body: &str) -> (u16, String) {
    let request = Request::builder()
        .method(Method::POST)
        .header("X-Signature-Ed25519", signature.as_bytes())
        .header("X-Signature-Timestamp", timestamp)
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap();
    let answer = endpoint.clone().call(request).await.unwrap();
    let status = answer.status().as_u16();
    (status, String::from_utf8(answer.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap())
}

async fn signed(endpoint: &Endpoint, body: &Value) -> (u16, String) {
    let (timestamp, body) = (now(0), body.to_string());
    send(endpoint, &timestamp, &sign(&timestamp, &body), &body).await
}

fn hello() -> Value {
    json!({
        "id": "5", "application_id": kido_test::APPLICATION_ID.to_string(), "type": 2, "token": "abc", "version": 1,
        "guild_id": support::GUILD, "channel_id": support::CHANNEL, "member": support::member(support::MIA),
        "data": { "id": "1", "name": "hello", "type": 1, "options": [{ "name": "name", "type": 3, "value": "Mia" }] },
    })
}

#[tokio::test]
async fn commands_work_the_same_over_http() {
    let (discord, running) = start(Client::builder("test.token").command::<Hello>()).await;
    let endpoint = running.interactions().unwrap();
    assert_eq!(signed(&endpoint, &json!({ "type": 1 })).await, (200, r#"{"type":1}"#.into()));
    assert_eq!(signed(&endpoint, &hello()).await, (202, String::new()));
    assert_eq!(discord.rest.take("POST", "/interactions/5/abc/callback").await.json(), json!({ "type": 5 }));
    assert_eq!(discord.rest.take("PATCH", "/messages/@original").await.json()["content"], "Hello, Mia!");
    assert!(discord.rest.received("GET", "/gateway/bot").is_empty(), "there is no gateway to connect to");

    running.client().stop();
    running.wait().await.unwrap();
    assert_eq!(signed(&endpoint, &hello()).await.0, 503, "a stopped bot must not accept work");
}

#[tokio::test]
async fn only_fresh_requests_from_discord_are_read() {
    let (discord, running) = start(Client::builder("test.token").command::<Hello>()).await;
    let endpoint = running.interactions().unwrap();
    let body = hello().to_string();
    let good = |timestamp: &str| sign(timestamp, &body);
    let time = now(0);
    let refused = (401, String::new());
    assert_eq!(send(&endpoint, &time, &"0".repeat(128), &body).await, refused, "made-up signature");
    assert_eq!(send(&endpoint, &time, "", &body).await, refused, "no signature");
    assert_eq!(send(&endpoint, &time, "zz", &body).await, refused, "not hexadecimal");
    assert_eq!(send(&endpoint, &time, &"é".repeat(64), &body).await, refused, "not ASCII");
    assert_eq!(send(&endpoint, &time, &good(&time), &body.replace("Mia", "Eve")).await, refused, "changed body");
    assert_eq!(send(&endpoint, &now(-1), &good(&time), &body).await, refused, "changed timestamp");
    // The clock runs on until the check: that brings a time in the future closer to the limit of 300 seconds.
    for offset in [-301, 310] {
        assert_eq!(
            send(&endpoint, &now(offset), &good(&now(offset)), &body).await,
            refused,
            "stale or from the future"
        );
    }
    assert_eq!(send(&endpoint, "soon", &good("soon"), &body).await, refused, "no number");
    // The signature is checked before anything looks at the body.
    assert_eq!(send(&endpoint, &time, &"0".repeat(128), "{").await, refused);
    assert_eq!(send(&endpoint, &time, &sign(&time, "{"), "{").await.0, 400);

    let get = Request::builder().body(Full::<Bytes>::default()).unwrap();
    assert_eq!(endpoint.clone().call(get).await.unwrap().status(), 405);
    let large = Request::post("/").body(Full::new(Bytes::from(vec![b' '; 5 << 20]))).unwrap();
    assert_eq!(endpoint.clone().call(large).await.unwrap().status(), 413);
    assert!(discord.rest.received("POST", "/callback").is_empty());
}

#[tokio::test]
async fn webhook_events_reach_typed_handlers() {
    let (sender, mut seen) = mpsc::unbounded_channel();
    type Seen = mpsc::UnboundedSender<String>;
    let bot = Client::builder("test.token")
        .state(sender)
        .event(async |client: Client<Seen>, event: Arc<ApplicationAuthorized>| {
            assert_eq!(event.scopes, [OAuth2Scope::ApplicationsCommands]);
            Ok(client.state().send(format!("{} {:?}", event.user.id, event.integration_type))?)
        })
        .event(async |client: Client<Seen>, event: Arc<EntitlementCreate>| {
            Ok(client.state().send(format!("entitlement {}", event.sku_id))?)
        })
        .event(async |client: Client<Seen>, event: Arc<GameDirectMessageCreate>| {
            let recipients = event.channel.as_ref().map_or(0, |channel| channel.recipients.len());
            Ok(client.state().send(format!("{}: {} {recipients}", event.author.id, event.content))?)
        })
        .event(async |client: Client<Seen>, event: Arc<LobbyMessageDelete>| {
            Ok(client.state().send(format!("{} {}", event.lobby_id, event.id))?)
        });
    let (_discord, running) = start(bot).await;
    let endpoint = running.webhook_events().unwrap();
    let received = (204, String::new());
    let event = |name: &str, data: Value| {
        json!({ "version": 1, "application_id": "1", "type": 1,
            "event": { "type": name, "timestamp": "2024-10-18T14:42:53.064834", "data": data } })
    };
    assert_eq!(signed(&endpoint, &json!({ "version": 1, "application_id": "1", "type": 0 })).await, received);

    let user = support::user("8");
    let data = json!({ "integration_type": 1, "scopes": ["applications.commands"], "user": user });
    assert_eq!(signed(&endpoint, &event("APPLICATION_AUTHORIZED", data)).await, received);
    assert_eq!(seen.recv().await.unwrap(), "8 Some(UserInstall)");
    let data = json!({ "id": "1", "sku_id": "12", "application_id": "1", "type": 4 });
    assert_eq!(signed(&endpoint, &event("ENTITLEMENT_CREATE", data)).await, received);
    assert_eq!(seen.recv().await.unwrap(), "entitlement 12");
    let data = json!({ "id": "1", "type": 0, "content": "hi", "author": user, "flags": 0,
        "channel": { "id": "4", "type": 1, "recipients": [user] } });
    assert_eq!(signed(&endpoint, &event("GAME_DIRECT_MESSAGE_CREATE", data)).await, received);
    assert_eq!(seen.recv().await.unwrap(), "8: hi 1");
    let data = json!({ "id": "1", "lobby_id": "2" });
    assert_eq!(signed(&endpoint, &event("LOBBY_MESSAGE_DELETE", data)).await, received);
    assert_eq!(seen.recv().await.unwrap(), "2 1");

    // Discord would repeat these for nothing.
    assert_eq!(signed(&endpoint, &event("SOMETHING_NEW", json!({}))).await, received);
    assert_eq!(signed(&endpoint, &event("LOBBY_MESSAGE_DELETE", json!([]))).await, received);
    let body = event("LOBBY_MESSAGE_DELETE", json!({})).to_string();
    assert_eq!(send(&endpoint, &now(0), &"0".repeat(128), &body).await.0, 401);
}

#[tokio::test]
async fn a_bot_without_the_gateway_cannot_wait_for_it() {
    let bot = Client::builder("test.token")
        .prefix("!")
        .cache(Caching::new(InMemory).keep::<Guild>(Policy::new()))
        .event(async |_: Client, _: Arc<MessageCreate>| Ok(()))
        .event(async |_: Client, _: Arc<ApplicationDeauthorized>| Ok(()));
    let error = bot.gateway(false).start().await.unwrap_err();
    let ClientError::Setup(problems) = error else { panic!("{error}") };
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].starts_with("MESSAGE_CREATE only comes through the gateway"));
}

#[test]
fn public_keys_are_64_digits() {
    assert!("ab".repeat(32).parse::<PublicKey>().is_ok());
    for wrong in ["", "ab", &"g".repeat(64), &"é".repeat(32)] {
        assert!(wrong.parse::<PublicKey>().is_err());
    }
}

#[tokio::test]
async fn an_interaction_counts_once() {
    let discord = FakeDiscord::start().await;
    let hub = TestHub::new();
    let start = || {
        let cluster = Cluster::new(hub.clone());
        Client::builder("test.token")
            .command::<Hello>()
            .gateway(false)
            .api_url(discord.rest.url())
            .cluster(cluster)
            .start()
    };
    let (one, two) = (start().await.unwrap(), start().await.unwrap());
    let (at_one, at_two) = (one.interactions().unwrap(), two.interactions().unwrap());
    assert_eq!(signed(&at_one, &hello()).await.0, 202);
    discord.rest.take("POST", "/callback").await;
    assert_eq!(signed(&at_one, &hello()).await.0, 409, "sent again");
    // The other process finds out a moment later.
    assert_eq!(signed(&at_two, &hello()).await.0, 202);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(discord.rest.received("POST", "/callback").is_empty(), "it ran twice");
}

#[tokio::test]
async fn a_click_finds_the_process_that_waits_for_it() {
    let discord = FakeDiscord::start().await;
    let hub = TestHub::new();
    let start = || {
        let cluster = Cluster::new(hub.clone());
        Client::builder("test.token").gateway(false).api_url(discord.rest.url()).cluster(cluster).start()
    };
    let (one, two) = (start().await.unwrap(), start().await.unwrap());
    let mut clicks = one.client().collect_clicks(Duration::from_secs(10), |_| true);
    let click = |id: &str, custom_id: &str| {
        let mut click = hello();
        (click["id"], click["type"]) = (id.into(), 3.into());
        click["data"] = json!({ "custom_id": custom_id, "component_type": 2 });
        click["message"] = support::message("1", "8", "a");
        click
    };
    assert_eq!(signed(&two.interactions().unwrap(), &click("6", "anything")).await.0, 202);
    let got = clicks.next().await.expect("the click did not come");
    assert_eq!(got.interaction().unwrap().id.get(), 6);
    drop(clicks);

    // Nobody waits anymore, and the user hears about it.
    assert_eq!(signed(&two.interactions().unwrap(), &click("7", "anything")).await.0, 202);
    let answer = discord.rest.take("POST", "/callback").await.json().to_string();
    assert!(answer.contains("expired"), "{answer}");
}

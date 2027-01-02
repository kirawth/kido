//! Webhooks, AutoMod, transcripts and limits of your own.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::sync::Arc;
use std::time::Duration;

use kido::automod::{AutoMod, Filter, Raid, Violation};
use kido::cooldown::Limit;
use kido::model::body::ExecuteWebhook;
use kido::prelude::*;
use kido_test::{Reply, TestDiscord};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::timeout;

#[tokio::test]
async fn a_webhook_is_found_made_and_repaired() {
    let discord = TestDiscord::start().await;
    let bot = Client::builder(discord.token()).api_url(discord.url()).gateway(false).start().await.unwrap();
    let client = bot.client();
    let (rest, app) = (discord.rest(), client.application_id().to_string());
    let hook = |id: &str, app: &str| json!({ "id": id, "type": 1, "token": format!("t{id}"), "application_id": app, "name": "x", "avatar": null });
    let sent = || Reply::json(json!({ "id": "100", "channel_id": "5", "content": "hi" }));
    let send = |text: &str| {
        let (client, message) = (client.clone(), ExecuteWebhook::new(text).username("Guard"));
        async move { client.webhooks().send(5, message).await }
    };
    // That of somebody else is not used.
    rest.once("GET", "/channels/5/webhooks", Reply::json(json!([hook("1", "999")])));
    rest.once("POST", "/channels/5/webhooks", Reply::json(hook("2", &app)));
    rest.always("POST", "/webhooks/2/t2", sent());
    assert_eq!(send("hi").await.unwrap().id, MessageId::new(100));
    let request = rest.take("POST", "/webhooks/2/t2").await;
    assert_eq!((request.json()["username"].as_str(), request.query.contains("wait=true")), (Some("Guard"), true));
    send("again").await.unwrap();
    assert_eq!(rest.received("GET", "/channels/5/webhooks").len(), 1, "it is remembered");

    // Somebody deletes it, and another one of ours is there.
    let gone = Reply::status(404).body(json!({ "code": 10015, "message": "Unknown Webhook" }));
    rest.always("POST", "/webhooks/2/t2", gone.clone());
    rest.once("GET", "/channels/5/webhooks", Reply::json(json!([hook("3", &app)])));
    rest.always("POST", "/webhooks/3/t3", sent());
    send("repaired").await.unwrap();
    // It does not try forever.
    rest.always("POST", "/webhooks/3/t3", gone);
    rest.always("GET", "/channels/5/webhooks", Reply::json(json!([hook("3", &app)])));
    assert!(send("no").await.is_err());
}

#[tokio::test]
async fn automod_tells_who_broke_a_rule() {
    let discord = TestDiscord::start().await;
    let (log, mut read) = unbounded_channel();
    let rules = AutoMod::new()
        .filter(Filter::words(["bad"]))
        .filter(Filter::spam(3, Duration::from_secs(60)))
        .raid(3, Duration::from_secs(60));
    let bot = Client::builder(discord.token())
        .api_url(discord.url())
        .state(log)
        .plugin(rules)
        .app_event(async |client, event: Arc<Violation>| {
            let (who, count) = (&event.message.author.username, event.messages.len());
            Ok(client.state().send(format!("{who} {:?} {count}", event.kind))?)
        })
        .app_event(async |client, raid: Arc<Raid>| Ok(client.state().send(format!("raid {}", raid.members.len()))?));
    let _running = bot.start().await.unwrap();
    let mut next = async || timeout(Duration::from_secs(5), read.recv()).await.expect("nothing was found").unwrap();
    discord.role("mod", 1 << 13);
    let (mia, moderator) = (discord.user("mia"), discord.user("sam").with_role("mod"));
    moderator.writes("bad").await;
    let message = mia.writes("hello").await;
    mia.edits(&message, "BAD!").await;
    assert_eq!(next().await, "mia Word(\"bad\") 1");
    mia.writes("one").await;
    mia.writes("two").await;
    assert_eq!(next().await, "mia Spam 3");
    for name in ["a", "b", "c", "d"] {
        discord.user(name);
    }
    let raid = next().await;
    assert!(raid.starts_with("raid "), "{raid}");
}

#[tokio::test]
async fn a_channel_becomes_a_page() {
    let discord = TestDiscord::start().await;
    let bot = Client::builder(discord.token()).api_url(discord.url()).start().await.unwrap();
    let mia = discord.user("mia");
    for number in 0..120 {
        mia.writes(&format!("number {number}")).await;
    }
    let first = mia.writes(&format!("hi <@{}> **bold**", mia.id())).await;
    let channel: Value = discord.messages("general")[0]["channel_id"].clone();
    let channel: u64 = channel.as_str().unwrap().parse().unwrap();
    let page = bot.client().transcript(channel, 1_000).await.unwrap();
    assert_eq!(page.messages, 121);
    assert!(page.html.contains("<h1>#general</h1>") && page.html.contains("<strong>bold</strong>"));
    assert!(page.html.find("number 0<").unwrap() < page.html.find("number 119<").unwrap(), "the oldest comes first");
    let page = bot.client().transcript(channel, 1).await.unwrap();
    assert!(page.messages == 1 && page.html.contains("bold"), "{first}");
}

#[tokio::test]
async fn limits_for_anything() {
    let discord = TestDiscord::start().await;
    let bot = Client::builder(discord.token()).api_url(discord.url()).gateway(false).start().await.unwrap();
    let limit = Limit::new(2, Duration::from_millis(300));
    let take = || bot.client().take_use("weather", limit);
    assert_eq!((take().await.unwrap(), take().await.unwrap()), (None, None));
    assert!(take().await.unwrap().is_some());
    assert_eq!(bot.client().take_use("news", limit).await.unwrap(), None);
    bot.client().wait_for_use("weather", limit).await.unwrap();
}

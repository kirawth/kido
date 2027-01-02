//! Programs that send requests through the proxy to a Discord for tests.

#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

use std::time::{Duration, Instant};

use kido_core::http::{Answer, Http};
use kido_proxy::Proxy;
use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// The address of a proxy for this Discord.
async fn proxy(discord: &FakeDiscord) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let proxy = Proxy::for_url(discord.rest.url());
    tokio::spawn(async move { proxy.serve(listener).await });
    url
}

fn program(url: &str, token: &str) -> Http {
    // Without retries, so that only the proxy can help.
    Http::builder(token).base_url(&format!("{url}/api/v10")).retries(0).build()
}

#[tokio::test]
async fn passes_everything_on() {
    let discord = FakeDiscord::start().await;
    let http = program(&proxy(&discord).await, "abc");
    let reply = Reply::json(json!({ "ok": true })).header("x-ratelimit-bucket", "b").header("set-cookie", "a=b");
    discord.rest.once("PUT", "/channels/5/messages/7/reactions/%F0%9F%91%8D/@me", reply);
    let Answer { status, headers, body, .. } = http
        .raw()
        .put("/channels/{a}/messages/{b}/reactions/{c}/@me")
        .param("a", 5)
        .param("b", 7)
        .param("c", "👍")
        .query(json!({ "x": "a b&c" }))
        .reason("für dich")
        .body("text/x-test", vec![0, 255, 1])
        .answer()
        .await
        .unwrap();
    assert_eq!((status.as_u16(), serde_json::from_slice::<Value>(&body).unwrap()), (200, json!({ "ok": true })));
    assert_eq!(headers.get("x-ratelimit-bucket").unwrap(), "b");
    assert!(headers.get("set-cookie").is_none());

    let received = discord.rest.take("PUT", "/@me").await;
    assert_eq!(received.query, "x=a%20b%26c");
    assert_eq!(received.header("authorization"), Some("Bot abc"));
    assert_eq!(received.header("x-audit-log-reason"), Some("f%C3%BCr%20dich"));
    assert_eq!(received.header("content-type"), Some("text/x-test"));
    assert_eq!(&received.body[..], [0, 255, 1]);

    // Errors of Discord come as they are, and are not repeated.
    discord.rest.always("GET", "/guilds/1", Reply::status(500).body(json!({ "message": "broken" })));
    let answer = http.raw().get("/guilds/{id}").param("id", 1).answer().await.unwrap();
    assert_eq!((answer.status.as_u16(), &answer.body[..]), (500, &br#"{"message":"broken"}"#[..]));
    assert_eq!(discord.rest.received("GET", "/guilds/1").len(), 1);
}

#[tokio::test]
async fn several_programs_share_a_limit() {
    let discord = FakeDiscord::start().await;
    let url = proxy(&discord).await;
    for remaining in [1, 0, 1, 0, 1, 0] {
        let reply = Reply::json(json!([]))
            .header("x-ratelimit-bucket", "pins")
            .header("x-ratelimit-limit", 2)
            .header("x-ratelimit-remaining", remaining)
            .header("x-ratelimit-reset-after", "0.5");
        discord.rest.once("GET", "/channels/5/pins", reply);
    }
    let started = Instant::now();
    let mut running = tokio::task::JoinSet::new();
    for _ in 0..6 {
        let http = program(&url, "abc");
        running.spawn(async move { http.raw().get("/channels/{id}/pins").param("id", 5).answer().await });
    }
    while let Some(answer) = running.join_next().await {
        assert_eq!(answer.unwrap().unwrap().status, 200);
    }
    assert!(started.elapsed() >= Duration::from_millis(900), "only two fit into each half second");

    // What is refused all the same is sent again once it may.
    discord.rest.once("GET", "/channels/6/pins", Reply::status(429).body(json!({ "retry_after": 0.2 })));
    let answer = program(&url, "abc").raw().get("/channels/{id}/pins").param("id", 6).answer().await.unwrap();
    assert_eq!(answer.status, 200);
    // Another bot does not wait for this one.
    assert_eq!(program(&url, "other").raw().get("/users/@me").answer().await.unwrap().status, 200);
}

#[tokio::test]
async fn says_what_is_wrong() {
    let discord = FakeDiscord::start().await;
    let url = proxy(&discord).await;
    let http = |path: &str| Http::builder("").base_url(&format!("{url}{path}")).retries(0).build();
    let answer = http("").raw().get("/live").answer().await.unwrap();
    assert_eq!(answer.status, 200);
    let answer = http("/api/v9").raw().get("/users/@me").answer().await.unwrap();
    assert_eq!(answer.status, 404);
    assert!(String::from_utf8_lossy(&answer.body).contains("/api/v10/"));

    // Nobody waits longer than a program does.
    let wait = Reply::status(429).body(json!({ "retry_after": 30.0 })).header("retry-after", 30);
    discord.rest.once("GET", "/channels/5/pins", wait);
    let started = Instant::now();
    let answer = http("/api/v10").raw().get("/channels/{id}/pins").param("id", 5).answer().await.unwrap();
    assert_eq!(answer.status, 429);
    let body: Value = serde_json::from_slice(&answer.body).unwrap();
    assert_eq!(body["retry_after"], 5.0);
    assert!(started.elapsed() < Duration::from_secs(15));
}

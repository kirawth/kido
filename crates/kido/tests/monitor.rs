//! What shows how a bot is doing.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido::cluster::Cluster;
use kido::cluster::conformance::TestHub;
use kido::monitor::{ErrorReports, Monitor};
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;

const KEY: &str = "a key with 16 or more characters";

/// Works or fails
#[derive(Command)]
struct Act {
    /// How
    how: String,
}

impl<S: State> Run<S> for Act {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        if self.how == "fail" {
            return Err("the \"database\" is gone".into());
        }
        ctx.reply("done").await?;
        Ok(())
    }
}

fn how(how: &str) -> Value {
    json!([{ "name": "how", "type": 3, "value": how }])
}

/// An address that nothing listens on.
async fn free_address() -> String {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string()
}

/// Asks for a page and returns the status and the body.
async fn get(address: &str, path: &str, headers: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    // In two parts, as a slow network would.
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {address}").as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    sleep(Duration::from_millis(5)).await;
    stream.write_all(format!("\r\n{headers}\r\n").as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.contains(&format!("Content-Length: {}\r\n", body.len())), "{head}");
    (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_owned())
}

#[tokio::test]
async fn pages_show_health_numbers_and_a_status() {
    let address = free_address().await;
    let builder = Client::builder(token()).command::<Act>().plugin(Monitor::new(&address).key(KEY));
    let mut bot = start(builder).await;
    assert_eq!(get(&address, "/live", "").await, (200, "live\n".to_owned()));
    assert_eq!(get(&address, "/ready", "").await, (200, "ready\n".to_owned()));
    for act in ["fine", "fail"] {
        let id = bot.command("act", how(act)).await;
        bot.response(&id).await;
    }
    // What is counted after the answer.
    sleep(Duration::from_millis(100)).await;

    let (status, text) = get(&address, "/metrics?x=y", "").await;
    assert_eq!(status, 200);
    for line in [
        "# TYPE kido_handler_duration_seconds histogram",
        "kido_events_total{event=\"INTERACTION_CREATE\"} 2",
        "kido_handlers_total{name=\"act\",ending=\"ran\"} 1",
        "kido_handlers_total{name=\"act\",ending=\"failed\"} 1",
        "kido_handler_duration_seconds_bucket{name=\"act\",le=\"+Inf\"} 2",
        "kido_handler_duration_seconds_count{name=\"act\"} 2",
        "kido_shard_connected{shard=\"0\"} 1",
    ] {
        assert!(text.lines().any(|found| found == line), "{line} is missing in\n{text}");
    }
    assert!(
        text.contains("kido_requests_total{route=\"POST /interactions/{interaction_id}/{interaction_token}/callback\"")
    );
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let value = line.rsplit_once(' ').unwrap().1;
        assert!(value.parse::<f64>().is_ok(), "{line}");
    }

    assert!(get(&address, "/", "").await.1.starts_with("<!doctype html>"));
    for headers in ["", "Authorization: Bearer wrong\r\n"] {
        assert_eq!(get(&address, "/status.json", headers).await.0, 401);
        assert_eq!(get(&address, "/cache.json", headers).await.0, 401);
    }
    let known = format!("authorization: Bearer {KEY}\r\n");
    let (status, text) = get(&address, "/status.json", &known).await;
    let page: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((status, &page["shards"][0]["status"]), (200, &json!("Connected")));
    assert_eq!(page["handlers"][0]["endings"]["failed"], 1);
    assert_eq!(page["errors"][0]["error"], "the \"database\" is gone");
    assert!(page["errors"][0]["code"].as_str().unwrap().starts_with("ERR-"));
    assert_eq!(get(&address, "/cache.json", &known).await.0, 200);
    assert_eq!(get(&address, "/other", &known).await.0, 404);
    assert!(!format!("{:?}", Monitor::new("x").key(KEY)).contains(KEY));

    let support::Bot { discord: _discord, gateway, running, .. } = bot;
    gateway.close(4000).await;
    let mut status = 0;
    for _ in 0..100 {
        status = get(&address, "/ready", "").await.0;
        if status == 503 {
            break;
        }
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(status, 503);
    running.client().stop();
    running.wait().await.unwrap();
    assert!(TcpStream::connect(&address).await.is_err());
}

#[tokio::test]
async fn without_a_key_there_is_no_page() {
    let address = free_address().await;
    let bot = start(Client::builder(token()).plugin(Monitor::new(&address))).await;
    for path in ["/", "/status.json", "/cache.json"] {
        assert_eq!(get(&address, path, "").await.0, 404);
    }
    // Somebody who sends too much or nothing at all harms nobody.
    let mut stream = TcpStream::connect(&address).await.unwrap();
    let _ = stream.write_all(&vec![b'x'; 100_000]).await;
    drop(stream);
    let _silent = TcpStream::connect(&address).await.unwrap();
    assert_eq!(get(&address, "/live", "").await.0, 200);

    // A second bot cannot listen there, and a short key is refused.
    let discord = kido_test::FakeDiscord::start().await;
    let second = Client::builder(token()).plugin(Monitor::new(&address)).api_url(discord.rest.url()).start().await;
    assert!(second.unwrap_err().to_string().contains(&address));
    let short = Client::builder(token()).plugin(Monitor::new(&address).key("short")).start().await;
    assert!(short.unwrap_err().to_string().contains("16 characters"));
    bot.stop().await;
}

#[tokio::test]
async fn a_process_without_shards_is_ready() {
    let (address, hub) = (free_address().await, TestHub::new());
    let bot = |address: &str| {
        let bot = Client::builder(token()).cluster(Cluster::new(hub.clone()));
        bot.plugin(Monitor::new(address).key(KEY))
    };
    let first = start(bot(&address)).await;
    let other = free_address().await;
    let second = bot(&other).api_url(first.discord.rest.url()).start().await.unwrap();
    assert_eq!(get(&other, "/ready", "").await.0, 200);
    let page = get(&other, "/status.json", &format!("Authorization: Bearer {KEY}\r\n")).await.1;
    let page: Value = serde_json::from_str(&page).unwrap();
    assert_eq!((&page["cluster"], &page["problem"]), (&json!(true), &Value::Null));
    second.client().stop();
    second.wait().await.unwrap();
    first.stop().await;
}

/// The code that the user saw and that the hook got.
#[tokio::test]
async fn users_get_the_code_of_an_error() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let codes = seen.clone();
    let builder = Client::builder(token()).command::<Act>().observe_errors(move |context, error| {
        codes.lock().unwrap().push((context.name.clone(), context.code.to_string(), error.to_string()));
    });
    let mut bot = start(builder).await;
    let id = bot.command("act", how("fail")).await;
    let answer = bot.answer(&id).await;
    let (name, code, error) = seen.lock().unwrap().remove(0);
    assert_eq!((name.as_str(), error.as_str()), ("act", "the \"database\" is gone"));
    assert_eq!(answer, format!("Something went wrong. Error code: `{code}`"));
    bot.stop().await;
}

#[tokio::test]
async fn errors_go_to_a_channel_once() {
    let builder = Client::builder(token()).command::<Act>().plugin(ErrorReports::to_channel(ChannelId::new(77)));
    let mut bot = start(builder).await;
    for _ in 0..3 {
        let id = bot.command("act", how("fail")).await;
        bot.response(&id).await;
    }
    let sent = bot.discord.rest.take("POST", "/channels/77/messages").await.json();
    let text = sent["content"].as_str().unwrap();
    assert!(
        text.starts_with("**ERR-")
            && text.contains("in `act`\n```\nthe \"database\" is gone\n```\n-# server 50, shard 0"),
        "{text}"
    );
    assert!(!text.contains("<@") && !text.contains("user"), "nobody has to know who it was: {text}");
    assert_eq!(sent["allowed_mentions"]["parse"], json!([]));
    sleep(Duration::from_millis(100)).await;
    assert!(bot.discord.rest.received("POST", "/channels/77/messages").is_empty(), "the same error is told once");
    bot.stop().await;
}

/// Takes one request and answers it.
async fn take_request(listener: &TcpListener) -> String {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    loop {
        stream.read_buf(&mut request).await.unwrap();
        let text = String::from_utf8_lossy(&request);
        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
        let length =
            head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length: ").map(str::to_owned));
        if body.len() == length.unwrap().parse::<usize>().unwrap() {
            break;
        }
    }
    stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}").await.unwrap();
    String::from_utf8(request).unwrap()
}

#[tokio::test]
async fn errors_go_to_sentry() {
    let sentry = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dsn = format!("http://publickey@{}/42", sentry.local_addr().unwrap());
    let reports = ErrorReports::to_sentry(&dsn).environment("test").release("my-bot@1.0.0");
    assert!(!format!("{reports:?}").contains("publickey"));
    let mut bot = start(Client::builder(token()).command::<Act>().plugin(reports)).await;
    let id = bot.command("act", how("fail")).await;
    let answer = bot.answer(&id).await;
    let request = take_request(&sentry).await;
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /api/42/envelope/ HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("sentry_key=publickey"), "{head}");
    // Sentry must never get the token.
    assert!(!request.contains(token()) && !head.to_lowercase().contains("authorization:"), "{head}");
    let lines: Vec<&str> = body.lines().collect();
    let [head, item, event] = [0, 1, 2].map(|line| serde_json::from_str::<Value>(lines[line]).unwrap());
    assert_eq!(head["event_id"], event["event_id"]);
    assert_eq!(head["event_id"].as_str().unwrap().len(), 32);
    assert_eq!((&item["type"], &item["length"]), (&json!("event"), &json!(lines[2].len())));
    assert_eq!(event["exception"]["values"], json!([{ "type": "act", "value": "the \"database\" is gone" }]));
    assert_eq!((&event["environment"], &event["release"]), (&json!("test"), &json!("my-bot@1.0.0")));
    assert!(answer.contains(event["tags"]["code"].as_str().unwrap()));
    bot.stop().await;

    let wrong = Client::builder(token()).plugin(ErrorReports::to_sentry("https://sentry.io")).start().await;
    assert!(wrong.unwrap_err().to_string().contains("DSN"));
}

//! The REST client against a local server.

use std::future::IntoFuture;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido_core::http::{Http, HttpError, Search};
use kido_core::model::body::*;
use kido_core::model::query::*;
use kido_core::model::*;
use kido_test::{FakeDiscord, Reply};
use serde_json::json;

const CHANNEL: ChannelId = ChannelId::new(5);

async fn start() -> (FakeDiscord, Http) {
    let discord = FakeDiscord::start().await;
    let http = Http::builder("secret-token").base_url(discord.rest.url()).timeout(Duration::from_secs(2)).build();
    (discord, http)
}

#[tokio::test]
async fn sends_what_discord_expects() {
    let (discord, http) = start().await;
    discord.rest.once(
        "POST",
        "/channels/5/messages",
        Reply::json(json!({ "id": "9", "channel_id": "5", "content": "hi" })),
    );
    let message = http.create_message(CHANNEL, "hi").reason("because: ü").await.unwrap();
    assert_eq!((message.id, message.content.as_str()), (MessageId::new(9), "hi"));

    let request = discord.rest.take("POST", "/messages").await;
    let mentions = json!({ "parse": ["users", "roles"], "replied_user": true });
    assert_eq!(request.json(), json!({ "content": "hi", "allowed_mentions": mentions }));
    assert_eq!(request.header("authorization"), Some("Bot secret-token"));
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.header("x-audit-log-reason"), Some("because%3A%20%C3%BC"));
    assert!(request.header("user-agent").unwrap().starts_with("DiscordBot (https://"));
}

#[tokio::test]
async fn everyone_is_only_notified_on_purpose() {
    let discord = FakeDiscord::start().await;
    let quiet = Http::builder("token").base_url(discord.rest.url()).allowed_mentions(AllowedMentions::none()).build();
    let none = json!({ "parse": [], "replied_user": false });
    quiet.create_message(CHANNEL, "@everyone").await.unwrap();
    assert_eq!(discord.rest.take("POST", "/messages").await.json()["allowed_mentions"], none);
    // The message decides first.
    let loud = CreateMessage::new().content("@everyone").allowed_mentions(AllowedMentions::all());
    quiet.create_message(CHANNEL, loud).await.unwrap();
    let sent = discord.rest.take("POST", "/messages").await.json();
    assert_eq!(sent["allowed_mentions"]["parse"], json!(["everyone", "users", "roles"]));
    // An edit only reads the mentions again if it changes the text.
    for (edit, mentions) in
        [(EditMessage::new().content("@here"), none), (EditMessage::new().embeds(Vec::new()), json!(null))]
    {
        quiet.update_message(CHANNEL, MessageId::new(7), edit).await.unwrap();
        assert_eq!(discord.rest.take("PATCH", "/messages/7").await.json()["allowed_mentions"], mentions);
    }
}

#[tokio::test]
async fn updates_send_only_what_was_set() {
    let (discord, http) = start().await;
    http.update_channel(CHANNEL, UpdateChannel::new().topic(None).name("general")).await.unwrap();
    assert_eq!(discord.rest.take("PATCH", "/channels/5").await.json(), json!({ "topic": null, "name": "general" }));
}

#[tokio::test]
async fn writes_query_parameters() {
    let (discord, http) = start().await;
    discord.rest.always("GET", "/channels/5/messages", Reply::json(json!([])));
    http.list_messages(CHANNEL).query(ListMessagesQuery::new().limit(5).before(MessageId::new(7))).await.unwrap();
    let mut query: Vec<_> = discord.rest.take("GET", "/messages").await.query.split('&').map(str::to_owned).collect();
    query.sort();
    assert_eq!(query, ["before=7", "limit=5"]);
}

#[tokio::test]
async fn uploads_files_next_to_the_message() {
    let (discord, http) = start().await;
    let file = File::new("a\"b.txt", "content").description("notes");
    http.create_message(CHANNEL, CreateMessage::new().content("see file").file(file)).await.unwrap();
    let request = discord.rest.take("POST", "/messages").await;
    let boundary =
        request.header("content-type").unwrap().strip_prefix("multipart/form-data; boundary=").unwrap().to_owned();
    let body = std::str::from_utf8(&request.body).unwrap();
    let parts: Vec<_> = body.split(&format!("--{boundary}")).collect();
    assert_eq!((parts[0], parts[3]), ("", "--\r\n"));
    let payload = parts[1].split_once("\r\n\r\n").unwrap();
    assert!(payload.0.contains("name=\"payload_json\""));
    let payload: serde_json::Value = serde_json::from_str(payload.1.trim()).unwrap();
    assert_eq!(payload["content"], "see file");
    assert_eq!(payload["attachments"], json!([{ "id": "0", "filename": "a\"b.txt", "description": "notes" }]));
    assert!(parts[2].contains("name=\"files[0]\"; filename=\"a%22b.txt\""));
    assert!(parts[2].ends_with("\r\n\r\ncontent\r\n"));
}

#[tokio::test]
async fn reports_discords_errors_without_the_token() {
    let (discord, http) = start().await;
    let body = json!({ "code": 50013, "message": "Missing Permissions" });
    discord.rest.once("POST", "/channels/5/messages", Reply::status(403).body(body));
    let error = http.create_message(CHANNEL, "hi").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "POST /channels/{channel_id}/messages failed with 403: Missing Permissions (code 50013)"
    );
    assert_eq!(error.discord().unwrap().code, 50013);
    assert!(!format!("{error:?} {http:?}").contains("secret"));
}

#[tokio::test]
async fn refuses_broken_messages_before_sending() {
    let (discord, http) = start().await;
    let error = http.create_message(CHANNEL, "x".repeat(2001)).await.unwrap_err();
    assert!(matches!(error, HttpError::Invalid(_)), "{error}");
    assert!(discord.rest.received("POST", "/messages").is_empty());
}

#[tokio::test]
async fn repeats_only_safe_requests() {
    let (discord, http) = start().await;
    for reply in [Reply::status(502), Reply::hang_up()] {
        discord.rest.once("GET", "/channels/5", reply.clone());
        assert!(http.get_channel(CHANNEL).await.is_ok());
        assert_eq!(discord.rest.received("GET", "/channels/5").len(), 2);
        discord.rest.take("GET", "/channels/5").await;
        discord.rest.take("GET", "/channels/5").await;

        // Discord knows by the nonce that it is the same message.
        discord.rest.once("POST", "/channels/5/messages", reply.clone());
        assert!(http.create_message(CHANNEL, "hi").await.is_ok());
        let nonce = |body: &[u8]| serde_json::from_slice::<serde_json::Value>(body).unwrap()["nonce"].clone();
        let first = nonce(&discord.rest.take("POST", "/messages").await.body);
        let second = nonce(&discord.rest.take("POST", "/messages").await.body);
        assert!(first.is_string() && first == second);

        discord.rest.once("POST", "/guilds/3/channels", reply);
        assert!(http.create_guild_channel(3.into(), CreateGuildChannel::new("new")).await.is_err());
        discord.rest.take("POST", "/guilds/3/channels").await;
        assert!(discord.rest.received("POST", "/guilds/3/channels").is_empty());
    }
}

#[tokio::test]
async fn retries_can_be_set() {
    let discord = FakeDiscord::start().await;
    let http = |retries| {
        Http::builder("t").base_url(discord.rest.url()).retries(retries).retry_wait(Duration::from_millis(1)).build()
    };
    discord.rest.always("GET", "/channels/5", Reply::status(503));
    for retries in [0, 1, 6] {
        assert!(http(retries).get_channel(CHANNEL).await.is_err());
        assert_eq!(discord.rest.received("GET", "/channels/5").len(), retries as usize + 1);
        for _ in 0..=retries {
            discord.rest.take("GET", "/channels/5").await;
        }
    }
}

#[tokio::test]
async fn the_same_question_is_asked_once() {
    let (discord, http) = start().await;
    let channel = Reply::json(json!({ "id": "5", "name": "general" })).after(Duration::from_millis(200));
    discord.rest.always("GET", "/channels/5", channel);
    let asked = futures_util::future::join_all((0..10).map(|_| http.get_channel(CHANNEL).into_future())).await;
    assert!(asked.iter().all(|channel| channel.as_ref().unwrap().name.as_deref() == Some("general")));
    assert_eq!(discord.rest.received("GET", "/channels/5").len(), 1);

    // Who asks after a change must see it.
    let before = tokio::spawn(http.get_channel(CHANNEL).into_future());
    tokio::time::sleep(Duration::from_millis(50)).await;
    http.update_channel(CHANNEL, UpdateChannel::new().name("new")).await.unwrap();
    http.get_channel(CHANNEL).await.unwrap();
    before.await.unwrap().unwrap();
    assert_eq!(discord.rest.received("GET", "/channels/5").len(), 3);

    // Errors are shared as well, and somebody who stops waiting does not take the others along.
    discord.rest.always("GET", "/channels/6", Reply::status(404).after(Duration::from_millis(200)));
    let gone = || http.get_channel(ChannelId::new(6)).into_future();
    let first = tokio::spawn(gone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (second, third) = (tokio::spawn(gone()), tokio::spawn(gone()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    first.abort();
    for waiting in [second, third] {
        assert_eq!(waiting.await.unwrap().unwrap_err().discord().unwrap().status, 404);
    }
}

#[tokio::test]
async fn a_request_can_give_up_before_it_is_sent() {
    let (discord, http) = start().await;
    let refusal = Reply::status(429).body(json!({ "retry_after": 30.0, "global": false }));
    discord.rest.once("DELETE", "/channels/5", refusal);
    let waiting = tokio::spawn(http.delete_channel(CHANNEL).into_future());
    discord.rest.take("DELETE", "/channels/5").await;
    let error = http.delete_channel(CHANNEL).longest_wait(Duration::from_millis(100)).await.unwrap_err();
    assert!(matches!(error, HttpError::WaitedTooLong(_)), "{error}");
    waiting.abort();
    assert!(discord.rest.received("DELETE", "/channels/5").is_empty());
}

#[tokio::test]
async fn gives_up_when_discord_does_not_answer() {
    let discord = FakeDiscord::start().await;
    let http = Http::builder("t").base_url(discord.rest.url()).timeout(Duration::from_millis(50)).build();
    discord.rest.always("POST", "/channels/5/messages", Reply::status(200).after(Duration::from_secs(5)));
    assert!(matches!(http.create_message(CHANNEL, "hi").await, Err(HttpError::Timeout)));
}

#[tokio::test]
async fn waits_out_a_rate_limit() {
    let (discord, http) = start().await;
    let refusal =
        Reply::status(429).header("x-ratelimit-scope", "user").body(json!({ "retry_after": 0.2, "global": false }));
    discord.rest.once("POST", "/channels/5/messages", refusal);
    let started = std::time::Instant::now();
    http.create_message(CHANNEL, "hi").await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[tokio::test]
async fn tokens_in_the_path_are_used_alone() {
    let (discord, http) = start().await;
    discord.rest.always("GET", "/webhooks/1/hook%2F..%2Fx", Reply::json(json!({ "id": "1" })));
    http.get_webhook_by_token(1.into(), "hook/../x").await.unwrap();
    let request = discord.rest.take("GET", "x").await;
    assert_eq!(request.path, "/webhooks/1/hook%2F..%2Fx");
    assert_eq!(request.header("authorization"), None);
}

#[tokio::test]
async fn a_search_may_not_be_ready() {
    let (discord, http) = start().await;
    let path = "/guilds/3/messages/search";
    discord.rest.once("GET", path, Reply::status(202).body(json!({ "code": 110000, "retry_after": 2 })));
    discord.rest.once("GET", path, Reply::json(json!({ "total_results": 1, "messages": [] })));
    let pending = http.search_guild_messages(3.into()).await.unwrap();
    assert_eq!(pending, Search::Indexing { retry_after: Duration::from_secs(2) });
    assert!(matches!(http.search_guild_messages(3.into()).await.unwrap(), Search::Found(_)));
}

#[tokio::test]
async fn raw_requests_escape_their_parameters() {
    let (discord, http) = start().await;
    let answer: serde_json::Value = http
        .raw()
        .post("/channels/{id}/new-thing")
        .param("id", "1/../2")
        .query(json!({ "a": [1, 2] }))
        .json(&json!([1]))
        .send()
        .await
        .unwrap();
    assert_eq!(answer, json!({ "id": "1" }));
    let request = discord.rest.take("POST", "/new-thing").await;
    assert_eq!((request.path.as_str(), request.query.as_str()), ("/channels/1%2F..%2F2/new-thing", "a=1&a=2"));

    assert!(http.raw().get("/channels/{id}").send::<()>().await.is_err());
    assert!(http.raw().get("/channels/{id}").param("id", 1).param("di", 1).send::<()>().await.is_err());
    http.raw().delete("/x").send::<()>().await.unwrap();
}

#[tokio::test]
async fn the_observer_sees_every_attempt() {
    let discord = FakeDiscord::start().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let http = Http::builder("t")
        .base_url(discord.rest.url())
        .observer(move |info| {
            log.lock().unwrap().push(format!(
                "{} {} {:?}",
                info.method,
                info.route,
                info.status.map(|status| status.as_u16())
            ))
        })
        .build();
    discord.rest.once("GET", "/channels/5", Reply::status(500));
    http.get_channel(CHANNEL).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["GET /channels/{channel_id} Some(500)", "GET /channels/{channel_id} Some(200)"]);
}

#[tokio::test]
async fn files_are_read_from_the_disk_and_read_again_after_an_error() {
    let (discord, http) = start().await;
    let path = std::env::temp_dir().join(format!("kido-upload-{}.bin", std::process::id()));
    let content: Vec<u8> = (0..3_000_000_u32).map(|number| number as u8).collect();
    std::fs::write(&path, &content).unwrap();
    discord.rest.next(Reply::status(502));
    discord.rest.always("POST", "/channels/5/messages", Reply::json(json!({ "id": "9", "channel_id": "5" })));

    let message = CreateMessage::new().file(File::open(&path).await.unwrap().name("big.bin"));
    http.create_message(CHANNEL, message).await.unwrap();
    let requests = discord.rest.received("POST", "/channels/5/messages");
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert!(request.body.windows(content.len()).any(|part| part == content), "the whole file arrives");
        assert_eq!(request.header("content-length"), Some(request.body.len().to_string().as_str()));
    }
    std::fs::remove_file(&path).unwrap();
    assert!(File::open(&path).await.is_err(), "a missing file is an error at once");
}

//! Shards against a local gateway. The rules themselves are tested in `session.rs`.

use std::sync::Mutex;
use std::time::Instant;

use kido_test::FakeDiscord;
use serde_json::{Value, json};

use super::*;
use crate::http::Http;
use crate::model::event::{MessageCreate, Resumed};
use crate::model::presence::{Activity, Status};
use crate::model::{ChannelId, UserId};

struct Bot {
    shards: Shards,
    events: Vec<mpsc::Receiver<Incoming>>,
    tasks: JoinSet<Result<(), GatewayError>>,
    stop: watch::Sender<bool>,
}

impl Bot {
    async fn start(discord: &FakeDiscord, wanted: Wanted) -> Self {
        let info = Http::builder("t").base_url(discord.rest.url()).build().get_gateway_bot().await.unwrap();
        let (stop, stopped) = watch::channel(false);
        let intents = Intents::GUILDS | Intents::GUILD_MESSAGES;
        let settings = Settings { token: "t".into(), intents, presence: None, shards: None, cluster: None, keep: None };
        let Started { shards, queues, tasks, .. } = start(&info, settings, wanted.into(), &stopped);
        Self { shards, events: queues.into_iter().map(|queue| queue.events).collect(), tasks, stop }
    }

    /// The text of the next message event.
    async fn message(&mut self) -> String {
        let event =
            tokio::time::timeout(Duration::from_secs(10), self.events[0].recv()).await.expect("no event").unwrap();
        event.event.downcast_ref::<MessageCreate>().expect("another event").content.clone()
    }

    async fn result(&mut self) -> Result<(), GatewayError> {
        tokio::time::timeout(Duration::from_secs(10), self.tasks.join_next())
            .await
            .expect("still running")
            .unwrap()
            .unwrap()
    }

    fn info(&self) -> ShardInfo {
        self.shards.get(0).unwrap()
    }
}

fn messages() -> Wanted {
    let mut wanted = Wanted::default();
    wanted.add::<MessageCreate>();
    wanted
}

fn message(content: impl Into<Value>) -> Value {
    json!({ "id": "1", "channel_id": "2", "content": content.into() })
}

const LONG: Duration = Duration::from_secs(40);

#[tokio::test]
async fn delivers_wanted_events_and_ignores_the_rest() {
    let discord = FakeDiscord::start().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut wanted = messages();
    wanted.observers.push(Box::new(move |event| log.lock().unwrap().push(event.name.to_owned())));
    let mut bot = Bot::start(&discord, wanted).await;
    let mut connection = discord.gateway.accept_ready().await;
    if cfg!(all(feature = "zlib", not(feature = "zstd"))) {
        assert_eq!(connection.query, "v=10&encoding=json&compress=zlib-stream");
    }
    connection.dispatch("GUILD_CREATE", json!({ "id": 5 })).await;
    connection.dispatch("SOMETHING_NEW", json!([1])).await;
    connection.send_text("{ not json").await;
    connection.dispatch("MESSAGE_CREATE", json!({ "id": [] })).await;
    connection.dispatch("MESSAGE_CREATE", message("hello")).await;
    assert_eq!(bot.message().await, "hello");
    let expected = ["READY", "GUILD_CREATE", "SOMETHING_NEW", "MESSAGE_CREATE", "MESSAGE_CREATE"];
    assert_eq!(*seen.lock().unwrap(), expected);
    assert_eq!((bot.info().status, bot.info().identifies), (ShardStatus::Connected, 1));
}

#[tokio::test]
async fn sends_heartbeats_and_measures_the_answer() {
    let discord = FakeDiscord::start().await;
    let bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_millis(100)).await;
    // The first heartbeat comes at a random time, so it may be before or after the identify.
    let mut opcodes =
        vec![connection.next_raw().await.unwrap()["op"].clone(), connection.next_raw().await.unwrap()["op"].clone()];
    opcodes.sort_by_key(|opcode| opcode.as_u64());
    assert_eq!(opcodes, [1, 2]);
    connection.send(json!({ "op": 11 })).await;
    connection.ready("s", discord.gateway.url(), &json!([0, 1])).await;
    assert_eq!(connection.next_raw().await.unwrap(), json!({ "op": 1, "d": 1 }));
    assert!(bot.info().latency.is_some());
}

#[tokio::test]
async fn replaces_a_connection_that_stops_answering() {
    let discord = FakeDiscord::start().await;
    let mut wanted = messages();
    wanted.add::<Resumed>();
    let mut bot = Bot::start(&discord, wanted).await;
    let mut dead = discord.gateway.accept().await;
    dead.hello(Duration::from_millis(100)).await;
    while dead.next_raw().await.unwrap()["op"] != 2 {}
    dead.ready("s", discord.gateway.url(), &json!([0, 1])).await;
    let code = loop {
        match dead.next_raw().await {
            Ok(payload) => assert_eq!(payload["op"], 1),
            Err(code) => break code,
        }
    };
    assert_eq!(code, Some(4000), "1000 and 1001 would end the session");

    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    let resume = connection.expect(6).await;
    assert_eq!(resume["d"], json!({ "token": "t", "session_id": "s", "seq": 1 }));
    connection.dispatch("RESUMED", json!({})).await;
    assert_eq!(bot.events[0].recv().await.unwrap().kind, EventKind::Resumed);
    let info = bot.info();
    assert_eq!((info.identifies, info.resumes, info.missed_heartbeats), (1, 1, 1));
}

#[tokio::test]
async fn resumes_after_a_drop_and_gets_what_it_missed() {
    let discord = FakeDiscord::start().await;
    let mut bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept_ready().await;
    connection.dispatch("MESSAGE_CREATE", message("before")).await;
    assert_eq!(bot.message().await, "before");
    drop(connection);

    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    assert_eq!(connection.expect(6).await["d"]["seq"], 2);
    connection.sequence = 2;
    connection.dispatch("MESSAGE_CREATE", message("missed")).await;
    connection.dispatch("RESUMED", json!({})).await;
    assert_eq!(bot.message().await, "missed");
}

#[tokio::test]
async fn starts_a_new_session_when_resuming_is_refused() {
    let discord = FakeDiscord::start().await;
    let bot = Bot::start(&discord, messages()).await;
    let started = Instant::now();
    drop(discord.gateway.accept_ready().await);

    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    connection.expect(6).await;
    connection.send(json!({ "op": 9, "d": false })).await;
    assert_eq!(connection.next().await, Err(Some(4000)));

    discord.gateway.accept_ready().await;
    assert!(started.elapsed() >= Duration::from_secs(5), "identified again too early");
    assert_eq!(bot.info().identifies, 2);
}

#[tokio::test]
async fn survives_a_disconnect_while_identifying() {
    let discord = FakeDiscord::start().await;
    let mut bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    connection.expect(2).await;
    drop(connection);
    let mut connection = discord.gateway.accept_ready().await;
    connection.dispatch("MESSAGE_CREATE", message("hi")).await;
    assert_eq!(bot.message().await, "hi");
}

#[tokio::test]
async fn reconnects_when_asked() {
    let discord = FakeDiscord::start().await;
    let _bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept_ready().await;
    connection.send(json!({ "op": 7, "d": null })).await;
    assert_eq!(connection.next().await, Err(Some(4000)));
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    connection.expect(6).await;
}

#[tokio::test]
async fn stops_on_close_codes_that_cannot_be_fixed_by_reconnecting() {
    let discord = FakeDiscord::start().await;
    let mut bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    connection.expect(2).await;
    connection.close(4014).await;
    assert!(matches!(bot.result().await, Err(GatewayError::DisallowedIntents(_))));
    assert_eq!(bot.info().status, ShardStatus::Stopped);
    assert!(discord.gateway.stays_quiet(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn closes_the_session_when_the_bot_stops() {
    let discord = FakeDiscord::start().await;
    let mut bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept_ready().await;
    bot.stop.send(true).unwrap();
    assert_eq!(connection.next().await, Err(Some(1000)));
    drop(connection);
    bot.result().await.unwrap();
    let error = bot.shards.request_channel_info(1.into()).await.unwrap_err();
    assert!(matches!(error, GatewayError::NotRunning));
}

#[tokio::test]
async fn stays_connected_while_handlers_are_busy() {
    let discord = FakeDiscord::start().await;
    let mut bot = Bot::start(&discord, messages()).await;
    let mut connection = discord.gateway.accept().await;
    // Long enough to send all events before the first heartbeat needs an answer.
    connection.hello(Duration::from_millis(500)).await;
    connection.expect(2).await;
    connection.ready("s", discord.gateway.url(), &json!([0, 1])).await;
    let total = EVENT_QUEUE + 500;
    for index in 0..total {
        connection.dispatch("MESSAGE_CREATE", message(index.to_string())).await;
    }
    // The queue is full and nothing takes events out, yet heartbeats go on. Their answers are stuck.
    for _ in 0..4 {
        assert_eq!(connection.next_raw().await.unwrap()["op"], 1);
        connection.send(json!({ "op": 11 })).await;
    }
    for index in 0..total {
        assert_eq!(bot.message().await, index.to_string());
    }
    assert_eq!(bot.info().missed_heartbeats, 0);
}

#[tokio::test]
async fn sends_every_command() {
    let discord = FakeDiscord::start().await;
    let bot = Bot::start(&discord, messages()).await;
    let shards = &bot.shards;
    // Commands wait until the shard is connected.
    shards.update_presence(UpdatePresence::new(Activity::playing("chess")).status(Status::Idle)).await.unwrap();
    let mut connection = discord.gateway.accept_ready().await;
    let presence = connection.expect(3).await;
    assert_eq!(presence["d"]["activities"], json!([{ "name": "chess", "type": 0 }]));

    shards.request_members(RequestMembers::by_id(5.into(), [UserId::new(7)]).nonce("n")).await.unwrap();
    let expected = json!({ "guild_id": "5", "user_ids": ["7"], "limit": 0, "presences": false, "nonce": "n" });
    assert_eq!(connection.expect(8).await["d"], expected);
    shards.request_members(RequestMembers::all(5.into())).await.unwrap();
    assert_eq!(connection.expect(8).await["d"]["query"], "");
    shards.update_voice_state(UpdateVoiceState::join(5.into(), ChannelId::new(6)).deafened()).await.unwrap();
    let expected = json!({ "guild_id": "5", "channel_id": "6", "self_mute": false, "self_deaf": true });
    assert_eq!(connection.expect(4).await["d"], expected);
    shards.request_soundboard_sounds(5.into()).await.unwrap();
    assert_eq!(connection.expect(31).await["d"], json!({ "guild_ids": ["5"] }));
    shards.request_channel_info(5.into()).await.unwrap();
    assert_eq!(connection.expect(43).await["d"]["fields"], json!(["status", "voice_start_time"]));

    // A new session starts with the presence that was set last.
    connection.close(4009).await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    assert_eq!(connection.expect(2).await["d"]["presence"]["status"], "idle");
}

#[tokio::test]
async fn starts_as_many_shards_as_discord_recommends() {
    let discord = FakeDiscord::with_shards(3, 3).await;
    let bot = Bot::start(&discord, messages()).await;
    let mut shards = Vec::new();
    for _ in 0..3 {
        let mut connection = discord.gateway.accept().await;
        connection.hello(LONG).await;
        shards.push(connection.expect(2).await["d"]["shard"].to_string());
    }
    shards.sort();
    assert_eq!(shards, ["[0,3]", "[1,3]", "[2,3]"]);
    assert_eq!(bot.shards.of_guild(GuildId::new(5 << 22)), 2);
}

#[tokio::test(start_paused = true)]
async fn commands_leave_room_for_heartbeats() {
    let (sender, mut commands) = mpsc::channel(500);
    for _ in 0..240 {
        sender.try_send(GatewayCommand::RequestChannelInfo(1.into())).unwrap();
    }
    let started = tokio::time::Instant::now();
    let mut budget = shard::Budget::default();
    let mut sent = Vec::new();
    for _ in 0..240 {
        budget.next(&mut commands).await.unwrap();
        sent.push(started.elapsed().as_secs());
    }
    let within = |from: u64| sent.iter().filter(|&&at| (from..from + 60).contains(&at)).count();
    assert!((0..180).all(|from| within(from) <= 110));
}

#[tokio::test]
async fn a_session_that_was_asked_for_is_handed_over() {
    let discord = FakeDiscord::start().await;
    let hub = crate::cluster::conformance::TestHub::new();
    let info = Http::builder("t").base_url(discord.rest.url()).build().get_gateway_bot().await.unwrap();
    let start = || {
        let (stop, stopped) = watch::channel(false);
        let (cluster, seal) = (Cluster::new(hub.clone()), Seal::new("t"));
        let peers = Peers::new(cluster.hub.clone(), seal.clone());
        let cluster = Some((cluster, peers, seal));
        let intents = Intents::GUILD_MESSAGES;
        let settings = Settings { token: "t".into(), intents, presence: None, shards: None, cluster, keep: None };
        (stop, super::start(&info, settings, messages().into(), &stopped))
    };
    let (stop, mut first) = start();
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    connection.expect(2).await;
    stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    connection.ready("s", discord.gateway.url(), &json!([0, 1])).await;
    assert_eq!(connection.next().await, Err(Some(4000)), "1000 would end the session");
    drop(connection);
    first.tasks.join_next().await.unwrap().unwrap().unwrap();

    let _second = start();
    let mut connection = discord.gateway.accept().await;
    connection.hello(LONG).await;
    assert_eq!(connection.expect(6).await["d"], json!({ "token": "t", "session_id": "s", "seq": 1 }));
}

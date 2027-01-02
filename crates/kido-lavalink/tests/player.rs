//! Players against servers that only write down what they are asked.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod fake;

use std::sync::Arc;
use std::time::Duration;

use hyper::Method;
use kido_core::client::{Client, Running};
use kido_core::model::{ChannelId, GuildId};
use kido_core::storage::InMemoryStorage;
use kido_lavalink::{EventKind, Events, Filters, Lavalink, LavalinkError, Node, Player, Repeat, Track};
use kido_test::{APPLICATION_ID, Connection, FakeDiscord};
use serde_json::{Value, json};
use tokio::time::timeout;

use self::fake::{FakeNode, PASSWORD, track};

const GUILD: GuildId = GuildId::new(5);
const CHANNEL: ChannelId = ChannelId::new(6);
const OTHER: ChannelId = ChannelId::new(7);

struct Setup {
    discord: FakeDiscord,
    bot: Running<()>,
    gateway: Connection,
    music: Lavalink,
    storage: Arc<InMemoryStorage>,
}

fn song(name: &str) -> Track {
    serde_json::from_value(track(name)).unwrap()
}

fn names(tracks: &[Track]) -> Vec<&str> {
    tracks.iter().map(|track| track.encoded.as_str()).collect()
}

fn playing(player: &Player) -> String {
    player.current().map(|track| track.encoded).unwrap_or_default()
}

async fn start_bot(
    discord: &FakeDiscord,
    nodes: &[&FakeNode],
    storage: &Arc<InMemoryStorage>,
) -> (Running<()>, Connection, Lavalink) {
    let nodes = nodes.iter().zip(["a", "b"]).map(|(node, name)| Node::new(node.url(), PASSWORD).name(name));
    let music = Lavalink::builder(nodes).remember(storage.clone()).build();
    let bot = Client::builder("token").api_url(discord.rest.url()).plugin(music.clone());
    let (bot, gateway) = tokio::join!(bot.start(), discord.gateway.accept_ready());
    (bot.unwrap(), gateway, music)
}

async fn setup(nodes: &[&FakeNode]) -> Setup {
    let (discord, storage) = (FakeDiscord::start().await, Arc::new(InMemoryStorage::default()));
    let (bot, gateway, music) = start_bot(&discord, nodes, &storage).await;
    for node in nodes {
        node.wait_until_connected().await;
    }
    until(|| music.nodes().iter().all(|node| node.is_connected)).await;
    Setup { discord, bot, gateway, music, storage }
}

async fn until(done: impl Fn() -> bool) {
    let wait = async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), wait).await.expect("it never happens");
}

async fn stop(bot: Running<()>) {
    bot.client().stop();
    bot.wait().await.unwrap();
}

/// Tells the bot where it is.
async fn place(gateway: &mut Connection, channel: Option<ChannelId>, session: &str) {
    let user = APPLICATION_ID.to_string();
    let state = json!({ "guild_id": GUILD, "channel_id": channel, "user_id": user, "session_id": session });
    gateway.dispatch("VOICE_STATE_UPDATE", state).await;
}

/// Lets the bot in where it asks to go.
async fn let_in(gateway: &mut Connection, session: &str) -> Value {
    let request = gateway.expect(4).await["d"].clone();
    let channel: ChannelId = serde_json::from_value(request["channel_id"].clone()).unwrap();
    place(gateway, Some(channel), session).await;
    let server = json!({ "guild_id": GUILD, "token": "voice token", "endpoint": "voice.example" });
    gateway.dispatch("VOICE_SERVER_UPDATE", server).await;
    request
}

impl Setup {
    async fn join(&mut self) -> Player {
        let (player, request) = tokio::join!(self.music.join(GUILD, CHANNEL), let_in(&mut self.gateway, "voice"));
        assert_eq!(request["self_deaf"], true);
        player.unwrap()
    }
}

async fn next(events: &mut Events) -> EventKind {
    timeout(Duration::from_secs(10), events.next()).await.unwrap().unwrap().kind
}

#[tokio::test]
async fn joins_and_plays_one_after_the_other() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    let voice = node.next(Method::PATCH).await.body;
    let expected =
        json!({ "token": "voice token", "endpoint": "voice.example", "sessionId": "voice", "channelId": "6" });
    assert_eq!(voice, json!({ "voice": expected }));

    let mut events = setup.music.events();
    player.play(song("one").with_data("for Kim")).await.unwrap();
    assert_eq!(
        node.next_track().await["track"],
        json!({ "encoded": "one", "userData": { "turn": 1, "kido": "for Kim" } })
    );
    player.play_all([song("two"), song("three")]).await.unwrap();
    assert_eq!(names(&player.queue()), ["two", "three"]);

    // The server sends back what it was given.
    node.event("TrackStartEvent", "one", json!({}));
    let EventKind::TrackStarted(started) = next(&mut events).await else { panic!("no start") };
    assert_eq!(started.data::<String>().unwrap(), "for Kim");

    node.finish("one");
    assert_eq!(node.next_track().await["track"]["encoded"], "two");
    assert!(matches!(next(&mut events).await, EventKind::TrackEnded(track) if track.encoded == "one"));
    assert_eq!((playing(&player).as_str(), names(&player.history())), ("two", vec!["one"]));

    node.finish("two");
    node.next_track().await;
    node.finish("three");
    for _ in 0..2 {
        next(&mut events).await;
    }
    assert!(matches!(next(&mut events).await, EventKind::QueueEnded));
    until(|| node.player().unwrap()["track"].is_null()).await;
    assert!(player.current().is_none());

    player.leave().await.unwrap();
    node.next(Method::DELETE).await;
    assert!(setup.gateway.expect(4).await["d"]["channel_id"].is_null());
    assert!(player.has_ended() && setup.music.player(GUILD).is_none());
}

#[tokio::test]
async fn has_every_button_of_a_music_player() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    player.play_all(["one", "two", "three", "four", "five"].map(song)).await.unwrap();
    node.next_track().await;

    player.skip().await.unwrap();
    assert_eq!(node.next_track().await["track"]["encoded"], "two");
    player.skip_to(1).await.unwrap();
    assert_eq!(node.next_track().await["track"]["encoded"], "four");
    assert!(player.previous().await.unwrap());
    assert_eq!((playing(&player).as_str(), names(&player.queue())), ("two", vec!["four", "five"]));
    player.move_track(1, 0);
    player.play_next(song("six")).await.unwrap();
    assert_eq!(names(&player.queue()), ["six", "five", "four"]);
    assert_eq!(player.remove(0).unwrap().encoded, "six");
    assert!(player.remove(9).is_none());

    player.set_repeat(Repeat::One);
    node.next_track().await;
    node.finish("two");
    assert_eq!(node.next_track().await["track"]["encoded"], "two");
    player.set_repeat(Repeat::All);
    player.skip().await.unwrap();
    assert_eq!(names(&player.queue()), ["four", "two"]);
    player.shuffle();
    assert_eq!(player.queue().len(), 2);
    node.next_track().await;

    player.pause().await.unwrap();
    assert_eq!(node.next(Method::PATCH).await.body, json!({ "paused": true }));
    player.resume().await.unwrap();
    assert_eq!(node.next(Method::PATCH).await.body, json!({ "paused": false }));
    player.seek(Duration::from_secs(61)).await.unwrap();
    assert_eq!(node.next(Method::PATCH).await.body, json!({ "position": 61_000 }));
    assert!(player.position() >= Duration::from_secs(61));
    player.set_volume(0.5).await.unwrap();
    assert_eq!(node.next(Method::PATCH).await.body, json!({ "volume": 50 }));
    let filters = Filters::new().speed(1.25).pitch(1.5).equalizer([0.25]).rotate(Duration::from_secs(5));
    player.set_filters(filters.clone()).await.unwrap();
    let expected = json!({
        "timescale": { "speed": 1.25, "pitch": 1.5 },
        "equalizer": [{ "band": 0, "gain": 0.25 }],
        "rotation": { "rotationHz": 0.2 },
    });
    assert_eq!(node.next(Method::PATCH).await.body, json!({ "filters": expected }));
    assert_eq!(player.filters(), filters);

    // What the server does not accept is taken back, and the music goes on.
    let error = player.set_filters(Filters::new().raw("nonsense", json!({}))).await.unwrap_err();
    assert!(matches!(error, LavalinkError::Refused { status: 400, .. }));
    assert_eq!(player.filters(), Filters::new());

    player.stop().await.unwrap();
    assert!(player.current().is_none() && player.queue().is_empty());
    assert!(node.next_track().await["track"]["encoded"].is_null());
}

#[tokio::test]
async fn searches_and_loads() {
    let node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let found = setup.music.search("two songs").await.unwrap();
    assert_eq!((names(&found.tracks), found.playlist), (vec!["one", "two"], None));
    let found = setup.music.search("https://example.com/list").await.unwrap();
    assert_eq!((found.tracks.len(), found.playlist.as_deref(), found.selected), (2, Some("Mine"), Some(1)));
    assert_eq!(names(&setup.music.search(" https://example.com/one ").await.unwrap().tracks), ["one"]);
    assert!(setup.music.search("nothing").await.unwrap().tracks.is_empty());
    let error = setup.music.load("what").await.unwrap_err();
    assert_eq!(error.to_string(), "this cannot be loaded: it is private");

    let player = setup.join().await;
    assert!(player.lyrics().await.unwrap().is_none());
    player.play(song("one")).await.unwrap();
    let lyrics = player.lyrics().await.unwrap().unwrap();
    assert_eq!((lyrics.lines[0].at, lyrics.lines[0].text.as_str()), (Duration::from_millis(1500), "La la"));
}

#[tokio::test]
async fn skips_what_cannot_be_played() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let (player, mut events) = (setup.join().await, setup.music.events());
    player.play(song("one")).await.unwrap();
    player.play_all(["broken", "two", "three"].map(song)).await.unwrap();
    node.next_track().await;
    node.finish("one");
    assert!(matches!(next(&mut events).await, EventKind::TrackEnded(_)));
    let EventKind::TrackFailed { track, reason } = next(&mut events).await else { panic!("no failure") };
    assert_eq!((track.encoded.as_str(), reason.contains("Invalid track")), ("broken", true));
    node.next_track().await;
    assert_eq!(node.next_track().await["track"]["encoded"], "two");

    // The server begins, and cannot go on.
    node.event(
        "TrackExceptionEvent",
        "two",
        json!({ "exception": { "message": "gone", "severity": "common", "cause": "x" } }),
    );
    node.event("TrackEndEvent", "two", json!({ "reason": "loadFailed" }));
    assert!(matches!(next(&mut events).await, EventKind::TrackFailed { reason, .. } if reason == "gone"));
    assert_eq!(node.next_track().await["track"]["encoded"], "three");
    node.event("TrackStuckEvent", "three", json!({ "thresholdMs": 10_000 }));
    assert!(matches!(next(&mut events).await, EventKind::TrackFailed { .. }));
    assert!(matches!(next(&mut events).await, EventKind::QueueEnded));
}

#[tokio::test]
async fn goes_on_at_another_server_when_one_goes_down() {
    let (mut first, mut second) = (FakeNode::start().await, FakeNode::start().await);
    let mut setup = setup(&[&first, &second]).await;
    let player = setup.join().await;
    assert_eq!(player.node(), "a");
    player.set_volume(0.3).await.unwrap();
    player.play_all(["one", "two"].map(song)).await.unwrap();
    first.say(json!({ "op": "playerUpdate", "guildId": "5", "state": { "time": 0, "position": 42_000, "connected": true, "ping": 9 } }));
    until(|| player.latency() == Some(Duration::from_millis(9))).await;

    let mut events = setup.music.events();
    first.go_down().await;
    let all = second.next_track().await;
    assert_eq!(
        (&all["track"]["encoded"], &all["volume"], &all["voice"]["sessionId"]),
        (&json!("one"), &json!(30), &json!("voice"))
    );
    let position = all["position"].as_u64().unwrap();
    assert!((42_000..52_000).contains(&position), "{position}");
    assert!(matches!(next(&mut events).await, EventKind::Moved { node } if node == "b"));
    second.finish("one");
    assert_eq!(second.next_track().await["track"]["encoded"], "two");

    // Both are there again, and it can be moved by hand.
    first.go_up().await;
    until(|| setup.music.nodes()[0].is_connected).await;
    assert!(player.move_to("a").await && !player.move_to("c").await);
    assert_eq!(first.next_track().await["track"]["encoded"], "two");
    second.next(Method::DELETE).await;
}

#[tokio::test]
async fn waits_for_the_only_server() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    player.play(song("one")).await.unwrap();
    node.next_track().await;
    node.go_down().await;
    until(|| !setup.music.nodes()[0].is_connected).await;
    assert!(matches!(setup.music.search("x").await.unwrap_err(), LavalinkError::NoNode));
    player.play_next(song("two")).await.unwrap();
    player.skip().await.unwrap();
    node.go_up().await;
    let all = node.next_track().await;
    assert_eq!((&all["track"]["encoded"], &all["voice"]["token"]), (&json!("two"), &json!("voice token")));
}

/// Stops the bot and starts it again with the same storage.
async fn restart(setup: Setup, meanwhile: impl AsyncFnOnce(), nodes: &mut [&mut FakeNode]) -> Setup {
    let Setup { discord, bot, storage, gateway, .. } = setup;
    stop(bot).await;
    drop(gateway);
    meanwhile().await;
    let nodes: Vec<&FakeNode> = nodes.iter().map(|node| &**node).collect();
    let (bot, gateway, music) = start_bot(&discord, &nodes, &storage).await;
    Setup { discord, bot, gateway, music, storage }
}

#[tokio::test]
async fn plays_on_while_the_bot_restarts() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    player.play_all(["one", "two"].map(song)).await.unwrap();
    player.set_repeat(Repeat::All);
    node.next_track().await;

    let mut setup = restart(setup, async || {}, &mut [&mut node]).await;
    // Only the connection to the channel is new.
    assert_eq!(let_in(&mut setup.gateway, "new voice").await["channel_id"], "6");
    let update = loop {
        let update = node.next(Method::PATCH).await.body;
        if update["voice"]["sessionId"] == "new voice" {
            break update;
        }
        assert!(update.get("track").is_none(), "{update}");
    };
    assert!(update.get("track").is_none(), "{update}");
    until(|| setup.music.player(GUILD).is_some()).await;
    let player = setup.music.player(GUILD).unwrap();
    assert_eq!((playing(&player).as_str(), names(&player.queue()), player.repeat()), ("one", vec!["two"], Repeat::All));
    node.finish("one");
    assert_eq!(node.next_track().await["track"]["encoded"], "two");
}

#[tokio::test]
async fn hears_what_it_missed_during_a_restart() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    setup.join().await.play_all(["one", "two"].map(song)).await.unwrap();
    node.next_track().await;
    let Setup { discord, bot, storage, .. } = setup;
    stop(bot).await;
    node.finish("one");
    let (_bot, mut gateway, music) = start_bot(&discord, &[&node], &storage).await;
    let_in(&mut gateway, "new voice").await;
    assert_eq!(node.next_track().await["track"]["encoded"], "two");
    assert_eq!(playing(&music.player(GUILD).unwrap()), "two");
    assert!(music.player(GUILD).unwrap().queue().is_empty());
}

#[tokio::test]
async fn survives_when_bot_and_server_restart() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    player.play_all(["one", "two"].map(song)).await.unwrap();
    player.seek(Duration::from_secs(50)).await.unwrap();
    let Setup { discord, bot, storage, .. } = setup;
    stop(bot).await;
    node.go_down().await;
    node.go_up().await;
    let (_bot, mut gateway, _music) = start_bot(&discord, &[&node], &storage).await;
    let_in(&mut gateway, "new voice").await;
    while node.next_track().await["position"] != 50_000 {}
    until(|| node.player().unwrap()["voice"]["sessionId"] == "new voice").await;
}

#[tokio::test]
async fn follows_what_people_do_with_the_bot() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    place(&mut setup.gateway, Some(OTHER), "voice").await;
    until(|| player.channel() == OTHER).await;
    node.next(Method::PATCH).await;
    assert_eq!(node.next(Method::PATCH).await.body["voice"]["channelId"], "7");
    // Of a connection that was over long ago.
    place(&mut setup.gateway, None, "old").await;

    // Discord has closed the connection, so the bot asks for another.
    node.say(json!({ "op": "event", "type": "WebSocketClosedEvent", "guildId": "5", "code": 4006, "reason": "", "byRemote": true }));
    assert!(setup.gateway.expect(4).await["d"]["channel_id"].is_null());
    place(&mut setup.gateway, None, "voice").await;
    let_in(&mut setup.gateway, "voice 2").await;
    until(|| node.player().is_some_and(|player| player["voice"]["sessionId"] == "voice 2")).await;

    let mut events = setup.music.events();
    place(&mut setup.gateway, None, "voice 2").await;
    assert!(matches!(next(&mut events).await, EventKind::Ended));
    node.next(Method::DELETE).await;
    assert!(player.has_ended() && setup.music.players().is_empty());
}

#[tokio::test]
async fn asks_for_another_voice_server_when_one_cannot_be_reached() {
    let mut node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let player = setup.join().await;
    player.play(song("one")).await.unwrap();
    place(&mut setup.gateway, Some(CHANNEL), "unreachable").await;
    assert!(setup.gateway.expect(4).await["d"]["channel_id"].is_null());
    let_in(&mut setup.gateway, "voice 2").await;
    until(|| node.player().is_some_and(|player| player["voice"]["sessionId"] == "voice 2")).await;
    player.play_next(song("two")).await.unwrap();
    player.skip().await.unwrap();
    while node.next_track().await["track"]["encoded"] != "two" {}
}

#[tokio::test]
async fn leaves_nothing_behind_when_it_remembers_nothing() {
    let (discord, mut node) = (FakeDiscord::start().await, FakeNode::start().await);
    let music = Lavalink::new([Node::new(node.url(), PASSWORD)]);
    let bot = Client::builder("token").api_url(discord.rest.url()).plugin(music.clone());
    let (bot, mut gateway) = tokio::join!(bot.start(), discord.gateway.accept_ready());
    until(|| music.nodes()[0].is_connected).await;
    let (player, _) = tokio::join!(music.join(GUILD, CHANNEL), let_in(&mut gateway, "voice"));
    player.unwrap().play(song("one")).await.unwrap();
    node.next_track().await;
    stop(bot.unwrap()).await;
    until(|| node.player().is_none()).await;
}

#[tokio::test]
async fn says_why_it_cannot_join() {
    let without = Lavalink::new([]);
    assert!(matches!(without.join(GUILD, CHANNEL).await.unwrap_err(), LavalinkError::NoNode));
    let node = FakeNode::start().await;
    let mut setup = setup(&[&node]).await;
    let music = setup.music.clone();
    let (result, _) = tokio::join!(music.join(GUILD, CHANNEL), setup.gateway.expect(4));
    assert!(matches!(result.unwrap_err(), LavalinkError::NoAnswer));
    assert!(music.players().is_empty());
}

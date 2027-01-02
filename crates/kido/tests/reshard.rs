//! Changing the number of shards while the bot runs, and keeping sessions over a restart.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido::app_event::{GuildJoined, GuildRecovered, GuildsLoaded};
use kido::cache::{Caching, InMemory, Policy};
use kido::client::Running;
use kido::gateway::{RawEvent, ReshardError, ShardStatus};
use kido::model::event::{MessageCreate, Ready};
use kido::model::presence::{Activity, UpdatePresence};
use kido::prelude::*;
use kido_test::{Connection, FakeDiscord, Reply};
use serde_json::{Value, json};
use support::*;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// Servers that two shards share.
const GUILDS: [u64; 2] = [5 << 23, 5 << 23 | 1 << 22];

/// A connection that gets its events late, each time by another time, as on the internet.
struct Late {
    send: mpsc::UnboundedSender<(Instant, &'static str, Value)>,
    /// What the bot sends, and the code with which it leaves.
    received: mpsc::UnboundedReceiver<Result<Value, Option<u16>>>,
}

impl Late {
    fn new(mut connection: Connection) -> Self {
        let (send, mut events) = mpsc::unbounded_channel::<(Instant, &'static str, Value)>();
        let (tell, received) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                let next = tokio::select! {
                    Some((at, name, data)) = events.recv() => {
                        sleep_until(at).await;
                        connection.dispatch(name, data).await;
                        continue;
                    }
                    next = connection.next() => next,
                };
                let is_gone = next.is_err();
                if tell.send(next).is_err() || is_gone {
                    return;
                }
            }
        });
        Self { send, received }
    }

    fn dispatch(&self, name: &'static str, data: Value) {
        let late = Duration::from_millis(fastrand::u64(..250));
        // The bot may have left already, and then Discord has nobody to tell.
        let _ = self.send.send((Instant::now() + late, name, data));
    }
}

/// Lets a shard connect. Returns what it said.
async fn accept(discord: &FakeDiscord, guilds: &[u64]) -> (Value, Late) {
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    let identify = connection.expect(2).await["d"].clone();
    let announced: Vec<_> = guilds.iter().map(|id| json!({ "id": id.to_string(), "unavailable": true })).collect();
    let ready = json!({
        "v": 10, "user": user("100"), "guilds": announced, "session_id": "s",
        "resume_gateway_url": discord.gateway.url(), "shard": identify["shard"], "application": { "id": "100", "flags": 0 },
    });
    connection.dispatch("READY", ready).await;
    for guild in guilds {
        connection.dispatch("GUILD_CREATE", guild_of(*guild)).await;
    }
    (identify, Late::new(connection))
}

fn guild_of(id: u64) -> Value {
    json!({ "id": id.to_string(), "name": "a", "member_count": 3 })
}

fn text(number: usize, guild: u64) -> Value {
    json!({
        "id": (1_000 + number).to_string(), "channel_id": "60", "guild_id": guild.to_string(), "author": user(MIA),
        "content": number.to_string(), "timestamp": "2024-01-01T00:00:00+00:00", "type": 0,
    })
}

type Seen = Arc<Mutex<Vec<String>>>;

fn bot(discord: &FakeDiscord, seen: &Seen) -> kido::client::ClientBuilder<()> {
    let note = |seen: &Seen| {
        let seen = seen.clone();
        move |text: String| seen.lock().unwrap().push(text)
    };
    let [message, ready, joined, recovered, loaded, raw] = std::array::from_fn(|_| note(seen));
    Client::builder(token())
        .api_url(discord.rest.url())
        .intents(Intents::GUILDS | Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT)
        .event(move |_, event: Arc<MessageCreate>| {
            message(event.content.clone());
            async { Ok(()) }
        })
        .event(move |_, _: Arc<Ready>| {
            ready("ready".into());
            async { Ok(()) }
        })
        .app_event(move |_, event: Arc<GuildJoined>| {
            joined(format!("joined {}", event.guild.id));
            async { Ok(()) }
        })
        .app_event(move |_, event: Arc<GuildRecovered>| {
            recovered(format!("recovered {}", event.guild));
            async { Ok(()) }
        })
        .app_event(move |_, _: Arc<GuildsLoaded>| {
            loaded("loaded".into());
            async { Ok(()) }
        })
        .observe_events(move |event: &RawEvent<'_>| {
            if event.name == "READY" {
                raw(format!("raw ready {}", event.shard.unwrap()));
            }
        })
}

fn status(bot: &Running<()>) -> Vec<(ShardStatus, u32, u64)> {
    bot.client().shards().iter().map(|shard| (shard.status, shard.guilds, shard.members)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_number_of_shards_changes_without_losing_or_repeating_an_event() {
    let discord = FakeDiscord::start().await;
    let seen = Seen::default();
    let running = tokio::spawn(bot(&discord, &seen).shards(1).start());
    let (_, mut old) = accept(&discord, &GUILDS).await;
    let bot = running.await.unwrap().unwrap();
    bot.client().shards().update_presence(UpdatePresence::new(Activity::playing("chess"))).await.unwrap();
    assert_eq!(old.received.recv().await.unwrap().unwrap()["op"], 3);
    while seen.lock().unwrap().len() < 3 {
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(std::mem::take(&mut *seen.lock().unwrap()), ["raw ready 0", "ready", "loaded"]);

    let client = bot.client().clone();
    let changing = tokio::spawn(async move { client.reshard(2).await });
    let mut new: Vec<Late> = Vec::new();
    let mut sent = 0;
    // The second one may only identify 5 seconds after the first.
    let accepting = async {
        let (first, connection) = accept(&discord, &GUILDS[..1]).await;
        let second = accept(&discord, &GUILDS[1..]).await;
        [(first, connection), second]
    };
    tokio::pin!(accepting);
    let mut left = None;
    let mut is_down = false;
    let mut talked_since: Option<Instant> = None;
    while talked_since.is_none_or(|since| since.elapsed() < Duration::from_secs(1)) {
        tokio::select! {
            accepted = &mut accepting, if new.is_empty() => {
                for (shard, (identify, connection)) in accepted.into_iter().enumerate() {
                    assert_eq!(identify["shard"], json!([shard, 2]));
                    assert_eq!(identify["presence"]["activities"][0]["name"], "chess");
                    new.push(connection);
                }
            }
            Some(message) = old.received.recv(), if left.is_none() => left = Some(message),
            () = sleep(Duration::from_millis(fastrand::u64(1..20))) => {
                let shard = fastrand::usize(..2);
                let data = text(sent, GUILDS[shard]);
                sent += 1;
                old.dispatch("MESSAGE_CREATE", data.clone());
                if let Some(connection) = new.get(shard) {
                    connection.dispatch("MESSAGE_CREATE", data);
                    if !is_down {
                        // An outage that only ends with the new shards.
                        is_down = true;
                        let gone = json!({ "id": GUILDS[0].to_string(), "unavailable": true });
                        old.dispatch("GUILD_DELETE", gone.clone());
                        new[0].dispatch("GUILD_DELETE", gone);
                    }
                }
            }
        }
        if changing.is_finished() && talked_since.is_none() {
            talked_since = Some(Instant::now());
            new[0].dispatch("GUILD_CREATE", guild_of(GUILDS[0]));
            new[1].dispatch("GUILD_CREATE", guild_of(GUILDS[1] + (2 << 22)));
        }
    }
    changing.await.unwrap().unwrap();
    assert_eq!(left.unwrap().unwrap_err(), Some(1000));
    sleep(Duration::from_millis(500)).await;

    let mut counts = HashMap::<String, usize>::new();
    for text in &*seen.lock().unwrap() {
        *counts.entry(text.clone()).or_default() += 1;
    }
    for special in ["raw ready 0", "raw ready 1"] {
        assert_eq!(counts.remove(special), Some(1), "{special}");
    }
    assert_eq!(counts.remove(&format!("recovered {}", GUILDS[0])), Some(1));
    assert_eq!(counts.remove(&format!("joined {}", GUILDS[1] + (2 << 22))), Some(1));
    for number in 0..sent {
        assert_eq!(counts.remove(&number.to_string()), Some(1), "message {number} of {sent}");
    }
    assert!(counts.is_empty(), "{counts:?}");
    assert_eq!(status(&bot), [(ShardStatus::Connected, 1, 3), (ShardStatus::Connected, 2, 6)]);

    // Commands go to the shard that has the server now.
    bot.client().shards().request_channel_info(GuildId::new(GUILDS[1])).await.unwrap();
    assert_eq!(new[1].received.recv().await.unwrap().unwrap()["op"], 43);
    bot.client().stop();
    bot.wait().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_cannot_work_changes_nothing() {
    let discord = FakeDiscord::start().await;
    let seen = Seen::default();
    let running = tokio::spawn(bot(&discord, &seen).shards(1).start());
    let (_, old) = accept(&discord, &GUILDS).await;
    let bot = running.await.unwrap().unwrap();
    let client = bot.client().clone();
    assert!(matches!(client.reshard(0).await, Err(ReshardError::Zero)));
    assert!(matches!(client.reshard(2000).await, Err(ReshardError::Sessions { needed: 2000, left: 1000 })));

    // Discord refuses a new shard.
    let changing = tokio::spawn(async move { client.reshard(3).await });
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(2).await;
    connection.close(4010).await;
    assert!(matches!(changing.await.unwrap(), Err(ReshardError::Gateway(_))));
    old.dispatch("MESSAGE_CREATE", text(7, GUILDS[0]));
    timeout(Duration::from_secs(5), async {
        while !seen.lock().unwrap().contains(&"7".to_owned()) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(status(&bot), [(ShardStatus::Connected, 2, 6)]);

    // The bot stops in the middle of it.
    let client = bot.client().clone();
    let changing = tokio::spawn(async move { client.reshard(2).await });
    let _half = discord.gateway.accept().await;
    bot.client().stop();
    bot.wait().await.unwrap();
    assert!(matches!(changing.await.unwrap(), Err(ReshardError::Stopped)));

    let without = Client::builder(token()).api_url(discord.rest.url()).gateway(false).start().await.unwrap();
    assert!(matches!(without.client().reshard(2).await, Err(ReshardError::NoGateway)));
}

#[tokio::test]
async fn a_restart_goes_on_with_the_session() {
    let file = std::env::temp_dir().join(format!("kido-sessions-{}", fastrand::u64(..)));
    let discord = FakeDiscord::start().await;
    let seen = Seen::default();
    let start = || bot(&discord, &seen).keep_sessions(&file).start();
    let running = start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(2).await;
    connection.ready("first", discord.gateway.url(), &json!([0, 1])).await;
    connection.dispatch("MESSAGE_CREATE", text(1, GUILDS[0])).await;
    while !seen.lock().unwrap().contains(&"1".to_owned()) {
        sleep(Duration::from_millis(5)).await;
    }
    running.client().stop();
    let waiting = tokio::spawn(running.wait());
    assert_eq!(connection.next().await.unwrap_err(), Some(4000), "Discord must keep the session");
    waiting.await.unwrap().unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("first"), "{written}");

    let running = start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    assert_eq!(connection.expect(6).await["d"], json!({ "token": token(), "session_id": "first", "seq": 2 }));
    connection.sequence = 2;
    connection.dispatch("MESSAGE_CREATE", text(2, GUILDS[0])).await;
    connection.dispatch("RESUMED", json!({})).await;
    while !seen.lock().unwrap().contains(&"2".to_owned()) {
        sleep(Duration::from_millis(5)).await;
    }
    // The bot crashes. What it did in the last seconds may come again.
    sleep(Duration::from_millis(2500)).await;
    drop(running);
    drop(connection);
    let running = start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    assert_eq!(connection.expect(6).await["d"]["seq"], 4);
    // Discord does not know it anymore.
    connection.send(json!({ "op": 9, "d": false })).await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(2).await;
    drop(running);

    // Another token, or a file that makes no sense.
    std::fs::write(&file, "something").unwrap();
    let running = start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(2).await;
    drop(running);
    std::fs::remove_file(&file).unwrap();
}

/// `cargo kido dev` only sets a variable, so this starts itself again with it.
#[tokio::test]
async fn a_restart_during_development_goes_on_too() {
    let Some(file) = std::env::var_os("KIDO_DEV_SESSIONS") else {
        let file = std::env::temp_dir().join(format!("kido-dev-{}", fastrand::u64(..)));
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", "a_restart_during_development_goes_on_too"]).env("KIDO_DEV_SESSIONS", &file);
        let output = again.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        return;
    };
    let discord = FakeDiscord::start().await;
    let plain = Client::builder(token()).api_url(discord.rest.url()).start().await.unwrap();
    let _connection = discord.gateway.accept_ready().await;
    plain.client().stop();
    plain.wait().await.unwrap();
    let cache = Caching::new(InMemory).keep::<Guild>(Policy::new());
    let _with_cache = Client::builder(token()).api_url(discord.rest.url()).cache(cache).start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(2).await;
    let _plain = Client::builder(token()).api_url(discord.rest.url()).start().await.unwrap();
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    connection.expect(6).await;
    let _ = std::fs::remove_file(file);
}

#[tokio::test]
async fn a_bot_that_has_grown_gets_more_shards() {
    let discord = FakeDiscord::start().await;
    let builder = Client::builder(token()).api_url(discord.rest.url()).shards(1).auto_reshard();
    let problem = Client::builder(token())
        .auto_reshard()
        .cluster(kido::cluster::Cluster::new(kido::cluster::conformance::TestHub::new()))
        .start()
        .await;
    assert!(problem.unwrap_err().to_string().contains("auto_reshard"));
    let clock = kido::clock::Clock::manual(Timestamp::from_secs(1_800_000_000));
    let running = tokio::spawn(builder.clock(clock.clone()).start());
    let guilds: Vec<u64> = (1..=2_001).map(|number| number << 22).collect();
    let (_, _old) = accept(&discord, &guilds).await;
    let bot = running.await.unwrap().unwrap();
    timeout(Duration::from_secs(30), async {
        while bot.client().shards().get(0).unwrap().members < 3 * 2_001 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let gateway = json!({
        "url": discord.gateway.url(), "shards": 2,
        "session_start_limit": { "total": 1000, "remaining": 1000, "reset_after": 0, "max_concurrency": 1 },
    });
    discord.rest.always("GET", "/gateway/bot", Reply::json(gateway));
    sleep(Duration::from_millis(50)).await;
    clock.advance(Duration::from_secs(3_601));
    assert_eq!(accept(&discord, &[]).await.0["shard"], json!([0, 2]));
    drop(bot);
}

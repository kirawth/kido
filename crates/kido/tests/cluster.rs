//! Several copies of one bot against a gateway that replays what they missed.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fastrand::Rng;
use kido::client::{ClientBuilder, Running};
use kido::cluster::{AskError, Cluster, Question};
use kido::gateway::ShardStatus;
use kido::model::presence::{Activity, UpdatePresence};
use kido::prelude::*;
use kido_core::cluster::conformance::TestHub;
use kido_test::{FakeDiscord, Reply, Sessions};
use serde::{Deserialize, Serialize};
use serde_json::json;
use support::message;
use tokio::time::{Instant, sleep};

const SHARDS: u32 = 8;
const LEASE: Duration = Duration::from_secs(1);

/// How often each message was handled.
type Seen = Arc<Mutex<HashMap<String, u32>>>;

/// Asks how many shards a process runs.
#[derive(Serialize, Deserialize)]
struct Shards(String);

impl Question for Shards {
    const NAME: &'static str = "shards";
    type Answer = (String, usize);
}

/// Nobody answers this.
#[derive(Serialize, Deserialize)]
struct Nothing;

impl Question for Nothing {
    const NAME: &'static str = "nothing";
    type Answer = ();
}

struct Cloud {
    discord: Arc<FakeDiscord>,
    sessions: Sessions,
    hub: TestHub,
    seen: Seen,
    bots: Vec<Running<()>>,
    sent: u32,
    rng: Rng,
}

impl Cloud {
    async fn start(bots: usize) -> Self {
        let discord = Arc::new(FakeDiscord::with_shards(SHARDS, 4).await);
        let sessions = discord.run_sessions(4).await;
        let (hub, seen) = (TestHub::new(), Seen::default());
        // Set it to repeat a failed run.
        let seed = std::env::var("SEED").map_or_else(|_| fastrand::u64(..), |seed| seed.parse().unwrap());
        println!("SEED={seed}");
        let mut cloud = Self { discord, sessions, hub, seen, bots: Vec::new(), sent: 0, rng: Rng::with_seed(seed) };
        for _ in 0..bots {
            cloud.add().await;
        }
        cloud.settle().await;
        // Until every process has written down its sessions. Before that, nobody can continue them.
        sleep(LEASE).await;
        cloud
    }

    /// A bot that talks to the others and handles no events.
    fn quiet(&self) -> ClientBuilder<()> {
        Client::builder("test.token")
            .api_url(self.discord.rest.url())
            .cluster(Cluster::new(self.hub.clone()).lease(LEASE))
            .on_ask(async |client, Shards(greeting)| {
                let shards = client.shards().iter().filter(|shard| shard.status == ShardStatus::Connected);
                Ok((greeting, shards.count()))
            })
    }

    fn builder(&self) -> ClientBuilder<()> {
        let seen = self.seen.clone();
        self.quiet().intents(Intents::GUILD_MESSAGES).event(move |_client, event: Arc<MessageCreate>| {
            *seen.lock().unwrap().entry(event.content.clone()).or_default() += 1;
            async { Ok(()) }
        })
    }

    async fn add(&mut self) {
        self.bots.push(self.builder().start().await.unwrap());
    }

    /// Waits until one bot is on every shard.
    async fn settle(&self) {
        let until = Instant::now() + Duration::from_secs(30);
        while self.sessions.connected() < SHARDS as usize {
            assert!(Instant::now() < until, "only {} shards are connected", self.sessions.connected());
            sleep(Duration::from_millis(20)).await;
        }
    }

    fn say(&mut self) {
        let content = self.sent.to_string();
        self.sessions.dispatch(self.rng.u64(..u64::from(SHARDS)), "MESSAGE_CREATE", message("1", "8", &content));
        self.sent += 1;
    }

    async fn talk(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.say();
            sleep(Duration::from_millis(self.rng.u64(..8))).await;
        }
    }

    fn mine(&self) -> Vec<usize> {
        let running = |bot: &Running<()>| {
            bot.client().shards().iter().filter(|shard| shard.status == ShardStatus::Connected).count()
        };
        self.bots.iter().map(running).collect()
    }

    /// Checks that every message was handled, and returns how many were handled more than once.
    async fn check(&self) -> usize {
        self.settle().await;
        let until = Instant::now() + Duration::from_secs(10);
        while self.seen.lock().unwrap().len() < self.sent as usize && Instant::now() < until {
            sleep(Duration::from_millis(20)).await;
        }
        let seen = self.seen.lock().unwrap();
        let missing: Vec<_> = (0..self.sent).filter(|number| !seen.contains_key(&number.to_string())).collect();
        assert!(missing.is_empty(), "nobody handled {missing:?} of {}", self.sent);
        let record = self.sessions.record();
        assert!(record.mistakes.is_empty(), "{:?}", record.mistakes);
        assert_eq!(record.identifies.len(), SHARDS as usize, "sessions were started again");
        seen.values().filter(|&&count| count > 1).count()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_processes_are_killed_at_random() {
    let mut cloud = Cloud::start(3).await;
    for _ in 0..12 {
        let time = Duration::from_millis(cloud.rng.u64(..1_500));
        cloud.talk(time).await;
        // Dropping a bot is what a kill looks like from outside: its connections are gone without a word.
        let victim = cloud.rng.usize(..cloud.bots.len());
        drop(cloud.bots.swap_remove(victim));
        let time = Duration::from_millis(cloud.rng.u64(..1_500));
        cloud.talk(time).await;
        cloud.add().await;
    }
    cloud.check().await;
    assert!(!cloud.sessions.record().resumes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rolling_restart_handles_everything_exactly_once() {
    let mut cloud = Cloud::start(3).await;
    for _ in 0..3 {
        cloud.talk(Duration::from_millis(500)).await;
        cloud.add().await;
        cloud.talk(Duration::from_millis(500)).await;
        let old = cloud.bots.remove(0);
        old.client().stop();
        let stopped = tokio::spawn(old.wait());
        cloud.talk(Duration::from_millis(500)).await;
        stopped.await.unwrap().unwrap();
    }
    assert_eq!(cloud.check().await, 0, "handled twice");
}

#[tokio::test(flavor = "multi_thread")]
async fn shards_are_shared_evenly_and_reached_from_everywhere() {
    let mut cloud = Cloud::start(1).await;
    assert_eq!(cloud.mine(), [8]);
    cloud.add().await;
    sleep(LEASE * 2).await;
    cloud.settle().await;
    assert_eq!(cloud.mine(), [4, 4]);

    let small = cloud.builder().cluster(Cluster::new(cloud.hub.clone()).lease(LEASE).max_shards(1));
    cloud.bots.push(small.start().await.unwrap());
    let http_only = cloud.quiet().gateway(false).start().await.unwrap();
    sleep(LEASE * 2).await;
    cloud.settle().await;
    let mut shards = cloud.mine();
    assert_eq!(shards.pop(), Some(1));
    shards.sort_unstable();
    assert_eq!(shards, [3, 4]);

    let client = http_only.client().clone();
    let peers = client.peers().unwrap();
    assert_eq!(peers.list().await.unwrap().len(), 4);
    let answers = peers.ask(&Shards("hi".into()), Duration::from_secs(5)).await.unwrap();
    let count = |(_, answer): &(String, Result<(String, usize), AskError>)| {
        let (greeting, shards) = answer.as_ref().unwrap();
        assert_eq!(greeting, "hi");
        *shards
    };
    assert_eq!((answers.len(), answers.iter().map(count).sum()), (4, 8));

    // Nobody waits for answers that cannot come.
    let started = Instant::now();
    let answers = peers.ask(&Nothing, Duration::from_secs(30)).await.unwrap();
    assert!(answers.len() == 4 && answers.iter().all(|(_, answer)| matches!(answer, Err(AskError::NoHandler))));
    assert!(started.elapsed() < Duration::from_secs(5));
    let gone = peers.ask_one("gone", &Nothing, Duration::from_secs(5)).await;
    assert!(matches!(gone, Err(AskError::NoProcess)));

    // Whatever belongs to a server is reached from everywhere.
    for shard in 0..8_u64 {
        let guild = GuildId::new(shard << 22 | 1);
        let process = client.process_of(guild).await.unwrap().unwrap();
        assert!(process.shards.iter().any(|running| u64::from(running.id) == shard));
        for asking in [&client, cloud.bots[0].client()] {
            let answer = asking.ask_guild(guild, &Shards("there".into()), Duration::from_secs(5)).await.unwrap();
            assert_eq!(answer, ("there".to_owned(), process.shards.len()));
        }
    }
    let totals = client.totals().await.unwrap();
    assert_eq!((totals.processes, totals.shards), (4, 8));

    // Two thirds of the shards belong to somebody else.
    cloud.bots[0].client().shards().update_presence(UpdatePresence::new(Activity::playing("chess"))).await.unwrap();
    sleep(Duration::from_millis(500)).await;
    let mut reached: Vec<_> = cloud.sessions.record().commands.iter().map(|(shard, _)| *shard).collect();
    reached.sort_unstable();
    assert_eq!(reached, (0..8).collect::<Vec<_>>());
    cloud.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shard_can_be_moved_by_hand_without_losing_events() {
    let mut cloud = Cloud::start(2).await;
    sleep(LEASE * 2).await;
    cloud.settle().await;
    let client = cloud.bots[0].client().clone();
    let peers = client.peers().unwrap();
    let (me, other) = (peers.id().to_owned(), cloud.bots[1].client().peers().unwrap().id().to_owned());
    let shards_of = async |process: &str| -> Vec<u32> {
        let all = peers.list().await.unwrap();
        all.iter().find(|one| one.id == process).unwrap().shards.iter().map(|shard| shard.id).collect()
    };
    for _ in 0..2 {
        let shard = shards_of(&me).await[0];
        peers.move_shard(shard, &other).await.unwrap();
        cloud.talk(LEASE * 2).await;
        cloud.settle().await;
        assert!(shards_of(&other).await.contains(&shard));
    }
    assert_eq!(cloud.mine(), [2, 6]);
    assert!(matches!(peers.move_shard(0, "gone").await, Err(AskError::NoProcess)));

    // The rest still goes to whoever is left.
    drop(cloud.bots.remove(1));
    cloud.talk(LEASE * 3).await;
    cloud.check().await;
    assert_eq!(cloud.mine(), [8]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_hub_and_lost_connections_lose_nothing() {
    let mut cloud = Cloud::start(3).await;
    cloud.hub.set_delay(Duration::from_millis(250));
    for _ in 0..6 {
        cloud.sessions.disconnect();
        cloud.talk(Duration::from_millis(400)).await;
    }
    cloud.add().await;
    drop(cloud.bots.remove(0));
    cloud.talk(LEASE * 2).await;
    cloud.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bots_go_on_without_the_hub() {
    let mut cloud = Cloud::start(2).await;
    sleep(LEASE * 2).await;
    cloud.settle().await;
    cloud.hub.set_broken(true);
    cloud.talk(LEASE * 3).await;
    assert_eq!(cloud.mine(), [4, 4]);
    cloud.hub.set_broken(false);
    cloud.talk(LEASE).await;
    drop(cloud.bots.pop());
    cloud.talk(LEASE * 2).await;
    cloud.check().await;
    assert_eq!(cloud.mine(), [8]);
}

async fn two_clients(discord: &FakeDiscord) -> [Running<()>; 2] {
    let hub = TestHub::new();
    let start = || Client::builder("t").api_url(discord.rest.url()).gateway(false).cluster(Cluster::new(hub.clone()));
    [start().start().await.unwrap(), start().start().await.unwrap()]
}

#[tokio::test]
async fn processes_share_the_rate_limit_of_a_route() {
    let discord = FakeDiscord::start().await;
    let [a, b] = two_clients(&discord).await;
    for remaining in [2, 1, 0, 2] {
        let reply = Reply::json(json!({ "id": "1", "channel_id": "5" }));
        let reply = reply.header("x-ratelimit-bucket", "b").header("x-ratelimit-limit", 3);
        let reply = reply.header("x-ratelimit-remaining", remaining).header("x-ratelimit-reset-after", 1.5);
        discord.rest.once("POST", "/channels/5/messages", reply);
    }
    let send = async |bot: &Running<()>| {
        bot.client().http().create_message(ChannelId::new(5), "hi").await.unwrap();
    };
    send(&b).await;
    send(&a).await;
    let full = Instant::now();
    send(&a).await;
    // As far as b knows by itself, there are two left.
    send(&b).await;
    assert!(full.elapsed() >= Duration::from_secs(1), "it did not wait: {:?}", full.elapsed());
}

#[tokio::test]
async fn processes_share_the_limit_of_all_routes() {
    let discord = FakeDiscord::start().await;
    let bots = two_clients(&discord).await;
    let started = Instant::now();
    let mut requests = tokio::task::JoinSet::new();
    for number in 0..60_usize {
        let client = bots[number % 2].client().clone();
        requests.spawn(async move { client.http().create_message(ChannelId::new(number as u64 + 1), "hi").await });
    }
    while let Some(sent) = requests.join_next().await {
        sent.unwrap().unwrap();
    }
    assert!(started.elapsed() >= Duration::from_millis(900), "60 requests in {:?}", started.elapsed());
}

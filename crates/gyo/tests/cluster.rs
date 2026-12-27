//! The console of a bot that runs in several processes.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use gyo::{Gyo, GyoBuilder, Mode, Outcome, Output};
use kido::client::Running;
use kido::cluster::Cluster;
use kido::prelude::*;
use kido_core::cluster::conformance::TestHub;
use kido_test::{FakeDiscord, Sessions};
use serde_json::{Value, json};
use support::{CHANNEL, GUILD, Log, MIA, OWNER, SECRET, message, text};

struct Cloud {
    discord: Arc<FakeDiscord>,
    sessions: Sessions,
    bots: Vec<(Running<()>, Log)>,
    next: u64,
}

impl Cloud {
    /// Each bot has a mode `who` with its number.
    async fn start(settings: impl Fn(usize) -> GyoBuilder) -> Self {
        let discord = Arc::new(FakeDiscord::with_shards(2, 2).await);
        let sessions = discord.run_sessions(2).await;
        let hub = TestHub::new();
        let mut bots = Vec::new();
        for number in 0..2 {
            let who = Mode::new("who", "Which bot this is", move |ctx| async move {
                Ok(Output::code(format!("bot {number} for {} {SECRET}", ctx.user_id())))
            });
            let (bot, log) = support::bot(settings(number).mode(who));
            let cluster = Cluster::new(hub.clone()).max_shards(1);
            bots.push((bot.cluster(cluster).api_url(discord.rest.url()).start().await.unwrap(), log));
            // One after the other, so that the first one gets the first shard.
            while sessions.connected() <= number {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        // Until each process has told the other which shard it runs.
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        Self { discord, sessions, bots, next: 9000 }
    }

    async fn say(&mut self, author: &str, content: &str) {
        self.next += 1;
        let mut message = message(&self.next.to_string(), author, content);
        message["guild_id"] = GUILD.into();
        message["member"] = json!({ "roles": [] });
        self.sessions.dispatch(0, "MESSAGE_CREATE", message);
    }

    async fn reply(&self) -> String {
        let sent = self.discord.rest.take("POST", &format!("/channels/{CHANNEL}/messages")).await;
        text(&sent.json()).to_owned()
    }

    fn id(&self, bot: usize) -> &str {
        self.bots[bot].0.client().peers().unwrap().id()
    }
}

#[tokio::test]
async fn input_runs_in_every_process_or_in_one() {
    let mut cloud = Cloud::start(|_| Gyo::builder()).await;
    cloud.say(OWNER, "!gyo who --all").await;
    let all = cloud.reply().await;
    for number in 0..2 {
        assert!(
            all.contains(&format!("bot {number} for {OWNER} [redacted]")) && all.contains(cloud.id(number)),
            "{all}"
        );
        let log = cloud.bots[number].1.lock().unwrap().clone();
        assert!(log.iter().any(|entry| (entry.action, entry.outcome) == ("remote", Outcome::Ok)), "{log:?}");
    }
    assert!(all.contains("2 of 2 processes"), "{all}");

    let second = cloud.id(1)[..6].to_owned();
    cloud.say(OWNER, &format!("!gyo who --on={second}")).await;
    let one = cloud.reply().await;
    assert!(one.contains("bot 1") && !one.contains("bot 0") && one.contains("✅"), "{one}");
    cloud.say(OWNER, "!gyo who --on=nobody").await;
    assert!(cloud.reply().await.contains("There is no such process"));

    cloud.say(OWNER, "!gyo --all").await;
    let summary = cloud.reply().await;
    assert_eq!(summary.matches("Memory: ").count(), 2, "{summary}");
    cloud.say(OWNER, "!gyo processes").await;
    let processes = cloud.reply().await;
    assert!(processes.contains(cloud.id(0)) && processes.contains(cloud.id(1)), "{processes}");
    cloud.say(OWNER, "!gyo shards").await;
    let shards = cloud.reply().await;
    assert_eq!(shards.matches("connected").count(), 2, "both know both shards: {shards}");
}

#[tokio::test]
async fn every_process_checks_the_owner_itself() {
    // Only the process that got the message counts this user as an owner.
    let mut cloud = Cloud::start(|_| Gyo::builder().application_owners(false)).await;
    cloud.say(OWNER, "!gyo who --all").await;
    assert!(cloud.reply().await.contains("Only the owners"));

    let mia = UserId::new(MIA.parse().unwrap());
    let mut cloud = Cloud::start(|number| {
        let gyo = Gyo::builder().application_owners(false);
        if number == 0 { gyo.owner(mia) } else { gyo }
    })
    .await;
    cloud.say(MIA, "!gyo who --all").await;
    let reply = cloud.reply().await;
    assert!(reply.contains("bot 0") && !reply.contains("bot 1 for"), "{reply}");
    assert!(reply.contains("does not count the user as an owner"), "{reply}");
}

#[tokio::test]
async fn stopping_reaches_the_other_processes() {
    let stopped = Arc::new(AtomicU32::new(0));
    let count = stopped.clone();
    let mut cloud = Cloud::start(move |_| {
        let count = count.clone();
        Gyo::builder().mode(Mode::new("wait", "Wait", move |ctx| {
            let count = count.clone();
            async move {
                ctx.stopped().await;
                count.fetch_add(1, Ordering::Relaxed);
                Ok(Output::code("done"))
            }
        }))
    })
    .await;
    cloud.say(OWNER, "!gyo wait --all").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let id = cloud.next.to_string();
    let deleted: Value = json!({ "id": id, "channel_id": CHANNEL, "guild_id": GUILD });
    cloud.sessions.dispatch(0, "MESSAGE_DELETE", deleted);
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    assert_eq!(stopped.load(Ordering::Relaxed), 2);
}

//! Events that need more than one of Discord's, and events of the bot itself.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::sync::Arc;
use std::time::Duration;

use kido::app_event::{AppEvent, GuildJoined, GuildLeft, GuildOutage, GuildsLoaded};
use kido::client::{ClientBuilder, Running};
use kido::cluster::Cluster;
use kido::invites::{InviteTracker, InviteUsed, Via};
use kido::model::event::{GuildBanAdd, GuildMemberAdd, GuildMemberRemove, MessageDelete};
use kido::prelude::*;
use kido_core::cluster::conformance::TestHub;
use kido_test::{Reply, TestDiscord};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

type Log = UnboundedSender<String>;

async fn start(
    discord: &TestDiscord,
    set: impl FnOnce(ClientBuilder<Log>) -> ClientBuilder<Log>,
) -> (Running<Log>, UnboundedReceiver<String>) {
    let (log, read) = unbounded_channel();
    let builder = Client::builder(discord.token()).api_url(discord.url()).state(log);
    (set(builder).start().await.unwrap(), read)
}

async fn next(read: &mut UnboundedReceiver<String>) -> String {
    timeout(Duration::from_secs(5), read.recv()).await.expect("nothing happened").unwrap()
}

fn say(client: &Client<Log>, text: impl Into<String>) -> kido::Result {
    client.state().send(text.into())?;
    Ok(())
}

#[tokio::test]
async fn a_start_is_not_a_new_server() {
    let discord = TestDiscord::start().await;
    let (bot, mut read) = start(&discord, |bot| {
        bot.app_event(async |client, event: Arc<GuildsLoaded>| say(&client, format!("loaded {}", event.all)))
            .app_event(async |client, event: Arc<GuildJoined>| say(&client, format!("joined {}", event.guild.name)))
            .app_event(async |client, event: Arc<GuildLeft>| say(&client, format!("left {}", event.guild)))
            .app_event(async |client, event: Arc<GuildOutage>| say(&client, format!("outage {}", event.guild)))
    })
    .await;
    assert_eq!(next(&mut read).await, "loaded true");
    discord.event("GUILD_CREATE", json!({ "id": "5", "name": "New" })).await;
    assert_eq!(next(&mut read).await, "joined New");
    discord.event("GUILD_DELETE", json!({ "id": "5", "unavailable": true })).await;
    assert_eq!(next(&mut read).await, "outage 5");
    discord.event("GUILD_DELETE", json!({ "id": "5" })).await;
    assert_eq!(next(&mut read).await, "left 5");
    bot.client().stop();
}

#[derive(Serialize, Deserialize)]
struct LevelUp {
    level: u32,
}

impl AppEvent for LevelUp {
    const NAME: &'static str = "level_up";
}

#[tokio::test]
async fn own_events_reach_every_process() {
    let discord = TestDiscord::start().await;
    let hub = TestHub::new();
    let join = |bot: ClientBuilder<Log>| {
        let level = async |client: Client<Log>, event: Arc<LevelUp>| say(&client, event.level.to_string());
        bot.gateway(false).cluster(Cluster::new(hub.clone())).shared_event(level)
    };
    let (one, mut read_one) = start(&discord, join).await;
    let (two, mut read_two) = start(&discord, join).await;
    one.client().emit(LevelUp { level: 1 });
    assert_eq!(next(&mut read_one).await, "1");
    tokio::time::sleep(Duration::from_millis(200)).await;
    one.client().emit_everywhere(LevelUp { level: 2 }).await.unwrap();
    assert_eq!((next(&mut read_one).await, next(&mut read_two).await), ("2".into(), "2".into()));
    two.client().emit_everywhere(LevelUp { level: 3 }).await.unwrap();
    assert_eq!((next(&mut read_one).await, next(&mut read_two).await), ("3".into(), "3".into()));
    assert!(read_one.try_recv().is_err(), "each process gets it once");
    one.client().stop();
    two.client().stop();
}

#[tokio::test]
async fn events_in_order_and_in_groups() {
    let discord = TestDiscord::start().await;
    let (bot, mut read) = start(&discord, |bot| {
        bot.intents(Intents::MESSAGE_CONTENT)
            .event_ordered(
                |message: &MessageCreate| message.author.id,
                async |client: Client<Log>, message| {
                    let message: Arc<MessageCreate> = message;
                    // The first ones take the longest.
                    let wait = 50 - 10 * message.content.parse::<u64>().unwrap_or_default();
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    assert_ne!(message.content, "3", "a panic must not stop the others");
                    say(&client, message.content.clone())
                },
            )
            .event_grouped(
                Duration::from_millis(400),
                |member: &GuildMemberAdd| member.guild_id,
                async |client, _, members: Vec<Arc<GuildMemberAdd>>| say(&client, format!("{} joined", members.len())),
            )
    })
    .await;
    let mia = discord.user("mia");
    for text in ["1", "2", "3", "4"] {
        mia.writes(text).await;
    }
    for text in ["1", "2", "4"] {
        assert_eq!(next(&mut read).await, text);
    }
    discord.connected().await;
    for name in ["a", "b", "c"] {
        discord.user(name);
    }
    // Mia may have joined before the bot listened.
    assert!(["3 joined", "4 joined"].contains(&&*next(&mut read).await));
    bot.client().stop();
}

#[tokio::test]
async fn the_audit_log_says_who_did_it() {
    fn by(entry: Option<kido::model::AuditLogEntry>) -> String {
        entry.map_or("nobody".into(), |entry| format!("{} {:?}", entry.user_id.unwrap(), entry.reason))
    }
    let discord = TestDiscord::start().await;
    let (bot, mut read) = start(&discord, |bot| {
        bot.event_with_actor(async |client, _: Arc<GuildBanAdd>, entry| say(&client, format!("ban {}", by(entry))))
            .event_with_actor(async |client, _: Arc<MessageDelete>, entry| {
                say(&client, format!("delete {}", by(entry)))
            })
            .event_with_actor(async |client, _: Arc<GuildMemberRemove>, entry| {
                say(&client, format!("left {}", by(entry)))
            })
    })
    .await;
    let (owner, mia, tom) = (discord.user("owner"), discord.user("mia"), discord.user("tom"));
    owner.bans("tom", "spam").await;
    assert_eq!(next(&mut read).await, format!("ban {} Some(\"spam\")", owner.id()));
    // This one was no kick.
    assert_eq!(next(&mut read).await, "left nobody");
    let _ = tom;

    // The second one has no entry of its own.
    for _ in 0..2 {
        let message = mia.writes("hi").await;
        owner.deletes(&message).await;
        assert_eq!(next(&mut read).await, format!("delete {} None", owner.id()));
    }
    let own = mia.writes("oops").await;
    mia.deletes(&own).await;
    assert_eq!(next(&mut read).await, "delete nobody");
    bot.client().stop();
}

#[tokio::test]
async fn invites_are_found() {
    let discord = TestDiscord::start().await;
    let (owner, mia, tom) = (discord.user("owner"), discord.user("mia"), discord.user("tom"));
    let (bot, mut read) = start(&discord, |bot| {
        bot.plugin(InviteTracker).app_event(async |client, event: Arc<InviteUsed>| {
            let via = match &event.via {
                Via::Invite(invite) => format!("{} of {}", invite.code, invite.inviter.as_ref().unwrap().username),
                other => format!("{other:?}"),
            };
            say(&client, via)
        })
    })
    .await;
    let (one, two) = (owner.invites(0).await, mia.invites(1).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    tom.leaves().await;
    tom.joins_with(&one).await;
    assert_eq!(next(&mut read).await, format!("{one} of owner"));
    tom.leaves().await;
    tom.joins_with(&two).await;
    assert_eq!(next(&mut read).await, format!("{two} of mia"));
    bot.client().stop();
}

#[tokio::test]
async fn members_and_long_lists_come_in_parts() {
    let discord = TestDiscord::start().await;
    discord.user("mia");
    discord.user("milo");
    let (bot, _read) = start(&discord, |bot| bot.intents(Intents::GUILD_MEMBERS | Intents::GUILDS)).await;
    discord.connected().await;
    let client = bot.client();
    let guild: u64 = discord.guild_id().parse().unwrap();
    // The bot, the developer, the owner, and the two.
    assert_eq!(client.members(guild).all().await.unwrap().len(), 5);
    let found = client.members(guild).named("mi", 10).await.unwrap();
    assert_eq!(found.len(), 2);
    let ids = found.iter().filter_map(|member| Some(member.user.as_ref()?.id)).collect::<Vec<_>>();
    assert_eq!(client.members(guild).with_ids(ids).await.unwrap().len(), 2);

    let bans =
        |from: u64, to: u64| (from..=to).map(|id| json!({ "user": { "id": id.to_string() } })).collect::<Vec<_>>();
    discord.rest().once("GET", "/guilds/7/bans", Reply::json(json!(bans(1, 1000))));
    discord.rest().once("GET", "/guilds/7/bans", Reply::json(json!(bans(1001, 1003))));
    let all = client.http().all_guild_bans(7.into()).all().await.unwrap();
    assert_eq!(all.len(), 1003);
    assert_eq!(discord.rest().take("GET", "/guilds/7/bans").await.query, "after=0&limit=1000");
    assert_eq!(discord.rest().take("GET", "/guilds/7/bans").await.query, "after=1000&limit=1000");
    client.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_handlers_that_take_time_get_a_task() {
    let discord = TestDiscord::start().await;
    let (bot, mut read) = start(&discord, |bot| {
        let task = || tokio::task::id().to_string();
        bot.event(move |client: Client<Log>, event: Arc<MessageDelete>| async move {
            say(&client, format!("quick {} {}", event.id, task()))
        })
        .event(move |client: Client<Log>, event: Arc<GuildMemberRemove>| async move {
            tokio::time::sleep(Duration::from_secs(60 * u64::from(event.user.id.get() == 1))).await;
            say(&client, format!("waited {}", event.user.id))
        })
        .event(move |client: Client<Log>, event: Arc<GuildBanAdd>| async move {
            std::thread::sleep(Duration::from_millis(5));
            say(&client, format!("busy {} {}", event.user.id, task()))
        })
    })
    .await;
    let mut seen = async |event: &str, data| {
        discord.event(event, data).await;
        let line = next(&mut read).await;
        line.rsplit_once(' ').map(|(what, task)| (what.to_owned(), task.to_owned())).unwrap()
    };
    let (_, shard) = seen("MESSAGE_DELETE", json!({ "id": "1", "channel_id": "2" })).await;
    let again = seen("MESSAGE_DELETE", json!({ "id": "2", "channel_id": "2" })).await;
    assert_eq!(again, ("quick 2".into(), shard.clone()), "it runs where the events are handed out");

    let left = |user: &str| json!({ "guild_id": "5", "user": { "id": user } });
    discord.event("GUILD_MEMBER_REMOVE", left("1")).await;
    assert_eq!(
        seen("GUILD_MEMBER_REMOVE", left("2")).await,
        ("waited".into(), "2".into()),
        "nobody waits for the first"
    );

    let (_, first) = seen("GUILD_BAN_ADD", left("3")).await;
    let (_, second) = seen("GUILD_BAN_ADD", left("4")).await;
    assert_eq!(first, shard);
    assert_ne!(second, shard, "it held up the others once, so it gets a task now");
    bot.client().stop();
}

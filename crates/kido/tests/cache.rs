//! The cache fed by gateway events.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;

use kido::cache::{Caching, InMemory, Key, NoCache, Policy, Projection};
use kido::model::presence::{Presence, Status};
use kido::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use support::*;
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct MemberName(Option<String>);

impl Projection for MemberName {
    type Of = Member;

    fn project(member: &Member) -> Self {
        Self(member.nick.clone())
    }
}

fn channel(id: u64, kind: u32) -> Value {
    json!({ "id": id.to_string(), "type": kind, "name": format!("channel{id}") })
}

fn with_guild(mut value: Value) -> Value {
    value["guild_id"] = GUILD.into();
    value
}

fn named(id: &str, nick: &str) -> Value {
    json!({ "user": user(id), "nick": nick, "roles": [] })
}

fn guild() -> Value {
    json!({
        "id": GUILD, "name": "Seireitei", "member_count": 2, "roles": [{ "id": "1", "name": "one" }, { "id": "2", "name": "two" }],
        "channels": [channel(10, 0), channel(11, 2)], "threads": [channel(12, 11)],
        "members": [named("8", "Mia"), named("9", "Ben")],
        "emojis": [{ "id": "30", "name": "wave" }],
        "voice_states": [{ "user_id": "8", "channel_id": "11", "session_id": "a" }],
        "presences": [{ "user": { "id": "8" }, "status": "idle" }],
    })
}

/// Sends an event and waits until the bot has handled it.
async fn apply<S: State>(bot: &mut Bot<S>, handled: &mut mpsc::UnboundedReceiver<()>, name: &str, data: Value) {
    bot.gateway.dispatch(name, data).await;
    bot.gateway.dispatch("TYPING_START", json!({ "channel_id": "1", "user_id": "1", "timestamp": 1 })).await;
    handled.recv().await.unwrap();
}

#[tokio::test]
async fn events_keep_the_cache_up_to_date() {
    let (done, mut handled) = mpsc::unbounded_channel();
    let caching = Caching::new(InMemory)
        .keep::<Guild>(Policy::new())
        .keep::<Channel>(Policy::new())
        .keep::<Role>(Policy::new())
        .keep::<Emoji>(Policy::new())
        .keep::<MemberName>(Policy::new().limit(1000))
        .keep::<User>(Policy::new())
        .keep::<VoiceState>(Policy::new())
        .keep::<Presence>(Policy::new());
    let bot = Client::builder(token())
        .cache(caching)
        .cache(Caching::new(InMemory).keep::<Message>(Policy::new().limit(10).keep_deleted()))
        .event(move |_, _: Arc<TypingStart>| {
            let _ = done.send(());
            async { Ok(()) }
        });
    let mut bot = start(bot).await;
    let client = bot.running.client().clone();
    let cache = client.cache();
    let id = GuildId::new(50);
    let nick = async |user: u64| cache.get::<MemberName>((id, user.into())).await.and_then(|name| name.0);
    let channels = async || {
        let mut ids: Vec<_> = cache.list::<Channel>(id).await.iter().map(|(id, _)| id.get()).collect();
        ids.sort_unstable();
        ids
    };

    apply(&mut bot, &mut handled, "GUILD_CREATE", guild()).await;
    let kept = cache.get::<Guild>(id).await.unwrap();
    assert_eq!((kept.name.as_str(), kept.members.len(), kept.member_count), ("Seireitei", 0, None));
    assert_eq!(channels().await, [10, 11, 12]);
    assert_eq!(cache.get::<Role>((id, 2.into())).await.unwrap().name, "two");
    assert_eq!((nick(8).await.as_deref(), nick(9).await.as_deref()), (Some("Mia"), Some("Ben")));
    assert_eq!(cache.get::<User>(UserId::new(9)).await.unwrap().username, "user9");
    assert_eq!(cache.get::<Presence>((id, 8.into())).await.unwrap().status, Status::Idle);
    assert_eq!(cache.list::<Guild>(()).await.len(), 1);

    let mut archived = with_guild(channel(12, 11));
    archived["thread_metadata"] = json!({ "archived": true, "auto_archive_duration": 60, "archive_timestamp": null });
    let mut member = with_guild(named("9", "Benny"));
    member["joined_at"] = Value::Null;
    for (name, data) in [
        ("CHANNEL_DELETE", with_guild(channel(10, 0))),
        ("THREAD_UPDATE", archived),
        ("GUILD_MEMBER_UPDATE", member),
        ("GUILD_MEMBER_REMOVE", with_guild(json!({ "user": user("8") }))),
        ("GUILD_ROLE_DELETE", with_guild(json!({ "role_id": "2" }))),
        ("GUILD_EMOJIS_UPDATE", with_guild(json!({ "emojis": [{ "id": "31", "name": "new" }] }))),
        ("VOICE_STATE_UPDATE", with_guild(json!({ "user_id": "8", "channel_id": null, "session_id": "a" }))),
        ("PRESENCE_UPDATE", with_guild(json!({ "user": { "id": "8" }, "status": "offline" }))),
        ("MESSAGE_CREATE", message("77", MIA, "hello")),
        ("MESSAGE_DELETE", json!({ "id": "77", "channel_id": CHANNEL })),
    ] {
        apply(&mut bot, &mut handled, name, data).await;
    }
    assert_eq!(channels().await, [11]);
    assert_eq!((nick(8).await, nick(9).await.as_deref()), (None, Some("Benny")));
    assert!(cache.get::<Role>((id, 2.into())).await.is_none());
    assert_eq!(cache.list::<Emoji>(id).await.iter().map(|(id, _)| id.get()).collect::<Vec<_>>(), [31]);
    assert_eq!((cache.count::<VoiceState>().await, cache.count::<Presence>().await), (0, 0));
    let deleted = cache.get::<Message>((ChannelId::new(60), 77.into())).await.unwrap();
    assert_eq!(deleted.content, "hello", "`keep_deleted` keeps it");

    // An outage changes nothing. Leaving removes everything of the guild.
    apply(&mut bot, &mut handled, "GUILD_DELETE", json!({ "id": GUILD, "unavailable": true })).await;
    assert_eq!(channels().await, [11]);
    apply(&mut bot, &mut handled, "GUILD_DELETE", json!({ "id": GUILD })).await;
    assert_eq!((channels().await, cache.count::<Guild>().await, nick(9).await), (vec![], 0, None));

    let stats = cache.stats().await;
    assert_eq!(stats.iter().map(|stats| stats.entries).sum::<usize>(), 3, "two users and a message: {stats:?}");

    cache.insert::<MemberName>((id, 5.into()), &serde_json::from_value(named("5", "Eve")).unwrap()).await;
    assert_eq!(nick(5).await.as_deref(), Some("Eve"));
    cache.remove::<MemberName>((id, 5.into())).await;
    assert_eq!(nick(5).await, None);

    // Tools read it as JSON, by the name of the resource or of the type.
    let deleted = cache.get_json("message", Key { scope: 60, id: 77 }).await.unwrap();
    assert_eq!(deleted["content"], "hello");
    assert_eq!(cache.list_json("message", 60).await, [(77, deleted)]);
    assert_eq!(cache.get_json("message", Key { scope: 60, id: 1 }).await, None);
    assert!(cache.list_json("nothing", 60).await.is_empty());
    cache.clear().await;
    assert!(cache.stats().await.iter().all(|stats| stats.entries == 0));
    bot.stop().await;
}

#[tokio::test]
async fn asks_for_the_intents_the_cache_needs() {
    let discord = kido_test::FakeDiscord::start().await;
    let caching = Caching::new(NoCache).keep::<Role>(Policy::new()).keep::<VoiceState>(Policy::new());
    let running = Client::builder(token()).cache(caching).api_url(discord.rest.url()).start().await.unwrap();
    let mut gateway = discord.gateway.accept().await;
    gateway.hello(std::time::Duration::from_secs(40)).await;
    let identify = gateway.expect(2).await;
    assert_eq!(identify["d"]["intents"], (Intents::GUILDS | Intents::GUILD_VOICE_STATES).bits());
    drop(running);
}

#[tokio::test]
async fn keeping_something_twice_is_a_mistake() {
    let caching = || Caching::new(InMemory).keep::<Role>(Policy::new());
    let result = Client::builder(token()).cache(caching()).cache(caching()).start().await;
    assert!(result.err().unwrap().to_string().contains("twice"));
}

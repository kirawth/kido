//! The cache fed by gateway events.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;

use kido::cache::{Caching, InMemory, Key, NoCache, Old, Policy, Projection};
use kido::client::ClientError;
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
    let nick = async |user: u64| cache.get::<MemberName>((id, user.into())).await.and_then(|name| name.0.clone());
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

#[tokio::test]
async fn handlers_can_see_what_was_there_before() {
    let (log, mut logged) = mpsc::unbounded_channel();
    let writer = |name: &'static str| {
        let log = log.clone();
        move |text: String| {
            let _ = log.send(format!("{name}: {text}"));
            async { Ok(()) }
        }
    };
    let (edited, deleted, bulk) = (writer("edited"), writer("deleted"), writer("bulk"));
    let (role, nick, voice, gone) = (writer("role"), writer("nick"), writer("voice"), writer("gone"));
    let caching = Caching::new(InMemory)
        .keep::<Message>(Policy::new().limit(10))
        .keep::<Role>(Policy::new())
        .keep::<MemberName>(Policy::new())
        .keep::<VoiceState>(Policy::new());
    let bot = Client::builder(token())
        .cache(caching)
        .event_with_old(move |_, event: Arc<MessageUpdate>, old: Old<Message>| {
            edited(format!("{:?} -> {}", old.get().map(|old| &old.content), event.content))
        })
        .event_with_old(move |_, _: Arc<MessageDelete>, old: Old<Message>| {
            deleted(format!("{:?}", old.get().map(|old| &old.content)))
        })
        .event_with_old(move |_, _: Arc<MessageDeleteBulk>, old: Old<Message>| {
            bulk(old.iter().map(|old| old.content.clone()).collect::<Vec<_>>().join("+"))
        })
        .event_with_old(move |_, event: Arc<GuildRoleUpdate>, old: Old<Role>| {
            role(format!("{:?} -> {}", old.get().map(|old| &old.name), event.role.name))
        })
        .event_with_old(move |_, event: Arc<GuildMemberUpdate>, old: Old<MemberName>| {
            nick(format!("{:?} -> {:?}", old.get().and_then(|old| old.0.clone()), event.nick))
        })
        .event_with_old(move |_, event: Arc<VoiceStateUpdate>, old: Old<VoiceState>| {
            voice(format!("{:?} -> {:?}", old.get().and_then(|old| old.channel_id), event.channel_id))
        })
        .event_with_old(move |_, _: Arc<GuildDelete>, old: Old<Role>| gone(old.into_iter().count().to_string()));
    let mut bot = start(bot).await;
    bot.gateway.dispatch("GUILD_CREATE", guild()).await;
    for (id, text) in [("1", "one"), ("2", "two"), ("3", "three")] {
        bot.gateway.dispatch("MESSAGE_CREATE", message(id, MIA, text)).await;
    }
    for (name, data, expected) in [
        ("MESSAGE_UPDATE", message("1", MIA, "uno"), "edited: Some(\"one\") -> uno"),
        ("MESSAGE_UPDATE", message("1", MIA, "eins"), "edited: Some(\"uno\") -> eins"),
        ("MESSAGE_UPDATE", message("9", MIA, "late"), "edited: None -> late"),
        ("MESSAGE_DELETE", json!({ "id": "1", "channel_id": CHANNEL }), "deleted: Some(\"eins\")"),
        ("MESSAGE_DELETE", json!({ "id": "1", "channel_id": CHANNEL }), "deleted: None"),
        ("MESSAGE_DELETE_BULK", json!({ "ids": ["2", "3", "4"], "channel_id": CHANNEL }), "bulk: two+three"),
        (
            "GUILD_ROLE_UPDATE",
            with_guild(json!({ "role": { "id": "1", "name": "first" } })),
            "role: Some(\"one\") -> first",
        ),
        ("GUILD_MEMBER_UPDATE", with_guild(named("8", "Mimi")), "nick: Some(\"Mia\") -> Some(\"Mimi\")"),
        (
            "VOICE_STATE_UPDATE",
            with_guild(json!({ "user_id": "8", "channel_id": null, "session_id": "a" })),
            "voice: Some(ChannelId(11)) -> None",
        ),
        ("GUILD_DELETE", json!({ "id": GUILD }), "gone: 2"),
    ] {
        bot.gateway.dispatch(name, data).await;
        assert_eq!(logged.recv().await.unwrap(), expected);
    }
    bot.stop().await;
}

#[tokio::test]
async fn handlers_sleep_through_changes_they_do_not_use() {
    let (log, mut logged) = mpsc::unbounded_channel();
    let bot = Client::builder(token())
        .cache(Caching::new(InMemory).keep::<MemberName>(Policy::new()))
        .event_if_changed(move |_, event: Arc<GuildMemberUpdate>, old: Old<MemberName>| {
            let _ = log.send(format!("{:?} -> {:?}", old.get().and_then(|old| old.0.clone()), event.nick));
            async { Ok(()) }
        });
    let mut bot = start(bot).await;
    bot.gateway.dispatch("GUILD_CREATE", guild()).await;
    let update = |id: &str, nick: &str, roles: Value| {
        let mut member = with_guild(named(id, nick));
        member["roles"] = roles;
        member
    };
    for (id, nick, roles) in
        [("8", "Mia", json!(["1"])), ("8", "Mimi", json!([])), ("8", "Mimi", json!(["2"])), ("99", "New", json!([]))]
    {
        bot.gateway.dispatch("GUILD_MEMBER_UPDATE", update(id, nick, roles)).await;
    }
    assert_eq!(logged.recv().await.unwrap(), "Some(\"Mia\") -> Some(\"Mimi\")");
    assert_eq!(logged.recv().await.unwrap(), "None -> Some(\"New\")");
    bot.stop().await;
}

#[tokio::test]
async fn one_user_in_many_servers_is_kept_once() {
    let (done, mut handled) = mpsc::unbounded_channel();
    let caching = Caching::new(InMemory).keep::<Member>(Policy::new()).keep::<User>(Policy::new());
    let bot = Client::builder(token()).cache(caching).event(move |_, _: Arc<TypingStart>| {
        let _ = done.send(());
        async { Ok(()) }
    });
    let mut bot = start(bot).await;
    for server in ["501", "502"] {
        let user = json!({ "id": "7001", "username": "mia", "global_name": "Mia" });
        let member = json!({ "guild_id": server, "nick": null, "roles": [], "user": user });
        bot.gateway.dispatch("GUILD_MEMBER_ADD", member).await;
    }
    bot.gateway.dispatch("TYPING_START", json!({ "channel_id": CHANNEL, "user_id": "8", "timestamp": 1 })).await;
    handled.recv().await.unwrap();
    let cache = bot.running.client().cache();
    let user = UserId::new(7001);
    let here = cache.get::<Member>((GuildId::new(501), user)).await.unwrap();
    let there = cache.get::<Member>((GuildId::new(502), user)).await.unwrap();
    assert!(Arc::ptr_eq(here.user.as_ref().unwrap(), there.user.as_ref().unwrap()));
    assert!(Arc::ptr_eq(here.user.as_ref().unwrap(), &cache.get::<User>(user).await.unwrap()));
    assert_eq!((there.guild_id, here.display_name()), (Some(GuildId::new(502)), "Mia"));
    bot.stop().await;
}

#[tokio::test]
async fn old_values_need_a_cache_that_has_them() {
    let handler = |_, _: Arc<MessageUpdate>, _: Old<Message>| async { Ok(()) };
    let wrong = |_, _: Arc<MessageUpdate>, _: Old<Role>| async { Ok(()) };
    let caching = Caching::new(InMemory).keep::<Role>(Policy::new());
    let bot = Client::builder(token()).event_with_old(handler).event_with_old(wrong).cache(caching);
    let Err(ClientError::Setup(problems)) = bot.start().await else { panic!("started") };
    assert_eq!(problems.len(), 2);
    assert!(problems[0].contains("MESSAGE_UPDATE, but the cache does not keep it"), "{problems:?}");
    assert!(problems[1].contains("MESSAGE_UPDATE, which does not change any"), "{problems:?}");
}

#[tokio::test]
async fn bans_invites_and_repairs() {
    let (done, mut handled) = mpsc::unbounded_channel();
    let caching = Caching::new(InMemory)
        .keep::<Ban>(Policy::new())
        .keep::<Invite>(Policy::new())
        .keep::<Role>(Policy::new())
        .keep::<MemberName>(Policy::new());
    let bot = Client::builder(token()).cache(caching).event(move |_, _: Arc<TypingStart>| {
        let _ = done.send(());
        async { Ok(()) }
    });
    let mut bot = start(bot).await;
    let client = bot.running.client().clone();
    let cache = client.cache();
    let id = GuildId::new(50);
    let invite = json!({
        "code": "abc", "channel_id": "1", "inviter": user("8"), "uses": 0, "max_uses": 5, "max_age": 0, "temporary": false,
        "created_at": "2024-01-01T00:00:00+00:00",
    });
    for (name, data) in [
        ("GUILD_CREATE", guild()),
        ("GUILD_BAN_ADD", with_guild(json!({ "user": user("3") }))),
        ("INVITE_CREATE", with_guild(invite)),
    ] {
        apply(&mut bot, &mut handled, name, data).await;
    }
    assert_eq!(cache.get::<Ban>((id, 3.into())).await.unwrap().user.username, "user3");
    assert_eq!(cache.get::<Invite>((id, "abc".into())).await.unwrap().max_uses, Some(5));
    assert!(cache.get::<Invite>((id, "abd".into())).await.is_none());
    let invites = cache.stats().await.into_iter().find(|stats| stats.resource == "invite").unwrap();
    assert_eq!((invites.entries, invites.hits, invites.misses), (1, 1, 1));
    apply(&mut bot, &mut handled, "INVITE_DELETE", with_guild(json!({ "code": "abc", "channel_id": "1" }))).await;
    assert_eq!(cache.count::<Invite>().await, 0);

    let found = cache.search::<MemberName>(id, |name| name.0.as_deref() == Some("Ben")).await;
    assert_eq!(found, [(UserId::new(9), Arc::new(MemberName(Some("Ben".into()))))]);

    // User 3 was unbanned and user 4 banned without the bot noticing.
    let bans = json!([{ "user": user("4"), "reason": "spam" }]);
    bot.discord.rest.once("GET", "/guilds/50/bans", kido_test::Reply::json(bans));
    let repaired = client.refresh_cache::<Ban>(id).await.unwrap();
    assert_eq!((repaired.added, repaired.changed, repaired.removed), (1, 0, 1));
    assert_eq!(cache.list::<Ban>(id).await[0].1.reason.as_deref(), Some("spam"));
    let roles = json!([{ "id": "1", "name": "one" }, { "id": "2", "name": "renamed" }]);
    bot.discord.rest.once("GET", "/guilds/50/roles", kido_test::Reply::json(roles));
    let repaired = client.refresh_cache::<Role>(id).await.unwrap();
    assert_eq!((repaired.added, repaired.changed, repaired.removed), (0, 1, 0));
    assert!(client.refresh_cache::<Channel>(id).await.is_err(), "channels are not kept");
}

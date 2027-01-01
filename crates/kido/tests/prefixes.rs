//! What messages can start with, and what happens when no command follows.

mod support;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use kido::client::{ClientError, RouteInfo, UnknownCommand};
use kido::prelude::*;
use serde_json::json;
use support::*;

/// Say pong
#[derive(Command)]
#[command(prefix, aliases("P"))]
struct Ping;

impl<S: State> Run<S> for Ping {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(format!("pong {:?}", ctx.prefix())).await?;
        Ok(())
    }
}

/// Only in messages
#[derive(Command)]
#[command(prefix_only)]
struct Secret;

impl<S: State> Run<S> for Secret {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("found").await?;
        Ok(())
    }
}

/// Prefixes that servers chose, and how often they were asked for.
#[derive(Default)]
struct Chosen {
    prefixes: Mutex<HashMap<GuildId, String>>,
    asked: AtomicU32,
}

async fn prefix(client: Client<Chosen>, guild: Option<GuildId>) -> kido::Result<Option<String>> {
    client.state().asked.fetch_add(1, Ordering::Relaxed);
    if guild == Some(GuildId::new(13)) {
        return Err("no luck".into());
    }
    Ok(guild.and_then(|guild| client.state().prefixes.lock().ok()?.get(&guild).cloned()))
}

impl<S: State> Bot<S> {
    async fn say_in(&mut self, guild: u64, content: &str) {
        let said = json!({
            "id": "5", "channel_id": CHANNEL, "guild_id": guild.to_string(), "content": content, "author": user(MIA),
        });
        self.gateway.dispatch("MESSAGE_CREATE", said).await;
    }
}

#[tokio::test]
async fn servers_choose_their_prefix_without_a_restart() {
    let chosen = Chosen::default();
    chosen.prefixes.lock().unwrap().extend([(GuildId::new(1), "?".into()), (GuildId::new(2), "m!".into())]);
    let mut bot = start(Client::builder(token()).state(chosen).command::<Ping>().prefix("!").prefixes(prefix)).await;
    for (guild, prefix) in [(1, "?"), (2, "m!"), (3, "!"), (13, "!")] {
        bot.say_in(guild, &format!("{prefix}ping")).await;
        assert_eq!(bot.sent_message().await["content"], format!("pong Some({prefix:?})"));
    }
    for (guild, content) in [(1, "!ping"), (1, "m!ping"), (2, "?ping"), (3, "?ping")] {
        bot.say_in(guild, content).await;
    }
    bot.quiet("POST", "/messages").await;
    let client = bot.running.client().clone();
    assert_eq!(
        client.state().asked.load(Ordering::Relaxed),
        4,
        "the answer is remembered, and a failure is not asked twice here"
    );

    client.state().prefixes.lock().unwrap().insert(GuildId::new(1), ".".into());
    client.forget_prefixes(GuildId::new(1));
    bot.say_in(1, ".ping").await;
    assert_eq!(bot.sent_message().await["content"], "pong Some(\".\")");
    assert_eq!(client.prefixes_in(Some(GuildId::new(1))).await, ["."]);
    assert_eq!(client.prefixes_in(None).await, ["!"]);
    bot.stop().await;
}

#[tokio::test]
async fn mentions_capitals_and_no_prefix() {
    let builder = Client::builder(token()).command::<Ping>().prefix("m!").ignore_case().mention_prefix();
    let mut bot = start(builder.prefix_optional(async |_, message| message.author.id == UserId::new(9))).await;
    let me = bot.running.client().user_id();
    for (content, prefix) in [
        ("M!PING", "M!"),
        ("m!p", "m!"),
        (&format!("<@{me}> Ping"), &format!("<@{me}>")),
        (&format!("<@!{me}>p"), &format!("<@!{me}>")),
    ] {
        bot.say(content).await;
        assert_eq!(bot.sent_message().await["content"], format!("pong Some({prefix:?})"));
    }
    // Only one user needs no prefix.
    bot.say("ping").await;
    bot.say("<@1> ping").await;
    bot.quiet("POST", "/messages").await;
    bot.gateway.dispatch("MESSAGE_CREATE", message("5", "9", "ping")).await;
    assert_eq!(bot.sent_message().await["content"], "pong Some(\"\")");
    bot.stop().await;
}

#[tokio::test]
async fn a_mention_needs_no_message_content() {
    let client = Client::builder(token()).command::<Ping>().mention_prefix();
    let discord = kido_test::FakeDiscord::start().await;
    let running = client.api_url(discord.rest.url()).start().await.unwrap();
    let mut gateway = discord.gateway.accept().await;
    gateway.hello(std::time::Duration::from_secs(41)).await;
    let identify = gateway.expect(2).await;
    let wanted = Intents::GUILD_MESSAGES | Intents::DIRECT_MESSAGES;
    assert_eq!(identify["d"]["intents"], json!(wanted.bits()));
    drop(running);
}

#[tokio::test]
async fn a_wrong_name_gets_suggestions() {
    async fn suggest(client: Client<()>, unknown: UnknownCommand) -> kido::Result {
        let text = match &*unknown.suggestions {
            [] => return Ok(()),
            [name, ..] => format!("{}{}? {}{name}!", unknown.prefix, unknown.word, unknown.prefix),
        };
        client.http().create_message(unknown.message.channel_id, text).await?;
        Ok(())
    }
    let builder = Client::builder(token()).command::<Ping>().guild_command::<Secret>(51).prefix("!");
    let mut bot = start(builder.on_unknown_command(suggest)).await;
    bot.say("!pign").await;
    assert_eq!(bot.sent_message().await["content"], "!pign? !ping!");
    // Nothing is close, or only in another server, or it is no command at all.
    for content in ["!music", "!secert", "!secret", "!?!", "! ", "pign"] {
        bot.say(content).await;
    }
    bot.quiet("POST", "/messages").await;
    bot.stop().await;
}

#[tokio::test]
async fn prefix_only_commands_are_not_registered() {
    let mut bot = start(Client::builder(token()).command::<Ping>().command::<Secret>().prefix("!")).await;
    let commands = bot.discord.rest.take("PUT", "/commands").await.json();
    assert_eq!(commands.as_array().unwrap().iter().map(|command| &command["name"]).collect::<Vec<_>>(), ["ping"]);
    let hidden =
        |route: &RouteInfo| matches!(route, RouteInfo::Command { name: "secret", slash: false, prefix: true, .. });
    assert!(bot.running.client().routes().iter().any(hidden));
    bot.say("!secret").await;
    assert_eq!(bot.sent_message().await["content"], "found");
    bot.stop().await;

    // An old slash command is deleted, even if it was the only one.
    let discord = kido_test::FakeDiscord::start().await;
    let route = format!("/applications/{}/commands", kido_test::APPLICATION_ID);
    let old = json!([{ "id": "1", "name": "secret", "type": 1, "description": "Only in messages" }]);
    discord.rest.always("GET", &route, kido_test::Reply::json(old));
    let bot = start_with(discord, Client::builder(token()).command::<Secret>().prefix("!")).await;
    assert_eq!(bot.discord.rest.take("PUT", "/commands").await.json(), json!([]));
    bot.stop().await;
}

/// Another ping
#[derive(Command)]
#[command(prefix, aliases("p"))]
struct Pong;

impl<S: State> Run<S> for Pong {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

#[tokio::test]
async fn mistakes_with_prefixes_stop_the_start() {
    let alone = Client::builder(token()).command::<Secret>().start().await;
    let Err(ClientError::Setup(problems)) = alone else { panic!("started") };
    assert_eq!(problems, ["`secret` has `prefix_only`, but the bot has no prefix"]);

    let bot = || Client::builder(token()).command::<Ping>().command::<Pong>().prefix("!");
    let Err(ClientError::Setup(problems)) = bot().ignore_case().start().await else { panic!("started") };
    assert!(problems.len() == 1 && problems[0].contains("`ping` and `pong`"), "{problems:?}");
}

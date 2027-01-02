//! What Discord is told about commands, and commands that only exist while the bot runs.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use kido::prelude::*;
use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};
use support::*;

/// Say hello
#[derive(Command)]
struct Hello;

/// Close it
#[derive(Command)]
struct Close;

/// Tickets
#[derive(Command)]
enum Ticket {
    Close(Close),
}

/// Only here
#[derive(Command)]
struct Here;

macro_rules! quiet {
    ($($name:ident)*) => {$(
        impl<S: State> Run<S> for $name {
            async fn run(self, _: Context<S>) -> kido::Result {
                Ok(())
            }
        }
    )*};
}
quiet!(Hello Close Here);

fn global() -> String {
    format!("/applications/{}/commands", kido_test::APPLICATION_ID)
}

fn in_guild() -> String {
    format!("/applications/{}/guilds/{GUILD}/commands", kido_test::APPLICATION_ID)
}

fn names(body: &Value) -> Vec<&str> {
    body.as_array().unwrap().iter().map(|command| command["name"].as_str().unwrap()).collect()
}

fn known(names: &[(&str, &str)]) -> Value {
    names.iter().map(|(id, name)| json!({ "id": id, "type": 1, "name": name, "description": "Say hello" })).collect()
}

#[tokio::test]
async fn shows_what_would_change() {
    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &global(), Reply::json(known(&[("1", "hello"), ("2", "ticket"), ("3", "old")])));
    let builder = Client::builder(token()).command::<Hello>().command::<Ticket>().guild_command::<Here>(50);
    let bot = start_with(discord, builder.register_commands(false)).await;
    let changes = bot.running.client().command_changes(None).await.unwrap();
    let text: Vec<_> = changes.iter().map(ToString::to_string).collect();
    assert_eq!(text, ["everywhere:\n  ~ ticket\n  - old", "in the server 50:\n  + here"]);
    assert!(bot.discord.rest.received("PUT", "/commands").is_empty());
    bot.stop().await;
}

#[tokio::test]
async fn commands_can_be_mentioned() {
    let discord = FakeDiscord::start().await;
    discord.rest.always("PUT", &global(), Reply::json(known(&[("11", "hello"), ("12", "ticket")])));
    discord.rest.always("GET", &in_guild(), Reply::json(known(&[("13", "here")])));
    let builder = || Client::builder(token()).command::<Hello>().command::<Ticket>().guild_command::<Here>(50);
    let bot = start_with(discord, builder()).await;
    let client = bot.running.client().clone();
    for (name, mention) in [("hello", Some("</hello:11>")), ("ticket close", Some("</ticket close:12>")), ("bye", None)]
    {
        assert_eq!(client.command_mention(name).await.unwrap().as_deref(), mention);
    }
    bot.stop().await;

    // Without registering, Discord is asked once.
    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &in_guild(), Reply::json(known(&[("13", "here")])));
    let bot = start_with(discord, builder().register_commands(false)).await;
    for _ in 0..2 {
        assert_eq!(bot.running.client().command_mention("here").await.unwrap().unwrap(), "</here:13>");
    }
    assert_eq!(bot.discord.rest.received("GET", &in_guild()).len(), 1);
    bot.stop().await;
}

#[tokio::test]
async fn development_leaves_nothing_behind() {
    let builder = || Client::builder(token()).command::<Hello>();
    let bot = start(builder().dev_guild_if(true, 50)).await;
    assert_eq!(names(&bot.discord.rest.take("PUT", "/commands").await.json()), ["hello"]);
    assert!(bot.discord.rest.received("GET", &global()).is_empty());
    bot.stop().await;

    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &in_guild(), Reply::json(known(&[("1", "hello")])));
    let bot = start_with(discord, builder().dev_guild_if(false, 50)).await;
    assert_eq!(names(&bot.discord.rest.take("PUT", &global()).await.json()), ["hello"]);
    assert_eq!(bot.discord.rest.take("PUT", &in_guild()).await.json(), json!([]));
    bot.stop().await;
}

#[tokio::test]
async fn servers_can_have_commands_of_their_own() {
    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &in_guild(), Reply::json(known(&[("1", "rules")])));
    let builder = Client::builder(token()).guild_command::<Here>(50).on_other_command(|ctx| async move {
        let topic: Option<String> = ctx.options()?.find("topic");
        ctx.reply(format!("{} about {topic:?}", ctx.name())).await?;
        Ok(())
    });
    let mut bot = start_with(discord, builder).await;
    assert_eq!(names(&bot.discord.rest.take("PUT", &in_guild()).await.json()), ["here", "rules"]);
    let id = bot.command("rules", json!([{ "name": "topic", "type": 3, "value": "spam" }])).await;
    assert_eq!(bot.answer(&id).await, "rules about Some(\"spam\")");
    bot.stop().await;
}

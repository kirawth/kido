//! Shorter ways to write commands and to add many of them.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use kido::client::ClientBuilder;
use kido::prelude::*;
use serde_json::json;
use support::*;

kido::load!(mod folder: u32 = "tests/folder");

/// Say nothing
#[command_fn]
async fn hush<S: State>(_: Context<S>) -> kido::Result {
    Ok(())
}

/// Count
#[command_fn(name = "count")]
async fn counting<S: State>(ctx: Context<S>) -> kido::Result {
    ctx.reply("1").await?;
    Ok(())
}

fn more(bot: ClientBuilder<u32>) -> ClientBuilder<u32> {
    bot.plugin(kido::commands![hush, counting])
}

#[tokio::test]
async fn folders_functions_and_lists_add_commands() {
    let mut bot = start(Client::builder(token()).state(6).prefix("!").plugin(folder::all).plugin(more)).await;
    let registered = bot.discord.rest.take("PUT", "/commands").await.json();
    let names: Vec<_> = registered.as_array().unwrap().iter().map(|it| it["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["count", "hush", "roll-die", "ticket"]);
    assert_eq!(registered[2]["description"], "Roll a die");
    assert_eq!(registered[2]["options"][0]["min_value"], 2);

    bot.say("!roll-die").await;
    assert_eq!(bot.sent_message().await["content"], "50 up to 6");
    let id = bot.command("ticket", json!([{ "name": "close", "type": 1, "options": [] }])).await;
    assert_eq!(bot.answer(&id).await, "closed");
    let id = bot.click("reopen").await;
    assert_eq!(bot.response(&id).await["data"]["content"], "open");
    bot.gateway.dispatch("GUILD_MEMBER_ADD", member("9")).await;
    assert_eq!(bot.sent_message().await["content"], "Hi user9");
    bot.stop().await;
}

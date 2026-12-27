//! A bot with settings from a file.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]
#![cfg(feature = "config")]

mod support;

use std::time::Duration;

use kido::client::ClientError;
use kido::config::Config;
use kido::prelude::*;
use kido_test::FakeDiscord;
use serde_json::json;
use support::token;

/// Say hello
#[derive(Command)]
#[command(prefix)]
struct Hello;

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("hello").await?;
        Ok(())
    }
}

fn load(name: &str, text: &str) -> Config {
    let path = std::env::temp_dir().join(format!("kido-{}-{name}.toml", std::process::id()));
    std::fs::write(&path, text).unwrap();
    let config = Config::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    config
}

#[tokio::test]
async fn settings_from_a_file_arrive() {
    let text = r#"
        [bot]
        intents = ["guild_members"]
        prefixes = ["!"]
        shards = 1
        dev_guild = "50"
        status = "idle"
        activity = { type = "watching", name = "the door" }
    "#;
    let discord = FakeDiscord::start().await;
    let bot = Client::builder(token()).config(&load("good", text)).state(5_u8).command::<Hello>();
    let _running = bot.api_url(discord.rest.url()).start().await.unwrap();
    discord.rest.take("PUT", "/guilds/50/commands").await;
    let mut connection = discord.gateway.accept().await;
    connection.hello(Duration::from_secs(41)).await;
    let identify = connection.expect(2).await;
    let intents = Intents::from_bits_retain(identify["d"]["intents"].as_u64().unwrap());
    assert!(intents.contains(Intents::GUILD_MEMBERS | Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT));
    let presence = &identify["d"]["presence"];
    assert_eq!((&presence["status"], &presence["activities"][0]["name"]), (&json!("idle"), &json!("the door")));
}

#[tokio::test]
async fn a_wrong_setting_stops_the_start() {
    let error =
        Client::builder(token()).config(&load("bad", "[bot]\nshard = 1")).state(5_u8).start().await.unwrap_err();
    let ClientError::Setup(problems) = error else { panic!("{error}") };
    assert_eq!(problems.len(), 1);
}

//! The look of the bot, and settings that come before the state.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::Arc;

use kido::prelude::*;
use kido::storage::{InMemoryStorage, Record, Storage};
use kido::style::{Look, Style};
use serde_json::json;
use support::*;

/// Save
#[derive(Command)]
struct Save {
    /// Whether it works
    fine: bool,
}

impl<S: State> Run<S> for Save {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        if self.fine {
            ctx.success("Saved.").await?
        } else {
            ctx.warning("Too much.").await?
        };
        Ok(())
    }
}

/// Break
#[derive(Command)]
struct Break;

impl<S: State> Run<S> for Break {
    async fn run(self, _: Context<S>) -> kido::Result {
        Err("oh no".into())
    }
}

#[tokio::test]
async fn cards_have_the_look_of_the_bot() {
    let style = Style { success: Look::new(1, "👍"), error: Look::new(2, ""), ..Style::default() };
    let mut bot = start(Client::builder(token()).style(style).command::<Save>().command::<Break>()).await;
    let option = |fine: bool| json!([{ "name": "fine", "type": 5, "value": fine }]);
    let command = bot.command("save", option(true)).await;
    let answer = bot.response(&command).await["data"].clone();
    assert_eq!(answer["embeds"], json!([{ "description": "👍 Saved.", "color": 1 }]));
    assert!(answer.get("flags").is_none(), "everybody sees it");
    let command = bot.command("save", option(false)).await;
    let answer = bot.response(&command).await["data"].clone();
    assert_eq!((&answer["embeds"][0]["description"], &answer["flags"]), (&json!("⚠️ Too much."), &json!(64)));
    let command = bot.command("break", json!([])).await;
    let answer = bot.response(&command).await["data"].clone();
    assert!(answer["embeds"][0]["description"].as_str().unwrap().starts_with("Something went wrong."));
    assert_eq!(answer["embeds"][0]["color"], 2);
    bot.stop().await;
}

#[tokio::test]
async fn settings_before_the_state_count() {
    let storage = Arc::new(InMemoryStorage::default());
    let style = Style { color: 5, ..Style::default() };
    let bot = start(Client::builder(token()).storage(storage.clone()).style(style).state(7_u8).command::<Save>()).await;
    let client = bot.running.client().clone();
    assert_eq!((*client.state(), client.style().color), (7, 5));
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Counter;
    impl kido::screen::Screen<u8> for Counter {
        const NAME: &'static str = "counter";
        type Action = ();
        fn draw(&self, _: &mut kido::screen::Ui<()>) -> CreateMessage {
            "x".into()
        }
        async fn act(&mut self, (): (), _: &kido::context::ComponentContext<u8>) -> kido::Result<kido::screen::After> {
            Ok(kido::screen::After::Stay)
        }
    }
    bot.stop().await;
    let bot = start(Client::builder(token()).storage(storage.clone()).state(7_u8).screen::<Counter>()).await;
    bot.running.client().send_screen(ChannelId::new(60), Counter).await.unwrap();
    let kept: Vec<(String, Record)> = storage.list("screen:counter").await.unwrap();
    assert_eq!(kept.len(), 1, "the storage is the one from before the state");
    bot.stop().await;
}

#[tokio::test]
async fn hooks_before_the_state_are_an_error() {
    let builder = Client::builder(token()).on_denied(|_, _| async { Ok(()) }).state(7_u8);
    let error = builder.start().await.unwrap_err();
    assert!(error.to_string().contains("`state` has to be called before"), "{error}");
}

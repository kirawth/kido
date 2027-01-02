//! Components and forms that only the right person can use, and values too large for them.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::time::Duration;

use kido::prelude::*;
use kido::stash::Stashed;
use serde_json::json;
use support::*;

/// Show buttons
#[derive(Command)]
struct Show;

#[derive(Component)]
#[component("open:{query}", owner_only)]
struct Open {
    query: Stashed<Vec<String>>,
}

#[derive(Component)]
#[component("buy:{price}", signed)]
struct Buy {
    price: u32,
}

#[derive(Modal)]
#[modal("note:{on}", title = "Note", signed)]
struct Note {
    on: u32,
    /// Text
    text: String,
}

impl<S: State> Run<S> for Show {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let query = vec!["a word".repeat(50), "another".into()];
        let query = ctx.client().stash(&query, Duration::from_secs(60)).await?;
        let open = ctx.sign(Open { query }).button("Open");
        ctx.reply(ActionRow::new([open, ctx.client().sign(Buy { price: 5 }).button("Buy")])).await?;
        Ok(())
    }
}

impl<S: State> Run<S> for Open {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        let query = self.query.load(ctx.client()).await?.unwrap_or_default();
        ctx.update(format!("{} {}", query.len(), query[1])).await
    }
}

impl<S: State> Run<S> for Buy {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.open(Note::form(self.price)).await
    }
}

impl<S: State> Run<S> for Note {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        ctx.reply(format!("{} {}", self.on, self.text)).await?;
        Ok(())
    }
}

#[tokio::test]
async fn nobody_else_can_use_or_change_them() {
    let builder = || Client::builder(token()).command::<Show>().component::<Open>().component::<Buy>().modal::<Note>();
    let mut bot = start(builder()).await;
    let id = bot.command("show", json!([])).await;
    let row = bot.response(&id).await["data"]["components"][0]["components"].clone();
    let (open, buy) = (row[0]["custom_id"].as_str().unwrap(), row[1]["custom_id"].as_str().unwrap());
    assert!(open.len() <= 100, "{open}");
    let press = |id: &str| json!({ "custom_id": id, "component_type": 2 });

    let id = bot.interaction(3, press(open), member("9")).await;
    assert_eq!(bot.answer(&id).await, "This is not for you.");
    let id = bot.click(open).await;
    assert_eq!(bot.response(&id).await["data"]["content"], "2 another");
    // Made up, without the signature, or with another one.
    let (made_up, unsigned) = (buy.replace("buy:5", "buy:1"), buy.split("%~").next().unwrap());
    let borrowed = format!("buy:5%~{}", open.split("%~").nth(1).unwrap());
    for forged in [&made_up, unsigned, &borrowed] {
        let id = bot.click(forged).await;
        assert_eq!(bot.answer(&id).await, "This menu has expired.", "{forged}");
    }
    let id = bot.interaction(3, press(buy), member("9")).await;
    let form = bot.response(&id).await["data"]["custom_id"].as_str().unwrap().to_owned();
    let filled = |id: &str| json!({ "custom_id": id, "components": [{ "type": 18, "component": { "type": 4, "custom_id": "text", "value": "hi" } }] });
    let id = bot.interaction(5, filled(&form), member("9")).await;
    assert_eq!(bot.answer(&id).await, "5 hi");
    let id = bot.interaction(5, filled(&form.replace("note:5", "note:6")), member("9")).await;
    assert_eq!(bot.answer(&id).await, "This menu has expired.");
    bot.stop().await;

    // The same token makes the same signature, and another secret does not.
    for (bot, works) in [(builder(), true), (builder().signing_key(*b"a secret of its own"), false)] {
        let mut bot = start(bot).await;
        let id = bot.interaction(3, press(buy), member("9")).await;
        assert_eq!(bot.response(&id).await["type"] == 9, works);
        bot.stop().await;
    }
}

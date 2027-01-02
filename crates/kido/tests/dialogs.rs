//! Questions, pages, collectors and long texts.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kido::collector::Ended;
use kido::dialog::{Answer, Confirm, Pages};
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;

/// Ask first
#[derive(Command)]
struct Ask;

impl<S: State> Run<S> for Ask {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let sure = Confirm::new("Sure?").yes("Delete").danger().ask(&ctx).await?;
        ctx.reply(format!("sure: {sure}")).await?;
        match Confirm::new("Really?").time(Duration::from_millis(300)).wait(&ctx).await? {
            Answer::Yes(click) => click.update(CreateMessage::new().content("Gone.")).await?,
            Answer::No(_) => {}
            Answer::Nothing => drop(ctx.reply("too slow").await?),
        }
        Ok(())
    }
}

/// The custom IDs of the buttons in the first row.
fn ids(message: &Value) -> Vec<String> {
    let buttons = message["components"][0]["components"].as_array().unwrap();
    buttons.iter().map(|button| button["custom_id"].as_str().unwrap().to_owned()).collect()
}

fn off(message: &Value) -> Vec<bool> {
    let buttons = message["components"][0]["components"].as_array().unwrap();
    buttons.iter().map(|button| button["disabled"] == true).collect()
}

fn press(id: &str) -> Value {
    json!({ "custom_id": id, "component_type": 2 })
}

#[tokio::test]
async fn questions_are_for_one_person() {
    let mut bot = start(Client::builder(token()).command::<Ask>()).await;
    let command = bot.command("ask", json!([])).await;
    let question = bot.response(&command).await["data"].clone();
    assert_eq!((&question["content"], off(&question)), (&json!("Sure?"), vec![false, false]));
    let yes = &ids(&question)[0];
    let stranger = bot.interaction(3, press(yes), member("9")).await;
    assert_eq!(bot.answer(&stranger).await, "This is not for you.");
    let click = bot.click(yes).await;
    let update = bot.response(&click).await;
    assert_eq!((&update["type"], off(&update["data"])), (&json!(7), vec![true, true]));
    assert!(update["data"].get("content").is_none(), "the question stays: {update}");

    let follow_up = format!("/token{command}");
    assert_eq!(bot.discord.rest.take("POST", &follow_up).await.json()["content"], "sure: true");
    let second = bot.discord.rest.take("POST", &follow_up).await.json();
    assert_eq!(second["content"], "Really?");
    // Nobody answers.
    let edit = bot.discord.rest.take("PATCH", "").await.json();
    assert_eq!(off(&edit), [true, true]);
    assert_eq!(bot.discord.rest.take("POST", &follow_up).await.json()["content"], "too slow");
    let late = bot.click(&ids(&second)[0]).await;
    assert_eq!(bot.answer(&late).await, "This menu has expired.");
    bot.stop().await;
}

/// Show names
#[derive(Command)]
struct Names;

static BUILT: AtomicUsize = AtomicUsize::new(0);

impl<S: State> Run<S> for Names {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let build = |page: usize| async move {
            BUILT.fetch_add(1, Ordering::Relaxed);
            if page == 3 {
                tokio::time::sleep(Duration::from_millis(2300)).await;
            }
            Ok(CreateMessage::from(format!("page {page}")))
        };
        let search = |text: String| async move { Ok((text == "mia").then_some(2)) };
        Pages::new(4, build).search(search).idle(Duration::from_secs(1)).show(&ctx).await
    }
}

#[tokio::test]
async fn pages_can_be_turned_and_searched() {
    let mut bot = start(Client::builder(token()).command::<Names>()).await;
    let command = bot.command("names", json!([])).await;
    let first = bot.response(&command).await["data"].clone();
    assert_eq!((&first["content"], off(&first)), (&json!("page 0"), vec![true, true, false, false, false]));
    assert_eq!(first["components"][0]["components"][2]["label"], "1/4");
    let ids = ids(&first);

    for (button, page) in [(3, 1), (3, 2), (1, 1), (0, 0)] {
        let click = bot.click(&ids[button]).await;
        assert_eq!(bot.response(&click).await["data"]["content"], format!("page {page}"));
    }
    assert_eq!(BUILT.load(Ordering::Relaxed), 3, "pages are kept");

    let click = bot.click(&ids[2]).await;
    let form = bot.response(&click).await;
    assert_eq!(form["type"], 9);
    let typed = |text: &str| json!({ "custom_id": form["data"]["custom_id"], "components": [{ "type": 18, "component": { "type": 4, "custom_id": "page", "value": text } }] });
    for (text, expected) in [("2", "page 1"), ("mia", "page 2"), ("9", "There is no such page.")] {
        let submitted = bot.interaction(5, typed(text), member(MIA)).await;
        assert_eq!(bot.response(&submitted).await["data"]["content"], expected);
    }
    // A slow page: Discord hears about it in time.
    let click = bot.click(&ids[4]).await;
    assert_eq!(bot.response(&click).await["type"], 6);
    assert_eq!(
        bot.discord.rest.take("PATCH", &format!("/token{click}/messages/@original")).await.json()["content"],
        "page 3"
    );
    let end = bot.discord.rest.take("PATCH", &format!("/token{click}/messages/@original")).await.json();
    assert_eq!(off(&end), [true; 5]);
    bot.stop().await;
}

/// Write much
#[derive(Command)]
struct Much {
    /// How many lines
    lines: u32,
}

impl<S: State> Run<S> for Much {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply_long("a line of text that is 35 letters.\n".repeat(self.lines as usize)).await?;
        Ok(())
    }
}

#[tokio::test]
async fn long_answers_become_messages_or_a_file() {
    let mut bot = start(Client::builder(token()).command::<Much>()).await;
    let lines = |count: u32| json!([{ "name": "lines", "type": 4, "value": count }]);
    let id = bot.command("much", lines(100)).await;
    assert!(bot.answer(&id).await.len() > 1900);
    assert!(bot.discord.rest.take("POST", &format!("/token{id}")).await.json()["content"].is_string());
    let id = bot.command("much", lines(1000)).await;
    let request = bot.discord.rest.take("POST", &format!("/interactions/{id}/token{id}/callback")).await;
    assert!(String::from_utf8_lossy(&request.body).contains("filename=\"text.txt\""));
    bot.stop().await;
}

#[tokio::test]
async fn any_event_can_be_collected() {
    let intents = Intents::GUILD_MESSAGE_REACTIONS;
    let mut bot = start(Client::builder(token()).intents(intents)).await;
    let client = bot.running.client().clone();
    let long = Duration::from_secs(60);
    let mut two =
        client.collect::<MessageReactionAdd>(long, |reaction| reaction.emoji.name.as_deref() == Some("👍")).most(2);
    let mut quiet = client.collect::<MessageReactionAdd>(long, |_| true).idle(Duration::from_millis(200));
    for emoji in ["👍", "👎", "👍", "👍"] {
        let reaction = json!({ "user_id": MIA, "channel_id": CHANNEL, "message_id": "70", "emoji": { "id": null, "name": emoji }, "burst": false, "type": 0 });
        bot.gateway.dispatch("MESSAGE_REACTION_ADD", reaction).await;
    }
    assert!(two.next().await.is_some() && two.ended().is_none());
    assert!(two.next().await.is_some());
    assert!(two.next().await.is_none());
    assert_eq!(two.ended(), Some(Ended::Enough));
    for _ in 0..4 {
        assert!(quiet.next().await.is_some());
    }
    assert!(quiet.next().await.is_none());
    assert_eq!(quiet.ended(), Some(Ended::Idle));
    let mut short = client.collect_messages(long, |_| true);
    short.restart(Duration::from_millis(10));
    assert!(short.next().await.is_none());
    assert_eq!(short.ended(), Some(Ended::Time));
    drop((two, quiet, short));
    bot.stop().await;
}

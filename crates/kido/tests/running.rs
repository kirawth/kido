//! What happens around a handler: slow ones, missing answers, time limits and suggestions.

#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

mod support;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kido::client::Ending;
use kido::command::{Remembered, Settled, best_matches};
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;
use tokio::time::sleep;

/// Answers late
#[derive(Command)]
struct Slow {
    /// How
    how: String,
}

impl<S: State> Run<S> for Slow {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        sleep(Duration::from_millis(2200)).await;
        if self.how == "late" {
            ctx.defer_ephemeral().await?;
        }
        let message = CreateMessage::new().content("done");
        ctx.reply(if self.how == "alone" { message.ephemeral() } else { message }).await?;
        Ok(())
    }
}

/// Answers late and says so
#[derive(Command)]
#[command(defer = "never")]
struct Patient;

impl<S: State> Run<S> for Patient {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        sleep(Duration::from_millis(2200)).await;
        ctx.reply("done").await?;
        Ok(())
    }
}

#[derive(Component)]
#[component("slow")]
struct SlowButton;

impl<S: State> Run<S> for SlowButton {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        sleep(Duration::from_millis(2200)).await;
        ctx.update("done").await
    }
}

#[tokio::test]
async fn slow_handlers_show_that_they_are_running() {
    let builder = Client::builder(token()).command::<Slow>().command::<Patient>().component::<SlowButton>();
    let mut bot = start(builder).await;
    let how = |how: &str| json!([{ "name": "how", "type": 3, "value": how }]);
    let id = bot.command("slow", how("open")).await;
    assert_eq!(bot.response(&id).await, json!({ "type": 5 }));
    assert_eq!(bot.discord.rest.take("PATCH", "/messages/@original").await.json()["content"], "done");

    // Everybody would see what replaces "thinking".
    for private in ["alone", "late"] {
        let id = bot.command("slow", how(private)).await;
        assert_eq!(bot.response(&id).await, json!({ "type": 5 }));
        let sent = bot.discord.rest.take("POST", &format!("/token{id}")).await.json();
        assert_eq!((&sent["content"], &sent["flags"]), (&json!("done"), &json!(64)));
        assert_eq!(bot.discord.rest.received("DELETE", &format!("/token{id}/messages/@original")).len(), 1);
    }
    let id = bot.click("slow").await;
    assert_eq!(bot.response(&id).await, json!({ "type": 6 }));
    assert_eq!(bot.discord.rest.take("PATCH", "/messages/@original").await.json()["content"], "done");

    let id = bot.command("patient", json!([])).await;
    assert_eq!(bot.answer(&id).await, "done");
    bot.stop().await;
}

/// Does as told
#[derive(Command)]
#[command(prefix, timeout = 1)]
struct End {
    /// How it ends
    how: String,
}

static AFTER: Mutex<Vec<bool>> = Mutex::new(Vec::new());

impl<S: State> Run<S> for End {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        if self.how == "stop" { ctx.deny("No.").await } else { Ok(Flow::Continue(())) }
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        match self.how.as_str() {
            "fail" => return Err("as told".into()),
            "hang" => sleep(Duration::from_secs(60)).await,
            _ => {}
        }
        ctx.reply("ran").await?;
        Ok(())
    }

    async fn after(_: &BaseContext<S>, result: &kido::Result) {
        AFTER.lock().unwrap().push(result.is_ok());
    }
}

#[tokio::test]
async fn hooks_know_how_a_command_ended() {
    let endings = Arc::new(Mutex::new(Vec::new()));
    let seen = endings.clone();
    let builder = Client::builder(token()).prefix("!").command::<End>().on_finish(move |ctx, finished| {
        seen.lock().unwrap().push((ctx.name().to_owned(), finished.ending));
        async {}
    });
    let mut bot = start(builder).await;
    for (how, answer) in
        [("run", "ran"), ("stop", "No."), ("fail", "Something went wrong."), ("hang", "This took too long.")]
    {
        bot.say(&format!("!end {how}")).await;
        assert!(bot.sent_message().await["content"].as_str().unwrap().starts_with(answer));
    }
    bot.stop().await;
    let expected =
        [Ending::Ran, Ending::Stopped, Ending::Failed, Ending::TimedOut].map(|ending| ("end".to_owned(), ending));
    assert_eq!(*endings.lock().unwrap(), expected);
    assert_eq!(*AFTER.lock().unwrap(), [true, false, false]);
}

static ASKED: AtomicU32 = AtomicU32::new(0);

struct Cities;

impl<S: State> Autocomplete<S> for Cities {
    async fn suggest(_: &AutocompleteContext<S>, input: &str) -> kido::Result<Vec<CommandChoice>> {
        ASKED.fetch_add(1, Ordering::Relaxed);
        let found = best_matches(input, ["Bergen", "Berlin", "New York"], |city| city);
        Ok(found.into_iter().map(|city| CommandChoice::new(city, city)).collect())
    }
}

/// Pick a city
#[derive(Command)]
#[command(middleware = (OwnerOnly, Cooldown<60>))]
struct City {
    /// Which one
    #[option(autocomplete = Settled<Remembered<Cities>, 100>)]
    city: String,
}

impl<S: State> Run<S> for City {
    async fn run(self, ctx: Context<S, (OwnerOnly, Cooldown<60>)>) -> kido::Result {
        ctx.reply(self.city).await?;
        Ok(())
    }
}

fn typed(text: &str) -> Value {
    json!({ "id": "1", "name": "city", "type": 1, "options": [{ "name": "city", "type": 3, "value": text, "focused": true }] })
}

#[tokio::test]
async fn suggestions_are_checked_and_wait_for_the_last_letter() {
    let mut bot = start(Client::builder(token()).command::<City>()).await;
    let id = bot.interaction(4, typed("ber"), member(MIA)).await;
    assert_eq!(bot.response(&id).await, json!({ "type": 8, "data": { "choices": [] } }));
    assert_eq!(ASKED.load(Ordering::Relaxed), 0, "she may not use the command");

    let early = bot.interaction(4, typed("b"), member(OWNER)).await;
    let late = bot.interaction(4, typed("berl"), member(OWNER)).await;
    let berlin = json!({ "type": 8, "data": { "choices": [{ "name": "Berlin", "value": "Berlin" }] } });
    assert_eq!(bot.response(&late).await, berlin);
    assert_eq!(bot.response(&early).await, json!({ "type": 8, "data": { "choices": [] } }));
    let again = bot.interaction(4, typed("berl"), member(OWNER)).await;
    assert_eq!(bot.response(&again).await, berlin);
    assert_eq!(ASKED.load(Ordering::Relaxed), 1);

    // Typing did not use up the cooldown.
    let id = bot.interaction(2, json!({ "id": "1", "name": "city", "type": 1, "options": [{ "name": "city", "type": 3, "value": "Rome" }] }), member(OWNER)).await;
    assert_eq!(bot.answer(&id).await, "Rome");
    bot.stop().await;
}

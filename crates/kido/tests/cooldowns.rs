//! Cooldowns of commands, through a running bot.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kido::cooldown::{Bucket, CooldownStore, InMemoryCooldowns, Limit, Scope};
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;

/// Once in a while for the whole server, but not for the owner, and failures are free.
struct Shared;

impl<S: State> CooldownRule<S> for Shared {
    async fn limit(ctx: &BaseContext<S>) -> kido::Result<Option<Limit>> {
        if ctx.client().owners().contains(&ctx.user().id) {
            return Ok(None);
        }
        Ok(Some(Limit::new(1, Duration::from_secs(60)).scope(Scope::Guild).unless_failed()))
    }
}

/// Play a game
#[derive(Command)]
#[command(prefix, middleware = (CooldownBy<Shared>, Cooldown<60, 3>))]
struct Play {
    /// How often
    #[option(max = 5)]
    times: u32,
}

type Limits = (CooldownBy<Shared>, Cooldown<60, 3>);

impl<S: State> Run<S> for Play {
    async fn check(&self, ctx: &Context<S, Limits>) -> kido::Result<Flow> {
        if self.times == 2 { ctx.deny("Not twice.").await } else { Ok(Flow::Continue(())) }
    }

    async fn run(self, ctx: Context<S, Limits>) -> kido::Result {
        if self.times == 0 {
            return Err("nothing to play".into());
        }
        ctx.reply("played").await?;
        Ok(())
    }
}

fn times(times: u32) -> Value {
    json!([{ "name": "times", "type": 4, "value": times }])
}

#[tokio::test]
async fn only_uses_that_ran_count() {
    let mut bot = start(Client::builder(token()).command::<Play>().prefix("!")).await;
    // Wrong options, a check that stops and a failure do not use up the one try of the server.
    bot.say("!play often").await;
    assert_eq!(bot.sent_message().await["content"], "`times` has to be a whole number.\nUsage: `play <times>`");
    for (times_, answer) in [(2, "Not twice."), (0, "Something went wrong."), (1, "played")] {
        let id = bot.command("play", times(times_)).await;
        assert!(bot.answer(&id).await.starts_with(answer));
    }
    // The server shares its try, so this is refused for somebody else.
    let data = json!({ "id": "1", "name": "play", "type": 1, "options": times(1) });
    let id = bot.interaction(2, data.clone(), member("9")).await;
    assert_eq!(bot.answer(&id).await, "Try again in 60 seconds.");
    // The owner has no limit from the rule, but the other one counts three tries.
    for answer in ["played", "played", "played", "Try again in 60 seconds."] {
        let id = bot.interaction(2, data.clone(), member(OWNER)).await;
        assert_eq!(bot.answer(&id).await, answer);
    }
    bot.stop().await;
}

/// A store that several bots share, or that is broken.
#[derive(Clone, Default)]
struct Store {
    counts: Arc<InMemoryCooldowns>,
    broken: Arc<AtomicBool>,
}

impl CooldownStore for Store {
    async fn take(&self, bucket: &Bucket) -> kido::Result<Option<Duration>> {
        if self.broken.load(Ordering::Relaxed) {
            return Err("gone".into());
        }
        self.counts.take(bucket).await
    }

    async fn give_back(&self, bucket: &Bucket) -> kido::Result {
        self.counts.give_back(bucket).await
    }
}

#[tokio::test]
async fn bots_can_share_a_store_and_survive_without_it() {
    let store = Store::default();
    let bot = || start(Client::builder(token()).command::<Play>().cooldowns(store.clone()));
    let (mut first, mut second) = (bot().await, bot().await);
    let id = first.command("play", times(1)).await;
    assert_eq!(first.answer(&id).await, "played");
    let id = second.command("play", times(1)).await;
    assert_eq!(second.answer(&id).await, "Try again in 60 seconds.");
    store.broken.store(true, Ordering::Relaxed);
    let id = second.command("play", times(1)).await;
    assert_eq!(second.answer(&id).await, "played");
    first.stop().await;
    second.stop().await;
}

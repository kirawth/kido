//! Texts in several languages, and what users have bought.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use kido::cache::{Caching, InMemory, Policy};
use kido::model::Locale;
use kido::prelude::*;
use kido::premium::HasSku;
use kido_test::{Reply, TestDiscord};
use serde_json::json;

kido::languages!(
    /// What the bot says.
    struct Texts("tests/languages", default = "en-US");
);

fn texts(language: &str) -> Texts {
    Texts::best(&[Locale::from(language)])
}

#[test]
fn each_language_has_its_words() {
    assert_eq!(Texts::LANGUAGES, ["de", "en-US", "pl"]);
    assert_eq!(texts("en-GB").hello("Mia"), "Hello, Mia! {}");
    assert_eq!(texts("ja").language(), "en-US");
    let de = texts("de");
    assert_eq!((de.hello("Mia"), de.only_here()), ("Hallo Mia!".into(), "Only in English".into()));
    assert_eq!(de.ticket_closed("Mia", "Help"), "\"Help\" wurde von Mia geschlossen.");
    assert_eq!(texts("en-US").ticket_closed("Mia", 5), "Mia closed \"5\".");
    assert_eq!(texts("en-US").ticket_help("x"), "First line\n  second x\n");
    assert_eq!((de.members(1, "Here"), de.members(0, "Here")), ("ein Mitglied".into(), "0 Mitglieder".into()));
    assert_eq!(texts("en-US").members(2, "Here"), "2 members in Here");
    let pl = texts("pl");
    assert_eq!([1, 3, 5].map(|count| pl.members(count, "")), ["1 osoba", "3 osoby", "5 osób"]);
    assert_eq!(Texts::MISSING[..3], ["de: only_here", "de: ticket.help", "pl: hello"]);
}

/// Say hello
#[derive(Command)]
#[command(prefix)]
struct Hello;

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(Texts::of(&ctx).await.hello(&ctx.user().username)).await?;
        Ok(())
    }
}

/// For those who paid
#[derive(Command)]
#[command(prefix, middleware = HasSku<77>)]
struct Gold;

impl<S: State> Run<S> for Gold {
    async fn run(self, ctx: Context<S, HasSku<77>>) -> kido::Result {
        ctx.reply("gold").await?;
        Ok(())
    }
}

#[tokio::test]
async fn answers_in_the_right_language() {
    let discord = TestDiscord::start().await;
    let bot = |chosen: Option<&'static str>| {
        Client::builder(discord.token())
            .api_url(discord.url())
            .prefix("!")
            .cache(Caching::new(InMemory).keep::<Guild>(Policy::new()))
            .language(move |_| async move { chosen.map(Locale::from) })
            .command::<Hello>()
    };
    let running = bot(None).start().await.unwrap();
    let mia = discord.user("mia");
    mia.say("!hello").await.expect_reply("Hello, mia! {}");
    discord.event("GUILD_UPDATE", json!({ "id": discord.guild_id(), "preferred_locale": "de" })).await;
    mia.say("!hello").await.expect_reply("Hallo mia!");
    drop(running);
    let _running = bot(Some("de")).start().await.unwrap();
    mia.slash("/hello").await.expect_reply("Hallo mia!");
}

#[tokio::test]
async fn premium_is_for_those_who_paid() {
    let discord = TestDiscord::start().await;
    let bot = |unlocked| {
        let bot = Client::builder(discord.token()).api_url(discord.url()).prefix("!").command::<Gold>();
        bot.unlock_premium(unlocked)
    };
    let running = bot(false).start().await.unwrap();
    let mia = discord.user("mia");
    let answer = mia.slash("/gold").await;
    answer.expect_reply("This is a premium feature.");
    let button = &answer.json()["components"][0]["components"][0];
    assert_eq!((&button["style"], &button["sku_id"]), (&json!(6), &json!("77")));

    // A prefix command has to ask.
    let route = format!("/applications/{}/entitlements", running.client().application_id());
    let owned = |ends: &str| json!([{ "id": "1", "sku_id": "77", "application_id": "1", "user_id": mia.id(), "type": 8, "deleted": false, "ends_at": ends }]);
    discord.rest().once("GET", &route, Reply::json(owned("2020-01-01T00:00:00+00:00")));
    discord.rest().always("GET", &route, Reply::json(json!([])));
    mia.say("!gold").await.expect_reply("This is a premium feature.");
    discord.rest().once("GET", &route, Reply::json(owned("2120-01-01T00:00:00+00:00")));
    mia.say("!gold").await.expect_reply("gold");
    drop(running);
    let _running = bot(true).start().await.unwrap();
    mia.slash("/gold").await.expect_reply("gold");
}

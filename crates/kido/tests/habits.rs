//! What happens around a prefix command: edits, private answers, and messages that go away.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::time::Duration;

use kido::client::{ClientBuilder, PrivateAnswers};
use kido::prelude::*;
use kido_test::TestDiscord;

/// Repeat a text
#[derive(Command)]
#[command(prefix)]
struct Echo {
    /// What
    text: String,
}

impl<S: State> Run<S> for Echo {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        for word in self.text.split('|') {
            ctx.reply(word).await?;
        }
        Ok(())
    }
}

/// Tell a secret
#[derive(Command)]
#[command(prefix)]
struct Secret;

impl<S: State> Run<S> for Secret {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let reply = ctx.reply(CreateMessage::new().content("working").ephemeral()).await?;
        reply.edit("the code is 5").await?;
        Ok(())
    }
}

/// Take a while
#[derive(Command)]
#[command(prefix, defer)]
struct Slow;

impl<S: State> Run<S> for Slow {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        tokio::time::sleep(Duration::from_millis(8500)).await;
        ctx.reply("done").await?;
        Ok(())
    }
}

async fn start(
    discord: &TestDiscord,
    set: impl FnOnce(ClientBuilder<()>) -> ClientBuilder<()>,
) -> kido::client::Running<()> {
    let builder = Client::builder(discord.token()).api_url(discord.url()).prefix("!");
    set(builder.plugin(kido::commands![Echo, Secret, Slow])).start().await.unwrap()
}

/// What can be read in the channel, without what users wrote.
fn answers(discord: &TestDiscord) -> Vec<String> {
    let messages = discord.messages("general").into_iter();
    let own = messages.filter(|message| !message["content"].as_str().unwrap().starts_with('!'));
    own.map(|message| message["content"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn edited_commands_change_their_answers() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, |bot| bot.edited_commands(Duration::from_secs(60)).delete_answers()).await;
    let mia = discord.user("mia");

    let command = mia.writes("!ecko a|b|c").await;
    mia.edits(&command, "!echo a|b|c").await;
    discord.eventually("the answers", |discord| answers(discord) == ["a", "b", "c"]).await;
    let ids =
        |discord: &TestDiscord| -> Vec<_> { discord.messages("general").iter().map(|m| m["id"].clone()).collect() };
    let before = ids(&discord);
    mia.edits(&command, "!echo d|e").await;
    discord.eventually("the new answers", |discord| answers(discord) == ["d", "e"]).await;
    assert_eq!(ids(&discord), before[..3]);

    // A preview of a link is also an edit, but the text is the same.
    mia.edits(&command, "!echo d|e").await;
    mia.say("!echo next").await.expect_reply("next");
    assert_eq!(answers(&discord), ["d", "e", "next"]);

    mia.deletes(&command).await;
    discord.eventually("the answers to go", |discord| answers(discord) == ["next"]).await;
    bot.client().stop();
}

#[tokio::test]
async fn private_answers_behind_a_button() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, |bot| bot.private_answers(PrivateAnswers::button())).await;
    let (mia, tom) = (discord.user("mia"), discord.user("tom"));
    let answer = mia.say("!secret").await;
    answer.expect_reply("Only you can see the answer.");
    // The command changes its answer right after that.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let shown = answer.click("Show").await;
    assert!(shown.expect_reply("the code is 5").is_private());
    tom.click(&answer, "Show").await.expect_reply("not for you");
    bot.client().stop();
}

#[tokio::test]
async fn private_answers_as_direct_messages() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, |bot| bot.private_answers(PrivateAnswers::DirectMessage)).await;
    discord.user("mia").writes("!secret").await;
    let code = |discord: &TestDiscord| {
        discord.direct_messages("mia").last().is_some_and(|message| message["content"] == "the code is 5")
    };
    discord.eventually("the message", code).await;
    assert!(answers(&discord).is_empty());
    bot.client().stop();
}

#[tokio::test]
async fn private_answers_for_a_moment() {
    let discord = TestDiscord::start().await;
    let time = PrivateAnswers::DeleteAfter(Duration::from_millis(300));
    let bot = start(&discord, |bot| bot.private_answers(time).remove_command_messages()).await;
    let mia = discord.user("mia");
    mia.say("!secret").await;
    discord.eventually("an empty channel", |discord| discord.messages("general").is_empty()).await;
    // A command that did not run is still there to be corrected.
    mia.say("!echo").await.expect_reply("`text` is missing");
    assert_eq!(discord.messages("general")[0]["content"], "!echo");
    bot.client().stop();
}

#[tokio::test]
async fn only_chosen_bots_are_heard() {
    let discord = TestDiscord::start().await;
    let (good, other) = (discord.user("good").as_bot(), discord.user("other").as_bot());
    let id: u64 = good.id().parse().unwrap();
    let bot = start(&discord, |bot| bot.allow_bots([id])).await;
    other.writes("!echo no").await;
    good.say("!echo yes").await.expect_reply("yes");
    assert_eq!(answers(&discord), ["yes"]);
    bot.client().stop();
}

#[tokio::test]
async fn typing_goes_on_until_the_answer() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, |bot| bot).await;
    discord.user("mia").writes("!slow").await;
    let route = format!("/channels/{}/typing", discord.channel("general"));
    for _ in 0..2 {
        discord.rest().take("POST", &route).await;
    }
    discord.eventually("the answer", |discord| answers(discord) == ["done"]).await;
    bot.client().stop();
}

#[tokio::test]
async fn work_beside_the_handlers_reports_errors() {
    let discord = TestDiscord::start().await;
    let (send, mut names) = tokio::sync::mpsc::unbounded_channel();
    let bot = start(&discord, move |bot| {
        bot.on_error(move |ctx, error| {
            send.send(format!("{}: {error}", ctx.name)).unwrap();
            async {}
        })
    })
    .await;
    bot.client().spawn("prices", async { Err("no answer".into()) });
    assert_eq!(names.recv().await.unwrap(), "prices: no answer");
    bot.client().spawn("forever", std::future::pending());
    let started = std::time::Instant::now();
    bot.client().stop();
    bot.wait().await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
}

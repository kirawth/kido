//! How users write the options of prefix commands, and options that are more than text.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::str::FromStr;
use std::time::Duration;

use kido::command::{CodeBlock, WebAddress};
use kido::prelude::*;
use kido::text::MessageLink;
use kido_test::TestDiscord;

/// Warn somebody
#[derive(Command)]
#[command(prefix)]
struct Warn {
    /// Who
    user: User,
    /// How often
    times: Option<u32>,
    /// Without telling them
    silent: Option<bool>,
    /// Why
    reason: Option<String>,
}

impl<S: State> Run<S> for Warn {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Self { user, times, silent, reason } = self;
        ctx.reply(format!("{} {times:?} {silent:?} {reason:?}", user.username)).await?;
        Ok(())
    }
}

/// Give a role to some people
#[derive(Command)]
#[command(prefix)]
struct Give {
    /// Who
    users: Vec<Member>,
    /// What
    role: Role,
}

impl<S: State> Run<S> for Give {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let names: Vec<_> = self.users.iter().filter_map(|member| Some(&*member.user.as_ref()?.username)).collect();
        ctx.reply(format!("{} for {}", self.role.name, names.join("+"))).await?;
        Ok(())
    }
}

#[derive(TextOption)]
struct Ticket(u32);

impl FromStr for Ticket {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let number = text.strip_prefix("T-").and_then(|text| text.parse().ok());
        number.map(Self).ok_or("has to be a ticket such as `T-15`")
    }
}

/// All kinds
#[derive(Command)]
#[command(prefix)]
struct Kinds {
    /// How long
    time: Duration,
    /// Which
    ticket: Option<Ticket>,
    /// Where
    link: Option<MessageLink>,
    /// Page
    page: Option<WebAddress>,
    /// Code
    code: Option<CodeBlock>,
}

impl<S: State> Run<S> for Kinds {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let link = self.link.map(|link| link.message.get());
        let host = self.page.as_ref().map(WebAddress::host);
        let code = self.code.map(|block| block.code);
        ctx.reply(format!("{:?} {:?} {link:?} {host:?} {code:?}", self.time, self.ticket.map(|ticket| ticket.0)))
            .await?;
        Ok(())
    }
}

/// Delete messages
#[derive(Command)]
#[command(prefix)]
enum Purge {
    Bots(PurgeBots),
}

/// Messages of bots
#[derive(Command)]
#[command(name = "bots", aliases("b"), shortcuts("pb"))]
struct PurgeBots {
    /// How many
    count: u32,
}

impl<S: State> Run<S> for PurgeBots {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(format!("{} deletes {}", ctx.name(), self.count)).await?;
        Ok(())
    }
}

async fn start(discord: &TestDiscord, ask: bool) -> kido::client::Running<()> {
    let builder = Client::builder(discord.token())
        .api_url(discord.url())
        .intents(Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT)
        .prefix("!")
        .plugin(kido::commands![Warn, Give, Kinds, Purge]);
    if ask { builder.ask_missing() } else { builder }.start().await.unwrap()
}

#[tokio::test]
async fn words_find_their_option() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, false).await;
    let mia = discord.user("mia");
    let tom = discord.user("tom");

    mia.say("!warn tom").await.expect_reply("tom None None None");
    // `too` is not a number, so it belongs to the reason.
    mia.say("!warn tom too loud").await.expect_reply("tom None None Some(\"too loud\")");
    mia.say("!warn tom 3 yes too loud").await.expect_reply("tom Some(3) Some(true) Some(\"too loud\")");
    mia.say("!warn --silent --times 2 tom loud").await.expect_reply("tom Some(2) Some(true) Some(\"loud\")");
    mia.say("!warn tom --reason=quiet").await.expect_reply("tom None None Some(\"quiet\")");
    mia.say("!warn tom -- --silent").await.expect_reply("tom None None Some(\"--silent\")");
    mia.say("!warn nobody").await.expect_reply("`user` has to be a user");

    let message = tom.writes("spam").await;
    mia.replies(&message, "!warn spam").await.expect_reply("tom None None Some(\"spam\")");
    bot.client().stop();
}

#[tokio::test]
async fn the_user_picks_if_a_name_is_not_clear() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, false).await;
    let owner = discord.user("owner");
    discord.user("mila");
    discord.user("milo");

    let question = owner.say("!warn mil loud").await;
    question.expect_reply("Which one is `user`?");
    let menu = question.json()["components"][0]["components"][0].clone();
    assert_eq!(menu["options"].as_array().unwrap().len(), 2);
    question.select(menu["custom_id"].as_str().unwrap(), &["milo (@milo)"]).await;
    question.next().await.expect_reply("milo None None Some(\"loud\")");
    bot.client().stop();
}

#[tokio::test]
async fn lists_take_several_values() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, false).await;
    let mia = discord.user("mia");
    let (tom, role) = (discord.user("tom"), discord.role("artist", 0));
    let (tom, own) = (format!("<@{}>", tom.id()), format!("<@{}>", mia.id()));

    mia.say(&format!("!give {own} {tom} <@&{role}>")).await.expect_reply("artist for mia+tom");
    mia.slash(&format!("/give users:{own} {tom} role:artist")).await.expect_reply("artist for mia+tom");
    let wrong = mia.slash(&format!("/give users:{own} bob role:artist")).await;
    assert!(wrong.expect_reply("`users` has to be a user").is_private());
    bot.client().stop();
}

#[tokio::test]
async fn texts_become_values() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, false).await;
    let mia = discord.user("mia");

    let link = "https://discord.com/channels/1/2/3";
    mia.slash(&format!("/kinds time:1h30m ticket:T-7 link:{link} page:https://kido.dev/x code:`a b`"))
        .await
        .expect_reply("5400s Some(7) Some(3) Some(\"kido.dev\") Some(\"a b\")");
    mia.say("!kinds 10m T-7").await.expect_reply("600s Some(7) None None None");
    for line in ["/kinds time:10m ticket:7", "!kinds 10m 7"] {
        let answer = if line.starts_with('/') { mia.slash(line).await } else { mia.say(line).await };
        answer.expect_reply("`ticket` has to be a ticket such as `T-15`");
    }
    mia.slash("/kinds time:soon").await.expect_reply("`time` has to be a time such as `10m`");
    bot.client().stop();
}

#[tokio::test]
async fn subcommands_have_other_names() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, false).await;
    let mia = discord.user("mia");
    for text in ["!purge bots 5", "!purge b 5", "!pb 5"] {
        mia.say(text).await.expect_reply("purge bots deletes 5");
    }
    bot.client().stop();
}

#[tokio::test]
async fn the_bot_asks_for_what_is_missing() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord, true).await;
    let mia = discord.user("mia");
    discord.user("tom");

    let question = mia.say("!warn").await;
    question.expect_reply("`user` is missing. Who");
    let menu = question.json()["components"][0]["components"][0]["custom_id"].as_str().unwrap().to_owned();
    question.select(&menu, &["tom"]).await;
    question.next().await.expect_reply("tom None None None");

    let question = mia.say("!pb").await;
    let form = question.click("count").await;
    form.submit(&[("count", "4")]).await;
    question.next().await.expect_reply("purge bots deletes 4");
    bot.client().stop();
}

#[tokio::test]
async fn other_names_need_a_prefix() {
    /// Play
    #[derive(Command)]
    #[command(aliases("p"))]
    struct Play;
    impl<S: State> Run<S> for Play {
        async fn run(self, _: Context<S>) -> kido::Result {
            Ok(())
        }
    }
    let problem = Client::builder("t").command::<Play>().start().await.err().unwrap().to_string();
    assert!(problem.contains("Add `prefix`"), "{problem}");
}

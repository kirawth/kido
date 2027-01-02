//! Bots against the Discord of `kido-test` that remembers.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::time::Duration;

use kido::dialog::Confirm;
use kido::prelude::*;
use kido_test::TestDiscord;

/// Ban somebody
#[derive(Command)]
#[command(permissions = Permissions::BAN_MEMBERS)]
struct Ban {
    /// Who
    user: Member,
    /// Why
    #[option(max_length = 20)]
    reason: Option<String>,
}

impl<S: State> Run<S> for Ban {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let name = self.user.user.as_ref().map_or("?", |user| &user.username);
        if Confirm::new(format!("Ban {name}?")).ask(&ctx).await? {
            self.user.ban(&ctx).await?;
            ctx.reply(format!("Banned for {}", self.reason.as_deref().unwrap_or("nothing"))).await?;
        }
        Ok(())
    }
}

/// Count
#[derive(Command)]
#[command(prefix)]
enum Count {
    Names(Names),
}

/// Names
#[derive(Command)]
struct Names {
    /// Only with this start
    #[option(autocomplete = Starts)]
    start: String,
    /// How
    order: Option<Order>,
}

#[derive(Choice, Debug)]
enum Order {
    #[choice(name = "A to Z")]
    Up,
    #[choice(name = "Z to A")]
    Down,
}

struct Starts;

impl<S: State> Autocomplete<S> for Starts {
    async fn suggest(_: &AutocompleteContext<S>, input: &str) -> kido::Result<Vec<CommandChoice>> {
        let names = ["mia", "milo", "tom"].into_iter().filter(|name| name.starts_with(input));
        Ok(names.map(|name| CommandChoice::new(name, name)).collect())
    }
}

impl<S: State> Run<S> for Names {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Self { start, order } = self;
        ctx.defer_ephemeral().await?;
        ctx.reply(format!("{start} {order:?}")).await?;
        Ok(())
    }
}

/// Say who you are
#[derive(Command)]
struct Hello;

#[derive(Component)]
#[component("role")]
struct PickRole;

#[derive(Modal)]
#[modal("about", title = "About you")]
struct About {
    /// Your name
    name: String,
    /// Favorite
    favorite: Role,
    /// News
    news: bool,
}

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let embed = Embed::new().title("Hello").description("Pick a role").field("Why", "To be somebody");
        let menu = PickRole.role_select().placeholder("Role");
        ctx.reply(CreateMessage::new().embed(embed).component(ActionRow::new([menu]))).await?;
        Ok(())
    }
}

impl<S: State> Run<S> for PickRole {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        let (Some(member), Some(role)) = (ctx.member(), ctx.values::<RoleId>().pop()) else { return Ok(()) };
        member.add_role(&ctx, role).await?;
        ctx.open(About::form()).await
    }
}

impl<S: State> Run<S> for About {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        ctx.reply(format!("{} likes {} {}", self.name, self.favorite.name, self.news)).await?;
        Ok(())
    }
}

async fn start(discord: &TestDiscord) -> kido::client::Running<()> {
    Client::builder(discord.token())
        .api_url(discord.url())
        .intents(Intents::GUILD_MEMBERS | Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT)
        .prefix("!")
        .command::<Ban>()
        .command::<Count>()
        .command::<Hello>()
        .component::<PickRole>()
        .modal::<About>()
        .start()
        .await
        .unwrap()
}

#[tokio::test]
async fn users_run_commands_and_the_server_remembers() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord).await;
    discord.user("tom");
    let owner = discord.user("owner");

    let question = owner.slash("/ban user:tom reason:too loud").await;
    question.expect_reply("Ban tom?").expect_reply("[Yes] [No]");
    assert!(discord.is_member("tom"));
    question.click("Yes").await.expect_reply("[Yes] off [No] off");
    question.next().await.expect_reply("Banned for too loud");
    assert!(discord.is_banned("tom") && !discord.is_member("tom"));

    // Without the permission, Discord does not even show it.
    let mia = discord.user("mia");
    assert!(!mia.can_see("ban") && owner.can_see("ban"));
    discord.role("mod", 4);
    assert!(mia.clone().with_role("mod").can_see("ban"));

    assert_eq!(mia.types("/count names start:mi").await, ["mia", "milo"]);
    let counted = mia.slash("/count names start:mia order:Z to A").await;
    assert!(counted.expect_reply("mia Some(Down)").is_private());
    assert!(mia.say("!count names tom").await.expect_reply("tom None").json()["message_reference"].is_object());
    bot.client().stop();
}

#[tokio::test]
async fn menus_forms_and_pictures() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord).await;
    let mia = discord.user("mia").in_channel("bots");
    discord.role("artist", 0);

    let hello = mia.slash("/hello").await;
    hello.expect_picture("hello");
    let form = hello.select("Role", &["artist"]).await;
    assert_eq!(discord.roles_of("mia"), ["artist"]);
    form.expect_picture("about");
    form.submit(&[("Your name", "Mia"), ("Favorite", "artist"), ("News", "true")])
        .await
        .expect_reply("Mia likes artist true");
    assert_eq!(discord.messages("bots").len(), 2);
    bot.client().stop();
}

#[tokio::test]
async fn discord_can_fail() {
    let discord = TestDiscord::start().await;
    let bot = start(&discord).await;
    let mia = discord.user("mia");
    mia.slash("/hello").await;

    discord.limit(Duration::from_millis(100));
    mia.slash("/hello").await.expect_reply("Pick a role");
    discord.disconnect().await;
    mia.slash("/hello").await.expect_reply("Pick a role");
    discord.slow_down(Duration::from_millis(300));
    mia.slash("/hello").await.expect_reply("Pick a role");
    bot.client().stop();
}

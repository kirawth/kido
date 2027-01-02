//! Bots against the Discord of `kido-test` that remembers.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::time::Duration;

use kido::dialog::Confirm;
use kido::prelude::*;
use kido_test::TestDiscord;
use serde_json::{Value, json};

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

/// Divide two numbers
#[derive(Command)]
#[command(prefix)]
struct Divide {
    /// The first
    by: String,
}

impl<S: State> Run<S> for Divide {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let by: u32 = self.by.len().try_into()?;
        let result = 100_u32.checked_div(by - 3).ok_or("the word has 3 letters")?;
        ctx.reply(format!("{result} for {}", ctx.user().mention())).await?;
        Ok(())
    }
}

#[tokio::test]
async fn a_bug_is_recorded_and_played_again() {
    let folder = std::env::temp_dir().join(format!("kido-bugs-{}", std::process::id()));
    let bot = |discord: &TestDiscord| {
        Client::builder(discord.token())
            .api_url(discord.url())
            .intents(Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT)
            .prefix("!")
            .command::<Divide>()
    };
    let discord = TestDiscord::start().await;
    let recorder = kido::record::Recorder::on_error(&folder, 100);
    let running = bot(&discord).plugin(recorder).start().await.unwrap();
    let tom = discord.user("tom");
    tom.say("!divide hello").await.expect_reply("50 for <@");
    let failed = tom.slash("/divide by:Tom").await;
    failed.expect_reply("Something went wrong");
    let code = failed.picture().split('`').nth(1).unwrap().to_owned();
    let file = folder.join(format!("{code}.jsonl"));
    let recording = loop {
        // The last event is the command that failed.
        match std::fs::read_to_string(&file) {
            Ok(text) if text.contains("INTERACTION_CREATE") && text.ends_with('\n') => break text,
            _ => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    };
    drop(running);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(!recording.to_lowercase().contains("tom"), "{recording}");

    let discord = TestDiscord::start().await;
    let running = bot(&discord).start().await.unwrap();
    let shown = discord.play(&recording).await;
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[0].contains("50 for <@2000"), "{shown:?}");
    assert!(shown[1].contains("Something went wrong"), "{shown:?}");
    drop(running);
}

/// A request of the page, and the JSON that comes back.
async fn ask(url: &str, method: &str, path: &str, header: &str, body: Value) -> (String, Value) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = url.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let body = body.to_string();
    let head =
        format!("{method} {path} HTTP/1.1\r\nconnection: close\r\ncontent-length: {}\r\n{header}\r\n\r\n", body.len());
    stream.write_all(format!("{head}{body}").as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_owned(), serde_json::from_str(body).unwrap_or_default())
}

#[tokio::test]
async fn a_bot_can_be_tried_in_a_browser() {
    let discord = TestDiscord::start().await;
    let window = discord.window(0).await.unwrap();
    let _running = Client::builder(discord.token())
        .api_url(discord.url())
        .command::<Ban>()
        .command::<Divide>()
        .start()
        .await
        .unwrap();
    discord.connected().await;
    let here = "host: localhost\r\nx-kido-window: 1";
    let tom = discord.user("tom").id;
    let owner = discord.user("owner").id;
    let state = ask(window.url(), "GET", &format!("/state?as={owner}&seen=0"), here, Value::Null).await.1;
    assert_eq!((&state["connected"], &state["me"]), (&json!(true), &json!(owner)));
    let channel = state["channels"][0]["id"].clone();
    let act = async |user: &str, mut what: Value| {
        what["as"] = user.into();
        what["channel"] = channel.clone();
        ask(window.url(), "POST", "/act", here, what).await.1
    };
    let answer = act(&owner, json!({ "do": "slash", "text": "/ban user:tom" })).await;
    assert_eq!(answer, json!({}));
    let state = ask(window.url(), "GET", &format!("/state?as={owner}&seen=0"), here, Value::Null).await.1;
    let question = &state["channels"][0]["messages"][0];
    assert_eq!(question["content"], "Ban tom?");
    let yes = &question["components"][0]["components"][0]["custom_id"];
    act(&owner, json!({ "do": "click", "message": question["id"], "id": yes })).await;
    discord.eventually("the ban", |discord| discord.is_banned("tom")).await;

    // What Discord would not allow is said, and the page goes on.
    let wrong = act(&owner, json!({ "do": "slash", "text": "/divide" })).await;
    assert!(wrong["error"].as_str().unwrap().contains("needs the option `by`"), "{wrong}");
    // Only one user sees this.
    act(&owner, json!({ "do": "slash", "text": "/divide by:Tom" })).await;
    for (user, count) in [(&owner, 1), (&discord.user("mia").id, 0)] {
        let state = ask(window.url(), "GET", &format!("/state?as={user}&seen=0"), here, Value::Null).await.1;
        let messages = state["channels"][0]["messages"].as_array().unwrap().clone();
        let private = messages.iter().filter(|message| message["flags"] == 64).count();
        assert_eq!(private, count, "{messages:?}");
    }
    // Other websites cannot use it.
    for header in ["host: evil.example\r\nx-kido-window: 1", "host: localhost"] {
        let what = json!({ "do": "write", "text": "x", "as": tom, "channel": channel });
        assert!(ask(window.url(), "POST", "/act", header, what).await.0.contains("403"));
    }
}

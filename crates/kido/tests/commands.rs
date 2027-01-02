//! Commands from a gateway event to the REST request that answers it.

mod support;

use kido::cache::{Caching, InMemory, Policy};
use kido::prelude::*;
use kido_test::{FakeDiscord, Reply};
use serde_json::{Value, json};
use support::*;

struct App {
    greeting: &'static str,
}

struct Moderator;

impl Middleware<App> for Moderator {
    type Output = String;

    async fn call(ctx: &BaseContext<App>) -> kido::Result<Flow<String>> {
        if ctx.user().id == UserId::new(666) {
            return Ok(Flow::Stop);
        }
        Ok(Flow::Continue(ctx.user().username.clone()))
    }
}

/// Greet somebody
#[derive(Command)]
#[command(
    middleware = (Moderator, GuildOnly),
    permissions = Permissions::BAN_MEMBERS | Permissions::KICK_MEMBERS,
    contexts(Guild),
    integrations(GuildInstall),
    names("de" = "gruss"),
    prefix,
    aliases("g")
)]
struct Greet {
    /// How often
    #[option(min = 1, max = 3)]
    times: Option<u8>,
    /// Who to greet
    #[option(name = "who", descriptions("de" = "Wen"))]
    user: User,
    /// Which color
    color: Option<Color>,
    /// What else to say
    #[option(max_length = 20)]
    extra: Option<String>,
}

#[derive(Choice, Clone, Debug, PartialEq)]
enum Color {
    DarkRed,
    #[choice(name = "Blue", value = "b", names("de" = "Blau"))]
    Blue,
}

impl Run<App> for Greet {
    async fn run(self, ctx: Context<App, (Moderator, GuildOnly)>) -> kido::Result {
        let (name, guild) = ctx.middleware();
        let color = self.color.map(|color| color.value());
        ctx.reply(format!(
            "{} {} from {name} in {guild}: {:?} {color:?} {:?}",
            ctx.state().greeting,
            self.user.username,
            self.times,
            self.extra
        ))
        .await?;
        Ok(())
    }
}

fn bot() -> kido::client::ClientBuilder<App> {
    Client::builder(token()).state(App { greeting: "Hi" })
}

fn resolved() -> Value {
    json!({ "users": { "9": user("9") } })
}

#[tokio::test]
async fn a_command_runs_with_middleware_state_and_options() {
    let mut bot = start(bot().command::<Greet>()).await;
    let options = json!([
        { "name": "who", "type": 6, "value": "9" },
        { "name": "times", "type": 4, "value": 2 },
        { "name": "color", "type": 3, "value": "b" },
    ]);
    let data = json!({ "id": "1", "name": "greet", "type": 1, "options": options, "resolved": resolved() });
    let id = bot.interaction(2, data.clone(), member(MIA)).await;
    assert_eq!(bot.answer(&id).await, "Hi user9 from user8 in 50: Some(2) Some(\"b\") None");

    // The middleware stops this one, so nothing is sent.
    bot.interaction(2, data, member("666")).await;
    bot.quiet("POST", "/callback").await;
    bot.stop().await;
}

#[tokio::test]
async fn registers_what_the_struct_says() {
    let bot = start(bot().command::<Greet>()).await;
    let commands = bot.discord.rest.take("PUT", "/commands").await.json();
    assert_eq!(
        commands,
        json!([{
            "type": 1, "name": "greet", "name_localizations": { "de": "gruss" }, "description": "Greet somebody",
            "default_member_permissions": "6", "contexts": [0], "integration_types": [0], "nsfw": false,
            "options": [
                { "type": 6, "name": "who", "description": "Who to greet", "description_localizations": { "de": "Wen" },
                  "required": true },
                { "type": 4, "name": "times", "description": "How often", "min_value": 1, "max_value": 3 },
                { "type": 3, "name": "color", "description": "Which color", "choices": [
                    { "name": "Dark Red", "value": "DarkRed" },
                    { "name": "Blue", "name_localizations": { "de": "Blau" }, "value": "b" },
                ] },
                { "type": 3, "name": "extra", "description": "What else to say", "max_length": 20 },
            ],
        }])
    );
    bot.stop().await;
}

#[tokio::test]
async fn skips_the_upload_when_nothing_changed() {
    let first = start(bot().command::<Greet>()).await;
    let mut commands = first.discord.rest.take("PUT", "/commands").await.json();
    first.stop().await;

    // What Discord returns has IDs and defaults added.
    commands[0]["id"] = "123".into();
    commands[0]["version"] = "1".into();
    commands[0]["application_id"] = kido_test::APPLICATION_ID.to_string().into();
    commands[0]["nsfw"] = false.into();
    commands[0]["options"][1]["required"] = false.into();
    commands[0]["options"][1]["name_localizations"] = Value::Null;
    let route = format!("/applications/{}/commands", kido_test::APPLICATION_ID);
    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &route, Reply::json(commands.clone()));
    let bot_again = start_with(discord, bot().command::<Greet>()).await;
    assert!(bot_again.discord.rest.received("PUT", "/commands").is_empty());
    bot_again.stop().await;

    commands[0]["description"] = "Old".into();
    let discord = FakeDiscord::start().await;
    discord.rest.always("GET", &route, Reply::json(commands));
    let changed = start_with(discord, bot().command::<Greet>()).await;
    assert_eq!(changed.discord.rest.received("PUT", "/commands").len(), 1);
    changed.stop().await;
}

/// Manage tickets
#[derive(Command)]
#[command(name = "ticket", permissions = Permissions::MANAGE_GUILD)]
enum Ticket {
    Open(Open),
    Notes(Notes),
}

/// Open a ticket
#[derive(Command)]
struct Open {
    /// Where
    #[option(autocomplete = Cities)]
    city: String,
}

/// Notes on a ticket
#[derive(Command)]
enum Notes {
    Add(AddNote),
}

/// Add a note
#[derive(Command)]
#[command(name = "add", middleware = Moderator)]
struct AddNote {
    /// The note
    text: String,
}

struct Cities;

impl Autocomplete<App> for Cities {
    async fn suggest(ctx: &AutocompleteContext<App>, input: &str) -> kido::Result<Vec<CommandChoice>> {
        assert_eq!(ctx.name(), "ticket open");
        Ok(vec![CommandChoice::new(format!("{input}lo"), format!("{input}lo"))])
    }
}

impl Run<App> for Open {
    async fn run(self, ctx: Context<App>) -> kido::Result {
        ctx.reply(self.city).await?;
        Ok(())
    }
}

impl Run<App> for AddNote {
    async fn run(self, ctx: Context<App, Moderator>) -> kido::Result {
        ctx.reply(format!("{}: {} ({})", ctx.middleware(), self.text, ctx.name())).await?;
        Ok(())
    }
}

#[tokio::test]
async fn subcommands_and_groups_reach_their_handlers() {
    let mut bot = start(bot().command::<Ticket>()).await;
    let commands = bot.discord.rest.take("PUT", "/commands").await.json();
    assert_eq!(commands[0]["options"][0]["type"], 1);
    assert_eq!(commands[0]["options"][1]["type"], 2);
    assert_eq!(commands[0]["options"][1]["options"][0]["options"][0]["name"], "text");

    let id = bot
        .command(
            "ticket",
            json!([{ "name": "notes", "type": 2, "options": [
                { "name": "add", "type": 1, "options": [{ "name": "text", "type": 3, "value": "hi" }] },
            ] }]),
        )
        .await;
    assert_eq!(bot.answer(&id).await, "user8: hi (ticket notes add)");

    let options = json!([{ "name": "open", "type": 1, "options": [{ "name": "city", "type": 3, "value": "Os", "focused": true }] }]);
    let id =
        bot.interaction(4, json!({ "id": "1", "name": "ticket", "type": 1, "options": options }), member(MIA)).await;
    let response = bot.response(&id).await;
    assert_eq!(response, json!({ "type": 8, "data": { "choices": [{ "name": "Oslo", "value": "Oslo" }] } }));
    bot.stop().await;
}

#[derive(Command)]
#[command(name = "Report message")]
struct ReportMessage(Message);

impl<S: State> Run<S> for ReportMessage {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(CreateMessage::new().content(self.0.content).ephemeral()).await?;
        Ok(())
    }
}

#[derive(Command)]
#[command(name = "launch", entry_point)]
struct Launch;

impl<S: State> Run<S> for Launch {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let launched = ctx.launch_activity().await?;
        ctx.reply(launched.id).await?;
        Ok(())
    }
}

#[tokio::test]
async fn context_menus_and_the_entry_point_work() {
    let mut bot = start(Client::builder(token()).command::<ReportMessage>().command::<Launch>()).await;
    let mut commands = bot.discord.rest.take("PUT", "/commands").await.json();
    commands.as_array_mut().unwrap().sort_by_key(|command| command["type"].as_u64());
    assert_eq!(
        commands,
        json!([
            { "type": 3, "name": "Report message", "description": "", "nsfw": false },
            { "type": 4, "name": "launch", "description": "", "handler": 1, "nsfw": false },
        ])
    );

    let resolved = json!({ "messages": { "70": message("70", MIA, "bad words") } });
    let data = json!({ "id": "1", "name": "Report message", "type": 3, "target_id": "70", "resolved": resolved });
    let id = bot.interaction(2, data, member(MIA)).await;
    let response = bot.response(&id).await;
    assert_eq!((&response["data"]["content"], &response["data"]["flags"]), (&json!("bad words"), &json!(64)));

    let launched = json!({ "resource": { "type": 12, "activity_instance": { "id": "i-1-gc-60" } } });
    bot.discord.rest.once("POST", "/interactions/1002/token1002/callback", kido_test::Reply::json(launched));
    let id = bot.interaction(2, json!({ "id": "2", "name": "launch", "type": 4 }), member(MIA)).await;
    assert_eq!(bot.response(&id).await, json!({ "type": 12 }));
    let follow_up = bot.discord.rest.take("POST", &format!("/token{id}")).await;
    assert_eq!(follow_up.json()["content"], "i-1-gc-60");
    bot.stop().await;
}

/// Take a while
#[derive(Command)]
#[command(defer = "ephemeral")]
struct Slow;

impl<S: State> Run<S> for Slow {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("first").await?;
        let second = ctx.reply("second").await?;
        second.edit("second, changed").await?;
        second.delete().await?;
        Ok(())
    }
}

#[tokio::test]
async fn reply_picks_respond_edit_or_follow_up() {
    let mut bot = start(Client::builder(token()).command::<Slow>()).await;
    let id = bot.command("slow", json!([])).await;
    assert_eq!(bot.response(&id).await, json!({ "type": 5, "data": { "flags": 64 } }));
    let webhook = format!("/webhooks/{}/token{id}", kido_test::APPLICATION_ID);
    let edit = bot.discord.rest.take("PATCH", &format!("{webhook}/messages/@original")).await;
    assert_eq!(edit.json()["content"], "first");
    let follow_up = bot.discord.rest.take("POST", &webhook).await;
    assert_eq!((follow_up.json()["content"].as_str(), follow_up.query.as_str()), (Some("second"), "wait=true"));
    assert_eq!(
        bot.discord.rest.take("PATCH", &format!("{webhook}/messages/1")).await.json()["content"],
        "second, changed"
    );
    bot.discord.rest.take("DELETE", &format!("{webhook}/messages/1")).await;
    bot.stop().await;
}

/// A guild where the sender of `Bot::say` has these permissions.
async fn guild_with(permissions: &str) -> FakeDiscord {
    let discord = FakeDiscord::start().await;
    let route = format!("/channels/{CHANNEL}/permissions/member/{MIA}");
    discord.rest.always("GET", &route, Reply::json(json!({ "permissions": permissions })));
    discord.rest.always("GET", "/guilds/50/members/9", Reply::json(member("9")));
    discord
}

#[tokio::test]
async fn prefix_commands_use_the_same_struct() {
    let discord = guild_with("6").await;
    discord.rest.always("GET", "/guilds/50/members/search", Reply::json(json!([])));
    let mut bot = start_with(discord, bot().command::<Greet>().prefix("!")).await;
    // Required options come first, as in Discord.
    bot.say("!g <@9> 2 \"dark red\" and more words").await;
    let sent = bot.sent_message().await;
    assert_eq!(sent["content"], "Hi user9 from user8 in 50: Some(2) Some(\"DarkRed\") Some(\"and more words\")");
    assert_eq!(sent["message_reference"]["message_id"], "1001");

    for (text, answer) in [
        ("!greet", "`who` is missing.\nUsage: `greet <who> [times] [color] [extra]`"),
        ("!greet mia", "`who` has to be a user.\nUsage: `greet <who> [times] [color] [extra]`"),
        ("!greet 9 7", "`times` has to be at most 3.\nUsage: `greet <who> [times] [color] [extra]`"),
    ] {
        bot.say(text).await;
        assert_eq!(bot.sent_message().await["content"], answer);
    }
    for text in ["greet <@9>", "!unknown", "! ", "!"] {
        bot.say(text).await;
    }
    bot.quiet("POST", "/messages").await;
    bot.stop().await;
}

#[tokio::test]
async fn prefix_commands_check_permissions_and_place() {
    let mut denied = start_with(guild_with("2").await, bot().command::<Greet>().prefix("!")).await;
    denied.say("!greet <@9>").await;
    assert_eq!(denied.sent_message().await["content"], "You need these permissions: ban members.");
    // The command is limited to guilds.
    denied.gateway.dispatch("MESSAGE_CREATE", message("5", MIA, "!greet <@9>")).await;
    assert_eq!(denied.sent_message().await["content"], "This command cannot be used here.");
    denied.stop().await;

    let mut elsewhere = start_with(guild_with("6").await, bot().guild_command::<Greet>(51).prefix("!")).await;
    elsewhere.say("!greet <@9>").await;
    elsewhere.quiet("POST", "/messages").await;
    elsewhere.stop().await;
}

/// Look at a channel
#[derive(Command)]
#[command(prefix)]
struct Look {
    /// Which one
    at: Channel,
}

impl<S: State> Run<S> for Look {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(self.at.name.unwrap_or_default()).await?;
        Ok(())
    }
}

#[tokio::test]
async fn prefix_commands_only_find_channels_the_user_can_see() {
    let discord = guild_with("0").await;
    // An ID, a kind, and what the user may do there: see it, or also manage threads.
    for (id, kind, permissions) in
        [("60", 0, "0"), ("61", 0, "1024"), ("62", 0, "0"), ("63", 12, "1024"), ("64", 12, "17179870208")]
    {
        let channel = json!({ "id": id, "type": kind, "name": format!("name{id}"), "guild_id": GUILD });
        discord.rest.always("GET", &format!("/channels/{id}"), Reply::json(channel));
        let route = format!("/channels/{id}/permissions/member/{MIA}");
        discord.rest.always("GET", &route, Reply::json(json!({ "permissions": permissions })));
    }
    let mut bot = start_with(discord, Client::builder(token()).command::<Look>().prefix("!")).await;
    for (id, answer) in [
        ("60", "name60"),
        ("61", "name61"),
        ("62", "`at` was not found.\nUsage: `look <at>`"),
        ("63", "`at` was not found.\nUsage: `look <at>`"),
        ("64", "name64"),
    ] {
        bot.say(&format!("!look <#{id}>")).await;
        assert_eq!(bot.sent_message().await["content"], answer, "{id}");
    }
    bot.stop().await;
}

/// Show what was found
#[derive(Command)]
#[command(prefix)]
struct Find {
    /// A user
    user: Mentionable,
    /// A role
    role: Option<Role>,
    /// A channel
    channel: Option<Channel>,
}

impl<S: State> Run<S> for Find {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Mentionable::User(user, member) = self.user else { return Ok(()) };
        let nick = member.and_then(|member| member.nick);
        let (role, channel) = (self.role.map(|role| role.name), self.channel.and_then(|channel| channel.name));
        ctx.reply(format!("{} {nick:?} {role:?} {channel:?}", user.username)).await?;
        Ok(())
    }
}

#[tokio::test]
async fn prefix_commands_use_what_is_already_there() {
    let cache =
        Caching::new(InMemory).keep::<Member>(Policy::new()).keep::<Role>(Policy::new()).keep::<Channel>(Policy::new());
    let mut bot = start(Client::builder(token()).command::<Find>().prefix("!").cache(cache)).await;
    bot.gateway
        .dispatch(
            "GUILD_CREATE",
            json!({
                "id": GUILD, "roles": [{ "id": GUILD, "name": "everyone" }, { "id": "20", "name": "helper" }],
                "channels": [{ "id": CHANNEL, "type": 0, "name": "general" }],
                "members": [{ "user": user("10"), "nick": "Cached", "roles": [] }],
            }),
        )
        .await;
    bot.say("!find <@10> <@&20> <#60>").await;
    assert_eq!(bot.sent_message().await["content"], "user10 Some(\"Cached\") Some(\"helper\") Some(\"general\")");

    // Nobody knew this one, but Discord sends the member along with the mention.
    let mut mention = message("5", MIA, "!find <@11>");
    mention["guild_id"] = GUILD.into();
    mention["member"] = json!({ "roles": [] });
    mention["mentions"] = json!([{ "id": "11", "username": "ben", "member": { "nick": "Ben", "roles": [] } }]);
    bot.gateway.dispatch("MESSAGE_CREATE", mention).await;
    assert_eq!(bot.sent_message().await["content"], "ben Some(\"Ben\") None None");
    // And the sender comes with every message.
    bot.say(&format!("!find <@{MIA}>")).await;
    assert_eq!(bot.sent_message().await["content"], "user8 None None None");
    for route in ["/members/10", "/members/11", "/members/8", "/roles/20", "/channels/60"] {
        bot.quiet("GET", route).await;
    }
    bot.stop().await;
}

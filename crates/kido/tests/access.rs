//! What members may do, and who gets to run a command.

mod support;

use kido::cache::{Caching, InMemory};
use kido::prelude::*;
use kido::switches::{Place, Switches};
use kido_test::Reply;
use serde_json::{Value, json};
use support::*;

const VIEW: u64 = Permissions::VIEW_CHANNEL.bits();
const SEND: u64 = Permissions::SEND_MESSAGES.bits();
const KICK: u64 = Permissions::KICK_MEMBERS.bits();

/// Show permissions
#[derive(Command)]
#[command(prefix, nsfw, permissions = Permissions::KICK_MEMBERS)]
struct Mine;

impl<S: State> Run<S> for Mine {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let (user, bot) = (ctx.permissions().await?.bits(), ctx.bot_permissions().await?.bits());
        ctx.reply(format!("{user} {bot}")).await?;
        Ok(())
    }
}

fn guild(bot: &str) -> Value {
    let overwrite = |id: &str, kind: u8, allow: u64, deny: u64| json!({ "id": id, "type": kind, "allow": allow.to_string(), "deny": deny.to_string() });
    json!({
        "id": GUILD, "owner_id": OWNER,
        "roles": [
            { "id": GUILD, "name": "everyone", "permissions": (VIEW | SEND).to_string() },
            { "id": "20", "name": "helper", "permissions": KICK.to_string() },
            { "id": "21", "name": "admin", "permissions": Permissions::ADMINISTRATOR.bits().to_string() },
        ],
        "channels": [
            { "id": CHANNEL, "type": 0, "nsfw": true, "permission_overwrites": [overwrite(GUILD, 0, 0, SEND)] },
            { "id": "61", "type": 0, "permission_overwrites": [overwrite(MIA, 1, SEND, VIEW)] },
        ],
        "threads": [
            { "id": "62", "type": 11, "parent_id": CHANNEL },
            { "id": "63", "type": 12, "parent_id": CHANNEL },
        ],
        "members": [{ "user": user(bot), "roles": ["21"] }, { "user": user("9"), "roles": [] }],
    })
}

/// A message by Mia, who has the role that may kick.
#[allow(clippy::indexing_slicing, reason = "a failure here is a failed test")]
fn said(id: &str, channel: &str, member: Value) -> Value {
    let mut message = message(id, MIA, "!mine");
    message["guild_id"] = GUILD.into();
    message["channel_id"] = channel.into();
    message["member"] = member;
    message
}

#[tokio::test]
async fn kept_permissions_need_no_requests() {
    let caching = Caching::new(InMemory).keep_permissions();
    let mut bot = start(Client::builder(token()).command::<Mine>().prefix("!").cache(caching)).await;
    let client = bot.running.client().clone();
    bot.gateway.dispatch("GUILD_CREATE", guild(&client.user_id().to_string())).await;

    // In a channel and in a thread of it, which follows the settings of the channel.
    for channel in [CHANNEL, "62"] {
        bot.gateway.dispatch("MESSAGE_CREATE", said("5", channel, json!({ "roles": ["20"] }))).await;
        let sent = bot.discord.rest.take("POST", &format!("/channels/{channel}/messages")).await.json();
        assert_eq!(sent["content"], format!("{} {}", VIEW | KICK, u64::MAX));
    }
    // Members in a timeout can only look.
    let timed_out = json!({ "roles": ["20"], "communication_disabled_until": "2999-01-01T00:00:00+00:00" });
    bot.gateway.dispatch("MESSAGE_CREATE", said("6", CHANNEL, timed_out)).await;
    assert_eq!(bot.sent_message().await["content"], "You need these permissions: kick members.");
    // The other channel is not age-restricted.
    bot.gateway.dispatch("MESSAGE_CREATE", said("7", "61", json!({ "roles": ["21"] }))).await;
    let sent = bot.discord.rest.take("POST", "/channels/61/messages").await.json();
    assert_eq!(sent["content"], "This command only works in age-restricted channels.");

    let (guild, owner) = (GuildId::new(50), OWNER.parse().unwrap());
    assert_eq!(client.permissions(guild, ChannelId::new(61), owner).await.unwrap().bits(), u64::MAX);

    bot.quiet("GET", "/channels/60").await;
    bot.quiet("GET", "/channels/61").await;
    for (channel, user) in [(CHANNEL, MIA), ("61", MIA), ("62", MIA), (CHANNEL, &client.user_id().to_string())] {
        bot.quiet("GET", &format!("/channels/{channel}/permissions/member/{user}")).await;
    }

    // Other members are not kept, and nobody knows who is in a private thread. Discord does.
    for (channel, user) in [("60", "9"), ("63", &*client.user_id().to_string())] {
        let route = format!("/channels/{channel}/permissions/member/{user}");
        bot.discord.rest.always("GET", &route, Reply::json(json!({ "permissions": "5" })));
        let asked = client.permissions(guild, channel.parse().unwrap(), user.parse().unwrap()).await.unwrap();
        // The bot is an administrator, for whom private threads make no difference.
        assert_eq!(asked.bits(), if channel == "63" { u64::MAX } else { 5 });
    }
    bot.stop().await;
}

#[tokio::test]
async fn changes_of_roles_channels_and_the_bot_arrive() {
    let caching = Caching::new(InMemory).keep_permissions();
    let mut bot = start(Client::builder(token()).command::<Mine>().prefix("!").cache(caching)).await;
    let me = bot.running.client().user_id().to_string();
    bot.gateway.dispatch("GUILD_CREATE", guild(&me)).await;
    let role = json!({ "id": "20", "name": "helper", "permissions": (KICK | 1).to_string() });
    bot.gateway.dispatch("GUILD_ROLE_UPDATE", json!({ "guild_id": GUILD, "role": role })).await;
    bot.gateway.dispatch("CHANNEL_UPDATE", json!({ "id": CHANNEL, "type": 0, "guild_id": GUILD, "nsfw": true })).await;
    bot.gateway
        .dispatch(
            "GUILD_MEMBER_UPDATE",
            json!({ "guild_id": GUILD, "user": user(&me), "roles": [], "joined_at": null }),
        )
        .await;
    bot.gateway.dispatch("MESSAGE_CREATE", said("5", CHANNEL, json!({ "roles": ["20"] }))).await;
    assert_eq!(bot.sent_message().await["content"], format!("{} {}", VIEW | SEND | KICK | 1, VIEW | SEND));
    bot.stop().await;
}

struct NoTrouble;

impl<S: State> Middleware<S> for NoTrouble {
    type Output = String;

    async fn call(ctx: &BaseContext<S>) -> kido::Result<Flow<String>> {
        if ctx.command_message().is_some_and(|message| message.content.contains("trouble")) {
            return ctx.deny("No trouble.").await;
        }
        Ok(Flow::Continue(ctx.name().to_owned()))
    }
}

/// Moderate
#[derive(Command)]
#[command(name = "mod", prefix, middleware = NoTrouble)]
enum Moderate {
    Warn(Warn),
}

/// Warn somebody
#[derive(Command)]
#[command(middleware = (NoTrouble, GuildOnly), defer)]
struct Warn {
    /// Who
    user: User,
    /// Why
    reason: Option<String>,
}

impl<S: State> Run<S> for Warn {
    async fn check(&self, ctx: &Context<S, (NoTrouble, GuildOnly)>) -> kido::Result<Flow> {
        if self.user.id == ctx.user().id {
            return ctx.deny("Not yourself.").await;
        }
        Ok(Flow::Continue(()))
    }

    async fn run(self, ctx: Context<S, (NoTrouble, GuildOnly)>) -> kido::Result {
        let (name, guild) = ctx.middleware();
        let reason = self.reason.unwrap_or_default();
        ctx.reply(format!("{name} in {guild}: {} {reason}", self.user.username)).await?;
        Ok(())
    }
}

#[tokio::test]
async fn checks_come_before_lookups() {
    let mut bot = start(Client::builder(token()).command::<Moderate>().prefix("!")).await;
    bot.discord.rest.always("GET", "/guilds/50/members/9", Reply::json(member("9")));

    bot.say("!mod warn <@9> trouble").await;
    assert_eq!(bot.sent_message().await["content"], "No trouble.");
    bot.say("!mod").await;
    assert_eq!(bot.sent_message().await["content"], "Use one of these: `mod warn`.");
    bot.quiet("GET", "/members/9").await;
    bot.quiet("POST", "/typing").await;

    bot.say("!mod WARN <@9> spam").await;
    assert_eq!(bot.sent_message().await["content"], "mod warn in 50: user9 spam");
    bot.discord.rest.take("POST", "/typing").await;
    bot.say(&format!("!mod warn <@{MIA}>")).await;
    assert_eq!(bot.sent_message().await["content"], "Not yourself.");

    // The same as a slash command.
    let warn = |id: &str| {
        let options = json!([{ "name": "warn", "type": 1, "options": [{ "name": "user", "type": 6, "value": id }] }]);
        json!({ "id": "1", "name": "mod", "type": 1, "options": options, "resolved": { "users": { id: user(id) } } })
    };
    for (who, answer) in [("9", "mod warn in 50: user9 "), (MIA, "Not yourself.")] {
        let id = bot.interaction(2, warn(who), member(MIA)).await;
        assert_eq!(bot.response(&id).await["type"], 5);
        let edit = bot.discord.rest.take("PATCH", &format!("/token{id}/messages/@original")).await;
        assert_eq!(edit.json()["content"], answer);
    }
    bot.stop().await;
}

/// Look at a page
#[derive(Component)]
#[component("page:{page}", bot_permissions = Permissions::MANAGE_MESSAGES)]
struct Page {
    page: u32,
}

impl<S: State> Run<S> for Page {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.reply(self.page.to_string()).await?;
        Ok(())
    }
}

#[tokio::test]
async fn one_hook_words_every_refusal() {
    let mut bot = start(Client::builder(token()).command::<Moderate>().component::<Page>().prefix("!").on_denied(
        async |ctx, denied| {
            let text = match &denied {
                Denied::Custom(reason) => format!("Nein: {reason}"),
                Denied::BadOption { option, usage, .. } => format!("{option} fehlt: {usage}"),
                Denied::Expired => "Zu alt".to_owned(),
                other => other.to_string(),
            };
            ctx.reply(text).await?;
            Ok(())
        },
    ))
    .await;
    bot.say("!mod warn <@9> trouble").await;
    assert_eq!(bot.sent_message().await["content"], "Nein: No trouble.");
    bot.say("!mod warn").await;
    assert_eq!(bot.sent_message().await["content"], "user fehlt: mod warn <user> [reason]");
    let id = bot.click("page:many").await;
    assert_eq!(bot.answer(&id).await, "Zu alt");
    bot.stop().await;
}

/// Clean up
#[derive(Command)]
#[command(prefix)]
enum Clean {
    Messages(CleanMessages),
}

/// Delete messages
#[derive(Command)]
#[command(name = "messages", bot_permissions = Permissions::MANAGE_MESSAGES | Permissions::READ_MESSAGE_HISTORY)]
struct CleanMessages;

impl<S: State> Run<S> for CleanMessages {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("clean").await?;
        Ok(())
    }
}

#[tokio::test]
async fn the_bot_needs_its_own_permissions() {
    let history = Permissions::READ_MESSAGE_HISTORY.bits().to_string();
    let both = (Permissions::READ_MESSAGE_HISTORY | Permissions::MANAGE_MESSAGES).bits().to_string();
    let mut bot = start(Client::builder(token()).command::<Clean>().component::<Page>().prefix("!")).await;
    let me = bot.running.client().user_id();
    for (permissions, clean, page) in [
        (&history, "I need these permissions: manage messages.", "I need these permissions: manage messages."),
        (&both, "clean", "5"),
    ] {
        let route = format!("/channels/{CHANNEL}/permissions/member/{me}");
        bot.discord.rest.always("GET", &route, Reply::json(json!({ "permissions": permissions })));
        bot.app_permissions = permissions.clone();
        bot.say("!clean messages").await;
        assert_eq!(bot.sent_message().await["content"], clean);
        let id = bot.command("clean", json!([{ "name": "messages", "type": 1 }])).await;
        assert_eq!(bot.answer(&id).await, clean);
        let id = bot.click("page:5").await;
        assert_eq!(bot.answer(&id).await, page);
    }
    bot.stop().await;
}

#[tokio::test]
async fn commands_can_be_switched_off() {
    let switches = Switches::in_memory();
    let bot = Client::builder(token()).command::<Clean>().command::<Moderate>().prefix("!").plugin(switches.clone());
    // A hook of the bot itself, next to the plugin.
    let bot = bot.command_switch(async |ctx| Ok(ctx.command().is_none_or(|command| command.name != "mod warn")));
    let mut bot = start(bot).await;
    let (everywhere, guild) = (Place::Everywhere, Place::Guild(GuildId::new(50)));
    let (channel, elsewhere) = (Place::Channel(ChannelId::new(60)), Place::Channel(ChannelId::new(61)));
    let off = "This command is switched off here.";

    bot.say("!mod warn <@9>").await;
    assert_eq!(bot.sent_message().await["content"], off);
    bot.quiet("GET", "/members/9").await;

    let use_it = json!([{ "name": "messages", "type": 1 }]);
    for (command, place, answer) in [
        ("clean", everywhere, off),
        ("clean", guild, off),
        ("clean messages", channel, off),
        ("clean", elsewhere, "clean"),
        ("messages", guild, "clean"),
    ] {
        switches.turn_off(command, place).await.unwrap();
        let id = bot.command("clean", use_it.clone()).await;
        assert_eq!(bot.answer(&id).await, answer, "{command} {place:?}");
        switches.turn_on(command, place).await.unwrap();
    }
    let id = bot.command("clean", use_it).await;
    assert_eq!(bot.answer(&id).await, "clean");

    switches.turn_off("b", guild).await.unwrap();
    switches.turn_off("a", guild).await.unwrap();
    assert_eq!(bot.running.client().extension::<Switches>().unwrap().off_in(guild).await.unwrap(), ["a", "b"]);
    bot.stop().await;
}

/// Kick a member
#[derive(Command)]
#[command(prefix)]
struct Kick {
    /// Who
    member: Member,
}

impl<S: State> Run<S> for Kick {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        let target = self.member.user.as_ref().map(|user| user.id).unwrap_or_default();
        if !ctx.can_moderate(target).await? {
            return ctx.deny("They are above you.").await;
        }
        if !ctx.bot_can_moderate(target).await? {
            return ctx.deny("They are above me.").await;
        }
        Ok(Flow::Continue(()))
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("kicked").await?;
        Ok(())
    }
}

/// Roles 20 and 21 are at the same height, 22 is above them and 23 below.
fn ranks(me: &str) -> Value {
    let role = |id: &str, position: i32| json!({ "id": id, "name": id, "permissions": "0", "position": position });
    json!({
        "id": GUILD, "owner_id": OWNER, "members": [{ "user": user(me), "roles": ["21", "23"] }],
        "roles": [role(GUILD, 0), role("20", 5), role("21", 5), role("22", 7), role("23", 1)],
    })
}

#[tokio::test]
async fn roles_decide_who_may_act_on_whom() {
    let member = |id: &str, roles: &[&str]| json!({ "user": user(id), "roles": roles, "permissions": "0" });
    for cached in [true, false] {
        let mut builder = Client::builder(token()).command::<Kick>();
        if cached {
            builder = builder.cache(Caching::new(InMemory).keep_permissions());
        }
        let mut bot = start(builder).await;
        let client = bot.running.client().clone();
        let me = client.user_id().to_string();
        bot.gateway.dispatch("GUILD_CREATE", ranks(&me)).await;
        bot.discord.rest.always("GET", "/guilds/50", Reply::json(ranks(&me)));
        bot.discord.rest.always("GET", &format!("/guilds/50/members/{me}"), Reply::json(member(&me, &["21", "23"])));
        for (by, by_roles, target, target_roles, answer) in [
            (MIA, &["22"][..], "9", &["23"][..], "kicked"),
            (MIA, &["22"], "9", &[], "kicked"),
            (MIA, &["20"], "9", &["21"], "They are above me."),
            (MIA, &["21"], "9", &["20"], "They are above you."),
            (MIA, &["23"], "9", &["23"], "They are above you."),
            (MIA, &[], "9", &[], "They are above you."),
            (MIA, &["22"], MIA, &["22"], "They are above you."),
            (MIA, &["22"], OWNER, &[], "They are above you."),
            (OWNER, &[], "9", &["22"], "They are above me."),
            (OWNER, &[], "9", &["23"], "kicked"),
        ] {
            let resolved = json!({
                "users": { target: user(target) }, "members": { target: { "roles": target_roles } },
            });
            let options = json!([{ "name": "member", "type": 6, "value": target }]);
            let data = json!({ "id": "1", "name": "kick", "type": 1, "options": options, "resolved": resolved });
            let id = bot.interaction(2, data, member(by, by_roles)).await;
            assert_eq!(bot.answer(&id).await, answer, "{by} {by_roles:?} {target} {target_roles:?}");
        }
        if cached {
            bot.quiet("GET", "/guilds/50").await;
            bot.quiet("GET", &format!("/members/{me}")).await;
        }
        // Somebody who is not in the server can be banned.
        bot.discord.rest.always("GET", "/guilds/50/members/99", Reply::status(404));
        assert!(client.can_moderate(GuildId::new(50), client.user_id(), UserId::new(99)).await.unwrap());
        bot.stop().await;
    }
}

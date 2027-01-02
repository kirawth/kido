//! Checks that combine, and those of subcommands.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use std::time::Duration;

use kido::cache::{Caching, InMemory};
use kido::prelude::*;
use serde_json::{Value, json};
use support::*;

macro_rules! says_ok {
    ($($name:ident: $middleware:ty),*) => {$(
        impl<S: State> Run<S> for $name {
            async fn run(self, ctx: Context<S, $middleware>) -> kido::Result {
                ctx.reply("ok").await?;
                Ok(())
            }
        }
    )*};
}

type Staff = Any<(OwnerOnly, HasRole<20>, (HasRole<21>, InChannel<60>))>;

/// For staff
#[derive(Command)]
#[command(middleware = (Staff, Not<HasRole<22>>))]
struct Clean;

/// Nothing at once
#[derive(Command)]
#[command(middleware = Alone)]
struct Work;

/// List them
#[derive(Command)]
struct List;

/// Delete one
#[derive(Command)]
#[command(permissions = Permissions::MANAGE_ROLES, nsfw)]
struct Delete;

/// Roles
#[derive(Command)]
#[command(prefix, permissions = Permissions::SEND_MESSAGES)]
enum Role {
    List(List),
    Delete(Delete),
}

/// Ban somebody
#[derive(Command)]
#[command(prefix, require = Permissions::BAN_MEMBERS)]
struct Ban {
    /// Who
    user: UserId,
}

#[derive(Component)]
#[component("wipe", require = Permissions::MANAGE_MESSAGES)]
struct Wipe;

says_ok!(Clean: (Staff, Not<HasRole<22>>), List: (), Delete: ());

impl<S: State> Run<S> for Work {
    async fn run(self, ctx: Context<S, Alone>) -> kido::Result {
        tokio::time::sleep(Duration::from_millis(400)).await;
        ctx.reply("ok").await?;
        Ok(())
    }
}

impl<S: State> Run<S> for Ban {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        ctx.require_above(self.user).await
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("ok").await?;
        Ok(())
    }
}

impl<S: State> Run<S> for Wipe {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update("ok").await
    }
}

fn with(id: &str, roles: &[&str], permissions: Permissions) -> Value {
    let mut member = member(id);
    member["roles"] = json!(roles);
    member["permissions"] = permissions.bits().to_string().into();
    member
}

fn command(name: &str, options: Value) -> Value {
    json!({ "id": "1", "name": name, "type": 1, "options": options })
}

#[tokio::test]
async fn checks_combine_and_give_one_answer() {
    let mut bot = start(Client::builder(token()).command::<Clean>().command::<Work>()).await;
    let none = Permissions::empty();
    for (by, answer) in [
        (with(OWNER, &[], none), "ok"),
        (with(MIA, &["20"], none), "ok"),
        (with(MIA, &["21"], none), "ok"),
        (with(MIA, &[], none), "Only the owner of this bot can do that."),
        (with(MIA, &["20", "22"], none), "You cannot use this here."),
    ] {
        let id = bot.interaction(2, command("clean", json!([])), by).await;
        assert_eq!(bot.answer(&id).await, answer);
    }
    let (first, second) = (bot.command("work", json!([])).await, bot.command("work", json!([])).await);
    assert_eq!(bot.answer(&second).await, "This is still running. Wait until it is done.");
    assert_eq!(bot.answer(&first).await, "ok");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let again = bot.command("work", json!([])).await;
    assert_eq!(bot.answer(&again).await, "ok");
    bot.stop().await;
}

#[tokio::test]
async fn subcommands_ask_for_more() {
    let caching = Caching::new(InMemory).keep_permissions();
    let builder =
        Client::builder(token()).command::<Role>().command::<Ban>().component::<Wipe>().prefix("!").cache(caching);
    let mut bot = start(builder).await;
    let info = bot.running.client().commands().into_iter().find(|command| command.name == "role").unwrap().clone();
    let needs: Vec<_> = info.subcommands.iter().map(|command| (command.permissions.unwrap(), command.nsfw)).collect();
    let both = Permissions::SEND_MESSAGES | Permissions::MANAGE_ROLES;
    assert_eq!(needs, [(Permissions::SEND_MESSAGES, false), (both, true)]);

    let everyone = json!({ "id": GUILD, "name": "everyone", "permissions": Permissions::SEND_MESSAGES.bits().to_string(), "position": 0 });
    let role = |id: &str, position: u8, permissions: Permissions| json!({ "id": id, "name": id, "permissions": permissions.bits().to_string(), "position": position });
    let bot_user = bot.running.client().user_id().to_string();
    let guild = json!({
        "id": GUILD, "owner_id": OWNER,
        "roles": [everyone, role("20", 1, Permissions::BAN_MEMBERS), role("21", 3, Permissions::empty()), role("22", 2, Permissions::empty())],
        "channels": [{ "id": CHANNEL, "type": 0, "nsfw": true }],
        "members": [{ "user": user(&bot_user), "roles": ["22"] }],
    });
    bot.gateway.dispatch("GUILD_CREATE", guild).await;

    let sub = |name: &str| command("role", json!([{ "name": name, "type": 1, "options": [] }]));
    let (send, manage) = (Permissions::SEND_MESSAGES, Permissions::MANAGE_ROLES);
    for (name, permissions, answer) in [
        ("list", send, "ok"),
        ("delete", send, "You need these permissions: manage roles."),
        // The server may have let her use the whole command without this.
        ("delete", manage, "ok"),
    ] {
        let id = bot.interaction(2, sub(name), with(MIA, &[], permissions)).await;
        assert_eq!(bot.answer(&id).await, answer);
    }
    bot.say("!role list").await;
    assert_eq!(bot.sent_message().await["content"], "ok");
    bot.say("!role delete").await;
    assert_eq!(bot.sent_message().await["content"], "You need these permissions: manage roles.");

    // `require` holds even if the server lets everybody use the command.
    let ban = command("ban", json!([{ "name": "user", "type": 6, "value": "9" }]));
    let id = bot.interaction(2, ban, with(MIA, &["20"], send)).await;
    assert_eq!(bot.answer(&id).await, "You need these permissions: ban members.");
    let id = bot.click("wipe").await;
    assert_eq!(bot.answer(&id).await, "You need these permissions: manage messages.");

    // The roles of who is banned decide as well.
    for (target, by, answer) in [
        ("20", "20", "You can only do this to members whose highest role is below yours."),
        ("21", "", "I can only do this to members whose highest role is below mine."),
        ("20", "", "ok"),
    ] {
        let (by, roles) = if by.is_empty() { (OWNER, vec![]) } else { (MIA, vec![by]) };
        let mut data = command("ban", json!([{ "name": "user", "type": 6, "value": "9" }]));
        data["resolved"] = json!({ "users": { "9": user("9") }, "members": { "9": { "roles": [target] } } });
        let id = bot.interaction(2, data, with(by, &roles, Permissions::BAN_MEMBERS)).await;
        assert_eq!(bot.answer(&id).await, answer);
    }
    bot.stop().await;
}

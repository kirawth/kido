//! What members may do, and who gets to run a command.

mod support;

use kido::cache::{Caching, InMemory};
use kido::prelude::*;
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
    assert_eq!(bot.sent_message().await["content"], "You do not have the permissions for this command.");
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

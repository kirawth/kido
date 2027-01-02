//! Short ways such as `member.ban(&ctx)`.

mod support;

use std::sync::Arc;
use std::time::Duration;

use kido::cache::{Caching, InMemory};
use kido::http::HttpError;
use kido::prelude::*;
use kido_test::Reply;
use serde_json::{Value, json};
use support::*;

/// Do everything to a member
#[derive(Command)]
#[command(prefix)]
struct Punish {
    /// Who
    member: Member,
}

impl<S: State> Run<S> for Punish {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        self.member.add_role(&ctx, RoleId::new(20)).await?;
        self.member.remove_role(&ctx, RoleId::new(21)).reason("too loud").await?;
        self.member.timeout(&ctx, Duration::from_secs(60)).await?;
        self.member.timeout(&ctx, Duration::ZERO).await?;
        self.member.dm(&ctx, "Bye").await?;
        self.member.kick(&ctx).await?;
        self.member.ban(&ctx).reason("spam").await?;
        ctx.reply("done").await?;
        Ok(())
    }
}

/// Checks the requests of `Punish`.
#[allow(clippy::indexing_slicing, reason = "a failure here is a failed test")]
async fn punished<S: State>(bot: &Bot<S>, id: &str) {
    let rest = &bot.discord.rest;
    let path = format!("/guilds/{GUILD}/members/{id}");
    rest.take("PUT", &format!("{path}/roles/20")).await;
    let request = rest.take("DELETE", &format!("{path}/roles/21")).await;
    assert_eq!(request.header("x-audit-log-reason"), Some("too%20loud"));
    assert!(rest.take("PATCH", &path).await.json()["communication_disabled_until"].is_string());
    assert_eq!(rest.take("PATCH", &path).await.json(), json!({ "communication_disabled_until": null }));
    assert_eq!(rest.take("POST", "/users/@me/channels").await.json(), json!({ "recipient_id": id }));
    assert_eq!(rest.take("POST", "/channels/77/messages").await.json()["content"], "Bye");
    rest.take("DELETE", &path).await;
    let ban = rest.take("PUT", &format!("/guilds/{GUILD}/bans/{id}")).await;
    assert_eq!(ban.header("x-audit-log-reason"), Some("spam"));
}

#[tokio::test]
async fn a_member_from_an_option_can_be_acted_on() {
    let mut bot = start(Client::builder(token()).prefix("!").command::<Punish>()).await;
    let rest = &bot.discord.rest;
    rest.always("POST", "/users/@me/channels", Reply::json(json!({ "id": "77", "type": 1 })));
    rest.always("PATCH", "/guilds/50/members/9", Reply::json(json!({ "roles": [] })));
    rest.always("GET", "/guilds/50/members/9", Reply::json(json!({ "user": user("9"), "roles": [] })));

    let resolved = json!({ "users": { "9": user("9") }, "members": { "9": { "roles": [] } } });
    let options = json!([{ "name": "member", "type": 6, "value": "9" }]);
    let data = json!({ "id": "1", "name": "punish", "type": 1, "options": options, "resolved": resolved });
    let id = bot.interaction(2, data, member(MIA)).await;
    punished(&bot, "9").await;
    assert_eq!(bot.answer(&id).await, "done");

    bot.say("!punish 9").await;
    punished(&bot, "9").await;
    bot.stop().await;
}

async fn on_message(client: Client<()>, message: Arc<MessageCreate>) -> kido::Result {
    match message.content.as_str() {
        "ban me" => message.author_member().ok_or("no member")?.ban(&client).await?,
        "incomplete" => {
            let refused = message.member.as_ref().ok_or("no member")?.ban(&client).await;
            assert!(matches!(refused, Err(HttpError::InvalidRoute(_))), "{refused:?}");
            message.channel_id.send(&client, "refused").await?;
        }
        _ => {
            let reply = message.reply(client.http(), message.link()).await?;
            reply.edit(&client, "edited").await?;
            message.react(&client, "👋").await?;
            message.pin(&client).await?;
            message.unpin(&client).await?;
            message.delete(&client).reason("old").await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn messages_and_their_authors_can_be_acted_on() {
    let mut bot = start(Client::builder(token()).event(on_message)).await;
    let mut event: Value = message("90", MIA, "hi");
    event["guild_id"] = GUILD.into();
    event["member"] = json!({ "roles": [] });
    let sent =
        json!({ "id": "91", "channel_id": CHANNEL, "author": user("1"), "timestamp": "2024-01-01T00:00:00+00:00" });
    let rest = &bot.discord.rest;
    rest.always("POST", "/channels/60/messages", Reply::json(sent.clone()));
    rest.always("PATCH", "/channels/60/messages/91", Reply::json(sent));

    bot.gateway.dispatch("MESSAGE_CREATE", event.clone()).await;
    let reply = bot.sent_message().await;
    assert_eq!(reply["content"], "https://discord.com/channels/50/60/90");
    assert_eq!(reply["message_reference"]["message_id"], "90");
    let rest = &bot.discord.rest;
    assert_eq!(rest.take("PATCH", "/channels/60/messages/91").await.json()["content"], "edited");
    rest.take("PUT", "/channels/60/messages/90/reactions/%F0%9F%91%8B/@me").await;
    rest.take("PUT", "/channels/60/messages/pins/90").await;
    rest.take("DELETE", "/channels/60/messages/pins/90").await;
    rest.take("DELETE", "/channels/60/messages/90").await;

    event["content"] = "ban me".into();
    bot.gateway.dispatch("MESSAGE_CREATE", event.clone()).await;
    bot.discord.rest.take("PUT", "/guilds/50/bans/8").await;

    event["content"] = "incomplete".into();
    bot.gateway.dispatch("MESSAGE_CREATE", event).await;
    assert_eq!(bot.sent_message().await["content"], "refused");
    bot.stop().await;
}

#[tokio::test]
async fn cached_members_know_their_guild() {
    let bot = Client::builder(token()).cache(Caching::new(InMemory).keep::<Member>(Default::default()));
    let mut bot = start(bot.event(async |client: Client<()>, guild: Arc<GuildCreate>| {
        let member = client.cache().get::<Member>((guild.id, UserId::new(9))).await.ok_or("not cached")?;
        Ok(member.ban(&client).await?)
    }))
    .await;
    let guild = json!({ "id": GUILD, "owner_id": OWNER, "members": [{ "user": user("9"), "roles": [] }] });
    bot.gateway.dispatch("GUILD_CREATE", guild).await;
    bot.discord.rest.take("PUT", "/guilds/50/bans/9").await;
    bot.stop().await;
}

//! Requests to Discord.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::http::Http;
use kido::prelude::*;

async fn short<S: State>(
    ctx: Context<S>,
    member: Member,
    message: Message,
    log: ChannelId,
) -> kido::Result {
    // #region short
    use std::time::Duration;

    message.react(&ctx, "👀").await?;
    message.delete(&ctx).await?;
    member.timeout(&ctx, Duration::from_secs(600)).reason("Spam").await?;
    member.dm(&ctx, "Please stop that.").await?;
    log.send(&ctx, format!("{} was warned", member.display_name())).await?;
    // #endregion
    Ok(())
}

async fn typed(http: &Http, guild: GuildId, user: UserId) -> kido::Result {
    // #region typed
    use kido::model::body::CreateGuildBan;

    let body = CreateGuildBan::new().delete_message_seconds(3600);
    http.create_guild_ban(guild, user, body).reason("Spam").await?;
    // #endregion
    Ok(())
}

async fn raw<S: State>(
    ctx: Context<S>,
    user_input: String,
) -> kido::Result {
    // #region raw
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    struct Invite {
        code: String,
    }

    let invite: Invite = ctx
        .client()
        .api()
        .post("/channels/{channel}/invites")
        .param("channel", ctx.channel_id())
        .json(&json!({ "max_age": 3600, "max_uses": 1 }))
        .reason(&user_input)
        .send()
        .await?;
    // #endregion
    ctx.reply(invite.code).await?;
    Ok(())
}

mod lists {
    use kido::prelude::*;

    // #region paged
    async fn spammers<S: State>(
        client: &Client<S>,
        guild: GuildId,
    ) -> kido::Result<usize> {
        let mut bans = client.http().all_guild_bans(guild);
        let mut found = 0;
        while let Some(ban) = bans.next().await? {
            if ban.reason.as_deref() == Some("spam") {
                found += 1;
            }
        }
        Ok(found)
    }
    // #endregion

    // #region members
    async fn members<S: State>(
        client: &Client<S>,
        guild: GuildId,
    ) -> kido::Result {
        let all = client.members(guild).all().await?;
        let some = client.members(guild).named("mi", 10).await?;
        println!("{} members, {} begin with mi", all.len(), some.len());
        Ok(())
    }
    // #endregion
}

async fn priority<S: State>(
    client: &Client<S>,
    channels: &[ChannelId],
    user: UserId,
) -> kido::Result {
    // #region priority
    for channel in channels {
        channel.send(client, "The bot is back.").low_priority().await?;
    }

    let role = RoleId::new(123456789012345678);
    let guild = GuildId::new(123456789012345678);
    client
        .http()
        .add_guild_member_role(guild, user, role)
        .longest_wait(Duration::from_secs(5))
        .await?;
    // #endregion
    Ok(())
}

fn settings(token: &str) -> ClientBuilder<()> {
    // #region settings
    Client::builder(token).http(|http| {
        http.retries(5)
            .retry_wait(Duration::from_secs(1))
            .most_waiting(10_000)
            .timeout(Duration::from_secs(10))
    })
    // #endregion
}

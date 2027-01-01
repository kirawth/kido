//! Requests to Discord.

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

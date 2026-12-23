//! Requests to Discord.

use kido::http::Http;
use kido::prelude::*;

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

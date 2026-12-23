//! Gateway events.

// #region event
use std::sync::Arc;

use kido::prelude::*;

async fn welcome<S: State>(
    client: Client<S>,
    member: Arc<GuildMemberAdd>,
) -> kido::Result {
    let (Some(guild), Some(user)) = (member.guild_id, &member.user) else {
        return Ok(());
    };
    let guild = client.http().get_guild(guild).await?;
    if let Some(channel) = guild.system_channel_id {
        client
            .http()
            .create_message(
                channel,
                format!("Welcome, {}!", user.mention()),
            )
            .await?;
    }
    Ok(())
}
// #endregion

fn bot(token: &str) -> kido::client::ClientBuilder<()> {
    // #region register
    Client::builder(token).event(welcome)
    // #endregion
}

fn message_content(token: &str) -> kido::client::ClientBuilder<()> {
    // #region intents
    Client::builder(token).intents(Intents::MESSAGE_CONTENT).event(
        |_: Client, message: Arc<MessageCreate>| async move {
            println!("{} characters", message.content.len());
            Ok(())
        },
    )
    // #endregion
}

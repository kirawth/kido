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

mod old {
    use kido::client::ClientBuilder;
    // #region old
    use std::sync::Arc;

    use kido::cache::{Caching, InMemory, Old, Policy};
    use kido::prelude::*;

    async fn edited<S: State>(
        client: Client<S>,
        new: Arc<MessageUpdate>,
        old: Old<Message>,
    ) -> kido::Result {
        const LOG: ChannelId = ChannelId::new(123456789012345678);
        let Some(old) = old.get() else { return Ok(()) };
        if old.content != new.content {
            let text =
                format!("Before: {}\nAfter: {}", old.content, new.content);
            client.http().create_message(LOG, text).await?;
        }
        Ok(())
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        let messages = Caching::new(InMemory)
            .keep::<Message>(Policy::new().limit(10_000));
        Client::builder(token)
            .intents(Intents::MESSAGE_CONTENT)
            .cache(messages)
            .event_with_old(edited)
    }
    // #endregion
}

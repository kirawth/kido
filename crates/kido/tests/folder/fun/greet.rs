use std::sync::Arc;

use kido::prelude::*;

#[event_fn]
pub async fn greet<S: State>(client: Client<S>, joined: Arc<GuildMemberAdd>) -> kido::Result {
    let name = joined.user.as_ref().map_or("?", |user| &user.username);
    client.http().create_message(ChannelId::new(60), CreateMessage::from(format!("Hi {name}"))).await?;
    Ok(())
}

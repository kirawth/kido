// #region events
use serenity::all::{
    Client, Context, EventHandler, GatewayIntents, Message,
};
use serenity::async_trait;

struct Handler;

#[async_trait]
impl EventHandler for Handler {
    async fn message(&self, ctx: Context, message: Message) {
        if message.content == "!ping"
            && let Err(error) =
                message.channel_id.say(&ctx.http, "Pong!").await
        {
            eprintln!("{error}");
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("DISCORD_TOKEN")?;
    let intents = GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::DIRECT_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT;
    Client::builder(token, intents)
        .event_handler(Handler)
        .await?
        .start()
        .await?;
    Ok(())
}
// #endregion

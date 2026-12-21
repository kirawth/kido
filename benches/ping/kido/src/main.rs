use kido::prelude::*;

/// Answers with pong
#[derive(Command)]
#[command(name = "ping")]
struct Ping;

impl Run<()> for Ping {
    async fn run(self, ctx: Context<()>) -> kido::Result {
        ctx.reply("Pong!").await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let mut bot = Client::builder(std::env::var("DISCORD_TOKEN")?).command::<Ping>();
    if let Ok(url) = std::env::var("BENCH_API") {
        bot = bot.api_url(url);
    }
    bot.run().await
}

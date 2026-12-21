use serenity::all::*;

struct Handler;

#[serenity::async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, _: Ready) {
        let ping = CreateCommand::new("ping").description("Answers with pong");
        Command::set_global_commands(&ctx.http, vec![ping]).await.unwrap();
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction
            && command.data.name == "ping"
        {
            let message = CreateInteractionResponseMessage::new().content("Pong!");
            command.create_response(&ctx.http, CreateInteractionResponse::Message(message)).await.unwrap();
        }
    }
}

#[tokio::main]
async fn main() {
    let mut http = HttpBuilder::new(std::env::var("DISCORD_TOKEN").unwrap());
    if let Ok(url) = std::env::var("BENCH_API") {
        // The rate limiter sends its requests to Discord whatever the proxy is.
        http = http.proxy(url).ratelimiter_disabled(true);
    }
    ClientBuilder::new_with_http(http.build(), GatewayIntents::empty())
        .event_handler(Handler)
        .await
        .unwrap()
        .start()
        .await
        .unwrap();
}

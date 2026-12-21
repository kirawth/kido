use std::sync::Arc;

use twilight_gateway::{ConfigBuilder, Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};
use twilight_http::Client;
use twilight_model::application::command::{Command, CommandType};
use twilight_model::application::interaction::InteractionData;
use twilight_model::gateway::payload::incoming::InteractionCreate;
use twilight_model::http::interaction::{InteractionResponse, InteractionResponseData, InteractionResponseType};
use twilight_model::id::Id;

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn handle(http: Arc<Client>, interaction: Box<InteractionCreate>) -> Result<(), Error> {
    let Some(InteractionData::ApplicationCommand(command)) = &interaction.data else { return Ok(()) };
    if command.name != "ping" {
        return Ok(());
    }
    let response = InteractionResponse {
        kind: InteractionResponseType::ChannelMessageWithSource,
        data: Some(InteractionResponseData { content: Some("Pong!".to_owned()), ..Default::default() }),
    };
    http.interaction(interaction.application_id).create_response(interaction.id, &interaction.token, &response).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let token = std::env::var("DISCORD_TOKEN")?;
    let mut http = Client::builder().token(token.clone());
    let mut config = ConfigBuilder::new(token, Intents::empty());
    if let (Ok(api), Ok(gateway)) = (std::env::var("BENCH_API"), std::env::var("BENCH_GATEWAY")) {
        http = http.proxy(api.trim_start_matches("http://").to_owned(), true);
        config = config.proxy_url(gateway);
    }
    let http = Arc::new(http.build());
    let application = http.current_user_application().await?.model().await?;
    #[expect(deprecated, reason = "the struct has no default")]
    let ping = Command {
        application_id: None,
        contexts: None,
        default_member_permissions: None,
        dm_permission: None,
        description: "Answers with pong".to_owned(),
        description_localizations: None,
        guild_id: None,
        id: None,
        integration_types: None,
        kind: CommandType::ChatInput,
        name: "ping".to_owned(),
        name_localizations: None,
        nsfw: None,
        options: Vec::new(),
        version: Id::new(1),
    };
    http.interaction(application.id).set_global_commands(&[ping]).await?;
    let mut shard = Shard::with_config(ShardId::ONE, config.build());
    while let Some(event) = shard.next_event(EventTypeFlags::INTERACTION_CREATE).await {
        if let Event::InteractionCreate(interaction) = event? {
            let http = http.clone();
            tokio::spawn(async move {
                if let Err(error) = handle(http, interaction).await {
                    eprintln!("{error}");
                }
            });
        }
    }
    Ok(())
}

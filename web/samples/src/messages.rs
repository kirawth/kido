//! Samples for the guide on messages.

use kido::client::ClientBuilder;
use kido::model::File;
use kido::model::event::GuildMemberAdd;
use kido::prelude::*;
use kido::settings::Settings;
use kido::style::{Look, Style};
use kido::template::{Template, Values};
use serde::{Deserialize, Serialize};

fn styled(token: &str) -> ClientBuilder<()> {
    // #region style
    Client::builder(token).style(Style {
        color: 0x6c5ce7,
        success: Look::new(0x00b894, "<:yes:123456789012345678>"),
        ..Style::default()
    })
    // #endregion
}

async fn cards<S: State>(ctx: &Context<S>) -> kido::Result {
    // #region cards
    ctx.success("Your settings are saved.").await?;
    ctx.warning("You have no coins left.").await?;
    let card = ctx.client().style().card().title("Your profile");
    ctx.reply(card).await?;
    // #endregion
    Ok(())
}

// #region welcome
#[derive(Clone, Default, Serialize, Deserialize)]
struct Welcome {
    /// What an admin has written or pasted.
    json: Option<String>,
    channel: Option<ChannelId>,
}

impl Settings for Welcome {
    const NAME: &'static str = "welcome";
}

/// Set the welcome message
#[derive(Command)]
#[command(permissions = Permissions::MANAGE_GUILD)]
struct SetWelcome {
    /// The message as JSON, such as from Discohook
    json: String,
}

impl<S: State> Run<S> for SetWelcome {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let template = match Template::from_json(&self.json) {
            Ok(template) => template,
            Err(error) => {
                ctx.warning(error.to_string()).await?;
                return Ok(());
            }
        };
        let Some(guild) = ctx.guild_id() else { return Ok(()) };
        let change = |welcome: &mut Welcome| {
            welcome.json = Some(template.to_json());
            welcome.channel = Some(ctx.channel_id());
        };
        ctx.client().change_settings(guild, change).await?;
        ctx.success("New members will see this.").await?;
        Ok(())
    }
}

async fn greet(
    client: Client,
    joined: std::sync::Arc<GuildMemberAdd>,
) -> kido::Result {
    let Some(guild) = joined.guild_id else { return Ok(()) };
    let welcome = client.settings::<Welcome>(guild).await?;
    let (Some(json), Some(channel)) = (&welcome.json, welcome.channel)
    else {
        return Ok(());
    };
    let values = Values::new().member(&joined);
    let message = Template::from_json(json)?.fill(&values)?;
    client.http().create_message(channel, message).await?;
    Ok(())
}
// #endregion

async fn upload<S: State>(ctx: &Context<S>) -> kido::Result {
    // #region files
    let small = File::new("hello.txt", "Hello!");
    let large =
        File::open("videos/intro.mp4").await?.description("The intro");
    ctx.reply(CreateMessage::new().file(small).file(large)).await?;
    // #endregion
    Ok(())
}

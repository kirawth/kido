use kido::prelude::*;
use kido::storage::FileStorage;
use kido_lavalink::{EventKind, Filters, Lavalink, Node};

// #region bot
#[tokio::main]
async fn main() -> kido::Result {
    let music = Lavalink::builder([
        Node::new("http://localhost:2333", "youshallnotpass"),
        Node::new(
            "https://music.example.com",
            std::env::var("MUSIC_PASSWORD")?,
        ),
    ])
    .search_with("scsearch")
    .remember(FileStorage::open("music.data")?)
    .build();

    let token = std::env::var("DISCORD_TOKEN")?;
    let bot = Client::builder(token).plugin(music);
    bot.command::<Play>().command::<Skip>().run().await
}
// #endregion bot

// #region play
/// Play a song
#[derive(Command)]
#[command(contexts(Guild))]
struct Play {
    /// A name or an address
    #[option(max_length = 200)]
    song: String,
}

impl<S: State> Run<S> for Play {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(guild) = ctx.guild_id() else { return Ok(()) };
        // Discord answers with an error if the user is in no channel.
        let state =
            ctx.http().get_voice_state(guild, ctx.user().id).await.ok();
        let Some(channel) = state.and_then(|state| state.channel_id) else {
            ctx.reply("Join a voice channel first.").await?;
            return Ok(());
        };
        let Some(music) = ctx.client().extension::<Lavalink>() else {
            return Ok(());
        };
        let found = music.search(&self.song).await?;
        let Some(track) = found.tracks.first().cloned() else {
            ctx.reply("Nothing was found.").await?;
            return Ok(());
        };

        let player = music.join(guild, channel).await?;
        let text = match found.playlist {
            Some(name) => {
                let text = format!(
                    "Added {} songs of {name}.",
                    found.tracks.len()
                );
                player.play_all(found.tracks).await?;
                text
            }
            None => {
                let text = format!("Added {}.", track.info.title);
                player.play(track.with_data(ctx.user().id)).await?;
                text
            }
        };
        ctx.reply(text).await?;
        Ok(())
    }
}
// #endregion play

// #region skip
/// Play the next song
#[derive(Command)]
#[command(contexts(Guild))]
struct Skip;

impl<S: State> Run<S> for Skip {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let music = ctx.client().extension::<Lavalink>();
        let player = ctx.guild_id().and_then(|guild| music?.player(guild));
        let Some(player) = player else {
            ctx.reply("Nothing is playing.").await?;
            return Ok(());
        };
        player.skip().await?;
        let track = player.current().map(|track| track.info.title);
        ctx.reply(track.unwrap_or("That was the last one.".into())).await?;
        Ok(())
    }
}
// #endregion skip

// #region filters
async fn nightcore(player: &kido_lavalink::Player) -> kido::Result {
    player.set_filters(Filters::new().speed(1.2).pitch(1.2)).await?;
    Ok(())
}
// #endregion filters

// #region events
fn announce(client: &Client<()>, music: &Lavalink, channel: ChannelId) {
    let (client, mut events) = (client.clone(), music.events());
    client.clone().spawn("music", async move {
        while let Some(event) = events.next().await {
            let text = match event.kind {
                EventKind::TrackStarted(track) => {
                    format!("Now playing: {}", track.info.title)
                }
                EventKind::TrackFailed { track, .. } => {
                    format!("Cannot play {}.", track.info.title)
                }
                EventKind::QueueEnded => {
                    "That was the last one.".to_owned()
                }
                _ => continue,
            };
            channel.send(&client, text).await?;
        }
        Ok(())
    });
}
// #endregion events

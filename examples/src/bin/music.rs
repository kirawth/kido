//! Plays sound files from the folder `sounds` in a voice channel: `/play`, `/pause`, `/skip`, `/volume` and
//! `/leave`. Files that are not Opus or WAV need FFmpeg.

use std::path::Path;

use kido::prelude::*;
use kido::voice::{Call, CallEvent, Source, TrackState};

const FOLDER: &str = "sounds";

/// What the folder holds. Users choose from this, and never name a path themselves.
fn sounds() -> Vec<String> {
    let entries = std::fs::read_dir(FOLDER).into_iter().flatten().flatten();
    let files = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    let mut names: Vec<_> = files.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    // Discord takes no more for a choice.
    names.retain(|name| name.chars().count() <= 100);
    names.sort();
    names
}

/// Leaves when the last track is over, or when nobody listens anymore.
async fn leave_when_done(call: Call) {
    let mut events = call.events();
    while let Some(event) = events.next().await {
        let is_done = match event {
            CallEvent::TrackEnded(_) => call.tracks().is_empty(),
            CallEvent::Left(_) => call.users().is_empty(),
            _ => false,
        };
        if is_done {
            call.leave().await;
        }
    }
}

/// Play a sound in your voice channel
#[derive(Command)]
#[command(contexts(Guild))]
struct Play {
    /// Which one
    #[option(autocomplete = Sounds)]
    name: String,
}

struct Sounds;

impl<S: State> Autocomplete<S> for Sounds {
    async fn suggest(_: &AutocompleteContext<S>, input: &str) -> kido::Result<Vec<CommandChoice>> {
        let input = input.to_lowercase();
        let fitting = sounds().into_iter().filter(|name| name.to_lowercase().contains(&input)).take(25);
        Ok(fitting.map(|name| CommandChoice::new(name.clone(), name)).collect())
    }
}

impl<S: State> Run<S> for Play {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(guild) = ctx.guild_id() else { return Ok(()) };
        if !sounds().contains(&self.name) {
            ctx.reply("There is no such sound.").await?;
            return Ok(());
        }
        // Discord answers with an error if the user is in no channel.
        let state = ctx.http().get_voice_state(guild, ctx.user().id).await.ok();
        let Some(channel) = state.and_then(|state| state.channel_id) else {
            ctx.reply("Join a voice channel first.").await?;
            return Ok(());
        };
        ctx.defer().await?;
        let voice = ctx.client().voice();
        let is_new = voice.call(guild).is_none();
        let call = voice.join(guild, channel).await?;
        call.play(Source::file(Path::new(FOLDER).join(&self.name)));
        if is_new {
            tokio::spawn(leave_when_done(call));
        }
        ctx.reply(format!("Playing `{}`.", self.name)).await?;
        Ok(())
    }
}

/// The call in this server. Without one, the user gets to know.
async fn call<S: State>(ctx: &Context<S>) -> kido::Result<Option<Call>> {
    let call = ctx.guild_id().and_then(|guild| ctx.client().voice().call(guild));
    if call.is_none() {
        ctx.reply("I am not in a voice channel.").await?;
    }
    Ok(call)
}

/// Pause the music, or let it go on
#[derive(Command)]
#[command(contexts(Guild))]
struct Pause;

impl<S: State> Run<S> for Pause {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(call) = call(&ctx).await? else { return Ok(()) };
        if let Some(track) = call.tracks().first() {
            if track.state() == TrackState::Paused { track.resume() } else { track.pause() }
        }
        ctx.reply("Done.").await?;
        Ok(())
    }
}

/// Play the next one
#[derive(Command)]
#[command(contexts(Guild))]
struct Skip;

impl<S: State> Run<S> for Skip {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(call) = call(&ctx).await? else { return Ok(()) };
        call.tracks().first().inspect(|track| track.stop());
        ctx.reply("Done.").await?;
        Ok(())
    }
}

/// Make this track quieter or louder
#[derive(Command)]
#[command(contexts(Guild))]
struct Volume {
    /// In percent
    #[option(min = 0, max = 200)]
    percent: u8,
}

impl<S: State> Run<S> for Volume {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(call) = call(&ctx).await? else { return Ok(()) };
        call.tracks().first().inspect(|track| track.set_volume(f32::from(self.percent) / 100.0));
        ctx.reply("Done.").await?;
        Ok(())
    }
}

/// Leave the voice channel
#[derive(Command)]
#[command(contexts(Guild))]
struct Leave;

impl<S: State> Run<S> for Leave {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(call) = call(&ctx).await? else { return Ok(()) };
        call.leave().await;
        ctx.reply("Bye.").await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let bot = Client::builder(kido_examples::setup()?).voice();
    let bot = bot.command::<Play>().command::<Pause>().command::<Skip>().command::<Volume>().command::<Leave>();
    bot.run().await
}

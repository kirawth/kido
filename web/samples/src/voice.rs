//! Voice channels.

mod main {
    // #region bot
    use kido::prelude::*;
    use kido::voice::Source;

    /// Play a song in your voice channel
    #[derive(Command)]
    #[command(contexts(Guild))]
    struct Play;

    impl<S: State> Run<S> for Play {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let Some(guild) = ctx.guild_id() else { return Ok(()) };
            // Discord answers with an error if the user is in no channel.
            let state =
                ctx.http().get_voice_state(guild, ctx.user().id).await.ok();
            let Some(channel) = state.and_then(|state| state.channel_id)
            else {
                ctx.reply("Join a voice channel first.").await?;
                return Ok(());
            };
            ctx.defer().await?;
            let call = ctx.client().voice().join(guild, channel).await?;
            call.play(Source::file("song.mp3"));
            ctx.reply("Here it comes.").await?;
            Ok(())
        }
    }

    #[tokio::main]
    async fn main() -> kido::Result {
        let token = std::env::var("DISCORD_TOKEN")?;
        Client::builder(token).voice().command::<Play>().run().await
    }
    // #endregion
}

mod player {
    use std::time::Duration;

    use kido::voice::{Call, Source};

    async fn control(call: Call) -> kido::Result {
        // #region player
        let first = call.play(Source::file("one.opus"));
        let second = call.play(Source::file("two.mp3")); // plays after the first

        first.set_volume(0.5);
        first.seek(Duration::from_secs(30))?;
        first.pause();
        first.resume();
        first.stop(); // the second one begins

        second.ended().await?; // the error says why it could not be played
        call.stop(); // ends everything in the queue
        // #endregion
        Ok(())
    }

    async fn events(call: Call) {
        // #region events
        use kido::voice::CallEvent;

        let mut events = call.events();
        while let Some(event) = events.next().await {
            match event {
                CallEvent::TrackEnded(_) if call.tracks().is_empty() => {
                    call.leave().await
                }
                CallEvent::Joined(user) => {
                    println!("{user} is in the channel")
                }
                CallEvent::Ended(reason) => {
                    println!("the call is over: {reason}")
                }
                _ => {}
            }
        }
        // #endregion
    }

    async fn listen(call: Call) {
        // #region listen
        let mut listener = call.listen();
        while let Some(mut audio) = listener.next().await {
            tokio::spawn(async move {
                while let Some(heard) = audio.next().await {
                    // 48 kHz, 16 bits, left and right in turn
                    println!(
                        "{} at {:?}: {} samples",
                        audio.user(),
                        heard.at,
                        heard.samples.len()
                    );
                }
            });
        }
        // #endregion
    }
}

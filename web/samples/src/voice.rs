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

    async fn queue(call: Call) {
        // #region queue
        use kido::voice::Repeat;

        let song = call.play_next(Source::file("urgent.opus"));
        song.move_to(3); // behind three others
        call.shuffle();
        call.set_repeat(Repeat::All); // or One, or Off

        call.skip();
        call.previous(); // back to the one before
        for track in call.history() {
            println!("{:?}", track.position());
        }
        call.set_fade(Duration::from_secs(4)); // from one into the next
        // #endregion
    }

    async fn filters(call: Call) {
        // #region filters
        use kido::voice::Filters;

        // Stronger bass, and every song about as loud
        call.set_filters(Filters::new().bass(8.0).even_loudness());
        // Faster and higher, "nightcore"
        call.set_filters(Filters::new().speed(1.25).pitch(1.25));
        // Around the head every eight seconds, "8D"
        let round = Duration::from_secs(8);
        call.set_filters(Filters::new().rotate(round));
        // An equalizer of your own: frequencies and decibels
        let own = Filters::new().band(200.0, -4.0).band(3_000.0, 3.0);
        call.set_filters(own);
        // As it was
        call.set_filters(Filters::new());
        // #endregion
    }

    async fn over(call: Call) {
        // #region over
        // The music goes on, but quieter.
        let bell = call.play_over(Source::file("bell.wav"));
        call.set_background(0.2); // how quiet, 0.3 if you do not say
        let _ = bell.ended().await;
        // #endregion
    }

    async fn alone(call: Call) {
        // #region alone
        call.pause_when_alone(true);
        call.leave_when_alone(Some(Duration::from_secs(5 * 60)));
        // #endregion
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

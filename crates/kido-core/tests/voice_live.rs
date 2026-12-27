//! Two bots in a voice channel of real Discord: one plays a tone, and the other checks what it hears.
//!
//! Set `DISCORD_TOKEN`, `DISCORD_TOKEN_2`, `DISCORD_GUILD_ID` and `DISCORD_VOICE_CHANNEL_ID`, then run
//! `cargo test -p kido-core --release --features voice --test voice_live -- --ignored --nocapture`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::io::Cursor;
use std::time::Duration;

use kido_core::client::Client;
use kido_core::model::{ChannelId, GuildId, UserId};
use kido_core::voice::{Call, CallEvent, Heard, Listener, Source};
use tokio::time::{sleep, timeout};

const PATIENCE: Duration = Duration::from_secs(20);

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set")).trim().to_owned()
}

async fn start(token: &str) -> (Client<()>, tokio::task::JoinHandle<()>) {
    let bot = Client::builder(setting(token)).register_commands(false).voice().start().await.unwrap();
    (bot.client().clone(), tokio::spawn(async move { bot.wait().await.unwrap() }))
}

fn tone(hertz: f64, time: Duration) -> Source {
    let sample = |number: u64| (number as f64 * hertz * std::f64::consts::TAU / 48_000.0).sin() * 12_000.0;
    let samples = (0..time.as_millis() as u64 * 48).flat_map(|number| [(sample(number) as i16).to_le_bytes(); 2]);
    Source::pcm(Cursor::new(samples.collect::<Vec<_>>().concat()))
}

/// How many times per second the sound goes from below to above zero.
fn frequency(heard: &[Heard]) -> f64 {
    let left: Vec<i16> = heard.iter().flat_map(|heard| heard.samples.iter().step_by(2).copied()).collect();
    let rises = left.windows(2).filter(|two| two[0] < 0 && two[1] >= 0).count();
    rises as f64 * 48_000.0 / left.len() as f64
}

/// Plays a tone and returns what the other hears of it.
async fn say(call: &Call, listener: &mut Listener, from: UserId, hertz: f64) -> Vec<Heard> {
    let track = call.play(tone(hertz, Duration::from_secs(5)));
    let mut audio = timeout(PATIENCE, listener.next()).await.expect("nobody was heard").unwrap();
    assert_eq!(audio.user(), from);
    let mut heard = Vec::new();
    while let Ok(Some(piece)) = timeout(Duration::from_secs(2), audio.next()).await {
        heard.push(piece);
    }
    track.ended().await.unwrap();
    heard
}

fn check(heard: &[Heard], hertz: f64) {
    let middle = &heard[25..heard.len().min(225)];
    println!("heard {} pieces, {:.1} Hz instead of {hertz}, {:?} long", heard.len(), frequency(middle), heard.last());
    assert!(heard.len() >= 240, "only {} of 250 pieces came", heard.len());
    assert!((frequency(middle) - hertz).abs() < 2.0);
}

async fn same_code(one: &Call, two: &Call) -> String {
    for _ in 0..100 {
        match (one.verification_code(), two.verification_code()) {
            (Some(first), Some(second)) if first == second => return first,
            _ => sleep(Duration::from_millis(100)).await,
        }
    }
    panic!("no common code: {:?} and {:?}", one.verification_code(), two.verification_code());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs two bots, a server and the internet"]
async fn one_bot_hears_the_other() {
    let guild: GuildId = setting("DISCORD_GUILD_ID").parse().unwrap();
    let channel: ChannelId = setting("DISCORD_VOICE_CHANNEL_ID").parse().unwrap();
    let ((speaker, first), (hearer, second)) = tokio::join!(start("DISCORD_TOKEN"), start("DISCORD_TOKEN_2"));
    let (speaking, hearing) = (speaker.voice(), hearer.voice());
    let call = speaking.join(guild, channel).await.unwrap();
    let other = hearing.join(guild, channel).await.unwrap();
    let mut listener = other.listen();
    let mut events = other.events();
    let code = same_code(&call, &other).await;
    println!("both show the code {code}");
    check(&say(&call, &mut listener, speaker.user_id(), 440.0).await, 440.0);

    // With somebody new, everything gets new keys.
    call.leave().await;
    let left = async { while !matches!(events.next().await, Some(CallEvent::Left(_))) {} };
    timeout(PATIENCE, left).await.expect("nobody left");
    let call = speaking.join(guild, channel).await.unwrap();
    let second_code = same_code(&call, &other).await;
    assert_ne!(code, second_code);
    check(&say(&call, &mut listener, speaker.user_id(), 660.0).await, 660.0);

    println!("speaker {:?}, latency {:?}", call.stats(), call.latency());
    drop(listener);
    tokio::join!(call.leave(), other.leave());
    speaker.stop();
    hearer.stop();
    first.await.unwrap();
    second.await.unwrap();
}

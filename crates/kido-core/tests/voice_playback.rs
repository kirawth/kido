//! Plays for a day against a local voice server, and reports frames that were late or never came.
//!
//! `cargo test -p kido-core --release --features voice --test voice_playback -- --ignored --nocapture` prints a line
//! each minute. `VOICE_MINUTES` makes it shorter.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use kido_core::client::Client;
use kido_core::voice::{Call, Source, Stats};
use kido_test::{APPLICATION_ID, FakeDiscord, VoiceServer};
use serde_json::json;
use tokio::time::sleep;

const CALLS: u64 = 3;
const DAY: u64 = 24 * 60;

/// What the voice servers received.
#[derive(Default)]
struct Received {
    frames: AtomicU64,
    /// Numbers that were left out.
    lost: AtomicU64,
    /// The longest time between two frames since the last report, in microseconds.
    longest: AtomicU64,
}

/// Ten seconds of a tone, as samples.
fn tone() -> Vec<u8> {
    let sample = |number: u32| (f64::from(number) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 12_000.0;
    (0..480_000).flat_map(|number| [(sample(number) as i16).to_le_bytes(); 2]).flatten().collect()
}

/// Ten seconds of silence, as Opus in Ogg.
fn opus() -> Vec<u8> {
    let page = |flags: u8, packets: &[&[u8]]| {
        let mut page = [b"OggS\0".as_slice(), &[flags], &[0; 20], &[packets.len() as u8]].concat();
        page.extend(packets.iter().map(|packet| packet.len() as u8));
        page.extend(packets.concat());
        page
    };
    let sound = page(0, &[[0xfc, 0xff, 0xfe].as_slice(); 250]);
    [page(2, &[b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0"]), page(0, &[b"OpusTags"]), sound].concat()
}

/// Keeps two tracks in the queue: samples, samples with another volume, and Opus.
async fn play_forever(call: Call, first: u64) {
    let (tone, opus) = (Arc::<[u8]>::from(tone()), Arc::<[u8]>::from(opus()));
    for number in first..=u64::MAX {
        while call.tracks().len() >= 2 {
            sleep(Duration::from_millis(500)).await;
        }
        match number % 3 {
            0 => call.play(Source::reader(Cursor::new(opus.clone()))),
            1 => call.play(Source::pcm(Cursor::new(tone.clone()))),
            _ => {
                let track = call.play(Source::pcm(Cursor::new(tone.clone())));
                track.set_volume(0.5);
                track
            }
        };
    }
}

async fn count(server: VoiceServer, received: Arc<Received>) {
    let mut last: Option<(Instant, u16)> = None;
    loop {
        let sequence = server.sound().await.sequence;
        let now = Instant::now();
        if let Some((then, before)) = last.replace((now, sequence)) {
            received.longest.fetch_max((now - then).as_micros() as u64, Relaxed);
            received.lost.fetch_add(sequence.wrapping_sub(before).wrapping_sub(1).into(), Relaxed);
        }
        received.frames.fetch_add(1, Relaxed);
    }
}

fn total(calls: &[Call]) -> Stats {
    calls.iter().map(Call::stats).fold(Stats::default(), |mut sum, stats| {
        sum.sent += stats.sent;
        sum.late += stats.late;
        sum.missing += stats.missing;
        sum.refused += stats.refused;
        sum
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a day"]
async fn plays_for_a_day() {
    let minutes = std::env::var("VOICE_MINUTES").map_or(DAY, |minutes| minutes.parse().unwrap());
    let discord = FakeDiscord::start().await;
    let bot = Client::builder("token").api_url(discord.rest.url()).voice().start().await.unwrap();
    let mut gateway = discord.gateway.accept().await;
    gateway.hello(Duration::from_secs(5)).await;
    let identify = gateway.expect(2).await;
    gateway.ready("session", discord.gateway.url(), &identify["d"]["shard"]).await;

    let received = Arc::new(Received::default());
    let mut calls = Vec::new();
    for guild in 1..=CALLS {
        let (server, voice) = (VoiceServer::start().await, bot.client().voice());
        let joining = tokio::spawn(async move { voice.join(guild, 100 + guild).await.unwrap() });
        gateway.expect(4).await;
        let (guild_id, channel) = (guild.to_string(), (100 + guild).to_string());
        let user = APPLICATION_ID.to_string();
        let state = json!({ "guild_id": guild_id, "channel_id": channel, "user_id": user, "session_id": "session" });
        gateway.dispatch("VOICE_STATE_UPDATE", state).await;
        let place = json!({ "guild_id": guild_id, "token": "secret", "endpoint": server.endpoint() });
        gateway.dispatch("VOICE_SERVER_UPDATE", place).await;
        let (mut connection, _) = server.accept_ready().await;
        let call = joining.await.unwrap();
        // Without company, nothing is sent.
        connection.send(json!({ "op": 11, "d": { "user_ids": ["1"] } })).await;
        // Heartbeats are answered while somebody reads.
        tokio::spawn(async move { while connection.next().await.is_ok() {} });
        tokio::spawn(count(server, received.clone()));
        tokio::spawn(play_forever(call.clone(), guild));
        calls.push(call);
    }
    tokio::spawn(async move { while gateway.next().await.is_ok() {} });

    println!("minute,sent,late,missing,refused,received,lost,longest_ms,calls");
    let start = tokio::time::Instant::now();
    for minute in 1..=minutes {
        tokio::time::sleep_until(start + Duration::from_secs(60 * minute)).await;
        let Stats { sent, late, missing, refused, .. } = total(&calls);
        let (frames, lost) = (received.frames.load(Relaxed), received.lost.load(Relaxed));
        let longest = received.longest.swap(0, Relaxed) as f64 / 1_000.0;
        let going = calls.iter().filter(|call| !call.has_ended()).count();
        println!("{minute},{sent},{late},{missing},{refused},{frames},{lost},{longest:.1},{going}");
    }
    let Stats { sent, late, missing, refused, .. } = total(&calls);
    assert!(calls.iter().all(|call| !call.has_ended()), "a call ended");
    assert_eq!((missing, refused), (0, 0));
    assert!(sent >= CALLS * minutes * 60 * 50 * 999 / 1_000, "only {sent} frames were sent");
    assert!(late <= sent / 1_000, "{late} of {sent} frames were late");
}

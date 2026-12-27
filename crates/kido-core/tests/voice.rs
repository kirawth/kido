//! Voice calls against a local voice server.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::io::Cursor;
use std::time::{Duration, Instant};

use kido_core::client::{Client, Running};
use kido_core::model::{ChannelId, GuildId, UserId};
use kido_core::voice::{Call, CallEvent, Source, SourceError, TrackState, VoiceError};
use kido_test::{APPLICATION_ID, Connection, FakeDiscord, VoiceConnection, VoiceServer};
use serde_json::{Value, json};

const GUILD: GuildId = GuildId::new(5);
const CHANNEL: ChannelId = ChannelId::new(6);
const OTHER: ChannelId = ChannelId::new(7);

struct Setup {
    /// Keeps the servers running.
    _discord: FakeDiscord,
    bot: Running<()>,
    gateway: Connection,
    voice: VoiceServer,
}

async fn setup() -> Setup {
    let discord = FakeDiscord::start().await;
    let bot = Client::builder("token").api_url(discord.rest.url()).voice().start().await.unwrap();
    let gateway = discord.gateway.accept_ready().await;
    Setup { _discord: discord, bot, gateway, voice: VoiceServer::start().await }
}

/// Tells the bot where it is.
async fn place(gateway: &mut Connection, channel: Option<ChannelId>) {
    let user = APPLICATION_ID.to_string();
    let state = json!({ "guild_id": GUILD, "channel_id": channel, "user_id": user, "session_id": "session" });
    gateway.dispatch("VOICE_STATE_UPDATE", state).await;
}

async fn announce(gateway: &mut Connection, voice: &VoiceServer) {
    let server = json!({ "guild_id": GUILD, "token": "secret", "endpoint": voice.endpoint() });
    gateway.dispatch("VOICE_SERVER_UPDATE", server).await;
}

/// Lets the bot in where it asks to go.
async fn let_in(gateway: &mut Connection, voice: &VoiceServer) -> Value {
    let request = gateway.expect(4).await["d"].clone();
    let channel: ChannelId = serde_json::from_value(request["channel_id"].clone()).unwrap();
    place(gateway, Some(channel)).await;
    announce(gateway, voice).await;
    request
}

impl Setup {
    async fn join(&mut self) -> (Call, VoiceConnection) {
        let voice = self.bot.client().voice();
        let (gateway, server) = (&mut self.gateway, &self.voice);
        let discord = async {
            let request = let_in(gateway, server).await;
            assert_eq!(request, json!({ "guild_id": "5", "channel_id": "6", "self_mute": false, "self_deaf": true }));
            server.accept_ready().await
        };
        let (call, (connection, identify)) = tokio::join!(voice.join(GUILD, CHANNEL), discord);
        let expected = json!({
            "server_id": "5", "user_id": APPLICATION_ID.to_string(), "session_id": "session", "token": "secret",
            "max_dave_protocol_version": 1,
        });
        assert_eq!(identify, expected);
        (call.unwrap(), connection)
    }
}

#[tokio::test]
async fn joins_and_leaves() {
    let mut setup = setup().await;
    let (call, mut connection) = setup.join().await;
    let mut events = call.events();
    assert_eq!((call.guild(), call.channel()), (GUILD, Some(CHANNEL)));
    assert_eq!(setup.bot.client().voice().calls().len(), 1);

    connection.send(json!({ "op": 11, "d": { "user_ids": ["1", "2", APPLICATION_ID.to_string()] } })).await;
    connection.send(json!({ "op": 13, "d": { "user_id": "1" } })).await;
    for expected in [1, 2] {
        let Some(CallEvent::Joined(user)) = events.next().await else { panic!() };
        assert_eq!(user, UserId::new(expected));
    }
    assert!(matches!(events.next().await, Some(CallEvent::Left(user)) if user.get() == 1));
    assert_eq!(call.users(), [UserId::new(2)]);

    call.leave().await;
    assert!(call.has_ended() && setup.bot.client().voice().call(GUILD).is_none());
    assert_eq!(setup.gateway.expect(4).await["d"]["channel_id"], Value::Null);
    assert!(matches!(events.next().await, Some(CallEvent::Ended(VoiceError::Left))));
    assert!(events.next().await.is_none());
    assert!(call.events().next().await.is_none());
}

#[tokio::test]
async fn moves_with_a_new_session() {
    let mut setup = setup().await;
    let (call, connection) = setup.join().await;
    let mut events = call.events();
    let voice = setup.bot.client().voice();
    let discord = async {
        let_in(&mut setup.gateway, &setup.voice).await;
        setup.voice.accept_ready().await.0
    };
    let (moved, second) = tokio::join!(voice.join(GUILD, OTHER), discord);
    drop(connection);
    assert_eq!((moved.unwrap().channel(), call.channel()), (Some(OTHER), Some(OTHER)));
    assert!(matches!(events.next().await, Some(CallEvent::Reconnecting)));
    assert!(matches!(events.next().await, Some(CallEvent::Connected(OTHER))));

    // Somebody drags it back. Discord hangs up first.
    second.close(4014).await;
    place(&mut setup.gateway, Some(CHANNEL)).await;
    announce(&mut setup.gateway, &setup.voice).await;
    let _third = setup.voice.accept_ready().await;
    assert!(matches!(events.next().await, Some(CallEvent::Reconnecting)));
    assert!(matches!(events.next().await, Some(CallEvent::Connected(CHANNEL))));
}

#[tokio::test]
async fn resumes_with_the_last_number() {
    let mut setup = setup().await;
    let (call, mut connection) = setup.join().await;
    let mut events = call.events();
    connection.send(json!({ "op": 11, "d": { "user_ids": ["1"] }, "seq": 41 })).await;
    assert!(matches!(events.next().await, Some(CallEvent::Joined(_))));
    connection.close(4015).await;
    let mut second = setup.voice.accept().await;
    let resume = second.expect(7).await;
    let expected = json!({ "server_id": "5", "session_id": "session", "token": "secret", "seq_ack": 41 });
    assert_eq!(resume["d"], expected);
    second.send(json!({ "op": 9, "d": null })).await;
    second.send(json!({ "op": 11, "d": { "user_ids": ["1", "2"] }, "seq": 42 })).await;
    assert!(matches!(events.next().await, Some(CallEvent::Joined(user)) if user.get() == 2));
    assert_eq!(call.channel(), Some(CHANNEL));
}

#[tokio::test]
async fn joins_again_when_the_session_is_gone() {
    let mut setup = setup().await;
    let (call, connection) = setup.join().await;
    let mut events = call.events();
    connection.close(4006).await;
    assert!(matches!(events.next().await, Some(CallEvent::Reconnecting)));
    assert_eq!(setup.gateway.expect(4).await["d"]["channel_id"], Value::Null);
    place(&mut setup.gateway, None).await;
    let_in(&mut setup.gateway, &setup.voice).await;
    let _second = setup.voice.accept_ready().await;
    assert!(matches!(events.next().await, Some(CallEvent::Connected(CHANNEL))));
}

#[tokio::test]
async fn goes_back_to_where_it_was_after_a_refused_move() {
    let mut setup = setup().await;
    let (call, connection) = setup.join().await;
    let moving = tokio::spawn(async move { call.join(OTHER).await });
    assert_eq!(setup.gateway.expect(4).await["d"]["channel_id"], "7");
    // Discord says nothing, and later the connection breaks.
    connection.close(4006).await;
    assert_eq!(setup.gateway.expect(4).await["d"]["channel_id"], Value::Null);
    place(&mut setup.gateway, None).await;
    assert_eq!(let_in(&mut setup.gateway, &setup.voice).await["channel_id"], "6");
    let _second = setup.voice.accept_ready().await;
    assert!(!moving.is_finished());
    moving.abort();
}

#[tokio::test]
async fn ends_when_somebody_disconnects_the_bot() {
    let mut setup = setup().await;
    let (call, connection) = setup.join().await;
    connection.close(4014).await;
    place(&mut setup.gateway, None).await;
    assert!(matches!(call.ended().await, VoiceError::Disconnected));

    // Joining once more is a new call.
    let (second, _connection) = setup.join().await;
    assert!(call.has_ended() && !second.has_ended());
}

#[tokio::test]
async fn says_why_it_cannot_join() {
    let discord = FakeDiscord::start().await;
    let bot = Client::builder("token").api_url(discord.rest.url()).start().await.unwrap();
    assert!(matches!(bot.client().voice().join(GUILD, CHANNEL).await, Err(VoiceError::NotEnabled)));

    let mut setup = setup().await;
    let voice = setup.bot.client().voice();
    let discord = async {
        let_in(&mut setup.gateway, &setup.voice).await;
        let mut connection = setup.voice.accept().await;
        connection.expect(0).await;
        connection.close(4017).await;
    };
    let (result, ()) = tokio::join!(voice.join(GUILD, CHANNEL), discord);
    assert!(matches!(result, Err(VoiceError::Refused(4017))));

    // Without the permission, Discord says nothing.
    let result = tokio::time::timeout(Duration::from_secs(15), voice.join(GUILD, CHANNEL)).await.unwrap();
    assert!(matches!(result, Err(VoiceError::NoAnswer)));
}

/// What Discord wants at the end of sound.
const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];

/// An Ogg file with packets of 20 ms. Each one has its number inside.
fn ogg(marks: std::ops::Range<u8>) -> Vec<u8> {
    let page = |flags: u8, packets: &[Vec<u8>]| {
        let mut page = [b"OggS\0".as_slice(), &[flags], &[0; 20], &[packets.len() as u8]].concat();
        page.extend(packets.iter().map(|packet| packet.len() as u8));
        page.extend(packets.concat());
        page
    };
    let packets: Vec<_> = marks.map(|mark| vec![0xfc, mark, 1, 2]).collect();
    let head = page(2, &[b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0".to_vec()]);
    [head, page(0, &[b"OpusTags".to_vec()]), page(0, &packets)].concat()
}

/// Somebody has to be there, or the bot saves itself the trouble.
async fn join_company(setup: &mut Setup) -> (Call, VoiceConnection) {
    let (call, mut connection) = setup.join().await;
    connection.send(json!({ "op": 11, "d": { "user_ids": ["1"] } })).await;
    (call, connection)
}

#[tokio::test]
async fn plays_one_track_after_the_other() {
    let mut setup = setup().await;
    let (call, mut connection) = join_company(&mut setup).await;
    let mut events = call.events();
    let first = call.play(Source::reader(Cursor::new(ogg(0..30))));
    let second = call.play(Source::reader(Cursor::new(ogg(30..50))));
    assert_eq!((call.tracks(), second.state()), (vec![first.clone(), second.clone()], TrackState::Queued));

    let speaking = connection.expect(5).await;
    assert_eq!(speaking["d"], json!({ "speaking": 1, "delay": 0, "ssrc": 1_000 }));
    let start = setup.voice.sound().await;
    let began = Instant::now();
    assert_eq!(start.opus[1], 0);
    for number in 1..55u8 {
        let sound = setup.voice.sound().await;
        // Nothing is missing between the two tracks. Silence follows the last.
        let expected = if number < 50 { vec![0xfc, number, 1, 2] } else { SILENCE.to_vec() };
        assert_eq!(sound.opus, expected);
        assert_eq!(sound.sequence, start.sequence.wrapping_add(number.into()));
        assert_eq!(sound.timestamp, start.timestamp.wrapping_add(u32::from(number) * 960));
    }
    let took = began.elapsed();
    assert!((Duration::from_millis(1_000)..Duration::from_millis(1_300)).contains(&took), "54 frames took {took:?}");
    assert_eq!(connection.expect(5).await["d"]["speaking"], 0);
    assert!(setup.voice.stays_silent(Duration::from_millis(100)).await);

    first.ended().await.unwrap();
    assert_eq!((second.state(), second.position()), (TrackState::Ended, Duration::from_millis(400)));
    assert!(call.tracks().is_empty());
    assert_eq!((call.stats().sent, call.stats().missing), (55, 0));
    let mut order = Vec::new();
    while order.len() < 4 {
        match events.next().await {
            Some(CallEvent::TrackStarted(track)) => order.push((track, true)),
            Some(CallEvent::TrackEnded(track)) => order.push((track, false)),
            _ => {}
        }
    }
    assert_eq!(order, [(first.clone(), true), (first, false), (second.clone(), true), (second, false)]);

    // After a rest, the time that passed shows.
    call.play(Source::reader(Cursor::new(ogg(0..1))));
    let next = setup.voice.sound().await;
    assert_eq!(next.sequence, start.sequence.wrapping_add(55));
    assert!(next.timestamp.wrapping_sub(start.timestamp) > 55 * 960 + 4_000);
}

#[tokio::test]
async fn pauses_seeks_and_stops() {
    let mut setup = setup().await;
    let (call, _connection) = join_company(&mut setup).await;
    let path = std::env::temp_dir().join(format!("kido-play-{}.ogg", std::process::id()));
    std::fs::write(&path, ogg(0..250)).unwrap();
    let track = call.play(Source::file(&path));
    let waiting = call.play(Source::file(&path));
    assert_eq!(setup.voice.sound().await.opus[1], 0);

    track.pause();
    while setup.voice.sound().await.opus != SILENCE {}
    for _ in 1..5 {
        assert_eq!(setup.voice.sound().await.opus, SILENCE);
    }
    assert!(setup.voice.stays_silent(Duration::from_millis(100)).await);
    assert_eq!(track.state(), TrackState::Paused);

    track.seek(Duration::from_secs(4)).unwrap();
    track.resume();
    assert_eq!(setup.voice.sound().await.opus, [0xfc, 200, 1, 2]);
    track.seek(Duration::from_millis(100)).unwrap();
    loop {
        let sound = setup.voice.sound().await.opus;
        if sound[1] == 5 {
            break;
        }
        assert!(sound == SILENCE || sound[1] > 200);
    }

    track.stop();
    while setup.voice.sound().await.opus[1] != 0 {}
    assert_eq!((track.state(), waiting.state()), (TrackState::Ended, TrackState::Playing));
    call.stop();
    waiting.ended().await.unwrap();
    std::fs::remove_file(&path).unwrap();

    let reader = call.play(Source::reader(Cursor::new(ogg(0..200))));
    assert!(matches!(reader.seek(Duration::ZERO), Err(SourceError::CannotSeek)));
    let missing = call.play(Source::file("not/there.ogg"));
    reader.stop();
    assert!(matches!(missing.ended().await, Err(SourceError::Io(_))));

    let last = call.play(Source::reader(Cursor::new(ogg(0..200))));
    call.leave().await;
    assert!(matches!(last.ended().await, Err(SourceError::CallEnded)));
    assert!(matches!(call.play(Source::file(&path)).ended().await, Err(SourceError::CallEnded)));
}

#[tokio::test]
async fn hears_what_it_plays() {
    // The bot encodes a tone, and the server sends it back as if somebody else had said it.
    let mut setup = setup().await;
    let (call, mut connection) = join_company(&mut setup).await;
    let tone = |sample: u32| ((f64::from(sample) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 16_000.0) as i16;
    let samples: Vec<u8> = (0..48_000).flat_map(|sample| [tone(sample).to_le_bytes(); 2].concat()).collect();
    let track = call.play(Source::pcm(Cursor::new(samples)));
    track.set_volume(0.5);

    let mut listener = call.listen();
    assert_eq!(setup.gateway.expect(4).await["d"]["self_deaf"], false);
    loop {
        if connection.expect(15).await["d"]["any"] == 100 {
            break;
        }
    }
    connection.send(json!({ "op": 5, "d": { "user_id": "1", "ssrc": 5, "speaking": 1 } })).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let echo = async {
        for number in 0..50 {
            let sound = setup.voice.sound().await;
            // One gets lost, and nobody knows who says the other.
            if number != 20 {
                setup.voice.send_sound(sound.from, 5, sound.sequence, sound.timestamp, &sound.opus).await;
            }
            setup.voice.send_sound(sound.from, 6, sound.sequence, sound.timestamp, &sound.opus).await;
        }
    };
    let hear = async {
        let mut audio = listener.next().await.unwrap();
        assert_eq!(audio.user(), UserId::new(1));
        let mut heard = Vec::new();
        while heard.len() < 45 {
            heard.push(audio.next().await.unwrap());
        }
        heard
    };
    let (heard, ()) = tokio::join!(hear, echo);
    for (number, heard) in (0..).zip(&heard) {
        assert_eq!((heard.at, heard.samples.len()), (Duration::from_millis(number * 20), 1_920));
    }
    let loudest = heard[5..].iter().flat_map(|heard| &heard.samples).map(|sample| sample.unsigned_abs()).max();
    assert!((7_000..9_000).contains(&loudest.unwrap()), "{loudest:?}");

    drop(listener);
    assert_eq!(setup.gateway.expect(4).await["d"]["self_deaf"], true);
}

//! Voice calls against a local voice server.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kido_core::client::{Client, Running};
use kido_core::model::{ChannelId, GuildId, UserId};
use kido_core::storage::{InMemoryStorage, Storage};
use kido_core::voice::{
    Call, CallEvent, CallRestored, Filters, Repeat, Source, SourceError, Speaker, Speech, TrackState, Transcriber,
    VoiceError,
};
use kido_test::{APPLICATION_ID, Connection, FakeDiscord, VoiceConnection, VoiceServer};
use kodecs_opus::{Decoder, Mapping};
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

/// Discord takes the bot out of the channel when the old shard leaves, and the new one goes back in.
#[tokio::test]
async fn goes_on_when_the_number_of_shards_changes() {
    for hangs_up_first in [true, false] {
        let mut setup = setup().await;
        let (call, mut connection) = setup.join().await;
        let mut events = call.events();
        let client = setup.bot.client().clone();
        let (hang_up, told) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            // Heartbeats are answered until then.
            tokio::select! {
                () = async { while connection.next().await.is_ok() {} } => {}
                _ = told => connection.close(4014).await,
            }
        });
        let changing = tokio::spawn(async move { client.reshard(1).await });
        let mut new = setup._discord.gateway.accept_ready().await;
        assert!(setup.gateway.next().await.is_err());
        // Both come at about the same time, in any order, and the bot may have hung up already.
        if hangs_up_first {
            let _ = hang_up.send(());
            tokio::time::sleep(Duration::from_millis(20)).await;
            place(&mut new, None).await;
        } else {
            place(&mut new, None).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = hang_up.send(());
        }
        changing.await.unwrap().unwrap();
        assert!(new.expect(4).await["d"]["channel_id"].is_null());
        let_in(&mut new, &setup.voice).await;
        let _second = setup.voice.accept_ready().await;
        assert!(matches!(events.next().await, Some(CallEvent::Reconnecting)));
        assert!(matches!(events.next().await, Some(CallEvent::Connected(CHANNEL))));
    }
}

#[tokio::test]
async fn goes_on_after_a_restart() {
    let storage = Arc::new(InMemoryStorage::default());
    let sessions = std::env::temp_dir().join(format!("kido-calls-{}", fastrand::u64(..)));
    let discord = FakeDiscord::start().await;
    let (told, mut restored) = tokio::sync::mpsc::unbounded_channel();
    let start = || {
        let told = told.clone();
        let bot = Client::builder("token").api_url(discord.rest.url()).storage(storage.clone()).voice().keep_calls();
        bot.keep_sessions(&sessions)
            .app_event(move |_, event: Arc<CallRestored>| {
                let _ = told.send(event.call.clone());
                async { Ok(()) }
            })
            .start()
    };
    let [first, second, paused] = [Song::new(0..200), Song::new(200..250), Song::new(0..100)];
    let voice = VoiceServer::start().await;
    let bot = start().await.unwrap();
    let mut gateway = discord.gateway.accept_ready().await;
    let calls = bot.client().voice();
    let (call, _connection) = tokio::join!(calls.join(GUILD, CHANNEL), async {
        let_in(&mut gateway, &voice).await;
        voice.accept_ready().await
    });
    let call = call.unwrap();
    call.play(first.source().named("First"));
    call.play(Source::reader(Cursor::new(ogg(0..10))));
    call.play(second.source());
    call.play(paused.source()).pause();
    call.set_repeat(Repeat::All);
    let heard = marks(&voice, 40).await;
    bot.client().stop();
    let stopping = tokio::spawn(bot.wait());
    while gateway.next().await.is_ok() {}
    stopping.await.unwrap().unwrap();
    let records = storage.list("calls").await.unwrap();
    assert!(!records[0].1.text.contains("song"), "{records:?}");

    // Discord still has the bot in the channel, and only a new arrival gets a voice server.
    let bot = start().await.unwrap();
    let mut gateway = discord.gateway.accept().await;
    gateway.hello(Duration::from_secs(41)).await;
    gateway.expect(6).await;
    gateway.dispatch("RESUMED", json!({})).await;
    assert_eq!(gateway.expect(4).await["d"]["channel_id"], Value::Null);
    place(&mut gateway, None).await;
    assert_eq!(let_in(&mut gateway, &voice).await["channel_id"], "6");
    let _connection = voice.accept_ready().await;
    let call = restored.recv().await.unwrap();
    let on = marks(&voice, 1).await[0];
    let last = heard[heard.len() - 1];
    // It played on until Discord had said goodbye.
    assert!((last..last + 150).contains(&on), "{on} comes after {last}");
    let names: Vec<_> = call.tracks().iter().map(|track| track.name().map(str::to_owned)).collect();
    assert_eq!((names, call.repeat()), (vec![Some("First".to_owned()), None, None], Repeat::All));
    call.skip();
    assert_eq!(call.tracks()[1].state(), TrackState::Queued);

    // A call that is over does not come back.
    call.leave().await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !storage.list("calls").await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    drop(bot);
    let _ = std::fs::remove_file(sessions);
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

/// A file with packets that have these numbers inside.
struct Song(std::path::PathBuf);

impl Song {
    fn new(marks: std::ops::Range<u8>) -> Self {
        let path = std::env::temp_dir().join(format!("kido-song-{}-{}.ogg", std::process::id(), fastrand::u64(..)));
        std::fs::write(&path, ogg(marks)).unwrap();
        Self(path)
    }

    fn source(&self) -> Source {
        Source::file(&self.0)
    }
}

impl Drop for Song {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The numbers of the next packets that are not silence.
async fn marks(voice: &VoiceServer, count: usize) -> Vec<u8> {
    let mut marks = Vec::new();
    while marks.len() < count {
        let opus = voice.sound().await.opus;
        if opus != SILENCE {
            marks.push(opus[1]);
        }
    }
    marks
}

#[tokio::test]
async fn changes_the_order_of_the_queue() {
    let mut setup = setup().await;
    let (call, _connection) = join_company(&mut setup).await;
    let songs: Vec<_> = (0..5).map(|number| Song::new(number * 10..number * 10 + 3)).collect();
    let [a, b, c, d, e] = songs.as_slice() else { panic!() };
    let long = Song::new(100..200);
    let first = call.play(long.source());
    marks(&setup.voice, 1).await;
    let (b, c, d) = (call.play(b.source()), call.play(c.source()), call.play(d.source()));
    let a = call.play_next(a.source());
    d.move_to(0);
    b.move_to(99);
    assert_eq!(call.tracks(), [&first, &d, &a, &c, &b].map(Clone::clone));
    c.stop();
    assert_eq!((c.state(), call.tracks().len()), (TrackState::Ended, 4));
    call.skip();
    let mut heard = marks(&setup.voice, 9).await;
    heard.retain(|mark| *mark < 100);
    assert_eq!(heard, [30, 31, 32, 0, 1, 2, 10, 11, 12][..heard.len()]);
    b.ended().await.unwrap();
    assert_eq!(call.history(), [&first, &d, &a, &b].map(Clone::clone), "what was never heard is no history");

    // Back to the last one, and from there to one far behind.
    assert_eq!(call.previous(), Some(b.clone()));
    assert_eq!(b.state(), TrackState::Queued);
    let (_, last) = (call.play(long.source()), call.play(e.source()));
    call.skip_to(&last);
    while !marks(&setup.voice, 1).await.contains(&42) {}
    last.ended().await.unwrap();

    let waiting: Vec<_> = (0..30).map(|_| call.play(long.source())).collect();
    call.shuffle();
    let mixed = call.tracks();
    assert_eq!((mixed.len(), &mixed[0]), (30, &waiting[0]));
    assert!(mixed != waiting && waiting.iter().all(|track| mixed.contains(track)));
}

#[tokio::test]
async fn repeats() {
    let mut setup = setup().await;
    let (call, _connection) = join_company(&mut setup).await;
    let (one, two) = (Song::new(0..3), Song::new(10..13));
    call.set_repeat(Repeat::One);
    let (first, _second) = (call.play(one.source()), call.play(two.source()));
    assert_eq!(marks(&setup.voice, 7).await, [0, 1, 2, 0, 1, 2, 0]);
    assert!(call.history().is_empty() && first.state() == TrackState::Playing);
    call.set_repeat(Repeat::All);
    while marks(&setup.voice, 1).await != [2] {}
    assert_eq!(marks(&setup.voice, 9).await, [10, 11, 12, 0, 1, 2, 10, 11, 12]);
    assert_eq!(call.tracks().len(), 2);

    // What was stopped does not come again, and neither does what cannot be read.
    first.stop();
    call.play(Source::file("not/there.ogg"));
    while marks(&setup.voice, 1).await != [12] {}
    assert_eq!(marks(&setup.voice, 3).await, [10, 11, 12]);
    assert_eq!(call.tracks().len(), 1);
}

/// A second of a tone, as samples.
fn tone(loudness: f64, seconds: u32) -> Source {
    let sample = move |at: u32| (f64::from(at) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * loudness;
    let samples: Vec<u8> =
        (0..48_000 * seconds).flat_map(|at| [(sample(at) as i16).to_le_bytes(); 2].concat()).collect();
    Source::pcm(Cursor::new(samples))
}

/// How loud each of the next frames is, as an average.
async fn loudness(voice: &VoiceServer, decoder: &mut Decoder, count: usize) -> Vec<f32> {
    // Not what came while nobody looked.
    while tokio::time::timeout(Duration::from_millis(5), voice.sound()).await.is_ok() {}
    let mut frames = Vec::new();
    for _ in 0..count {
        let mut samples = [0.0; 1_920];
        decoder.decode_float(&voice.sound().await.opus, &mut samples).unwrap();
        frames.push((samples.iter().map(|sample| sample * sample).sum::<f32>() / 1_920.0).sqrt());
    }
    frames
}

#[tokio::test]
async fn fades_from_one_into_the_next_and_plays_over_it() {
    let mut setup = setup().await;
    let (call, _connection) = join_company(&mut setup).await;
    let mut decoder = Decoder::new(48_000, &Mapping::family0(2).unwrap()).unwrap();
    call.set_fade(Duration::from_millis(400));
    let (one, two) = (call.play(tone(16_000.0, 1)), call.play(tone(16_000.0, 2)));
    let start = Instant::now();
    let heard = loudness(&setup.voice, &mut decoder, 75).await;
    // Both are the same tone, so together they are louder than one, and there is no gap.
    assert!(heard[5..70].iter().all(|loud| *loud > 0.25), "{heard:?}");
    one.ended().await.unwrap();
    assert_eq!(two.state(), TrackState::Playing);
    two.ended().await.unwrap();
    let took = start.elapsed();
    assert!((2_500..2_900).contains(&took.as_millis()), "3 seconds that share 0.4 took {took:?}");

    call.set_fade(Duration::ZERO);
    let music = call.play(tone(16_000.0, 3));
    let before = loudness(&setup.voice, &mut decoder, 30).await[29];
    let speech = call.play_over(tone(0.0, 1));
    let during = loudness(&setup.voice, &mut decoder, 40).await[39];
    assert!((during / before - 0.3).abs() < 0.03, "{before} became {during}");
    assert_eq!(call.tracks(), [music]);
    speech.ended().await.unwrap();
    let after = loudness(&setup.voice, &mut decoder, 30).await[29];
    assert!((after / before - 1.0).abs() < 0.03, "{before} became {after}");

    // Also when there is nothing else, and the filters are for the queue alone.
    call.stop();
    call.set_filters(Filters::new().speed(2.0));
    assert_eq!(call.filters(), Filters::new().speed(2.0));
    let start = Instant::now();
    call.play_over(tone(1_000.0, 1)).ended().await.unwrap();
    assert!(start.elapsed() > Duration::from_millis(900));
    let start = Instant::now();
    call.play(tone(1_000.0, 2)).ended().await.unwrap();
    assert!((900..1_300).contains(&start.elapsed().as_millis()), "{:?}", start.elapsed());
}

#[tokio::test]
async fn waits_and_leaves_when_it_is_alone() {
    let mut setup = setup().await;
    let (call, mut connection) = join_company(&mut setup).await;
    call.pause_when_alone(true);
    let song = Song::new(0..250);
    let track = call.play(song.source());
    marks(&setup.voice, 5).await;
    connection.send(json!({ "op": 13, "d": { "user_id": "1" } })).await;
    while setup.voice.sound().await.opus != SILENCE {}
    for _ in 1..5 {
        setup.voice.sound().await;
    }
    assert!(setup.voice.stays_silent(Duration::from_millis(200)).await);
    let position = track.position();
    connection.send(json!({ "op": 11, "d": { "user_ids": ["2"] } })).await;
    assert_eq!(u128::from(marks(&setup.voice, 1).await[0]), position.as_millis() / 20);

    call.leave_when_alone(Some(Duration::from_millis(300)));
    connection.send(json!({ "op": 13, "d": { "user_id": "2" } })).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    connection.send(json!({ "op": 11, "d": { "user_ids": ["3"] } })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.has_ended(), "somebody came back");
    connection.send(json!({ "op": 13, "d": { "user_id": "3" } })).await;
    let start = Instant::now();
    assert!(matches!(call.ended().await, VoiceError::Left));
    assert!(start.elapsed() > Duration::from_millis(250));
}

/// Two people speak: user 1 with source 5, user 2 with source 6. Sends what the bot plays back as their words.
async fn company_speaks(setup: &Setup, connection: &mut VoiceConnection, frames: u32) {
    loop {
        if connection.expect(15).await["d"]["any"] == 100 {
            break;
        }
    }
    for (user, ssrc) in [("1", 5), ("2", 6)] {
        connection.send(json!({ "op": 5, "d": { "user_id": user, "ssrc": ssrc, "speaking": 1 } })).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    while tokio::time::timeout(Duration::from_millis(5), setup.voice.sound()).await.is_ok() {}
    for _ in 0..frames {
        let sound = setup.voice.sound().await;
        for ssrc in [5, 6] {
            setup.voice.send_sound(sound.from, ssrc, sound.sequence, sound.timestamp, &sound.opus).await;
        }
    }
}

/// How loud each frame of a recording is, and how many there are.
fn read_recording(path: &std::path::Path) -> Vec<f32> {
    let file = std::fs::read(path).unwrap();
    let (mut rest, mut packets) = (file.as_slice(), Vec::new());
    while !rest.is_empty() {
        assert_eq!(&rest[..4], b"OggS");
        let count = usize::from(rest[26]);
        let (sizes, mut data) = rest[27..].split_at(count);
        let mut packet = Vec::new();
        for size in sizes {
            let (part, after) = data.split_at((*size).into());
            (packet, data) = ([packet, part.to_vec()].concat(), after);
            if *size < 255 {
                packets.push(std::mem::take(&mut packet));
            }
        }
        rest = data;
    }
    assert!(packets[0].starts_with(b"OpusHead") && packets[1].starts_with(b"OpusTags"));
    let mut decoder = Decoder::new(48_000, &Mapping::family0(2).unwrap()).unwrap();
    let loudness = |packet: &Vec<u8>| {
        let mut samples = [0.0; 1_920];
        decoder.decode_float(packet, &mut samples).unwrap();
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / 1_920.0).sqrt()
    };
    packets[2..].iter().map(loudness).collect()
}

#[tokio::test]
async fn records_those_who_agreed() {
    let mut setup = setup().await;
    let (call, mut connection) = join_company(&mut setup).await;
    let folder = std::env::temp_dir().join(format!("kido-record-{}", fastrand::u64(..)));
    call.play(tone(8_000.0, 20));

    let recording = call.record(&folder);
    recording.allow(1);
    assert_eq!(recording.allowed(), [UserId::new(1)]);
    company_speaks(&setup, &mut connection, 50).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(recording.stop().await.unwrap(), [folder.join("1.opus")], "nobody asked the other one");
    let frames = read_recording(&folder.join("1.opus"));
    // They began to speak after the recording did.
    assert!(frames[0] < 0.001, "{frames:?}");
    let loud = frames.iter().filter(|loud| (0.01..0.19).contains(*loud)).count();
    assert!((45..=51).contains(&loud), "{loud} of {} frames: {frames:?}", frames.len());

    let recording = call.record_mixed(folder.join("all.ogg"));
    recording.allow(1);
    recording.allow(2);
    company_speaks(&setup, &mut connection, 50).await;
    recording.forbid(2);
    assert_eq!(recording.stop().await.unwrap(), [folder.join("all.ogg")]);
    // How loud two are together depends on how many milliseconds apart they arrive, and `record.rs` tests the sum.
    let frames = read_recording(&folder.join("all.ogg"));
    let heard = frames.iter().filter(|loud| (0.005..0.37).contains(*loud)).count();
    assert!((45..=60).contains(&heard), "{heard} of {}: {frames:?}", frames.len());
    assert!(matches!(call.record(&folder).stop().await.as_deref(), Ok([])));

    // It can be played like any other file.
    call.stop();
    let length = Instant::now();
    call.play(Source::file(folder.join("all.ogg"))).ended().await.unwrap();
    assert!(length.elapsed() > Duration::from_secs(1));
    if let Ok(path) = std::env::var("KEEP_RECORDING") {
        std::fs::copy(folder.join("all.ogg"), path).unwrap();
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

struct Parrot;

impl Speaker for Parrot {
    async fn speak(&self, text: &str) -> kido_core::Result<Source> {
        if text.is_empty() { Err("nothing to say".into()) } else { Ok(tone(8_000.0, text.len() as u32)) }
    }
}

impl Transcriber for Parrot {
    async fn transcribe(&self, speech: Speech) -> kido_core::Result<String> {
        Ok(format!(" {} s from {} ", speech.length().as_secs(), speech.user))
    }
}

#[tokio::test]
async fn speaks_and_understands() {
    let mut setup = setup().await;
    let (call, mut connection) = join_company(&mut setup).await;
    call.say(&Parrot, "hello").await.unwrap();
    assert!(call.say(&Parrot, "").await.is_err());
    let mut transcripts = call.transcribe(Parrot, |user| user.get() == 2);
    company_speaks(&setup, &mut connection, 60).await;
    let heard = transcripts.next().await.unwrap().unwrap();
    assert_eq!((heard.user.get(), heard.text.as_str()), (2, "1 s from 2"));
    assert!(!format!("{heard:?}").contains("1 s"), "what people say stays out of the log");
    call.leave().await;
    assert!(transcripts.next().await.is_none());
}

#[tokio::test]
async fn speaks_on_a_stage_and_sets_the_status() {
    use kido_test::Reply;

    let mut setup = setup().await;
    let (call, _connection) = setup.join().await;
    let rest = &setup._discord.rest;
    let state = "/guilds/5/voice-states/@me";
    for (method, path) in [
        ("DELETE", "/stage-instances/6"),
        ("PATCH", state),
        ("PATCH", "/guilds/5/voice-states/9"),
        ("PUT", "/channels/6/voice-status"),
        ("POST", "/channels/6/send-soundboard-sound"),
    ] {
        rest.always(method, path, Reply::status(204));
    }
    let stage = json!({
        "id": "1", "guild_id": "5", "channel_id": "6", "topic": "Rust", "privacy_level": 2,
        "discoverable_disabled": false, "guild_scheduled_event_id": null,
    });
    rest.always("POST", "/stage-instances", Reply::json(stage));
    assert_eq!(call.start_stage("Rust").await.unwrap().topic, "Rust");
    call.ask_to_speak().await.unwrap();
    call.speak_on_stage().await.unwrap();
    call.let_speak(9, true).await.unwrap();
    call.leave_stage().await.unwrap();
    call.end_stage().await.unwrap();
    call.set_status("Now: a song").await.unwrap();
    let sound = json!({ "name": "quack", "sound_id": "1", "volume": 1.0, "emoji_id": null, "emoji_name": "🦆",
        "guild_id": "77", "available": true });
    call.play_soundboard(&serde_json::from_value(sound).unwrap()).await.unwrap();

    let body =
        |method: &str, path: &str| rest.received(method, path).into_iter().map(|sent| sent.json()).collect::<Vec<_>>();
    assert_eq!(body("POST", "/stage-instances"), [json!({ "topic": "Rust", "channel_id": "6" })]);
    let own = body("PATCH", state);
    assert!(own[0]["request_to_speak_timestamp"].is_string() && own[0]["channel_id"] == "6");
    assert_eq!(
        own[1..],
        [json!({ "channel_id": "6", "suppress": false }), json!({ "channel_id": "6", "suppress": true })]
    );
    assert_eq!(body("PATCH", "/guilds/5/voice-states/9"), [json!({ "channel_id": "6", "suppress": false })]);
    assert_eq!(body("PUT", "/channels/6/voice-status"), [json!({ "status": "Now: a song" })]);
    assert_eq!(
        body("POST", "/channels/6/send-soundboard-sound"),
        [json!({ "sound_id": "1", "source_guild_id": "77" })]
    );
}

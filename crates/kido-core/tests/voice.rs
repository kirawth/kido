//! Voice calls against a local voice server.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::time::Duration;

use kido_core::client::{Client, Running};
use kido_core::model::{ChannelId, GuildId, UserId};
use kido_core::voice::{Call, CallEvent, VoiceError};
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

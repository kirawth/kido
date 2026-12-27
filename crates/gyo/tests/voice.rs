//! The mode `voice` against a fake voice server.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

mod support;

use gyo::Gyo;
use kido::prelude::*;
use kido::voice::Source;
use kido_test::{APPLICATION_ID, FakeDiscord, VoiceServer};
use serde_json::json;
use support::*;

#[tokio::test]
async fn shows_calls_and_leaves_them() {
    let (bot, log) = bot(Gyo::builder());
    let mut console = Console { bot: start_with(FakeDiscord::start().await, bot.voice()).await, log, next: 5000 };
    assert!(text(&console.say("!gyo voice").await).contains("0 calls"));

    let (server, voice) = (VoiceServer::start().await, console.bot.running.client().voice());
    let gateway = &mut console.bot.gateway;
    let discord = async {
        gateway.expect(4).await;
        let user = APPLICATION_ID.to_string();
        let state = json!({ "guild_id": GUILD, "channel_id": "77", "user_id": user, "session_id": "session" });
        gateway.dispatch("VOICE_STATE_UPDATE", state).await;
        let place = json!({ "guild_id": GUILD, "token": "secret", "endpoint": server.endpoint() });
        gateway.dispatch("VOICE_SERVER_UPDATE", place).await;
        server.accept_ready().await.0
    };
    let guild: GuildId = GUILD.parse().unwrap();
    let (call, _connection) = tokio::join!(voice.join(guild, 77), discord);
    let call = call.unwrap();
    let track = call.play(Source::pcm(tokio::io::repeat(0)));

    let shown = console.say("!gyo voice").await;
    assert!([GUILD, "77", "1 call", "0 more"].iter().all(|part| text(&shown).contains(part)), "{shown}");
    assert!(text(&console.say("!gyo vc stop 1").await).contains("in no voice channel there"));
    assert!(text(&console.say(&format!("!gyo vc stop {GUILD}")).await).contains("has ended"));
    track.ended().await.unwrap();
    assert!(text(&console.say(&format!("!gyo voice leave {GUILD}")).await).contains("has left"));
    assert!(call.has_ended());
    console.bot.stop().await;
}

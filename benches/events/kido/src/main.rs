//! Kido with a handler for every event of the mix, or only for messages.

use bench_common::{METER, env};
use kido::model::event::*;
use kido::prelude::*;

macro_rules! handle {
    ($bot:expr, $($event:ident)*) => {
        $bot$(.event(|_, _: std::sync::Arc<$event>| async {
            METER.handled();
            Ok(())
        }))*
    };
}

#[tokio::main]
async fn main() -> kido::Result {
    let mut bot = Client::builder(env("DISCORD_TOKEN")).api_url(env("BENCH_API")).intents(Intents::all()).event(
        |_, _: std::sync::Arc<Ready>| async {
            METER.ready();
            Ok(())
        },
    );
    bot = handle!(bot, MessageCreate);
    if env("BENCH_HANDLE") == "all" {
        bot = handle!(bot, MessageUpdate MessageDelete MessageReactionAdd MessageReactionRemove TypingStart PresenceUpdate
            GuildMemberAdd GuildMemberUpdate GuildMemberRemove VoiceStateUpdate ChannelUpdate GuildRoleUpdate);
    }
    bot.run().await
}

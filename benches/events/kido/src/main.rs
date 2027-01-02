//! Kido with a handler for every event of the mix, or only for messages. With `BENCH_CACHE`, it also keeps
//! everything that the other libraries keep by default.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bench_common::{METER, env, filled};
use kido::cache::{Caching, InMemory, Policy};
use kido::model::event::*;
use kido::model::presence::Presence;
use kido::model::*;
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
    if std::env::var_os("BENCH_CACHE").is_some() {
        let all = Policy::new();
        let caching = Caching::new(InMemory)
            .keep::<Guild>(all)
            .keep::<Channel>(all)
            .keep::<Role>(all)
            .keep::<Emoji>(all)
            .keep::<User>(all)
            .keep::<Member>(all)
            .keep::<Presence>(all)
            .keep::<VoiceState>(all)
            .keep::<Message>(all);
        bot = bot.cache(caching).event(|_, _: std::sync::Arc<GuildCreate>| async {
            static GUILDS: AtomicUsize = AtomicUsize::new(1);
            if GUILDS.fetch_add(1, Ordering::Relaxed).to_string() == env("BENCH_GUILDS") {
                tokio::time::sleep(Duration::from_secs(2)).await;
                filled();
            }
            Ok(())
        });
    }
    bot.run().await
}

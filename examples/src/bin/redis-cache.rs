//! `/server` answers from a cache in Redis, which is still there after a restart.
//!
//! Start Redis first, for example with `docker run --rm -p 6379:6379 redis`.

use std::sync::Arc;
use std::time::Duration;

use kido::cache::{Caching, Policy, Projection};
use kido::prelude::*;
use kido::redis::Redis;
use serde::{Deserialize, Serialize};

/// The only fields of a channel that this bot needs. Nothing else is stored.
#[derive(Clone, Serialize, Deserialize)]
struct ChannelName {
    name: String,
    is_voice: bool,
}

impl Projection for ChannelName {
    type Of = Channel;

    fn project(channel: &Channel) -> Self {
        Self { name: channel.name.clone().unwrap_or_default(), is_voice: channel.kind == ChannelType::GuildVoice }
    }
}

/// Show what the bot knows about this server
#[derive(Command)]
#[command(contexts(Guild))]
struct Server;

impl<S: State> Run<S> for Server {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(id) = ctx.guild_id() else { return Ok(()) };
        // Without Redis, nothing is found and the bot asks Discord instead.
        let guild = match ctx.cache().get::<Guild>(id).await {
            Some(guild) => guild,
            None => Arc::new(ctx.http().get_guild(id).await?),
        };
        let channels = ctx.cache().list::<ChannelName>(id).await;
        let voice = channels.iter().filter(|(_, channel)| channel.is_voice).count();
        let first = channels.first().map_or("none".to_owned(), |(_, channel)| channel.name.clone());
        ctx.reply(format!("**{}** has {} channels, {voice} for voice. One is {first}.", guild.name, channels.len()))
            .await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let token = kido_examples::setup()?;
    let url = std::env::var("REDIS_URL").unwrap_or("redis://127.0.0.1".to_owned());
    let redis = Redis::connect(&url).await?.prefix("example");
    let day = Policy::new().ttl(Duration::from_secs(24 * 60 * 60));
    let caching = Caching::new(redis).keep::<Guild>(day).keep::<ChannelName>(day.limit(10_000));
    Client::builder(token).cache(caching).command::<Server>().run().await
}

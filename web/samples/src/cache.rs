//! Caches.

use std::time::Duration;

use kido::cache::{Caching, InMemory, Policy};
use kido::client::ClientBuilder;
use kido::prelude::*;

fn bot(token: &str) -> ClientBuilder<()> {
    // #region keep
    let caching = Caching::new(InMemory)
        .keep::<Guild>(Policy::new())
        .keep::<Channel>(Policy::new())
        .keep::<Message>(
            Policy::new().limit(1_000).ttl(Duration::from_secs(60 * 60)),
        );
    Client::builder(token).cache(caching)
    // #endregion
}

fn permissions(token: &str) -> ClientBuilder<()> {
    // #region permissions
    Client::builder(token).cache(Caching::new(InMemory).keep_permissions())
    // #endregion
}

async fn read<S: State>(
    ctx: Context<S>,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> kido::Result {
    // #region read
    let guild = ctx.cache().get::<Guild>(guild_id).await;
    // Things inside a guild need its ID as well.
    let channel = ctx.cache().get::<Channel>((guild_id, channel_id)).await;
    let channels = ctx.cache().list::<Channel>(guild_id).await;
    // #endregion
    println!("{guild:?} {channel:?} {}", channels.len());
    Ok(())
}

// #region projection
mod projection {
    use kido::cache::Projection;
    use kido::prelude::*;
    use serde::{Deserialize, Serialize};

    /// All this bot needs to know about a channel.
    #[derive(Clone, Serialize, Deserialize)]
    pub struct ChannelName(pub Box<str>);

    impl Projection for ChannelName {
        type Of = Channel;

        fn project(channel: &Channel) -> Self {
            Self(channel.name.as_deref().unwrap_or_default().into())
        }
    }
}
// #endregion

async fn redis(token: &str) -> kido::Result<ClientBuilder<()>> {
    // #region redis
    let redis = kido::redis::Redis::connect("redis://127.0.0.1")
        .await?
        .prefix("my-bot");
    let week = Policy::new().ttl(Duration::from_secs(7 * 24 * 60 * 60));
    let bot = Client::builder(token)
        // Kept across restarts.
        .cache(
            Caching::new(redis).keep::<Guild>(week).keep::<Channel>(week),
        )
        // Read often, and cheap to lose.
        .cache(
            Caching::new(InMemory)
                .keep::<projection::ChannelName>(Policy::new()),
        );
    // #endregion
    Ok(bot)
}

async fn near(token: &str) -> kido::Result<ClientBuilder<()>> {
    // #region redis-near
    let redis = kido::redis::Redis::connect("redis://127.0.0.1")
        .await?
        .prefix("my-bot")
        .near(Duration::from_secs(5));
    let bot = Client::builder(token)
        .cache(Caching::new(redis).keep::<Guild>(Policy::new()));
    // #endregion
    Ok(bot)
}

async fn cooldowns(token: &str) -> kido::Result<ClientBuilder<()>> {
    // #region redis-cooldowns
    let redis = kido::redis::Redis::connect("redis://127.0.0.1")
        .await?
        .prefix("my-bot");
    let bot = Client::builder(token).cooldowns(redis);
    // #endregion
    Ok(bot)
}

mod more {
    use kido::cache::{Caching, InMemory, Policy};
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    async fn search<S: State>(
        ctx: &Context<S>,
        guild: GuildId,
        role: RoleId,
    ) {
        // #region search
        let team = ctx
            .cache()
            .search::<Member>(guild, |member| member.roles.contains(&role))
            .await;
        // #endregion
        drop(team);
    }

    fn saved(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        // #region saved
        let messages = Caching::new(InMemory::saved_in("cache"))
            .keep::<Message>(Policy::new().limit(10_000));
        // #endregion
        bot.cache(messages)
    }

    // #region refresh
    async fn load_bans<S: State>(
        client: &Client<S>,
        guild: GuildId,
    ) -> kido::Result {
        let repaired = client.refresh_cache::<Ban>(guild).await?;
        println!("{} bans were missing", repaired.added);
        Ok(())
    }
    // #endregion
}

//! Several processes.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::gateway::ShardStatus;
use kido::prelude::*;

mod start {
    // #region start
    use std::time::Duration;

    use kido::cache::{Caching, Policy};
    use kido::cluster::Cluster;
    use kido::prelude::*;
    use kido::redis::Redis;

    #[tokio::main]
    async fn main() -> kido::Result {
        let redis =
            Redis::connect("redis://127.0.0.1").await?.prefix("my-bot");
        let week = Policy::new().ttl(Duration::from_secs(7 * 24 * 60 * 60));
        Client::builder(std::env::var("DISCORD_TOKEN")?)
            .cluster(Cluster::new(redis.clone()))
            .cache(Caching::new(redis).keep::<Guild>(week))
            .run()
            .await
    }
    // #endregion
}

fn answer(bot: ClientBuilder<()>) -> ClientBuilder<()> {
    // #region answer
    bot.on_ask("shards", |client, _question| async move {
        let shards = client.shards().iter();
        let here =
            shards.filter(|shard| shard.status != ShardStatus::Elsewhere);
        Ok(here.count().into())
    })
    // #endregion
}

async fn ask(client: Client<()>) -> kido::Result {
    // #region ask
    let Some(peers) = client.peers() else { return Ok(()) };
    let answers = peers.ask("shards", (), Duration::from_secs(2)).await?;
    for (process, answer) in answers {
        println!("{process} runs {}", answer?);
    }
    // #endregion
    Ok(())
}

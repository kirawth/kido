//! Several processes.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::cluster::Question;
use kido::prelude::*;
use serde::{Deserialize, Serialize};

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

// #region question
/// How many songs wait in a server.
#[derive(Serialize, Deserialize)]
struct SongsLeft {
    guild: GuildId,
}

impl Question for SongsLeft {
    const NAME: &'static str = "songs_left";
    type Answer = usize;
}
// #endregion

fn answer(bot: ClientBuilder<Songs>) -> ClientBuilder<Songs> {
    // #region answer
    bot.on_ask(async |client, question: SongsLeft| {
        Ok(client.state().waiting(question.guild))
    })
    // #endregion
}

struct Songs;

impl Songs {
    fn waiting(&self, _guild: GuildId) -> usize {
        0
    }
}

async fn ask(client: Client<Songs>, guild: GuildId) -> kido::Result {
    let wait = Duration::from_secs(2);
    // #region ask
    let songs = client.ask_guild(guild, &SongsLeft { guild }, wait).await?;
    // #endregion
    // #region ask_all
    let Some(peers) = client.peers() else { return Ok(()) };
    for (process, answer) in peers.ask(&SongsLeft { guild }, wait).await? {
        match answer {
            Ok(songs) => println!("{process}: {songs}"),
            Err(error) => println!("{process}: {error}"),
        }
    }
    // #endregion
    println!("{songs}");
    Ok(())
}

async fn totals(client: Client<()>) -> kido::Result {
    // #region totals
    let totals = client.totals().await?;
    println!("{} servers, {} members", totals.guilds, totals.members);
    // #endregion
    Ok(())
}

async fn move_one(client: Client<()>) -> kido::Result {
    let Some(peers) = client.peers() else { return Ok(()) };
    // #region move
    let processes = peers.list().await?;
    let quiet = processes.iter().min_by_key(|process| process.memory);
    if let Some(quiet) = quiet {
        peers.move_shard(7, &quiet.id).await?;
    }
    // #endregion
    Ok(())
}

async fn reshard(client: Client<Songs>) -> kido::Result {
    // #region reshard
    client.reshard(8).await?;
    // #endregion
    Ok(())
}

fn keep(token: &str) -> ClientBuilder<()> {
    // #region keep
    Client::builder(token).keep_sessions("sessions").auto_reshard()
    // #endregion
}

//! Settings in a file.

mod main {
    // #region load
    use kido::config::Config;
    use kido::prelude::*;

    #[tokio::main]
    async fn main() -> kido::Result {
        let config = Config::load("kido.toml")?;
        let token = std::env::var("DISCORD_TOKEN")?;
        Client::builder(token).config(&config).run().await
    }
    // #endregion
}

mod own {
    use gyo::Gyo;
    use kido::client::ClientBuilder;
    use kido::config::Config;

    // #region own
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Tickets {
        category: kido::model::ChannelId,
        #[serde(default)]
        limit: Option<u32>,
    }

    fn tickets(config: &Config) -> kido::Result<Tickets> {
        Ok(config.section("tickets")?)
    }
    // #endregion

    fn gyo(bot: ClientBuilder<()>, config: &Config) -> ClientBuilder<()> {
        // #region gyo
        bot.config(config).plugin(Gyo::builder().config(config).build())
        // #endregion
    }
}

//! Texts in several languages, and what users buy.

mod texts {
    // #region use
    use kido::prelude::*;

    kido::languages!(
        /// Everything the bot says.
        pub struct Texts("languages", default = "en-US");
    );

    /// Say hello
    #[derive(Command)]
    struct Hello;

    impl<S: State> Run<S> for Hello {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let texts = Texts::of(&ctx).await;
            ctx.reply(texts.hello(ctx.user().mention())).await?;
            // The number comes first: "1 member", "5 members".
            ctx.reply(texts.members(5)).await?;
            Ok(())
        }
    }
    // #endregion

    // #region complete
    #[test]
    fn everything_is_translated() {
        assert_eq!(Texts::MISSING, [""; 0]);
    }
    // #endregion
}

mod choose {
    use kido::client::ClientBuilder;
    use kido::prelude::*;
    use kido::settings::Settings;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Config {
        language: Option<Locale>,
    }

    impl Settings for Config {
        const NAME: &'static str = "config";
    }

    fn add(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        // #region choose
        bot.language(|ctx| async move {
            let config =
                ctx.client().settings::<Config>(ctx.guild_id()?).await;
            config.ok()?.language.clone()
        })
        // #endregion
    }
}

mod premium {
    // #region premium
    use kido::prelude::*;
    use kido::premium::HasSku;

    /// The ID is on the page of the product in the Developer Portal.
    type Gold = HasSku<1234567890>;

    /// Draw a picture
    #[derive(Command)]
    #[command(middleware = Gold)]
    struct Draw;

    impl<S: State> Run<S> for Draw {
        async fn run(self, ctx: Context<S, Gold>) -> kido::Result {
            ctx.reply("🎨").await?;
            Ok(())
        }
    }
    // #endregion

    async fn limit<S: State>(ctx: Context<S>) -> kido::Result {
        // #region sku
        let gold = SkuId::new(1234567890);
        let limit = if ctx.has_sku(gold).await? { 100 } else { 10 };
        // #endregion
        println!("{limit}");
        Ok(())
    }

    fn unlocked(token: &str) -> kido::client::ClientBuilder<()> {
        // #region unlock
        Client::builder(token).unlock_premium(cfg!(debug_assertions))
        // #endregion
    }
}

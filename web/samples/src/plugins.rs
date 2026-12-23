//! Plugins.

// #region plugin
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kido::client::ClientBuilder;
use kido::plugin::Plugin;
use kido::prelude::*;

/// Counts the bot's requests and adds `/requests` to show the number.
pub struct RequestCounter;

#[derive(Default)]
struct Count(AtomicU64);

impl<S: State> Plugin<S> for RequestCounter {
    fn install(self, bot: ClientBuilder<S>) -> ClientBuilder<S> {
        let count = Arc::new(Count::default());
        let counting = count.clone();
        bot.extension(count)
            .observe_requests(move |_| {
                counting.0.fetch_add(1, Ordering::Relaxed);
            })
            .command::<Requests>()
    }
}

/// Show how many requests the bot has made
#[derive(Command)]
struct Requests;

impl<S: State> Run<S> for Requests {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let count = ctx
            .client()
            .extension::<Arc<Count>>()
            .ok_or("the plugin is not installed")?;
        ctx.reply(format!("{} requests", count.0.load(Ordering::Relaxed)))
            .await?;
        Ok(())
    }
}
// #endregion

fn bot(token: &str) -> ClientBuilder<()> {
    // #region install
    Client::builder(token).plugin(RequestCounter)
    // #endregion
}

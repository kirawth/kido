//! The smallest useful bot: `/ping` shows how long an answer takes.

use std::time::Instant;

use kido::prelude::*;

/// Check whether the bot is awake
#[derive(Command)]
struct Ping;

impl<S: State> Run<S> for Ping {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let start = Instant::now();
        let reply = ctx.reply("Pong!").await?;
        reply.edit(format!("Pong! That took {} ms.", start.elapsed().as_millis())).await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let token = kido_examples::setup()?;
    Client::builder(token).command::<Ping>().run().await
}

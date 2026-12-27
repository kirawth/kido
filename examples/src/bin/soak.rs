//! A bot that watches itself. Leave it running for a day and look at the numbers:
//!
//! ```sh
//! cargo run --release -p kido-examples --bin soak > soak.csv
//! ```
//!
//! The memory should stay flat after the first minutes, and every lost connection should end in a resume.

use std::time::Duration;

use kido::cache::{Caching, InMemory, Policy};
use kido::prelude::*;
use kido_examples::soak::Soak;

/// Check whether the bot is awake
#[derive(Command)]
struct Ping;

impl<S: State> Run<S> for Ping {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("Pong!").await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let token = kido_examples::setup()?;
    let caching = Caching::new(InMemory)
        .keep::<Guild>(Policy::new())
        .keep::<Channel>(Policy::new())
        .keep::<Role>(Policy::new())
        .keep::<Message>(Policy::new().limit(1_000));
    let soak = Soak { every: Duration::from_secs(60) };
    Client::builder(token).command::<Ping>().cache(caching).plugin(soak).run().await
}

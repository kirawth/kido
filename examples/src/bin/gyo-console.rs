//! A bot with the developer console. Mention it with `gyo` after that, or use `/gyo`.
//!
//! With `cargo run --bin gyo-console --features gyo/shell`, the console can run commands on your machine.

use gyo::{Gyo, Mode, Output};
use kido::cache::{Caching, InMemory, Policy};
use kido::prelude::*;

/// Say hello
#[derive(Command)]
struct Hello;

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(format!("Hello, {}!", ctx.user().mention())).await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    let token = kido_examples::setup()?;
    let guilds = Mode::new("guilds", "List the servers of the bot", |ctx| async move {
        let guilds = ctx.client().cache().list::<Guild>(()).await;
        let names: Vec<_> = guilds.iter().map(|(_, guild)| guild.name.as_str()).collect();
        Ok(Output::code(names.join("\n")).status(format!("{} servers", names.len())))
    });
    // Whoever owns the application is let in without being named here, and so are the members of its team.
    let gyo = Gyo::builder()
        .owners_from_env("OWNER_IDS")
        .team_members(true)
        .warn_others(true)
        .slash_command()
        .mode(guilds)
        .audit(|entry| println!("{} by {}: {:?}", entry.action, entry.user, entry.outcome))
        .build();
    Client::builder(token)
        .cache(Caching::new(InMemory).keep::<Guild>(Policy::new()).keep::<Channel>(Policy::new()))
        .command::<Hello>()
        .plugin(gyo)
        .run()
        .await
}

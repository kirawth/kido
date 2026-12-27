//! Launching Activities.

use kido::prelude::*;

// #region launch
/// Play chess with everyone here
#[derive(Command)]
struct Play;

impl<S: State> Run<S> for Play {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let launched = ctx.launch_activity().await?;
        println!("started {}", launched.id);
        Ok(())
    }
}
// #endregion

// #region entry-point
/// Play chess
#[derive(Command)]
#[command(entry_point)]
struct Launch;
// #endregion

impl<S: State> Run<S> for Launch {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.launch_activity().await?;
        Ok(())
    }
}

async fn players(client: Client<()>, instance_id: &str) -> kido::Result {
    // #region instance
    let instance = client
        .http()
        .get_activity_instance(client.application_id(), instance_id)
        .await?;
    println!("{} are playing", instance.users.len());
    // #endregion
    Ok(())
}

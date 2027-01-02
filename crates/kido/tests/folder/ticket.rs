use kido::prelude::*;

/// Tickets
#[derive(Command)]
pub enum Ticket {
    Close(Close),
}

/// Close it
#[derive(Command)]
pub struct Close;

impl<S: State> Run<S> for Close {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("closed").await?;
        Ok(())
    }
}

#[derive(Component)]
#[component("reopen")]
pub struct Reopen;

impl<S: State> Run<S> for Reopen {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update("open").await
    }
}

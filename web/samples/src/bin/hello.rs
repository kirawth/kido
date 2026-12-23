use kido::prelude::*;

/// Say hello
#[derive(Command)]
struct Hello {
    /// Who to greet
    user: Option<User>,
}

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let user = self.user.as_ref().unwrap_or(ctx.user());
        ctx.reply(format!("Hello, {}!", user.mention())).await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    tracing_subscriber::fmt().init();
    let token = std::env::var("DISCORD_TOKEN")?;
    Client::builder(token).command::<Hello>().run().await
}

//! Interactions and events over HTTP.

use std::sync::Arc;

use kido::client::ClientBuilder;
use kido::prelude::*;

/// Say hello
#[derive(Command)]
struct Hello;

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply("Hello!").await?;
        Ok(())
    }
}

async fn serve(token: String) -> kido::Result {
    // #region serve
    let running = Client::builder(token)
        .command::<Hello>()
        .gateway(false)
        .start()
        .await?;

    let app = axum::Router::new()
        .route_service("/interactions", running.interactions()?);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    tokio::select! {
        result = axum::serve(listener, app).into_future() => result?,
        result = running.run() => result?,
    }
    // #endregion
    Ok(())
}

// #region event
async fn installed(
    _client: Client<()>,
    event: Arc<ApplicationAuthorized>,
) -> kido::Result {
    println!("{} added the app", event.user.username);
    Ok(())
}
// #endregion

fn register(bot: ClientBuilder<()>) -> ClientBuilder<()> {
    // #region register
    bot.event(installed)
    // #endregion
}

fn events(
    running: &kido::client::Running<()>,
) -> kido::Result<axum::Router> {
    // #region events
    let app = axum::Router::new()
        .route_service("/interactions", running.interactions()?)
        .route_service("/events", running.webhook_events()?);
    // #endregion
    Ok(app)
}

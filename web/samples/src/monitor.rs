//! Seeing what the bot does.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::monitor::{ErrorReports, Monitor, timed};
use kido::prelude::*;
use kido::record::Recorder;

fn pages(token: &str, key: String) -> ClientBuilder<()> {
    // #region pages
    Client::builder(token).plugin(Monitor::new("127.0.0.1:9000").key(key))
    // #endregion
}

fn reports(token: &str, dsn: &str) -> ClientBuilder<()> {
    // #region reports
    Client::builder(token)
        .plugin(ErrorReports::to_channel(ChannelId::new(123)))
        .plugin(
            ErrorReports::to_sentry(dsn)
                .environment("production")
                .release(concat!("my-bot@", env!("CARGO_PKG_VERSION"))),
        )
    // #endregion
}

fn own_reports(token: &str) -> ClientBuilder<()> {
    // #region observe
    Client::builder(token).observe_errors(|context, error| {
        println!("{} {}: {error}", context.code, context.name);
    })
    // #endregion
}

fn slow(token: &str) -> ClientBuilder<()> {
    // #region slow
    Client::builder(token).slow_after(Duration::from_secs(1))
    // #endregion
}

struct Database;

impl Database {
    async fn points(&self, _: UserId) -> kido::Result<u32> {
        Ok(5)
    }
}

// #region timed
/// Shows your points
#[derive(Command)]
struct Points;

impl Run<Database> for Points {
    async fn run(self, ctx: Context<Database>) -> kido::Result {
        let asked = ctx.state().points(ctx.user().id);
        let points = timed("database", asked).await?;
        ctx.reply(format!("You have {points} points.")).await?;
        Ok(())
    }
}
// #endregion

fn record(token: &str) -> ClientBuilder<()> {
    // #region record
    Client::builder(token).plugin(Recorder::on_error("bugs", 500))
    // #endregion
}

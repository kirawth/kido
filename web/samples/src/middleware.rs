//! Checks that run before handlers.

use kido::client::ClientBuilder;
use kido::prelude::*;

mod built_in {
    use kido::prelude::*;

    // #region built-in
    /// Delete the newest messages
    #[derive(Command)]
    #[command(middleware = (
        GuildOnly,
        Cooldown<30>,
        RequirePermissions<{ Permissions::MANAGE_MESSAGES.bits() }>,
    ))]
    struct Clean;
    // #endregion
}

// #region middleware
/// Lets only server boosters through, and passes on since when.
struct Booster;

impl<S: State> Middleware<S> for Booster {
    type Output = Timestamp;

    async fn call(ctx: &BaseContext<S>) -> kido::Result<Flow<Timestamp>> {
        if let Some(since) =
            ctx.member().and_then(|member| member.premium_since)
        {
            return Ok(Flow::Continue(since));
        }
        ctx.reply(
            CreateMessage::new()
                .content("This is for server boosters.")
                .ephemeral(),
        )
        .await?;
        Ok(Flow::Stop)
    }
}

/// Thank a booster
#[derive(Command)]
#[command(middleware = Booster)]
struct Thanks;

impl<S: State> Run<S> for Thanks {
    async fn run(self, ctx: Context<S, Booster>) -> kido::Result {
        let since = ctx.middleware().format(TimestampStyle::LongDate);
        ctx.reply(format!(
            "You have boosted this server since {since}. Thank you!"
        ))
        .await?;
        Ok(())
    }
}
// #endregion

fn bot(token: &str) -> ClientBuilder<()> {
    // #region global
    // Runs before every command, component and modal.
    Client::builder(token).middleware::<GuildOnly>().command::<Thanks>()
    // #endregion
}

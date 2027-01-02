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

mod combined {
    use kido::prelude::*;

    // #region combined
    /// The owner, a helper, or a trainee in the training channel
    type Team = Any<(
        OwnerOnly,
        HasRole<111111111111111111>,
        (HasRole<222222222222222222>, InChannel<333333333333333333>),
    )>;

    /// Delete the newest messages
    #[derive(Command)]
    #[command(middleware = (Team, Not<InChannel<444444444444444444>>))]
    struct Clean;
    // #endregion
}

mod needs {
    use kido::prelude::*;

    // #region bot-permissions
    /// Ban a member
    #[derive(Command)]
    #[command(
        permissions = Permissions::BAN_MEMBERS,
        bot_permissions = Permissions::BAN_MEMBERS,
    )]
    struct Ban {
        /// Who to ban
        user: User,
    }
    // #endregion
}

mod cooldowns {
    use kido::prelude::*;

    // #region cooldown
    use std::time::Duration;

    use kido::cooldown::{Limit, Scope};

    /// Three songs in ten minutes, or ten for server boosters.
    struct Songs;

    impl<S: State> CooldownRule<S> for Songs {
        async fn limit(
            ctx: &BaseContext<S>,
        ) -> kido::Result<Option<Limit>> {
            if ctx.client().owners().contains(&ctx.user().id) {
                return Ok(None);
            }
            let booster = ctx
                .member()
                .is_some_and(|member| member.premium_since.is_some());
            let uses = if booster { 10 } else { 3 };
            let limit = Limit::new(uses, Duration::from_secs(600))
                .scope(Scope::Member)
                .refill()
                .unless_failed();
            Ok(Some(limit))
        }
    }

    /// Play a song
    #[derive(Command)]
    #[command(middleware = CooldownBy<Songs>)]
    struct Play {
        /// What to play
        song: String,
    }
    // #endregion
}

mod switches {
    use kido::client::ClientBuilder;
    use kido::prelude::*;
    use kido::redis::Redis;
    // #region switches
    use kido::switches::{Place, Switches};

    /// Turn a command off in this server
    #[derive(Command)]
    #[command(
        permissions = Permissions::MANAGE_GUILD,
        middleware = GuildOnly,
    )]
    struct Disable {
        /// Which one, such as `play`
        command: String,
    }

    impl<S: State> Run<S> for Disable {
        async fn run(self, ctx: Context<S, GuildOnly>) -> kido::Result {
            if let Some(switches) = ctx.client().extension::<Switches>() {
                let here = Place::Guild(*ctx.middleware());
                switches.turn_off(&self.command, here).await?;
            }
            ctx.reply("Done.").await?;
            Ok(())
        }
    }

    async fn bot(token: &str) -> kido::Result<ClientBuilder<()>> {
        let redis = Redis::connect("redis://127.0.0.1").await?;
        Ok(Client::builder(token)
            .plugin(Switches::new(redis))
            .command::<Disable>())
    }
    // #endregion

    async fn is_on(_: Option<GuildId>, _: &str) -> kido::Result<bool> {
        Ok(true)
    }

    fn hook(token: &str) -> ClientBuilder<()> {
        // #region command-switch
        Client::builder(token).command_switch(async |ctx| {
            // Your own function, which reads your database.
            is_on(ctx.guild_id(), ctx.name()).await
        })
        // #endregion
    }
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
        ctx.deny("This is for server boosters.").await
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

// #region check
/// Warn a member
#[derive(Command)]
struct Warn {
    /// Who to warn
    user: User,
}

impl<S: State> Run<S> for Warn {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        if self.user.bot {
            return ctx.deny("Bots do not read warnings.").await;
        }
        Ok(Flow::Continue(()))
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(format!("{} was warned.", self.user.mention())).await?;
        Ok(())
    }
}
// #endregion

fn words(token: &str) -> ClientBuilder<()> {
    // #region denied
    Client::builder(token).on_denied(async |ctx, denied| {
        let german = ctx.locale() == Some(&Locale::German);
        let text = match &denied {
            Denied::OwnerOnly if german => {
                "Das darf nur der Besitzer.".into()
            }
            Denied::Cooldown(wait) if german => {
                format!("Versuche es in {} Sekunden.", wait.as_secs() + 1)
            }
            // As text, a reason is what Kido says by default.
            other => other.to_string(),
        };
        ctx.reply(CreateMessage::new().content(text).ephemeral()).await?;
        Ok(())
    })
    // #endregion
}

mod moderation {
    use kido::prelude::*;

    /// Kick a member
    #[derive(Command)]
    struct Kick {
        /// Who to kick
        user: User,
    }

    impl<S: State> Run<S> for Kick {
        // #region can-moderate
        async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
            ctx.require_above(self.user.id).await
        }
        // #endregion

        async fn run(self, _: Context<S>) -> kido::Result {
            Ok(())
        }
    }
}

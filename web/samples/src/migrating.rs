//! Kido's side of the migration guides.

mod poise {
    use kido::prelude::*;

    // #region ban
    /// Ban a member
    #[derive(Command)]
    #[command(permissions = Permissions::BAN_MEMBERS, contexts(Guild))]
    struct Ban {
        /// Who to ban
        user: User,
        /// Why they are being banned
        reason: Option<String>,
    }

    impl<S: State> Run<S> for Ban {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let guild = ctx.guild_id().ok_or("not in a server")?;
            let reason =
                self.reason.as_deref().unwrap_or("No reason given");
            ctx.http()
                .create_guild_ban(guild, self.user.id, Default::default())
                .reason(reason)
                .await?;
            ctx.reply(format!("Banned {}", self.user.username)).await?;
            Ok(())
        }
    }
    // #endregion

    // #region main
    #[tokio::main]
    async fn main() -> kido::Result {
        Client::builder(std::env::var("DISCORD_TOKEN")?)
            .command::<Ban>()
            .run()
            .await
    }
    // #endregion
}

mod serenity {
    // #region events
    use std::sync::Arc;

    use kido::prelude::*;

    async fn on_message(
        client: Client,
        message: Arc<MessageCreate>,
    ) -> kido::Result {
        if message.content == "!ping" {
            client
                .http()
                .create_message(message.channel_id, "Pong!")
                .await?;
        }
        Ok(())
    }

    #[tokio::main]
    async fn main() -> kido::Result {
        let token = std::env::var("DISCORD_TOKEN")?;
        Client::builder(token)
            .intents(Intents::MESSAGE_CONTENT)
            .event(on_message)
            .run()
            .await
    }
    // #endregion
}

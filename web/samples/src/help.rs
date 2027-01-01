//! The help command.

mod basic {
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    // #region command
    /// Ban a member
    ///
    /// They cannot come back until somebody unbans them.
    #[derive(Command)]
    #[command(
        prefix,
        category = "Moderation",
        examples("ban @mia spam"),
        aliases("b"),
        permissions = Permissions::BAN_MEMBERS,
    )]
    struct Ban {
        /// Who to ban
        member: Member,
        /// Why, for the audit log
        reason: Option<String>,
    }
    // #endregion

    impl<S: State> Run<S> for Ban {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let reason = self.reason.unwrap_or_default();
            Ok(self.member.ban(&ctx).reason(&reason).await?)
        }
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        // #region plugin
        use kido::help::Help;

        Client::builder(token).command::<Ban>().plugin(Help::new())
        // #endregion
    }
}

mod style {
    use kido::help::{Help, HelpTexts};
    use kido::prelude::*;

    fn show_if<S: State>() -> Help<S> {
        // #region show-if
        Help::new().show_if(async |ctx, command| {
            let is_owner = ctx.client().owners().contains(&ctx.user().id);
            Ok(is_owner || command.category != Some("Owner"))
        })
        // #endregion
    }

    fn texts<S: State>() -> Help<S> {
        // #region texts
        Help::new().color(0xFFD23F).texts(|locale| {
            let mut texts = HelpTexts::default();
            if locale.is_some_and(|locale| locale.as_str() == "de") {
                texts.title = "Befehle".into();
                texts.back = "Zurück".into();
            }
            texts
        })
        // #endregion
    }

    fn render<S: State>() -> Help<S> {
        // #region render
        Help::new().render(|page| {
            let embed =
                Embed::new().title(page.title()).description(page.text());
            let message = CreateMessage::new().embed(embed);
            page.controls.iter().cloned().fold(message, |message, row| {
                // One row for each menu, and one for the buttons.
                message.component(row)
            })
        })
        // #endregion
    }
}

mod own {
    use kido::client::ClientBuilder;
    // #region own
    use kido::help::{self, Help};
    use kido::prelude::*;

    /// Zeigt, was der Bot kann
    #[derive(Command)]
    struct Hilfe {
        /// Ein Befehl oder ein Suchwort
        thema: Option<String>,
    }

    impl<S: State> Run<S> for Hilfe {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            help::show(&ctx, self.thema.as_deref().unwrap_or("")).await
        }
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        Client::builder(token)
            .command::<Hilfe>()
            .plugin(Help::new().without_command())
    }
    // #endregion
}

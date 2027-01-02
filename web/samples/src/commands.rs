//! Commands, options and subcommands.

mod basic {
    // #region command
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
    // #endregion

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        // #region register
        Client::builder(token).command::<Hello>()
        // #endregion
    }

    fn dev_guild(token: &str) -> kido::client::ClientBuilder<()> {
        // #region dev-guild
        Client::builder(token)
            .dev_guild(123456789012345678)
            .command::<Hello>()
        // #endregion
    }
}

mod replies {
    use kido::prelude::*;

    async fn replies<S: State>(ctx: Context<S>) -> kido::Result {
        // #region replies
        // Text, an embed or components are enough on their own.
        let reply = ctx.reply("Working on it…").await?;

        // The same message can be changed or deleted later.
        reply.edit("Done.").await?;

        // Further replies are new messages. Only the user sees this one.
        let secret = CreateMessage::new().content("Psst.").ephemeral();
        ctx.reply(secret).await?;
        // #endregion
        Ok(())
    }
}

mod markup {
    use kido::text::{bold, escape, heading, link, list, small};

    fn rules(server: &str, rules: &[&str]) -> String {
        // #region text
        let lines = [
            heading(2, "Rules"),
            format!("Welcome to {}!", bold(escape(server))),
            list(rules),
            small(link("Why we have rules", "https://example.com")),
        ];
        // #endregion
        lines.join("\n")
    }
}

mod mentions {
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    async fn mentions<S: State>(ctx: Context<S>) -> kido::Result {
        // #region mentions
        let loud = CreateMessage::new()
            .content("@everyone The event starts!")
            .allowed_mentions(AllowedMentions::all());
        ctx.reply(loud).await?;
        // #endregion
        Ok(())
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        // #region mentions-default
        // Nobody, unless a message says otherwise.
        Client::builder(token).allowed_mentions(AllowedMentions::none())
        // #endregion
    }
}

mod settings {
    use kido::prelude::*;

    // #region settings
    /// Lock this channel for a while
    #[derive(Command)]
    #[command(
        name = "lock",
        permissions = Permissions::MANAGE_CHANNELS,
        contexts(Guild),
        names("de" = "sperren"),
        descriptions("de" = "Diesen Kanal für eine Weile sperren"),
    )]
    struct LockChannel;
    // #endregion
}

mod data {
    use kido::prelude::*;

    // #region data
    /// The part of the bot that a server can subscribe to.
    struct Premium;

    /// Play with sound effects
    #[derive(Command)]
    #[command(data = Premium, category = "Music")]
    struct Effects;

    struct CheckPremium;

    impl<S: State> Middleware<S> for CheckPremium {
        type Output = ();

        async fn call(ctx: &BaseContext<S>) -> kido::Result<Flow> {
            let command = ctx.command();
            if command.is_some_and(|it| it.data::<Premium>().is_some()) {
                return ctx.deny("This needs a subscription.").await;
            }
            Ok(Flow::Continue(()))
        }
    }
    // #endregion
}

mod slow {
    use kido::prelude::*;

    async fn summarize<S: State>(_: &Context<S>) -> kido::Result<String> {
        Ok(String::new())
    }

    fn finish(token: &str) -> kido::client::ClientBuilder<()> {
        // #region finish
        Client::builder(token).on_finish(|ctx, finished| async move {
            println!(
                "{} {:?} after {:?}",
                ctx.name(),
                finished.ending,
                finished.duration
            );
        })
        // #endregion
    }

    // #region other
    async fn add_command(
        ctx: &BaseContext<()>,
        guild: GuildId,
        name: &str,
    ) -> kido::Result {
        let mut command = ApplicationCommand::default();
        command.name = name.to_owned();
        command.description = "Made by this server".to_owned();
        let app = ctx.client().application_id();
        ctx.http()
            .create_guild_application_command(app, guild, &command)
            .await?;
        Ok(())
    }

    fn other(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).on_other_command(|ctx| async move {
            // Look up in your database what this server wants to say here.
            ctx.reply(format!("This is `{}`.", ctx.name())).await?;
            Ok(())
        })
    }
    // #endregion

    // #region defer
    /// Summarize this channel
    #[derive(Command)]
    #[command(defer)]
    struct Summary;

    impl<S: State> Run<S> for Summary {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            // Discord shows "thinking" until the reply, for up to 15 minutes.
            let summary = summarize(&ctx).await?;
            ctx.reply(summary).await?;
            Ok(())
        }
    }
    // #endregion
}

mod menus {
    use kido::prelude::*;

    // #region menu
    #[derive(Command)]
    #[command(name = "Show avatar")]
    struct Avatar(User);

    impl<S: State> Run<S> for Avatar {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            ctx.reply(self.0.avatar_url()).await?;
            Ok(())
        }
    }
    // #endregion
}

mod options {
    use kido::prelude::*;

    // #region options
    /// Order a drink
    #[derive(Command)]
    struct Order {
        /// What to drink
        drink: Drink,
        /// How many
        #[option(min = 1, max = 5)]
        count: Option<u32>,
        /// Who pays
        payer: Option<User>,
        /// Where to bring it
        #[option(channel_types(GuildText, PublicThread))]
        channel: Option<Channel>,
        /// Wishes
        #[option(max_length = 100)]
        note: Option<String>,
    }

    #[derive(Choice)]
    enum Drink {
        Tea,
        Coffee,
        #[choice(name = "Orange juice")]
        Juice,
    }
    // #endregion
}

mod autocomplete {
    use kido::prelude::*;

    // #region autocomplete
    /// Show the time in a city
    #[derive(Command)]
    struct Time {
        /// Which city
        #[option(autocomplete = Cities)]
        city: String,
    }

    struct Cities;

    impl<S: State> Autocomplete<S> for Cities {
        async fn suggest(
            _: &AutocompleteContext<S>,
            input: &str,
        ) -> kido::Result<Vec<CommandChoice>> {
            let cities = ["Dhaka", "Osaka", "Oslo", "Quito"];
            let input = input.to_lowercase();
            let matching = cities
                .iter()
                .filter(|city| city.to_lowercase().starts_with(&input));
            Ok(matching
                .map(|&city| CommandChoice::new(city, city))
                .collect())
        }
    }
    // #endregion
}

mod subcommands {
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    // #region subcommands
    /// Keep notes
    #[derive(Command)]
    enum Note {
        Add(AddNote),
        Shared(Shared),
    }

    /// Write a note
    #[derive(Command)]
    #[command(name = "add")]
    struct AddNote {
        /// What to remember
        text: String,
    }

    /// Notes of the whole server
    #[derive(Command)]
    enum Shared {
        List(ListNotes),
    }

    /// Show them all
    #[derive(Command)]
    #[command(name = "list")]
    struct ListNotes;

    impl<S: State> Run<S> for AddNote {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            ctx.reply(format!("I will remember: {}", self.text)).await?;
            Ok(())
        }
    }
    // #endregion

    impl<S: State> Run<S> for ListNotes {
        async fn run(self, _: Context<S>) -> kido::Result {
            Ok(())
        }
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        // #region subcommands-register
        Client::builder(token).command::<Note>()
        // #endregion
    }
}

mod functions {
    // #region function
    use kido::prelude::*;

    /// Roll a die
    #[command_fn(prefix)]
    async fn roll<S: State>(
        ctx: Context<S>,
        /// How many sides it has
        #[option(min = 2)]
        sides: Option<u32>,
    ) -> kido::Result {
        let sides = sides.unwrap_or(6);
        ctx.reply(format!("Up to {sides}")).await?;
        Ok(())
    }
    // #endregion

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        // #region function-register
        Client::builder(token).command::<roll>()
        // #endregion
    }
}

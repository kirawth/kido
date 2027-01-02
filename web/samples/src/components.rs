//! Buttons, menus, layouts and collectors.

mod button {
    use kido::prelude::*;

    // #region button
    #[derive(Component)]
    #[component("cookie:{eaten}", owner_only)]
    struct EatCookie {
        eaten: u32,
    }

    impl EatCookie {
        fn message<S: State>(self, ctx: &BaseContext<S>) -> CreateMessage {
            let (who, eaten) = (ctx.user().mention(), self.eaten);
            let button = ctx.sign(self).button("Eat one");
            CreateMessage::new()
                .content(format!("{who} ate {eaten} cookies."))
                .component(ActionRow::new([button]))
        }
    }

    impl<S: State> Run<S> for EatCookie {
        async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
            let eaten = self.eaten.saturating_add(1);
            ctx.update(Self { eaten }.message(&ctx)).await
        }
    }
    // #endregion

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        // #region register
        Client::builder(token).component::<EatCookie>()
        // #endregion
    }
}

mod select {
    use kido::prelude::*;

    // #region select
    #[derive(Choice)]
    enum Color {
        Red,
        Green,
        Blue,
    }

    #[derive(Component)]
    #[component("color")]
    struct PickColor;

    impl PickColor {
        fn row(&self) -> ActionRow {
            ActionRow::new([self
                .choice_select::<Color>()
                .placeholder("Pick a color")])
        }
    }

    impl<S: State> Run<S> for PickColor {
        async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
            let answer = match ctx.values::<Color>().first() {
                Some(Color::Red) => "Like a rose.",
                Some(Color::Green) => "Like the grass.",
                Some(Color::Blue) => "Like the sky.",
                None => "Nothing at all?",
            };
            ctx.update(answer).await
        }
    }
    // #endregion
}

mod layout {
    use kido::prelude::*;

    async fn send<S: State>(ctx: Context<S>) -> kido::Result {
        // #region layout
        let panel = Container::new()
            .accent_color(0xFFD23F)
            .child("## Release notes\nThree things are new.")
            .child(Separator::new())
            .child(ActionRow::new([Button::link(
                "https://example.com",
                "Read more",
            )]));
        ctx.reply(panel).await?;
        // #endregion
        Ok(())
    }
}

mod collector {
    use std::time::Duration;

    use kido::collector::Ended;
    use kido::dialog::{Confirm, Pages};
    use kido::prelude::*;

    // #region confirm
    /// Forget all notes
    #[command_fn]
    async fn forget<S: State>(ctx: Context<S>) -> kido::Result {
        let question = Confirm::new("Delete all your notes?");
        if question.yes("Delete").danger().ask(&ctx).await? {
            // ... delete them
            ctx.reply("They are gone.").await?;
        }
        Ok(())
    }
    // #endregion

    // #region pages
    /// List the members
    #[command_fn]
    async fn members<S: State>(ctx: Context<S>) -> kido::Result {
        let names = ["mia".to_owned(), "tom".to_owned()];
        let pages = names.chunks(20).map(|names| names.join("\n"));
        Pages::of(pages)
            .search(|text| {
                let index = names.iter().position(|name| *name >= text);
                async move { Ok(index.map(|index| index / 20)) }
            })
            .show(&ctx)
            .await
    }
    // #endregion

    // #region collector
    /// Counts thumbs up, until ten are there or a minute has passed without
    /// one.
    async fn count_votes<S: State>(
        ctx: &Context<S>,
        message: MessageId,
    ) -> kido::Result {
        let hour = Duration::from_secs(60 * 60);
        let mut votes = ctx
            .client()
            .collect::<MessageReactionAdd>(hour, move |vote| {
                vote.message_id == message
                    && vote.emoji.name.as_deref() == Some("👍")
            })
            .most(10)
            .idle(Duration::from_secs(60));
        let mut count = 0;
        while votes.next().await.is_some() {
            count += 1;
        }
        let end = match votes.ended() {
            Some(Ended::Enough) => "Accepted",
            _ => "Not enough votes",
        };
        ctx.reply(format!("{end}: {count}")).await?;
        Ok(())
    }
    // #endregion
}

mod stashed {
    // #region stash
    use std::time::Duration;

    use kido::prelude::*;
    use kido::stash::Stashed;

    #[derive(Component)]
    #[component("search:{words}:{page}")]
    struct Turn {
        words: Stashed<Vec<String>>,
        page: u32,
    }

    async fn button<S: State>(
        ctx: &BaseContext<S>,
        words: Vec<String>,
    ) -> kido::Result<Button> {
        let week = Duration::from_secs(7 * 24 * 60 * 60);
        let words = ctx.client().stash(&words, week).await?;
        Ok(Turn { words, page: 2 }.button("Next page"))
    }

    impl<S: State> Run<S> for Turn {
        async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
            let Some(words) = self.words.load(ctx.client()).await? else {
                return ctx.update("This search is too old.").await;
            };
            let text =
                format!("Page {} for {}", self.page, words.join(", "));
            ctx.update(text).await
        }
    }
    // #endregion
}

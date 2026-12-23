//! Buttons, menus, layouts and collectors.

mod button {
    use kido::prelude::*;

    // #region button
    #[derive(Component)]
    #[component("cookie:{owner}:{eaten}")]
    struct EatCookie {
        owner: UserId,
        eaten: u32,
    }

    impl EatCookie {
        fn message(self) -> CreateMessage {
            let text = format!(
                "{} ate {} cookies.",
                self.owner.mention(),
                self.eaten
            );
            CreateMessage::new()
                .content(text)
                .component(ActionRow::new([self.button("Eat one")]))
        }
    }

    impl<S: State> Run<S> for EatCookie {
        async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
            // The values come from the user, so check them before you act on them.
            if ctx.user().id != self.owner {
                let refusal = CreateMessage::new()
                    .content("Get your own cookies.")
                    .ephemeral();
                ctx.reply(refusal).await?;
                return Ok(());
            }
            let eaten = self.eaten.saturating_add(1);
            ctx.update(Self { eaten, ..self }.message()).await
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

    use kido::prelude::*;

    #[derive(Component)]
    #[component("confirm:{asked_by}:{yes}")]
    struct Confirm {
        asked_by: UserId,
        yes: bool,
    }

    // #region collector
    /// Asks a question. `None` if nobody answers within a minute.
    async fn confirm<S: State>(
        ctx: &Context<S>,
        question: &str,
    ) -> kido::Result<Option<bool>> {
        let asked_by = ctx.user().id;
        let mut clicks = ctx.client().collect_components(
            Duration::from_secs(60),
            move |confirm: &Confirm, click| {
                confirm.asked_by == asked_by && click.user().id == asked_by
            },
        );
        let buttons = ActionRow::new([
            Confirm { asked_by, yes: true }.button("Yes"),
            Confirm { asked_by, yes: false }
                .button("No")
                .style(ButtonStyle::Secondary),
        ]);
        ctx.reply(
            CreateMessage::new().content(question).component(buttons),
        )
        .await?;
        let Some((answer, click)) = clicks.next().await else {
            return Ok(None);
        };
        click
            .update(if answer.yes { "Alright." } else { "Never mind." })
            .await?;
        Ok(Some(answer.yes))
    }
    // #endregion
}

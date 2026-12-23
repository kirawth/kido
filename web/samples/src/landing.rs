//! The samples of the landing page.

// #region command
use kido::prelude::*;

/// Look somebody up
#[derive(Command)]
struct Whois {
    /// Who to look up
    user: User,
}

impl<S: State> Run<S> for Whois {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let created = self.user.id.created_at();
        let embed = Embed::new()
            .title(&*self.user.username)
            .color(0xFFD23F)
            .inline_field("ID", self.user.id.to_string())
            .inline_field(
                "Joined Discord",
                created.format(TimestampStyle::Relative),
            );
        ctx.reply(embed).await?;
        Ok(())
    }
}
// #endregion

mod typed_components {
    use kido::prelude::*;

    // #region component
    #[derive(Component)]
    #[component("ticket:close:{owner}")]
    struct CloseTicket {
        owner: UserId,
    }

    impl<S: State> Run<S> for CloseTicket {
        async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
            if ctx.user().id != self.owner {
                let refusal = CreateMessage::new()
                    .content("This is not your ticket.");
                ctx.reply(refusal.ephemeral()).await?;
                return Ok(());
            }
            ctx.update("Ticket closed.").await
        }
    }
    // #endregion

    fn button(owner: UserId) -> Button {
        // #region button
        CloseTicket { owner }.button("Close").style(ButtonStyle::Danger)
        // #endregion
    }
}

mod caching {
    use kido::client::ClientBuilder;

    // #region cache
    use kido::cache::{Caching, InMemory, Policy, Projection};
    use kido::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Serialize, Deserialize)]
    struct MemberRoles(Vec<RoleId>);

    impl Projection for MemberRoles {
        type Of = Member;

        fn project(member: &Member) -> Self {
            Self(member.roles.clone())
        }
    }

    fn caching() -> Caching<InMemory> {
        Caching::new(InMemory)
            .keep::<Guild>(Policy::new())
            .keep::<MemberRoles>(Policy::new().limit(50_000))
    }
    // #endregion

    fn bot(token: &str) -> ClientBuilder<()> {
        Client::builder(token).cache(caching())
    }
}

mod console {
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    fn bot(token: &str) -> ClientBuilder<()> {
        // #region gyo
        Client::builder(token)
            .prefix("!")
            .plugin(gyo::Gyo::builder().build())
        // #endregion
    }
}

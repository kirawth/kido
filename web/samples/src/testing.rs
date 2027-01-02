//! How bots can be tested.

// #region unit
use kido::prelude::*;

#[derive(Component)]
#[component("vote:{poll}:{option}")]
struct Vote {
    poll: u64,
    option: u8,
}

#[test]
fn a_vote_fits_into_a_custom_id() {
    let vote = Vote { poll: u64::MAX, option: u8::MAX };
    assert!(vote.custom_id().len() <= 100);
}

/// Look at a poll
#[derive(Command)]
#[command(contexts(Guild))]
struct Poll {
    /// Its number
    #[option(min = 1)]
    id: u64,
}

#[test]
fn the_command_looks_right_to_users() {
    let command = Poll::definition();
    assert_eq!(command.name, "poll");
    assert!(command.options[0].required);
}
// #endregion

// #region bot
/// Give somebody a role
#[derive(Command)]
#[command(permissions = Permissions::MANAGE_ROLES)]
struct Give {
    /// To whom
    member: Member,
    /// What
    role: Role,
}

impl<S: State> Run<S> for Give {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        self.member.add_role(&ctx, self.role.id).await?;
        ctx.reply("Done!").await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kido::prelude::*;
    use kido_test::TestDiscord;

    use super::Give;

    #[tokio::test]
    async fn roles_can_be_given() -> kido::Result {
        let discord = TestDiscord::start().await;
        let _bot = Client::builder(discord.token())
            .api_url(discord.url())
            .command::<Give>()
            .start()
            .await?;
        discord.role("artist", 0);
        let tom = discord.user("tom");
        assert!(!tom.can_see("give"));

        let owner = discord.user("owner");
        let answer = owner.slash("/give member:tom role:artist").await;
        answer.expect_reply("Done!");
        assert_eq!(discord.roles_of("tom"), ["artist"]);
        Ok(())
    }
}
// #endregion

mod played {
    use kido::prelude::*;
    use kido_test::TestDiscord;

    fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).command::<super::Give>()
    }

    // #region play
    #[tokio::test]
    async fn nothing_goes_wrong_anymore() -> kido::Result {
        let discord = TestDiscord::start().await;
        let _bot =
            bot(discord.token()).api_url(discord.url()).start().await?;
        let recording = std::fs::read_to_string("bugs/ERR-7K2F.jsonl")?;
        let shown = discord.play(&recording).await;
        assert!(!shown.iter().any(|text| text.contains("went wrong")));
        Ok(())
    }
    // #endregion
}

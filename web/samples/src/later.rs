//! What a bot does later, and what it remembers.

mod tasks {
    // #region task
    use kido::prelude::*;
    use kido::schedule::Task;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize)]
    struct Reminder {
        channel: ChannelId,
        text: String,
    }

    impl<S: State> Task<S> for Reminder {
        const NAME: &'static str = "reminder";

        async fn run(self, client: Client<S>) -> kido::Result {
            self.channel.send(&client, self.text).await?;
            Ok(())
        }
    }

    /// Remind me of something
    #[derive(Command)]
    struct Remind {
        /// Such as 2h30m, or 3 days
        after: std::time::Duration,
        /// Of what
        text: String,
    }

    impl<S: State> Run<S> for Remind {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let channel = ctx.channel_id();
            let task = Reminder { channel, text: self.text };
            ctx.client().tasks().after(self.after, &task).await?;
            ctx.reply("I will!").await?;
            Ok(())
        }
    }

    pub fn bot(token: &str) -> kido::client::ClientBuilder<()> {
        Client::builder(token).command::<Remind>().task::<Reminder>()
    }
    // #endregion
}

mod every {
    use kido::client::ClientBuilder;
    use kido::prelude::*;
    // #region every
    use kido::schedule::{Every, Weekday};

    async fn report<S: State>(_: Client<S>) -> kido::Result {
        Ok(())
    }

    fn add(bot: ClientBuilder<()>) -> ClientBuilder<()> {
        // At 8:00 in UTC+2.
        let monday = Every::week(Weekday::Monday, 8, 0).offset(120);
        bot.every("daily report", Every::day(18, 30), report).every(
            "weekly report",
            monday,
            report,
        )
    }
    // #endregion
}

mod jobs {
    // #region job
    use kido::jobs::Job;
    use kido::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize)]
    struct GiveRole {
        guild: GuildId,
        role: RoleId,
    }

    impl<S: State> Job<S> for GiveRole {
        type Item = UserId;

        const NAME: &'static str = "give_role";

        async fn run(
            &self,
            client: &Client<S>,
            user: &UserId,
        ) -> kido::Result {
            let http = client.http();
            http.add_guild_member_role(self.guild, *user, self.role)
                .await?;
            Ok(())
        }
    }
    // #endregion

    async fn give_all<S: State>(
        client: &Client<S>,
        job: GiveRole,
        members: Vec<UserId>,
    ) -> kido::Result {
        // #region start
        let jobs = client.jobs::<GiveRole>();
        let id = jobs.start(&job, &members).await?;

        // Later, for example after a click on a button:
        if let Some(status) = jobs.status(&id).await? {
            println!("{} of {} done", status.done, status.total);
        }
        jobs.cancel(&id).await?;
        // #endregion
        Ok(())
    }
}

mod settings {
    // #region settings
    use kido::prelude::*;
    use kido::settings::Settings;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Greeting {
        channel: Option<ChannelId>,
        text: String,
    }

    impl Settings for Greeting {
        const NAME: &'static str = "greeting";
    }

    /// Choose where to greet new members
    #[derive(Command)]
    #[command(contexts(Guild), permissions = Permissions::MANAGE_GUILD)]
    struct GreetIn {
        /// The channel
        channel: Channel,
    }

    impl<S: State> Run<S> for GreetIn {
        async fn run(self, ctx: Context<S>) -> kido::Result {
            let Some(guild) = ctx.guild_id() else { return Ok(()) };
            let change = |greeting: &mut Greeting| {
                greeting.channel = Some(self.channel.id)
            };
            ctx.client().change_settings(guild, change).await?;
            ctx.reply("Saved.").await?;
            Ok(())
        }
    }
    // #endregion

    async fn read<S: State>(
        client: &Client<S>,
        guild: GuildId,
    ) -> kido::Result {
        // #region read
        let greeting = client.settings::<Greeting>(guild).await?;
        // #endregion
        println!("{}", greeting.text);
        Ok(())
    }
}

mod storage {
    use kido::prelude::*;
    use kido::redis::Redis;

    fn file(token: &str) -> kido::Result {
        // #region file
        let storage = kido::storage::FileStorage::open("bot.data")?;
        let bot = Client::builder(token).storage(storage);
        // #endregion
        drop(bot);
        Ok(())
    }

    async fn redis(token: &str) -> kido::Result {
        // #region redis
        let redis = Redis::connect("redis://127.0.0.1").await?;
        let bot = Client::builder(token).storage(redis.clone());
        // #endregion
        drop(bot);
        Ok(())
    }
}

mod dashboard {
    use kido::cluster::Cluster;
    use kido::prelude::*;
    use kido::redis::Redis;

    async fn start(token: &str) -> kido::Result {
        // #region dashboard
        let redis = Redis::connect("redis://127.0.0.1").await?;
        let website = Client::builder(token)
            .gateway(false)
            .register_commands(false)
            .storage(redis.clone())
            .cluster(Cluster::new(redis));
        // #endregion
        website.run().await
    }
}

mod locks {
    use kido::prelude::*;

    async fn import<S: State>(client: &Client<S>) -> kido::Result {
        // #region lock
        let Some(lock) = client.try_lock("import").await? else {
            return Err("an import is running already".into());
        };
        // Here, nobody else imports.
        lock.release().await;
        // #endregion
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // #region clock
    use std::time::Duration;

    use kido::clock::Clock;
    use kido::prelude::*;
    use kido_test::TestDiscord;

    use super::tasks::bot;

    #[tokio::test]
    async fn reminds_after_thirty_days() {
        let discord = TestDiscord::start().await;
        let clock = Clock::manual(Timestamp::now());
        let bot = bot(discord.token())
            .api_url(discord.url())
            .clock(clock.clone());
        let bot = bot.start().await.unwrap();

        let mia = discord.user("mia");
        mia.slash("/remind after:30d text:Pay the rent").await;
        clock.advance(Duration::from_secs(30 * 24 * 60 * 60));
        discord
            .eventually("the reminder", |discord| {
                let messages = discord.messages("general");
                messages.iter().any(|m| m["content"] == "Pay the rent")
            })
            .await;
        bot.client().stop();
    }
    // #endregion
}

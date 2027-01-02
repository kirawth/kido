//! Commands in messages.

use kido::client::{ClientBuilder, UnknownCommand};
use kido::prelude::*;

// #region command
/// Roll dice
#[derive(Command)]
#[command(prefix, aliases("r"))]
struct Roll {
    /// Number of sides
    #[option(min = 2, max = 100)]
    sides: Option<u32>,
}
// #endregion

impl<S: State> Run<S> for Roll {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

// #region prefix-only
/// Show how long the bot has been running
#[derive(Command)]
#[command(prefix_only)]
struct Uptime;
// #endregion

impl<S: State> Run<S> for Uptime {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

/// Stands for a database.
#[derive(Clone)]
struct Database;

impl Database {
    async fn prefix(&self, _: GuildId) -> kido::Result<Option<String>> {
        Ok(None)
    }

    async fn set_prefix(&self, _: GuildId, _: &str) -> kido::Result {
        Ok(())
    }

    async fn is_premium(&self, _: UserId) -> bool {
        false
    }
}

fn simple(token: &str) -> ClientBuilder<()> {
    // #region register
    Client::builder(token).prefix("!").command::<Roll>()
    // #endregion
}

fn dynamic(token: &str, database: Database) -> ClientBuilder<Database> {
    // #region prefixes
    Client::builder(token)
        .state(database)
        .command::<Roll>()
        .prefix("!")
        .prefixes(async |client, guild| match guild {
            Some(guild) => client.state().prefix(guild).await,
            None => Ok(None),
        })
    // #endregion
}

// #region change
/// Change the prefix of this server
#[derive(Command)]
#[command(
    name = "prefix",
    prefix,
    contexts(Guild),
    permissions = Permissions::MANAGE_GUILD,
    middleware = GuildOnly,
)]
struct SetPrefix {
    /// The new prefix
    #[option(max_length = 5)]
    new: String,
}

impl Run<Database> for SetPrefix {
    async fn run(self, ctx: Context<Database, GuildOnly>) -> kido::Result {
        let guild = *ctx.middleware();
        ctx.state().set_prefix(guild, &self.new).await?;
        ctx.client().forget_prefixes(guild);
        ctx.reply("The prefix was changed.").await?;
        Ok(())
    }
}
// #endregion

fn more(token: &str, database: Database) -> ClientBuilder<Database> {
    // #region more
    Client::builder(token)
        .state(database)
        .command::<Roll>()
        .prefix("m!")
        .mention_prefix()
        .ignore_case()
        .prefix_optional(async |client, message| {
            client.state().is_premium(message.author.id).await
        })
    // #endregion
}

// #region unknown
async fn on_unknown<S: State>(
    client: Client<S>,
    unknown: UnknownCommand,
) -> kido::Result {
    if let Some(name) = unknown.suggestions.first() {
        let text = format!("Did you mean `{}{name}`?", unknown.prefix);
        unknown.message.reply(&client, text).await?;
    }
    Ok(())
}

fn bot(token: &str) -> ClientBuilder<()> {
    Client::builder(token)
        .command::<Roll>()
        .prefix("!")
        .on_unknown_command(on_unknown)
}
// #endregion

mod shortcuts {
    use kido::prelude::*;

    // #region shortcuts
    /// Delete messages
    #[derive(Command)]
    #[command(prefix)]
    enum Purge {
        Bots(PurgeBots),
    }

    /// Delete messages of bots
    #[derive(Command)]
    #[command(name = "bots", aliases("b"), shortcuts("pb"))]
    struct PurgeBots {
        /// How many
        count: u32,
    }
    // #endregion

    impl<S: State> Run<S> for PurgeBots {
        async fn run(self, _: Context<S>) -> kido::Result {
            Ok(())
        }
    }
}

fn habits(token: &str, logger: kido::model::UserId) -> ClientBuilder<()> {
    use std::time::Duration;

    use kido::client::PrivateAnswers;

    // #region habits
    Client::builder(token)
        .command::<Roll>()
        .prefix("!")
        .edited_commands(Duration::from_secs(5 * 60))
        .delete_answers()
        .private_answers(PrivateAnswers::button())
        .allow_bots([logger])
    // #endregion
}

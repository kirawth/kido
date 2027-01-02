//! `/mod ban`, `/mod kick`, `/mod timeout` and a menu to report a message.
//!
//! Shows subcommands, choices, and checks that tell users why something is not possible.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::model::body::CreateGuildBan;
use kido::prelude::*;
use kido::text::message_link;

const REPORTS: &str = "mod-reports";

/// Tells the moderator if the role of somebody is too high. Discord checks the permissions of the moderator
/// before the command runs, but not this.
async fn may_act<S: State>(ctx: &Context<S>, user: UserId) -> kido::Result<Flow> {
    if !ctx.can_moderate(user).await? {
        return ctx.deny("Their highest role is not below yours.").await;
    }
    if !ctx.bot_can_moderate(user).await? {
        return ctx.deny("Their highest role is not below mine.").await;
    }
    Ok(Flow::Continue(()))
}

fn id(member: &Member) -> UserId {
    member.user.as_ref().map(|user| user.id).unwrap_or_default()
}

/// Keep the server in order
#[derive(Command)]
#[command(name = "mod", permissions = Permissions::MODERATE_MEMBERS, contexts(Guild))]
enum Moderate {
    Ban(Ban),
    Kick(Kick),
    Timeout(TimeOut),
}

/// Ban a member
#[derive(Command)]
struct Ban {
    /// Who to ban
    user: User,
    /// Why, for the audit log
    #[option(max_length = 200)]
    reason: Option<String>,
    /// Delete what they wrote in the last days
    #[option(min = 0, max = 7)]
    days: Option<u32>,
}

impl<S: State> Run<S> for Ban {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        may_act(ctx, self.user.id).await
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        // Users can be banned before they join, so this is not about a member.
        let guild = ctx.guild_id().ok_or("not in a server")?;
        let body = CreateGuildBan::new().delete_message_seconds(self.days.unwrap_or(0) * 24 * 60 * 60);
        let reason = self.reason.unwrap_or("No reason given".to_owned());
        ctx.http().create_guild_ban(guild, self.user.id, body).reason(&reason).await?;
        ctx.reply(format!("Banned {}: {reason}", self.user.mention())).await?;
        Ok(())
    }
}

/// Remove a member, who can come back with an invite
#[derive(Command)]
struct Kick {
    /// Who to kick
    member: Member,
    /// Why, for the audit log
    #[option(max_length = 200)]
    reason: Option<String>,
}

impl<S: State> Run<S> for Kick {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        may_act(ctx, id(&self.member)).await
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        let reason = self.reason.unwrap_or("No reason given".to_owned());
        self.member.kick(&ctx).reason(&reason).await?;
        ctx.reply(format!("Kicked {}: {reason}", id(&self.member).mention())).await?;
        Ok(())
    }
}

#[derive(Choice)]
enum Length {
    TenMinutes,
    OneHour,
    OneDay,
    OneWeek,
}

impl Length {
    fn duration(&self) -> Duration {
        const MINUTE: u64 = 60;
        Duration::from_secs(match self {
            Self::TenMinutes => 10 * MINUTE,
            Self::OneHour => 60 * MINUTE,
            Self::OneDay => 24 * 60 * MINUTE,
            Self::OneWeek => 7 * 24 * 60 * MINUTE,
        })
    }
}

/// Keep a member from writing for a while
#[derive(Command)]
#[command(name = "timeout")]
struct TimeOut {
    /// Who needs a break
    member: Member,
    /// For how long
    length: Length,
}

impl<S: State> Run<S> for TimeOut {
    async fn check(&self, ctx: &Context<S>) -> kido::Result<Flow> {
        may_act(ctx, id(&self.member)).await
    }

    async fn run(self, ctx: Context<S>) -> kido::Result {
        let length = self.length.duration();
        self.member.timeout(&ctx, length).await?;
        let end = Timestamp::now() + length;
        ctx.reply(format!("{} can write again {}.", id(&self.member).mention(), end.format(TimestampStyle::Relative)))
            .await?;
        Ok(())
    }
}

/// Anybody can use this on a message with a right click.
#[derive(Command)]
#[command(name = "Report to moderators", contexts(Guild), defer = "ephemeral")]
struct Report(Message);

impl<S: State> Run<S> for Report {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let Some(guild) = ctx.guild_id() else { return Ok(()) };
        let Self(message) = self;
        let channels = ctx.http().list_guild_channels(guild).await?;
        let Some(reports) = channels.into_iter().find(|channel| channel.name.as_deref() == Some(REPORTS)) else {
            ctx.reply(format!("This server has no channel named #{REPORTS}.")).await?;
            return Ok(());
        };
        let link = message_link(Some(guild), message.channel_id, message.id);
        let embed = Embed::new()
            .title("Reported message")
            .url(link)
            .description(message.content)
            .inline_field("Author", message.author.mention())
            .inline_field("Reported by", ctx.user().mention());
        reports.send(&ctx, embed).await?;
        ctx.reply("Thank you, the moderators will look at it.").await?;
        Ok(())
    }
}

pub fn bot(token: &str) -> ClientBuilder<()> {
    Client::builder(token).command::<Moderate>().command::<Report>()
}

#[tokio::main]
async fn main() -> kido::Result {
    bot(&kido_examples::setup()?).run().await
}

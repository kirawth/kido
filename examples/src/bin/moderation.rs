//! `/mod ban`, `/mod kick`, `/mod timeout` and a menu to report a message.
//!
//! Shows subcommands, choices, a middleware that passes data to its commands, and errors that users
//! should see.

use std::time::Duration;

use kido::client::ClientBuilder;
use kido::model::body::{CreateGuildBan, UpdateGuildMember};
use kido::prelude::*;

const REPORTS: &str = "mod-reports";

/// The guild and the member who uses the command. Discord checks their permissions before the command
/// runs, but not whether their role is high enough for the target.
struct InGuild;

struct Moderator {
    guild: Guild,
    member: Member,
}

impl<S: State> Middleware<S> for InGuild {
    type Output = Moderator;

    async fn call(ctx: &BaseContext<S>) -> kido::Result<Flow<Moderator>> {
        let (Some(id), Some(member)) = (ctx.guild_id(), ctx.member()) else { return Ok(Flow::Stop) };
        let guild = ctx.http().get_guild(id).await?;
        Ok(Flow::Continue(Moderator { guild, member: member.clone() }))
    }
}

impl Moderator {
    fn position(&self, member: &Member) -> i32 {
        let roles = self.guild.roles.iter().filter(|role| member.roles.contains(&role.id));
        roles.map(|role| role.position).max().unwrap_or(0)
    }

    /// Why the moderator cannot act on somebody. `target` is `None` for users who are not in the guild.
    fn objection(&self, moderator: UserId, user: UserId, target: Option<&Member>) -> Option<&'static str> {
        if user == moderator {
            return Some("You cannot do that to yourself.");
        }
        if user == self.guild.owner_id {
            return Some("That is the owner of this server.");
        }
        let target = target.filter(|_| moderator != self.guild.owner_id)?;
        (self.position(target) >= self.position(&self.member)).then_some("Their highest role is not below yours.")
    }
}

type ModContext<S> = Context<S, InGuild>;

/// Tells only the moderator why something is not possible. Returns whether it is.
async fn may_act<S: State>(ctx: &ModContext<S>, user: UserId, target: Option<&Member>) -> kido::Result<bool> {
    let Some(objection) = ctx.middleware().objection(ctx.user().id, user, target) else { return Ok(true) };
    ctx.reply(CreateMessage::new().content(objection).ephemeral()).await?;
    Ok(false)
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
#[command(middleware = InGuild)]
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
    async fn run(self, ctx: ModContext<S>) -> kido::Result {
        let guild = ctx.middleware().guild.id;
        // Users can be banned before they join, so this may find nobody.
        let target = ctx.http().get_guild_member(guild, self.user.id).await.ok();
        if !may_act(&ctx, self.user.id, target.as_ref()).await? {
            return Ok(());
        }
        let body = CreateGuildBan::new().delete_message_seconds(self.days.unwrap_or(0) * 24 * 60 * 60);
        let reason = self.reason.unwrap_or("No reason given".to_owned());
        ctx.http().create_guild_ban(guild, self.user.id, body).reason(&reason).await?;
        ctx.reply(format!("Banned {}: {reason}", self.user.mention())).await?;
        Ok(())
    }
}

/// Remove a member, who can come back with an invite
#[derive(Command)]
#[command(middleware = InGuild)]
struct Kick {
    /// Who to kick
    member: Member,
    /// Why, for the audit log
    #[option(max_length = 200)]
    reason: Option<String>,
}

impl<S: State> Run<S> for Kick {
    async fn run(self, ctx: ModContext<S>) -> kido::Result {
        let user = self.member.user.as_ref().ok_or("Discord left out the user")?;
        if !may_act(&ctx, user.id, Some(&self.member)).await? {
            return Ok(());
        }
        let reason = self.reason.unwrap_or("No reason given".to_owned());
        ctx.http().delete_guild_member(ctx.middleware().guild.id, user.id).reason(&reason).await?;
        ctx.reply(format!("Kicked {}: {reason}", user.mention())).await?;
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
#[command(name = "timeout", middleware = InGuild)]
struct TimeOut {
    /// Who needs a break
    member: Member,
    /// For how long
    length: Length,
}

impl<S: State> Run<S> for TimeOut {
    async fn run(self, ctx: ModContext<S>) -> kido::Result {
        let user = self.member.user.as_ref().ok_or("Discord left out the user")?;
        if !may_act(&ctx, user.id, Some(&self.member)).await? {
            return Ok(());
        }
        let end = Timestamp::now() + self.length.duration();
        let body = UpdateGuildMember::new().communication_disabled_until(end);
        ctx.http().update_guild_member(ctx.middleware().guild.id, user.id, body).await?;
        ctx.reply(format!("{} can write again {}.", user.mention(), end.format(TimestampStyle::Relative))).await?;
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
        let link = format!("https://discord.com/channels/{guild}/{}/{}", message.channel_id, message.id);
        let embed = Embed::new()
            .title("Reported message")
            .url(link)
            .description(message.content)
            .inline_field("Author", message.author.mention())
            .inline_field("Reported by", ctx.user().mention());
        ctx.http().create_message(reports.id, CreateMessage::new().embed(embed)).await?;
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

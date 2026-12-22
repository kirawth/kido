// #region ban
use poise::serenity_prelude as serenity;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Context<'a> = poise::Context<'a, (), Error>;

/// Ban a member
#[poise::command(
    slash_command,
    guild_only,
    default_member_permissions = "BAN_MEMBERS"
)]
async fn ban(
    ctx: Context<'_>,
    #[description = "Who to ban"] user: serenity::User,
    #[description = "Why they are being banned"] reason: Option<String>,
) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("not in a server")?;
    let reason = reason.as_deref().unwrap_or("No reason given");
    guild.ban_with_reason(ctx, user.id, 0, reason).await?;
    ctx.say(format!("Banned {}", user.name)).await?;
    Ok(())
}
// #endregion

// #region main
#[tokio::main]
async fn main() -> Result<(), Error> {
    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![ban()],
            ..Default::default()
        })
        .setup(|ctx, _, framework| {
            Box::pin(async move {
                poise::builtins::register_globally(
                    ctx,
                    &framework.options().commands,
                )
                .await?;
                Ok(())
            })
        })
        .build();
    let token = std::env::var("DISCORD_TOKEN")?;
    serenity::ClientBuilder::new(
        token,
        serenity::GatewayIntents::non_privileged(),
    )
    .framework(framework)
    .await?
    .start()
    .await?;
    Ok(())
}
// #endregion

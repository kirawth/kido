use kido::prelude::*;

/// Roll a die
///
/// It is fair.
#[command_fn(prefix, middleware = GuildOnly)]
pub async fn roll_die(
    ctx: Context<u32, GuildOnly>,
    /// How many sides it has
    #[option(min = 2)]
    sides: Option<u32>,
) -> kido::Result {
    let sides = sides.unwrap_or(*ctx.state());
    ctx.reply(format!("{} up to {sides}", ctx.middleware())).await?;
    Ok(())
}

//! What all examples do first, and a plugin for the one that runs for days.

pub mod soak;

/// Reads `.env`, turns on the log and returns the token of the bot.
pub fn setup() -> kido::Result<String> {
    // Without the file, the variables have to be set in some other way.
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().with_writer(std::io::stderr).init();
    std::env::var("DISCORD_TOKEN").map_err(|_| "set DISCORD_TOKEN, for example in a `.env` file".into())
}

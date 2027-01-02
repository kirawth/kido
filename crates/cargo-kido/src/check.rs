//! `cargo kido check`.

use kido_core::http::{Http, HttpError};
use kido_core::model::{Application, ApplicationFlags, Permissions, UserGuild};

use crate::{Result, project};

/// Slash commands that Discord allows for everywhere.
const COMMANDS: usize = 100;

/// Intents that have to be switched on at Discord, how the switch is called, and the flags that say it is on.
const PRIVILEGED: [(&str, &str, ApplicationFlags); 3] = [
    (
        "MESSAGE_CONTENT",
        "Message Content Intent",
        ApplicationFlags::GATEWAY_MESSAGE_CONTENT.union(ApplicationFlags::GATEWAY_MESSAGE_CONTENT_LIMITED),
    ),
    (
        "GUILD_MEMBERS",
        "Server Members Intent",
        ApplicationFlags::GATEWAY_GUILD_MEMBERS.union(ApplicationFlags::GATEWAY_GUILD_MEMBERS_LIMITED),
    ),
    (
        "GUILD_PRESENCES",
        "Presence Intent",
        ApplicationFlags::GATEWAY_PRESENCE.union(ApplicationFlags::GATEWAY_PRESENCE_LIMITED),
    ),
];

pub fn run() -> Result {
    let root = project::root()?;
    let token = std::env::var("DISCORD_TOKEN").ok();
    let token = token.or_else(|| {
        project::variables(&root).into_iter().find(|(name, _)| name == "DISCORD_TOKEN").map(|(_, token)| token)
    });
    let token = token.filter(|token| !token.is_empty());
    let token = token.ok_or("there is no token. Set DISCORD_TOKEN, or put it into the file .env")?;
    let sources = project::sources(&root);
    let code: String = sources.iter().filter_map(|file| std::fs::read_to_string(file).ok()).collect();

    let mut http = Http::builder(&token);
    if let Ok(url) = std::env::var("KIDO_API_URL") {
        http = http.base_url(&url);
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let problems = runtime.block_on(look(&http.build(), &code))?;
    match problems {
        0 => println!("\nEverything looks good."),
        1 => return Err("\nOne thing needs your attention.".into()),
        _ => return Err(format!("\n{problems} things need your attention.").into()),
    }
    Ok(())
}

/// Prints what it finds and returns the number of problems.
async fn look(http: &Http, code: &str) -> Result<usize> {
    let application = match http.get_my_application().await {
        Ok(application) => application,
        Err(HttpError::Discord(error)) if error.status == 401 => {
            return Err(
                "Discord does not accept the token. Copy it again from the page Bot, not from General Information"
                    .into(),
            );
        }
        Err(error) => return Err(error.into()),
    };
    good(&format!("The token belongs to {}", application.name));
    let mut problems = settings(&application, code);

    let commands = http.list_application_commands(application.id).await?;
    let typed = commands.iter().filter(|command| u32::from(command.kind) == 1).count();
    if typed > COMMANDS * 9 / 10 {
        note(&format!("{typed} of {COMMANDS} slash commands are used. `prefix_only` and subcommands help"));
    } else {
        good(&format!("{typed} slash commands are registered for all servers"));
    }

    let guilds = http.list_my_guilds().await?;
    if guilds.is_empty() {
        problems += 1;
        let url = format!("https://discord.com/oauth2/authorize?client_id={}", application.id);
        bad(&format!("The bot is in no server. Invite it: {url}"));
    }
    let needed = needed_permissions(code);
    let lacks = |guild: &UserGuild| needed.difference(guild.permissions);
    let lacking: Vec<_> = guilds
        .iter()
        .filter(|guild| !guild.permissions.contains(Permissions::ADMINISTRATOR) && !lacks(guild).is_empty())
        .collect();
    if needed.is_empty() || guilds.is_empty() {
        // Nothing to compare.
    } else if lacking.is_empty() {
        good("The bot has the permissions of `bot_permissions` in every server");
    }
    for guild in lacking.iter().take(10) {
        problems += 1;
        bad(&format!("In {}, the bot lacks {}", guild.name, lacks(guild).names()));
    }
    Ok(problems)
}

fn settings(application: &Application, code: &str) -> usize {
    let mut problems = 0;
    for (intent, switch, flags) in PRIVILEGED {
        let (wanted, on) = (code.contains(intent), application.flags.intersects(flags));
        match (wanted, on) {
            (true, false) => {
                problems += 1;
                bad(&format!(
                    "The code asks for {intent}, but the switch `{switch}` is off on the page Bot. Discord will refuse the connection"
                ));
            }
            (false, true) => note(&format!(
                "The switch `{switch}` is on, but {intent} is not in the code. An event handler may need it"
            )),
            (true, true) => good(&format!("{intent} is switched on")),
            (false, false) => {}
        }
    }
    if let Some(url) = application.interactions_endpoint_url.as_deref().filter(|url| !url.is_empty()) {
        note(&format!("Commands and clicks go to {url}, so a bot that only connects to the gateway gets none"));
    }
    if !application.bot_public {
        note("Only you can invite the bot. That is the switch `Public Bot`");
    }
    if application.bot_require_code_grant {
        problems += 1;
        bad("`Requires OAuth2 Code Grant` is on, so ordinary invite links fail. Switch it off on the page Bot");
    }
    problems
}

/// Every permission in a `bot_permissions = …` of the code.
fn needed_permissions(code: &str) -> Permissions {
    let settings = code.split("bot_permissions").skip(1).filter_map(|rest| rest.trim_start().strip_prefix('='));
    let names = settings.flat_map(|rest| {
        let end = rest.find([',', ')', ']']).unwrap_or(rest.len());
        rest.get(..end).unwrap_or_default().split('|').filter_map(|name| name.trim().rsplit("::").next())
    });
    names.filter_map(Permissions::from_name).fold(Permissions::empty(), Permissions::union)
}

fn good(text: &str) {
    println!("  ok    {text}");
}

fn note(text: &str) {
    println!("  note  {text}");
}

fn bad(text: &str) {
    println!("  FIX   {text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_found_in_the_code() {
        let code = "#[command(bot_permissions = Permissions::BAN_MEMBERS | Permissions::KICK_MEMBERS, nsfw)]\n\
                    #[command(name = \"x\", bot_permissions = Permissions::MANAGE_ROLES)] fn bot_permissions()";
        let expected = Permissions::BAN_MEMBERS | Permissions::KICK_MEMBERS | Permissions::MANAGE_ROLES;
        assert_eq!(needed_permissions(code), expected);
    }
}

//! `cargo kido`: starts, runs, checks and deploys bots.

mod add;
mod check;
mod deploy;
mod dev;
mod new;
mod play;
mod project;

use std::process::ExitCode;

/// What went wrong, in words for the user.
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const HELP: &str = "\
Makes, runs, checks and deploys Discord bots.

Usage: cargo kido <command>

  new <name>              Makes a bot. --yes takes the standard answers, --prefix adds prefix commands,
                          --docker adds a Dockerfile
  add command <name>      Adds a command to src/commands. `admin/ban` puts it into a folder
  add button <name>       Adds a button
  add form <name>         Adds a form
  add event <event>       Adds a handler, such as for guild_member_add
  dev [arguments]         Builds the bot and restarts it when a file changes
  play [arguments]        Like dev, with a pretend Discord that you use in a browser. Needs no token
  check                   Looks at the token, intents, permissions, commands and settings at Discord
  deploy <target>         Writes files for docker, compose, kubernetes, systemd or fly

`dev` and `check` read DISCORD_TOKEN from the environment or from the file .env.";

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    // Cargo passes the name of the command along.
    if arguments.first().is_some_and(|first| first == "kido") {
        arguments.remove(0);
    }
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["new", rest @ ..] => new::run(rest),
        ["add", kind, name] => add::run(kind, name),
        ["dev", rest @ ..] => dev::run(rest, &[]),
        ["play", rest @ ..] => play::run(rest),
        ["check"] => check::run(),
        ["deploy", target] => deploy::run(target),
        ["--version" | "-V"] => {
            println!("cargo-kido {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("`cargo kido {}` is not complete or does not exist.\n\n{HELP}", words.join(" ")).into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

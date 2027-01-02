//! `cargo kido new`.

use std::io::{IsTerminal, Write, stdin, stdout};
use std::path::Path;

use crate::{Result, deploy, project};

/// The line of `build.rs` that lets Cargo notice new files.
pub const WATCH: &str = "fn main() { println!(\"cargo::rerun-if-changed=src/commands\"); }";

/// What the bot should have.
struct Wishes {
    prefix: bool,
    docker: bool,
}

pub fn run(arguments: &[&str]) -> Result {
    let has = |flag: &str| arguments.contains(&flag);
    let unknown =
        arguments.iter().find(|word| word.starts_with("--") && !["--yes", "--prefix", "--docker"].contains(word));
    if let Some(unknown) = unknown {
        return Err(format!("`new` has no option {unknown}, only --yes, --prefix and --docker").into());
    }
    let asks = stdin().is_terminal() && !has("--yes");
    let name = match arguments.iter().find(|word| !word.starts_with("--")) {
        Some(name) => (*name).to_owned(),
        None if asks => ask("What is the bot called?")?,
        None => return Err("give the bot a name: cargo kido new my-bot".into()),
    };
    let names = project::Names::new(&name)?;
    let root = std::env::current_dir()?.join(&name);
    if root.exists() {
        return Err(format!("{} exists already", root.display()).into());
    }
    let wants = |flag: &str, question: &str| {
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(has(flag) || asks && yes(question)?)
    };
    let wishes = Wishes {
        prefix: wants("--prefix", "Should it also listen to messages such as !hello?")?,
        docker: wants("--docker", "Do you want a Dockerfile?")?,
    };
    write(&root, &names.command, &wishes)?;
    println!(
        "\nNext:\n  cd {name}\n  copy .env.example to .env and put the token of your bot into it\n  cargo kido dev"
    );
    if wishes.prefix {
        println!(
            "\nSwitch on the message content intent at https://discord.com/developers/applications, on the page Bot."
        );
    }
    Ok(())
}

fn ask(question: &str) -> Result<String> {
    print!("{question} ");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

fn yes(question: &str) -> Result<bool> {
    Ok(ask(&format!("{question} (y/N)"))?.to_lowercase().starts_with('y'))
}

fn write(root: &Path, name: &str, wishes: &Wishes) -> Result {
    let version = env!("CARGO_PKG_VERSION");
    let (prefix, intents, command) = if wishes.prefix {
        (
            "\n        .prefix(\"!\")",
            "\n        .intents(Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT)",
            "#[command(prefix)]\n",
        )
    } else {
        ("", "", "")
    };
    let fill = |text: &str| {
        text.replace("{{name}}", name)
            .replace("{{version}}", version)
            .replace("{{prefix}}", prefix)
            .replace("{{intents}}", intents)
            .replace("{{command}}", command)
    };
    for (file, text) in [
        ("Cargo.toml", include_str!("template/Cargo.toml.txt")),
        ("build.rs", include_str!("template/build.rs.txt")),
        ("src/main.rs", include_str!("template/main.rs.txt")),
        ("src/commands/hello.rs", include_str!("template/hello.rs.txt")),
        (".env.example", include_str!("template/env.txt")),
        (".gitignore", "/target\n.env\n"),
        ("README.md", include_str!("template/README.md.txt")),
    ] {
        project::write(root, file, &fill(text))?;
    }
    if wishes.docker { deploy::write(root, name, "docker") } else { Ok(()) }
}

//! Makes projects and builds them.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use kido_test::{FakeDiscord, Reply};
use serde_json::json;

/// An empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn kido(folder: &Path, arguments: &[&str], variables: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-kido"));
    command.arg("kido").args(arguments).current_dir(folder).env_remove("DISCORD_TOKEN");
    command.envs(variables.iter().copied()).output().unwrap()
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

#[test]
fn a_new_bot_passes_its_own_test() {
    let folder = folder("new");
    let made = kido(&folder, &["new", "my_bot", "--yes", "--prefix", "--docker"], &[]);
    assert!(made.status.success(), "{}", said(&made));
    let bot = folder.join("my_bot");
    for (kind, name) in
        [("command", "admin/ban_user"), ("button", "vote"), ("form", "report"), ("event", "guild_member_add")]
    {
        let added = kido(&bot, &["add", kind, name], &[]);
        assert!(added.status.success(), "{}", said(&added));
    }
    assert!(!kido(&bot, &["add", "button", "vote"], &[]).status.success(), "nothing is overwritten");
    assert!(said(&kido(&bot, &["add", "event", "member_add"], &[])).contains("guild_member_add"));
    assert!(kido(&bot, &["deploy", "systemd"], &[]).status.success());
    for (target, file) in [("compose", "compose.yaml"), ("kubernetes", "kubernetes.yaml"), ("fly", "fly.toml")] {
        assert!(kido(&bot, &["deploy", target], &[]).status.success());
        let text = std::fs::read_to_string(bot.join(file)).unwrap();
        assert!(!text.contains("{{") && !text.contains('\t'), "{text}");
    }
    assert!(std::fs::read_to_string(bot.join("my-bot.service")).unwrap().contains("ExecStart=/usr/local/bin/my-bot"));
    assert!(std::fs::read_to_string(bot.join("Dockerfile")).unwrap().contains("CMD [\"my-bot\"]"));

    // The crates of this version are not published yet.
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut manifest =
        std::fs::read_to_string(bot.join("Cargo.toml")).unwrap() + "\n[workspace]\n\n[patch.crates-io]\n";
    for name in ["kido", "kido-core", "kido-macros", "kido-test"] {
        manifest += &format!("{name} = {{ path = {:?} }}\n", crates.join(name));
    }
    std::fs::write(bot.join("Cargo.toml"), manifest).unwrap();
    std::fs::copy(crates.join("../Cargo.lock"), bot.join("Cargo.lock")).unwrap();
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["test", "--offline"])
        .current_dir(&bot)
        .env("RUSTFLAGS", "-D warnings")
        .env("CARGO_TARGET_DIR", folder.join("../bots"));
    let tested = cargo.output().unwrap();
    assert!(tested.status.success(), "{}", said(&tested));
    assert!(said(&tested).contains("it_says_hello ... ok"));
}

#[tokio::test]
async fn check_finds_what_is_wrong() {
    let folder = folder("check");
    assert!(kido(&folder, &["new", "checked", "--yes", "--prefix"], &[]).status.success());
    let bot = folder.join("checked");
    let source = "#[command(bot_permissions = Permissions::BAN_MEMBERS)]\n";
    std::fs::write(bot.join("src/commands/ban.rs"), source).unwrap();
    let check = async |discord: &FakeDiscord| {
        let (bot, url) = (bot.clone(), discord.rest.url().to_owned());
        let run = move || said(&kido(&bot, &["check"], &[("DISCORD_TOKEN", "test.token"), ("KIDO_API_URL", &url)]));
        tokio::task::spawn_blocking(run).await.unwrap()
    };
    assert!(said(&kido(&bot, &["check"], &[])).contains("there is no token"));

    let discord = FakeDiscord::start().await;
    let guild = |permissions: u64| json!([{ "id": "5", "name": "Home", "owner": false, "permissions": permissions.to_string(), "features": [] }]);
    discord.rest.always("GET", "/users/@me/guilds", Reply::json(guild(2)));
    let found = check(&discord).await;
    assert!(
        found.contains("asks for MESSAGE_CONTENT") && found.contains("In Home, the bot lacks ban members"),
        "{found}"
    );

    discord.rest.always("GET", "/users/@me/guilds", Reply::json(guild(4)));
    let application = json!({ "id": "1", "name": "Helper", "flags": 1 << 19, "bot_public": true });
    discord.rest.always("GET", "/applications/@me", Reply::json(application));
    let found = check(&discord).await;
    assert!(found.contains("Everything looks good"), "{found}");

    discord.rest.always(
        "GET",
        "/applications/@me",
        Reply::status(401).body(json!({ "code": 0, "message": "401: Unauthorized" })),
    );
    assert!(check(&discord).await.contains("does not accept the token"));
}

#[test]
fn dev_runs_the_bot_again_after_a_change() {
    let folder = folder("dev");
    std::fs::create_dir(folder.join("src")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"tiny\"\nedition = \"2024\"\n\n[workspace]\n")
        .unwrap();
    std::fs::write(folder.join(".env"), "WHO=mia\n").unwrap();
    let source = |text: &str| {
        let code = format!("fn main() {{ println!(\"{text} {{}}\", std::env::var(\"WHO\").unwrap()); }}");
        std::fs::write(folder.join("src/main.rs"), code).unwrap();
    };
    source("first");
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-kido"));
    command
        .args(["kido", "dev"])
        .current_dir(&folder)
        .stdout(Stdio::piped())
        .env("CARGO_TARGET_DIR", folder.join("target"));
    let mut dev = command.spawn().unwrap();
    let mut lines = BufReader::new(dev.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert!(lines.any(|line| line == "first mia"));
    assert!(lines.any(|line| line.contains("The bot ended")));
    source("second");
    assert!(lines.any(|line| line == "second mia"));
    dev.kill().unwrap();
    dev.wait().unwrap();
}

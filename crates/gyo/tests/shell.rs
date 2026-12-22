//! Commands in the console.

#![cfg(feature = "shell")]
#![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

mod support;

use std::time::{Duration, Instant};

use gyo::{Gyo, Outcome};
use serde_json::json;
use support::*;

/// The same command for PowerShell and other shells.
fn command<'a>(windows: &'a str, other: &'a str) -> &'a str {
    if cfg!(windows) { windows } else { other }
}

#[tokio::test]
async fn output_and_exit_code_are_shown() {
    let mut console = console(Gyo::builder().folder(env!("CARGO_MANIFEST_DIR"))).await;
    let script = command(
        "echo 'größe 🦀'; [Console]::Error.WriteLine('oh no'); exit 3",
        "echo 'größe 🦀'; echo oh no >&2; exit 3",
    );
    console.write(OWNER, &format!("!gyo $ {script}")).await;
    let end = console.ended().await;
    for part in ["```ansi\n", "größe 🦀", "oh no", "❌ sh", "exit 3"] {
        assert!(text(&end).contains(part), "{part} in {end}");
    }
    assert_eq!(console.logged(), [("run", Outcome::Failed)]);

    console.write(OWNER, &format!("!gyo sh {}", command("Get-ChildItem -Name", "ls"))).await;
    let end = console.ended().await;
    assert!(text(&end).contains("Cargo.toml") && text(&end).contains("✅"), "{end}");
    console.write(OWNER, "!gyo git --version").await;
    assert!(text(&console.ended().await).contains("git version"));
    console.bot.stop().await;
}

#[tokio::test]
async fn a_missing_shell_is_reported() {
    let mut console = console(Gyo::builder().shell("no-such-shell")).await;
    let reply = console.say("!gyo sh ls").await;
    assert!(text(&reply).contains("❌ sh"), "{reply}");
    assert!(text(&console.say("!gyo sh rm -rf /").await).contains("deletes files"));
    console.bot.stop().await;
}

#[tokio::test]
async fn secrets_in_the_output_are_hidden() {
    let mut console = console(Gyo::builder()).await;
    let halves = command(
        "Write-Host -NoNewline correct-horse; Start-Sleep 1; Write-Host -NoNewline '-battery'; Start-Sleep 1",
        "printf correct-horse; sleep 1; printf -- -battery; sleep 1",
    );
    console.write(OWNER, &format!("!gyo sh {halves}")).await;
    loop {
        let message = console.any().await;
        // The first line repeats the command.
        assert!(!text(&message).lines().skip(2).any(|line| line.contains("orse")), "{message}");
        if text(&message).contains("✅") {
            assert!(text(&message).contains("[redacted]"));
            break;
        }
    }
    console.bot.stop().await;
}

#[tokio::test]
async fn input_can_be_sent() {
    let mut console = console(Gyo::builder()).await;
    let script = command("$name = [Console]::In.ReadLine(); echo \"Hello $name.\"", "read name; echo \"Hello $name.\"");
    let live = console.say(&format!("!gyo sh {script}")).await;
    assert!(text(&live).contains("⏳ sh"), "{live}");
    let form = console.press(&live, "send").await;
    let id = console.submit(form["data"]["custom_id"].as_str().unwrap(), json!({ "text": "Mia" })).await;
    assert_eq!(console.bot.response(&id).await["type"], 6);
    console.edited_to("Hello Mia.").await;
    console.bot.stop().await;
}

/// A command that starts another one, which would write to a file after a while.
fn with_child(file: &std::path::Path) -> String {
    let file = file.display();
    if cfg!(windows) {
        format!("!gyo sh powershell -NoProfile -Command \"Start-Sleep 4; Set-Content '{file}' x\"")
    } else {
        format!("!gyo sh sh -c \"sleep 4; echo x > '{file}'\" & wait")
    }
}

#[tokio::test]
async fn killing_a_command_ends_what_it_started() {
    let file = std::env::temp_dir().join(format!("gyo-test-{}", std::process::id()));
    let mut console = console(Gyo::builder()).await;
    let live = console.say(&with_child(&file)).await;
    let started = Instant::now();
    console.press(&live, "stop").await;
    let end = console.edited_to("❌ sh").await;
    assert!(started.elapsed() < Duration::from_millis(2500), "{:?}", started.elapsed());
    assert!(text(&end).contains("stopped"));
    assert_eq!(console.logged().last(), Some(&("run", Outcome::Stopped)));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!file.exists(), "the child is still running");
    console.bot.stop().await;
}

#[tokio::test]
async fn commands_have_a_time_limit() {
    let mut console = console(Gyo::builder().shell_timeout(Duration::from_secs(1))).await;
    console.write(OWNER, &format!("!gyo sh {}", command("Start-Sleep 60", "sleep 60"))).await;
    let end = console.ended().await;
    assert!(text(&end).contains("stopped after 1.0 s"), "{end}");
    assert_eq!(console.logged(), [("run", Outcome::TimedOut)]);
    console.bot.stop().await;
}

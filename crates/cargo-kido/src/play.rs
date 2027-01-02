//! `cargo kido play`.

use std::time::Duration;

use kido_test::TestDiscord;

use crate::{Result, dev};

/// Where the page is, unless something else is there.
const PORT: u16 = 4020;

pub fn run(arguments: &[&str]) -> Result {
    let (sender, started) = std::sync::mpsc::channel();
    // The fake Discord lives for as long as this program.
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build();
        let Ok(runtime) = runtime.map_err(|error| sender.send(Err(error))) else { return };
        runtime.block_on(async {
            let discord = TestDiscord::start().await;
            discord.user("mia");
            let window = match discord.window(PORT).await {
                Ok(window) => Ok(window),
                Err(_) => discord.window(0).await,
            };
            let window = match window {
                Ok(window) => window,
                Err(error) => return drop(sender.send(Err(error))),
            };
            let _ = sender.send(Ok((window.url().to_owned(), discord.token(), discord.url().to_owned())));
            std::future::pending::<()>().await;
        });
    });
    let (window, token, api) = started.recv_timeout(Duration::from_secs(30))??;
    println!("Open {window} in a browser. Nothing here reaches the real Discord.");
    dev::run(arguments, &[("DISCORD_TOKEN", token), ("KIDO_API_URL", &api)])
}

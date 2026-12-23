//! The developer console.

mod setup {
    // #region setup
    use gyo::Gyo;
    use kido::prelude::*;

    #[tokio::main]
    async fn main() -> kido::Result {
        let token = std::env::var("DISCORD_TOKEN")?;
        let gyo = Gyo::builder().build();
        Client::builder(token).prefix("!").plugin(gyo).run().await
    }
    // #endregion
}

mod modes {
    // #region mode
    use gyo::{Gyo, Mode, Output};
    use kido::prelude::*;

    fn guilds() -> Mode {
        Mode::new("guilds", "List the servers", |ctx| async move {
            let guilds = ctx.client().cache().list::<Guild>(()).await;
            let names: Vec<_> =
                guilds.iter().map(|(_, guild)| &*guild.name).collect();
            Ok(Output::code(names.join("\n"))
                .status(format!("{} servers", names.len())))
        })
    }

    fn console() -> Gyo {
        Gyo::builder().mode(guilds()).build()
    }
    // #endregion
}

mod audit {
    use gyo::Gyo;

    fn console(database_url: String) -> Gyo {
        // #region security
        Gyo::builder()
            .secret(database_url)
            .confirm("deletes something on Discord", |mode, input| {
                mode == "eval" && input.contains("rest.delete")
            })
            .audit(|entry| {
                println!(
                    "{} by {}: {:?}",
                    entry.action, entry.user, entry.outcome
                );
            })
            .build()
        // #endregion
    }
}

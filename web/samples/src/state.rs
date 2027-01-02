//! Data that handlers share.

// #region state
use std::sync::atomic::{AtomicU64, Ordering};

use kido::prelude::*;

struct App {
    visits: AtomicU64,
}

/// Count visits
#[derive(Command)]
struct Visit;

impl Run<App> for Visit {
    async fn run(self, ctx: Context<App>) -> kido::Result {
        let visits = ctx.state().visits.fetch_add(1, Ordering::Relaxed) + 1;
        ctx.reply(format!("Visit number {visits}.")).await?;
        Ok(())
    }
}
// #endregion

fn bot(token: &str) -> kido::client::ClientBuilder<App> {
    // #region register
    let app = App { visits: AtomicU64::new(0) };
    // The state comes first, then what uses it.
    Client::builder(token).state(app).command::<Visit>()
    // #endregion
}

mod install {
    use kido::client::ClientBuilder;
    use kido::prelude::*;

    mod ticket {
        use kido::client::ClientBuilder;
        use kido::prelude::*;

        #[derive(Component)]
        #[component("close")]
        struct CloseTicket;

        impl<S: State> Run<S> for CloseTicket {
            async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
                ctx.update("Closed.").await
            }
        }

        /// Open a ticket
        #[derive(Command)]
        struct OpenTicket;

        impl<S: State> Run<S> for OpenTicket {
            async fn run(self, _: Context<S>) -> kido::Result {
                Ok(())
            }
        }

        // #region install
        pub fn add<S: State>(bot: ClientBuilder<S>) -> ClientBuilder<S> {
            bot.command::<OpenTicket>().component::<CloseTicket>()
        }
        // #endregion
    }

    fn bot(token: &str) -> ClientBuilder<()> {
        // #region install-use
        Client::builder(token).plugin(ticket::add)
        // #endregion
    }
}

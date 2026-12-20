use kido::prelude::*;

/// Ban a member
#[derive(Command)]
#[command(middleware = GuildOnly)]
struct Ban;

impl<S: State> Run<S> for Ban {
    async fn run(self, _: Context<S, OwnerOnly>) -> kido::Result {
        Ok(())
    }
}

fn main() {}

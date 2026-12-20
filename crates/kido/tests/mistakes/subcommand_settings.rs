use kido::prelude::*;

/// Close
#[derive(Command)]
#[command(permissions = Permissions::MANAGE_CHANNELS)]
struct Close;

impl<S: State> Run<S> for Close {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

/// Tickets
#[derive(Command)]
enum Ticket {
    Close(Close),
}

fn main() {}

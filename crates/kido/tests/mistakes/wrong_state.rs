use kido::prelude::*;

struct App;

/// Ban a member
#[derive(Command)]
struct Ban;

impl Run<App> for Ban {
    async fn run(self, _: Context<App>) -> kido::Result {
        Ok(())
    }
}

fn bot() {
    let _ = Client::builder("token").command::<Ban>();
}

fn main() {}

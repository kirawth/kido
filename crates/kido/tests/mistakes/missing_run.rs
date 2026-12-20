use kido::prelude::*;

/// Ban a member
#[derive(Command)]
struct Ban;

fn bot() {
    let _ = Client::builder("token").command::<Ban>();
}

fn main() {}

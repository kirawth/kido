use kido::prelude::*;

/// Close
#[derive(Command)]
#[command(name = "end")]
struct Close;

/// End
#[derive(Command)]
struct End;

impl<S: State> Run<S> for Close {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

impl<S: State> Run<S> for End {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

/// Tickets
#[derive(Command)]
enum Ticket {
    Close(Close),
    End(End),
}

/// Say hello
#[command_fn]
fn hello(name: String) {}

fn main() {}

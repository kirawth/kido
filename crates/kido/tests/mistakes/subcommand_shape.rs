use kido::prelude::*;

/// Tickets
#[derive(Command)]
enum Ticket {
    Open,
    Close { id: u64 },
}

fn main() {}

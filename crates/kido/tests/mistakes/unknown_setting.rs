use kido::prelude::*;

/// Ban a member
#[derive(Command)]
#[command(middelware = GuildOnly)]
struct Ban {
    /// Who
    #[option(maximum = 5)]
    days: u8,
}

fn main() {}

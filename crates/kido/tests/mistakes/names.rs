use kido::prelude::*;

/// Bad names
#[derive(Command)]
#[command(name = "Ban User", names("xx" = "ban"))]
struct Names {
    /// One
    first: u8,
    /// Same
    #[option(name = "first")]
    second: u8,
    /// This description is far too long for Discord, which allows one hundred characters and not a single one more
    third: u8,
}

fn main() {}

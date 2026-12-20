use kido::prelude::*;

/// Try limits
#[derive(Command)]
struct Limits {
    /// Length of a number
    #[option(max_length = 5)]
    number: u8,
    /// Size of a text
    #[option(min = 5)]
    text: String,
    /// Fraction of an integer
    #[option(max = 1.5)]
    integer: i64,
    /// Upside down
    #[option(min = 5, max = 1)]
    swapped: f64,
    /// Too long
    #[option(max_length = 7000)]
    long: String,
    /// Channel types of a user
    #[option(channel_types(GuildText))]
    user: User,
}

fn main() {}

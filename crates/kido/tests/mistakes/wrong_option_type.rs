use kido::prelude::*;

struct Settings;

/// Change settings
#[derive(Command)]
struct Change {
    /// The settings
    settings: Settings,
}

fn main() {}

use kido::prelude::*;

#[derive(Choice)]
enum Color {
    Red(u8),
    #[choice(name = "Blue", value = "c")]
    Navy,
    #[choice(value = "c")]
    Blue,
}

#[derive(Choice)]
struct NotAnEnum;

fn main() {}

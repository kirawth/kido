use kido::prelude::*;

#[derive(Modal)]
#[modal("report")]
struct NoTitle {
    details: String,
}

#[derive(Modal)]
#[modal("many", title = "Too many")]
struct Many {
    /// A
    a: String,
    /// B
    b: String,
    /// C
    c: String,
    /// D
    d: String,
    /// E
    e: String,
    /// F
    f: String,
}

#[derive(Modal)]
#[modal("number", title = "A number")]
struct WrongType {
    /// How many
    count: u8,
}

fn main() {}

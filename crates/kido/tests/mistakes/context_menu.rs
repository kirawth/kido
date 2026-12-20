use kido::prelude::*;

#[derive(Command)]
struct Report(String);

#[derive(Command)]
#[command(prefix)]
struct Info(User, Member);

fn main() {}

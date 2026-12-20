use kido::prelude::*;

#[derive(Component)]
struct NoPattern;

#[derive(Component)]
#[component("ticket:{number}")]
struct Unknown {
    id: u64,
}

#[derive(Component)]
#[component("{id}:close")]
struct Start {
    id: u64,
}

#[derive(Component)]
#[component("ticket:id-{id}")]
struct Mixed {
    id: u64,
}

fn main() {}

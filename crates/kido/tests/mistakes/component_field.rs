use kido::prelude::*;

struct Id(u64);

#[derive(Component)]
#[component("ticket:{id}")]
struct Close {
    id: Id,
}

fn main() {}

use kido::prelude::*;

/// Leaf
#[derive(Command)]
struct Leaf;

impl<S: State> Run<S> for Leaf {
    async fn run(self, _: Context<S>) -> kido::Result {
        Ok(())
    }
}

/// Inner
#[derive(Command)]
enum Inner {
    Leaf(Leaf),
}

/// Middle
#[derive(Command)]
enum Middle {
    Inner(Inner),
}

/// Outer
#[derive(Command)]
enum Outer {
    Middle(Middle),
}

fn main() {}

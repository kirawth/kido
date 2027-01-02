# kido-lavalink

Plays music in [Kido](https://crates.io/crates/kido) bots through [Lavalink](https://lavalink.dev), a separate program that finds and sends the sound. It has a queue, search, filters and lyrics, moves to another server when one goes down, and goes on playing while the bot restarts.

```rust
use kido::prelude::*;
use kido_lavalink::{Lavalink, Node};

let music = Lavalink::new([Node::new("http://localhost:2333", "youshallnotpass")]);
Client::builder(token).plugin(music.clone()).run().await
```

[The guide](https://kido.h4sib.pro/docs/guides/lavalink) shows the rest.

Kido's own player in `kido::voice` needs no other program. Use this crate if your bot plays in very many channels at once, or if you run Lavalink already. What Lavalink can play is up to the server and its plugins, and so is whether that is allowed.

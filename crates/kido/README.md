# kido

A framework for Discord bots. A command, a button or a form is a struct, and one function runs when somebody uses it.

```rust,no_run
use kido::prelude::*;

/// Say hello
#[derive(Command)]
struct Hello {
    /// Who to greet
    user: Option<User>,
}

impl<S: State> Run<S> for Hello {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        let user = self.user.as_ref().unwrap_or(ctx.user());
        ctx.reply(format!("Hello, {}!", user.mention())).await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> kido::Result {
    Client::builder(std::env::var("DISCORD_TOKEN")?).command::<Hello>().run().await
}
```

```sh
cargo add kido
cargo add tokio --features macros,rt-multi-thread
```

- [Guide](https://kido.h4sib.pro/docs), from the first command to deployment
- [API reference](https://docs.rs/kido)
- [Examples](https://github.com/kirawth/kido/tree/main/examples/src/bin)
- [How it compares](https://github.com/kirawth/kido#when-to-use-something-else) with Poise, Serenity and Twilight

## Features

| Feature | Default | Meaning |
|---|---|---|
| `zlib` | yes | Gateway compression in pure Rust |
| `zstd` | no | Gateway compression through the C library, which needs a C compiler |
| `config` | no | Settings in a TOML file, in `kido::config` |
| `redis` | no | A cache in Redis and several processes, in `kido::redis` |
| `redis-tls` | no | The same with encrypted connections |
| `voice` | no | Voice channels, in `kido::voice` |

Kido needs Rust 1.89 or newer, or 1.94 for voice, and runs on Tokio.

Inspired by [Seyfert](https://seyfert.dev). Kido is an independent project, not affiliated with Seyfert or Discord. Built by [h4sib.pro](https://h4sib.pro).

Licensed under MIT or Apache-2.0, at your choice.

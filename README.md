<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/kirawth/kido/main/brand/kido-logo-dark.svg">
    <img src="https://raw.githubusercontent.com/kirawth/kido/main/brand/kido-logo-light.svg" alt="Kido" width="360">
  </picture>
</p>

<p align="center"><strong>Speak the command.</strong><br>A framework for Discord bots in Rust.</p>

<p align="center">
  <a href="https://github.com/kirawth/kido/actions/workflows/ci.yml"><img src="https://github.com/kirawth/kido/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/kido"><img src="https://img.shields.io/crates/v/kido" alt="crates.io"></a>
  <a href="https://docs.rs/kido"><img src="https://img.shields.io/docsrs/kido" alt="docs.rs"></a>
  <a href="#license"><img src="https://img.shields.io/crates/l/kido" alt="MIT or Apache-2.0"></a>
</p>

In Kido, a command, a button or a form is a struct, and one function runs when somebody uses it. The compiler checks how they fit together.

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

[Guide](https://kido.h4sib.pro/docs) · [API reference](https://docs.rs/kido) · [Examples](examples/src/bin)

## What it has

- **Commands**: slash commands with subcommands, autocomplete and translations, context menus, and the same struct as a prefix command, with a prefix for each server
- **A help command** that is ready to use and can be restyled
- **Components and modals**: buttons, menus and forms that carry typed values in their custom IDs, and layouts with Components V2
- **Middleware** that runs before a handler and passes data to it, with the types checked
- **Checks** that are ready: cooldowns, permissions of users and of the bot, and commands that are switched off in a server
- **Events**: only those that a handler needs are requested and parsed
- **A cache** in which you choose the resources, their fields, how many and for how long, in memory or in Redis
- **The REST API**: all of its 250 operations, listed in the [coverage table](https://kido.h4sib.pro/docs/coverage), and a raw client for whatever Discord adds
- **Interactions and webhook events over HTTP**, with checked signatures, for any server built on tower
- **Logging in with Discord** through OAuth2, and a client that acts for a user
- **Several processes** that share shards, sessions and rate limits, so that an update or a crash loses no event
- **Voice**: playing sound with a queue, and listening, with the end-to-end encryption that Discord requires
- **A settings file**, if you want one
- **Rate limits and reconnects** that are taken care of
- **Plugins**, such as [`gyo`](crates/gyo), a developer console inside Discord for the bot's owners

## When to use something else

| | Kido | [Poise](https://crates.io/crates/poise) | [Serenity](https://crates.io/crates/serenity) | [Twilight](https://twilight.rs) |
|---|---|---|---|---|
| What it is | Framework | Framework on Serenity | Library | Separate parts |
| A command is | a struct | a function | up to you | up to you |
| Buttons and forms | routed to a type | up to you, with a derive for forms | up to you | up to you |
| Cache | chosen types and fields | Serenity's | chosen kinds | chosen kinds and types |
| Voice | [built in](https://kido.h4sib.pro/docs/guides/voice), new | with Songbird | with Songbird | with Songbird |
| In use | new | for years | for years | for years |

Take Serenity or Poise if you want the largest community, the most answers online, and voice that has been in use for years. Take Twilight if you want to put together your own framework. Take Kido if you want one design for commands, buttons, forms, checks and the cache.

[The benchmarks](benches) compare all four, and Seyfert, discord.js and discord.py, with their code and method.

## Crates

| Crate | What it is |
|---|---|
| [`kido`](crates/kido) | The framework. This is the one to add |
| [`kido-core`](crates/kido-core) | Types, REST client, gateway, cache and the machinery of the framework |
| [`kido-macros`](crates/kido-macros) | The derive macros |
| [`kido-redis`](crates/kido-redis) | The cache in Redis and several processes, through the feature `redis` of `kido` |
| [`gyo`](crates/gyo) | The developer console |
| [`kido-lavalink`](crates/kido-lavalink) | Music through Lavalink servers |
| [`kido-proxy`](crates/kido-proxy) | One rate limit for several programs with the same bot |

Kido needs Rust 1.89 or newer, or 1.94 for voice, and runs on Tokio.

## Help and contributing

Ask in the [discussions](https://github.com/kirawth/kido/discussions), report bugs in the [issues](https://github.com/kirawth/kido/issues), and read [CONTRIBUTING.md](CONTRIBUTING.md) before you change something. Security problems go [here](SECURITY.md).

## Credits

Inspired by [Seyfert](https://seyfert.dev), a framework for TypeScript. Kido is an independent project, not affiliated with Seyfert or Discord.

The name comes from *Bleach*, where kidō are spells cast by speaking an incantation. This is a fan reference with no affiliation.

Built by [h4sib.pro](https://h4sib.pro).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. What you contribute is licensed the same way, without further terms.

# kido-core

What the [`kido`](https://crates.io/crates/kido) framework is made of. Bots use `kido`, which re-exports all of this together with the derive macros.

Depend on this crate instead if you write a plugin or a cache backend and want to do without the macros, or if you only need a part, such as the REST client:

```rust,no_run
use kido_core::http::Http;
use kido_core::model::ChannelId;

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let http = Http::new(&std::env::var("DISCORD_TOKEN")?);
http.create_message(ChannelId::new(123456789012345678), "The build is done.").await?;
# Ok(()) }
```

| Module | What it has |
|---|---|
| `model` | Discord's types, without any input or output |
| `http` | A method for every REST operation, with rate limits |
| `gateway` | Shards that connect, resume and hand out events |
| `cache` | What to keep of the events, and backends for it. The feature `conformance` has tests for your own |
| `cluster` | Several processes that run one bot |
| `endpoint` | Interactions and webhook events over HTTP |
| `oauth2` | Logging in with Discord |
| `voice` | Voice channels, with the feature `voice` |
| `config` | Settings in a file, with the feature `config` |
| `client`, `command`, `component`, `modal`, `middleware`, … | The framework |

Licensed under MIT or Apache-2.0, at your choice.

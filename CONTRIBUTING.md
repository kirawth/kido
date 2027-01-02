# Contributing

Thank you for helping. For anything larger than a fix, please open an issue first, so that nobody writes something that does not fit.

## Setting up

You need Rust 1.89 or newer. The site also needs Node.js 24 and pnpm. Then:

```sh
cargo test --workspace --all-features
```

The tests talk to a stand-in for Discord on your own machine, so they need neither a token nor the internet. Those of `kido-redis` need a Redis and are skipped without one:

```sh
docker run --detach --publish 6379:6379 redis:8-alpine
REDIS_URL=redis://127.0.0.1:6379 cargo test -p kido-redis
```

To try a change on Discord, copy `.env.example` to `.env`, fill in the token of a test bot, and start one of the examples, such as `cargo run -p kido-examples --bin ping`.

## Where things are

| Folder | What is in it |
|---|---|
| `crates/kido-core/src/model`, `http`, `gateway` | Discord's types, REST and gateway. They know nothing of the framework |
| `crates/kido-core/src` | The framework on top of them |
| `crates/kido-macros` | The derives. `crates/kido/tests/mistakes` has the errors they report |
| `crates/kido-redis`, `crates/gyo` | The Redis cache and the console. They use only what is public |
| `crates/kido-test` | The stand-in for Discord |
| `crates/cargo-kido` | The tool `cargo kido` |
| `spec` | Discord's API description, and what generates code from it |
| `examples`, `web/samples` | Bots to run, and the code samples of the site |
| `benches` | Benchmarks, a workspace of its own |
| `web` | The site |

## Generated code

Most REST methods and types are written by `python spec/generate.py`. Files that it writes say so in their first line. Change `spec/config.py` instead of them, run it again, and commit both. When Discord adds something, replace `spec/openapi.json` first, and list what you leave out in `api-coverage.toml`.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

- A fix comes with a test that fails without it.
- Library code does not panic and has no `unsafe`.
- Tokens and message content never reach the log.
- A dependency needs a reason. A Discord library is never one.
- Something that makes Kido faster comes with a measurement from before and after.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org), such as `fix(http): …`, and each one builds.
- Add a line to `CHANGELOG.md` if users will notice the change.

Error messages of the macros differ between versions of Rust. CI uses the version in `.github/workflows/ci.yml`. After changing one, run `TRYBUILD=overwrite cargo test -p kido --test mistakes` with it and read what changed.

What you contribute is licensed under MIT and Apache-2.0, like the rest.

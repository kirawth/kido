# Changelog

All crates in this repository share one version. The format follows [Keep a Changelog](https://keepachangelog.com), and versions follow [semantic versioning](https://semver.org).

## 2.0.0

Several processes, HTTP and OAuth2. The [guide](https://kido.h4sib.pro/docs/migrating/version-2) shows what to change.

New:

- Several processes can run one bot and share shards, sessions and rate limits through Redis (`cluster`)
- Interactions and webhook events over HTTP (`endpoint`), and bots without a gateway connection
- Logging in with Discord (`oauth2`), and a client for the operations of a user (`Http::user`)
- The last 29 REST operations: lobbies, linked roles, entitlements, invite targets and more
- Settings in a TOML file (feature `config`), also for `gyo`
- `gyo`: `--all` and `--on` run input in other processes, and `processes` lists them
- `launch_activity` in forms

Changed:

- `launch_activity` returns the ID of the instance
- Tokens in `Webhook` and `VoiceServerUpdate` are a `Secret`
- `LobbyMember` in messages is called `MessageLobbyMember`
- `RawEvent::shard` is an `Option`
- `RedisCache` is called `Redis`. The old name is deprecated

Fixed:

- Problems found before `ClientBuilder::state` was called are no longer forgotten

## 1.0.0

The first release.

- `kido`: commands, components, modals, middleware, events, collectors, prefix commands, plugins and an in-memory cache
- `kido-core`: Discord's types, a REST client for 221 of 250 operations with rate limits, and a gateway client that resumes lost connections
- `kido-redis`: the cache in Redis
- `gyo`: a developer console for the owners of a bot

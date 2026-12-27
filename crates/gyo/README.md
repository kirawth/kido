# gyo

An owner-only developer console for [Kido](https://crates.io/crates/kido) bots. Run code, look into results and watch the bot from Discord.

```rust,no_run
use gyo::Gyo;
use kido::prelude::*;

#[tokio::main]
async fn main() -> kido::Result {
    let gyo = Gyo::builder().owner(123456789012345678).build();
    Client::builder(std::env::var("DISCORD_TOKEN")?).prefix("!").plugin(gyo).run().await
}
```

Write `!gyo`, `!g` or `@YourBot gyo` in a channel, followed by a mode or by code. Whoever owns the application in the Developer Portal is an owner without `.owner(..)`. In a team, that is its owner and its members with the role Admin or Developer; `.team_members(false)` leaves only its owner. `.owners_from_env("OWNER_IDS")` adds the users in a variable such as `OWNER_IDS=123,456`.

A prefix other than a mention needs the message content intent, which has to be switched on in the Developer Portal. `Gyo::builder().slash_command()` adds `/gyo`, which works without it.

## Modes

| Mode | What it does | Example |
|---|---|---|
| *(none)* | Shows how the bot is doing | `!g` |
| `eval` | Runs a [Rhai](https://rhai.rs/book/) script. Code without a mode is one, too | `!g client.shards()` |
| `retain`, `reset` | Keeps variables between scripts or not, forgets them | `!g retain off` |
| `rest` | Shows the newest requests to Discord | `!g rest --errors live` |
| `events` | Shows events while they arrive | `!g events MESSAGE_CREATE` |
| `middlewares` | Shows how often middleware ran and what it decided | `!g mw` |
| `shards`, `processes` | Connections to Discord, and the processes of a [cluster](https://docs.rs/kido/latest/kido/cluster) | `!g shards` |
| `voice` | Voice channels the bot is in, and how sound goes out. Needs the feature `voice` | `!g vc` |
| `cache`, `cmd` | Cached data and commands | `!g cmd sync` |
| `cat`, `ls` | Shows files and folders | `!g cat src/main.rs:1-40` |
| `curl` | Fetches a URL | `!g curl https://example.com` |
| `sql`, `redis` | Asks your database through an adapter you write | `!g sql select 1` |
| `sh`, `git` | Runs a command, with live output, input and a button that kills it. Needs the feature `shell` | `!g $ cargo --version` |
| `help` | Lists the modes or explains one | `!g help cat` |

Replies have buttons to turn pages, run again, edit, compare with the run before, save as a file, and delete. Values have menus to open what is inside them. Editing your message runs it again, and deleting it deletes the reply.

## Scripts

| Name | What it has |
|---|---|
| `client` | `id`, `user_id`, `shards()`, `commands()`, `stop()` |
| `rest` | `get(path)`, `get(path, query)`, `post(path, body)`, `put`, `patch`, `delete` |
| `cache` | `stats()`, `get(resource, id)`, `get(resource, guild, id)`, `list(resource, guild)`, `clear()` |
| `ctx` | `user_id`, `channel_id`, `guild_id`, `message` |
| `last` | The result of the script before |

```text
let me = rest.get("/users/@me");
rest.post("/channels/" + ctx.channel_id + "/messages", #{ content: `I am ${me.username}` })
```

Functions in Rhai see only their parameters, so pass `rest` to one that needs it. `Gyo::builder().constant(..)` adds a value of your own, and `.engine(..)` adds functions and types.

A script runs on a thread of its own for up to 30 seconds, with limits on operations, nesting and the size of values. A function that you add and that never returns cannot be stopped.

Consoles for JavaScript bots can also run code in the bot's own language, reload its files and show the source of a command. Rust is compiled, so gyo has none of these.

## Several processes

If the bot runs as a [cluster](https://docs.rs/kido/latest/kido/cluster), `--all` runs any input in every process and `--on=<process>` in one, such as `!g cache --all`. `!g processes` lists them. Each process checks the owner again, hides its own secrets and writes to its own audit hook.

Such a run may take up to 55 seconds and shows its output at the end. The input and the output pass through the hub, for example Redis. They are signed with the bot's token but not encrypted.

## Your own modes

```rust
use gyo::{Gyo, Mode, Output};

let greet = Mode::new("greet", "Greet someone", |ctx| async move {
    Ok(Output::code(format!("Hello, {}!", ctx.input())))
});

let gyo: Gyo = Gyo::builder()
    .mode(greet)
    .confirm("deploys the bot", |mode, input| mode == "sh" && input.contains("deploy"))
    .audit(|entry| println!("{} by {}: {:?}", entry.action, entry.user, entry.outcome))
    .build();
```

## Security

Whoever controls an owner's Discord account controls the console. Use two-factor authentication.

- Only user IDs count, never roles or permissions. They are checked again for every button, menu and form.
- If Discord does not say who owns the application, only the users given to `owner` and `owners_from_env` get in.
- Others are told that only owners can use it. `.warn_others(false)` turns that off, and then they get no answer. The audit hook hears about them either way.
- The bot's token, environment variables whose name sounds like a secret, and values given to `secret` are hidden in everything that is shown, also when they are encoded. This prevents accidents. It cannot stop an owner who wants a secret to get out.
- Risky input, such as `rm -rf` or a `DELETE` without `WHERE`, asks first. This is a list of patterns against accidents, too, and not a sandbox.
- `eval` acts as the bot, but scripts cannot reach files or programs. The feature `shell` is off by default because it gives owners the machine that the bot runs on. Turn it on only if that is acceptable, and run the bot as a user with few rights.

## Features

| Feature | Default | Meaning |
|---|---|---|
| `eval` | yes | Scripts |
| `shell` | no | `sh` and `git` |
| `config` | no | `Gyo::builder().config(..)`, for settings in a file |
| `voice` | no | `voice`. Needs Rust 1.94 |

The name comes from *Hunter × Hunter*, where gyo is focusing aura in the eyes to see what is hidden. This is a fan reference with no affiliation.

Licensed under MIT or Apache-2.0, at your choice.

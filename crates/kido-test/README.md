# kido-test

A local stand-in for Discord, to test bots made with [Kido](https://kido.h4sib.pro).

```rust
let discord = TestDiscord::start().await;
let bot = Client::builder(discord.token()).api_url(discord.url()).command::<Ban>().start().await?;
discord.user("tom");

let owner = discord.user("owner");
owner.slash("/ban user:tom reason:too loud").await.expect_reply("Banned tom");
assert!(discord.is_banned("tom"));
```

Users run slash commands and context menus, write prefix commands, click buttons, pick from menus and fill in forms. The server remembers members, roles, bans, channels and messages, and sends the events that the bot has the intents for. Discord can also be made slow, refuse requests or close the connection.

The [testing guide](https://kido.h4sib.pro/docs/guides/testing) shows more.

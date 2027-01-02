# {{name}}

A Discord bot made with [Kido](https://kido.h4sib.pro).

1. Make an application at https://discord.com/developers/applications and copy its token from the page Bot.
2. Copy `.env.example` to `.env` and put the token into it.
3. Run `cargo kido dev`. The bot restarts when you change a file.

Commands are in `src/commands`, one file each. `cargo kido add command ban` makes another one, and `cargo test` runs the bot against a stand-in for Discord.

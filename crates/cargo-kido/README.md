# cargo-kido

Starts, runs, checks and deploys Discord bots made with [Kido](https://kido.h4sib.pro).

```sh
cargo install cargo-kido

cargo kido new my-bot        # asks a few questions and makes a bot that runs
cargo kido add command ban   # adds a file with a command, button, form or event
cargo kido dev               # builds and restarts the bot when a file changes
cargo kido play              # the same with a pretend Discord in your browser, without a token
cargo kido check             # looks at the token, intents, permissions and commands
cargo kido deploy docker     # writes files for Docker, Compose, Kubernetes, systemd or Fly.io
```

The [guide](https://kido.h4sib.pro/docs/start/cargo-kido) explains each of them.

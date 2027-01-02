# kido-proxy

One rate limit for all programs that send requests to Discord with the same bot, such as a bot in several processes, a dashboard and a script. They can be written in any language.

```sh
cargo install kido-proxy
kido-proxy 127.0.0.1:8080
```

Then tell each program to use `http://127.0.0.1:8080/api/v10` instead of `https://discord.com/api/v10`. Nothing else changes: they send their own token, which the proxy never writes down. It waits for rate limits for them, so that Discord refuses nothing.

Bots made with [Kido](https://kido.h4sib.pro) do not need it when they run as a cluster, because they count together in Redis.

The connection to the proxy is not encrypted, and tokens go over it. So only listen where nobody else can reach it: on `127.0.0.1`, or on `0.0.0.0` inside a container whose port you do not publish.

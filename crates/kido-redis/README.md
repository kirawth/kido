# kido-redis

Keeps the cache of a [`kido`](https://crates.io/crates/kido) bot in Redis, so that it survives restarts, and lets several processes run one bot together.

Turn on the feature `redis` of `kido`, or `redis-tls` for encrypted connections, and use it as `kido::redis`:

```rust,ignore
use kido::cache::{Caching, Policy};
use kido::redis::Redis;

let redis = Redis::connect("redis://127.0.0.1").await?.prefix("mybot");
let caching = Caching::new(redis).keep::<Guild>(Policy::new());
Client::builder(token).cache(caching).run().await
```

`Client::builder(token).cluster(Cluster::new(redis))` shares shards, sessions and rate limits with every other process that does the same. [The guide to several processes](https://kido.h4sib.pro/docs/guides/scaling) has more.

It works with Redis 6 or later and with Valkey, but not with Redis Cluster, and it says so at the start. If Redis goes away, the bot goes on without a cache until it is back, and processes keep the shards they have.

[The guide to the cache](https://kido.h4sib.pro/docs/guides/redis) explains the rest.

Licensed under MIT or Apache-2.0, at your choice.

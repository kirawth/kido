# kido-redis

Keeps the cache of a [`kido`](https://crates.io/crates/kido) bot in Redis, so that it survives restarts and several processes can read it.

Turn on the feature `redis` of `kido`, or `redis-tls` for encrypted connections, and use it as `kido::redis`:

```rust,ignore
use kido::cache::{Caching, Policy};
use kido::redis::RedisCache;

let redis = RedisCache::connect("redis://127.0.0.1").await?.prefix("mybot");
let caching = Caching::new(redis).keep::<Guild>(Policy::new());
Client::builder(token).cache(caching).run().await
```

It works with Redis 6 or later and with Valkey, but not with Redis Cluster. If Redis goes away, the bot goes on without a cache until it is back.

[The guide](https://kido.h4sib.pro/docs/guides/redis) explains the rest.

Licensed under MIT or Apache-2.0, at your choice.

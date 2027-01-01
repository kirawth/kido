//! Lua scripts, so that two processes never both get the last use. Times are those of Redis.

use std::time::Duration;

use kido_core::Error;
use kido_core::cooldown::{Bucket, CooldownStore};

use crate::Redis;
use crate::hub::{millis, script};

/// Returns how long to wait in milliseconds, 0 if the use counted.
const TAKE_WINDOW: &str = "
local used = tonumber(redis.call('GET', KEYS[1]) or 0)
if used >= tonumber(ARGV[1]) then return math.max(redis.call('PTTL', KEYS[1]), 1) end
if redis.call('INCR', KEYS[1]) == 1 and redis.call('PTTL', KEYS[1]) < 0 then
    redis.call('PEXPIRE', KEYS[1], ARGV[2])
end
return 0";

const GIVE_BACK_WINDOW: &str = "
if tonumber(redis.call('GET', KEYS[1]) or 0) > 0 then redis.call('DECR', KEYS[1]) end
return 0";

/// Keeps when everything is as if nothing was ever used.
const TAKE_REFILL: &str = "
local time = redis.call('TIME')
local now = time[1] * 1000 + time[2] / 1000
local step = ARGV[2] / ARGV[1]
local ends = math.max(tonumber(redis.call('GET', KEYS[1]) or now), now) + step
local wait = ends - now - ARGV[2]
if wait > 0.5 then return math.ceil(wait) end
redis.call('SET', KEYS[1], string.format('%.3f', ends), 'PX', math.ceil(ends - now))
return 0";

const GIVE_BACK_REFILL: &str = "
local ends = redis.call('GET', KEYS[1])
if ends then redis.call('SET', KEYS[1], string.format('%.3f', ends - ARGV[2] / ARGV[1]), 'KEEPTTL') end
return 0";

impl Redis {
    async fn cooldown(&self, code: &str, bucket: &Bucket) -> Result<u64, Error> {
        let mut command = script(code, &[format!("{}:cooldown:{}", self.prefix, bucket.key)]);
        command.arg(bucket.uses).arg(millis(bucket.per));
        Ok(self.run(command).await?)
    }
}

/// Counts cooldowns in Redis, so that they outlive a restart and all processes count together. Pass it to
/// [`ClientBuilder::cooldowns`](kido_core::client::ClientBuilder::cooldowns).
impl CooldownStore for Redis {
    async fn take(&self, bucket: &Bucket) -> Result<Option<Duration>, Error> {
        let wait = self.cooldown(if bucket.refill { TAKE_REFILL } else { TAKE_WINDOW }, bucket).await?;
        Ok((wait > 0).then(|| Duration::from_millis(wait)))
    }

    async fn give_back(&self, bucket: &Bucket) -> Result<(), Error> {
        self.cooldown(if bucket.refill { GIVE_BACK_REFILL } else { GIVE_BACK_WINDOW }, bucket).await?;
        Ok(())
    }
}

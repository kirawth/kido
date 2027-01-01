//! Lua scripts, because each operation has to happen at once.

use std::time::Duration;

use kido_core::cluster::{Entry, Hub, HubError, Lease, Window};
use redis::{Cmd, FromRedisValue, Value, cmd};
use tokio::sync::mpsc;

use crate::Redis;

const TAKE: &str = "
local wait = 0
for _, key in ipairs(KEYS) do
    local left = redis.call('GET', key)
    if left and tonumber(left) <= 0 then
        wait = math.max(wait, redis.call('PTTL', key), 1)
    end
end
if wait > 0 then return wait end
for i, key in ipairs(KEYS) do
    if redis.call('EXISTS', key) == 1 then
        redis.call('DECR', key)
    else
        redis.call('SET', key, ARGV[2 * i - 1] - 1, 'PX', ARGV[2 * i])
    end
end
return 0";

const CORRECT: &str = "
local left = tonumber(redis.call('GET', KEYS[1]) or ARGV[1])
redis.call('SET', KEYS[1], math.min(left, ARGV[1]), 'PX', ARGV[2])
return 0";

/// `KEYS` holds the owner and the value of each entry in turn.
const CLAIM: &str = "
local claimed = {}
for i = 1, #KEYS, 2 do
    if #claimed >= tonumber(ARGV[3]) then break end
    if redis.call('SET', KEYS[i], ARGV[1], 'NX', 'PX', ARGV[2]) then
        claimed[#claimed + 1] = {(i - 1) / 2, redis.call('GET', KEYS[i + 1])}
    end
end
return claimed";

/// Stores values and keeps the entries, or gives them up if the lease is empty. An empty value is none.
const RENEW: &str = "
local lost = {}
for i = 1, #KEYS, 2 do
    local owner = redis.call('GET', KEYS[i])
    if owner and owner ~= ARGV[1] then
        lost[#lost + 1] = (i - 1) / 2
    else
        if ARGV[2] == '' then
            redis.call('DEL', KEYS[i])
        else
            redis.call('SET', KEYS[i], ARGV[1], 'PX', ARGV[2])
        end
        local value = ARGV[3 + (i + 1) / 2]
        if value == '' then
            redis.call('DEL', KEYS[i + 1])
        else
            redis.call('SET', KEYS[i + 1], value, 'PX', ARGV[3])
        end
    end
end
return lost";

/// Times are those of Redis, so the clocks of the processes do not matter.
const ANNOUNCE: &str = "
local time = redis.call('TIME')
local now = time[1] * 1000 + math.floor(time[2] / 1000)
redis.call('ZADD', KEYS[1], now + ARGV[3], ARGV[1])
redis.call('HSET', KEYS[2], ARGV[1], ARGV[2])
for _, id in ipairs(redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', now)) do
    redis.call('ZREM', KEYS[1], id)
    redis.call('HDEL', KEYS[2], id)
end
local last = redis.call('ZREVRANGE', KEYS[1], 0, 0, 'WITHSCORES')
if last[2] then
    redis.call('PEXPIREAT', KEYS[1], last[2])
    redis.call('PEXPIREAT', KEYS[2], last[2])
end
return redis.call('HGETALL', KEYS[2])";

const AGREE: &str = "
local settled = redis.call('GET', KEYS[1]) or ARGV[1]
redis.call('SET', KEYS[1], settled, 'PX', ARGV[2])
return settled";

pub(crate) fn script(code: &str, keys: &[String]) -> Cmd {
    let mut command = cmd("EVAL");
    command.arg(code).arg(keys.len()).arg(keys);
    command
}

/// Redis refuses an expiry of zero.
pub(crate) fn millis(time: Duration) -> u64 {
    (time.as_micros().div_ceil(1000) as u64).max(1)
}

impl Redis {
    fn hub_key(&self, kind: &str, key: &str) -> String {
        format!("{}:hub:{kind}:{key}", self.prefix)
    }

    /// Owner and value of each entry.
    fn entry_keys<'a>(&self, keys: impl Iterator<Item = &'a String>) -> Vec<String> {
        keys.flat_map(|key| [self.hub_key("owner", key), self.hub_key("value", key)]).collect()
    }

    fn channel(&self) -> String {
        format!("{}:hub:messages", self.prefix)
    }

    pub(crate) async fn run<T: FromRedisValue>(&self, command: Cmd) -> Result<T, HubError> {
        let results = self.link.ask(vec![command]).await.ok_or_else(|| HubError("Redis does not answer".into()))?;
        let result = results.into_iter().next().unwrap_or(Value::Nil);
        let result = result.extract_error().map_err(|error| HubError(error.to_string()))?;
        T::from_redis_value(result).map_err(|error| HubError(error.to_string()))
    }

    /// Returns the keys of entries that belong to others.
    async fn store_entries(&self, lease: Lease, time: &str, entries: Vec<Entry>) -> Result<Vec<String>, HubError> {
        let keep = millis(lease.time + lease.keep);
        let mut command = script(RENEW, &self.entry_keys(entries.iter().map(|entry| &entry.key)));
        command.arg(lease.owner).arg(time).arg(keep);
        for entry in &entries {
            command.arg(entry.value.as_deref().unwrap_or_default());
        }
        let lost: Vec<usize> = self.run(command).await?;
        Ok(lost.into_iter().filter_map(|index| entries.get(index)).map(|entry| entry.key.clone()).collect())
    }
}

/// Lets the processes of a bot work together through Redis. See [`kido_core::cluster`].
impl Hub for Redis {
    async fn take(&self, windows: Vec<Window>) -> Result<Duration, HubError> {
        let keys: Vec<_> = windows.iter().map(|window| self.hub_key("window", &window.key)).collect();
        let mut command = script(TAKE, &keys);
        for window in windows {
            command.arg(window.limit).arg(millis(window.length));
        }
        self.run(command).await.map(Duration::from_millis)
    }

    async fn correct(&self, key: String, remaining: u32, ends_in: Duration) -> Result<(), HubError> {
        let mut command = script(CORRECT, &[self.hub_key("window", &key)]);
        command.arg(remaining).arg(millis(ends_in));
        self.run(command).await
    }

    async fn claim(&self, lease: Lease, keys: Vec<String>, most: usize) -> Result<Vec<Entry>, HubError> {
        let mut command = script(CLAIM, &self.entry_keys(keys.iter()));
        command.arg(lease.owner).arg(millis(lease.time)).arg(most);
        let claimed: Vec<(usize, Option<String>)> = self.run(command).await?;
        let entry = |(index, value)| keys.get(index).map(|key: &String| Entry::new(key, value));
        Ok(claimed.into_iter().filter_map(entry).collect())
    }

    async fn renew(&self, lease: Lease, entries: Vec<Entry>) -> Result<Vec<String>, HubError> {
        let time = millis(lease.time).to_string();
        self.store_entries(lease, &time, entries).await
    }

    async fn release(&self, lease: Lease, entries: Vec<Entry>) -> Result<(), HubError> {
        self.store_entries(lease, "", entries).await.map(drop)
    }

    async fn announce(&self, id: String, about: String, lives: Duration) -> Result<Vec<(String, String)>, HubError> {
        let mut command = script(ANNOUNCE, &[self.hub_key("processes", "times"), self.hub_key("processes", "about")]);
        command.arg(id).arg(about).arg(lives.as_millis() as u64);
        let mut processes: Vec<(String, String)> = self.run(command).await?;
        processes.sort();
        Ok(processes)
    }

    async fn agree(&self, key: String, value: String, lasts: Duration) -> Result<String, HubError> {
        let mut command = script(AGREE, &[self.hub_key("agreed", &key)]);
        command.arg(value).arg(millis(lasts));
        self.run(command).await
    }

    async fn publish(&self, message: String) -> Result<(), HubError> {
        let mut command = cmd("PUBLISH");
        command.arg(self.channel()).arg(message);
        self.run(command).await
    }

    async fn listen(&self, messages: mpsc::Sender<String>) {
        self.link.listen(&self.channel(), messages).await;
    }
}

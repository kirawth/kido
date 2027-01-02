use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use kido_core::cache::{Key, Policy, Projection, Store};
use redis::{Cmd, FromRedisValue, Value, cmd, from_redis_value};

use crate::compact;
use crate::link::Link;
use crate::near::{Held, Near};

/// Entries written by one command, so that a large guild does not keep Redis busy for long.
const CHUNK: usize = 500;

/// Writes entries and remembers when. Every entry gets a later time than all others, because the limit
/// depends on the order.
const WRITE: &str = "
local order, base, ttl = KEYS[1], ARGV[1], tonumber(ARGV[2])
local time = redis.call('TIME')
local last = redis.call('ZRANGE', order, -1, -1, 'WITHSCORES')[2] or 0
local at = math.max(time[1] * 1000000 + time[2], last + 1)
for i = 3, #ARGV, 3 do
    redis.call('HSET', base .. ARGV[i], ARGV[i + 1], ARGV[i + 2])
    redis.call('ZADD', order, at, ARGV[i] .. ':' .. ARGV[i + 1])
    if ttl > 0 then redis.call('PEXPIRE', base .. ARGV[i], ttl) end
    at = at + 1
end
if ttl > 0 then redis.call('PEXPIRE', order, ttl) end
return 0";

/// Deletes what is too old or too much, but not more than a part at once. Returns 1 if there is more.
const TRIM: &str = "
local order, base, ttl, limit = KEYS[1], ARGV[1], tonumber(ARGV[2]), tonumber(ARGV[3])
local time = redis.call('TIME')
local oldest = time[1] * 1000000 + time[2] - ttl * 1000
local extra = limit >= 0 and redis.call('ZCARD', order) - limit or 0
for i = 1, 1000 do
    local entry = redis.call('ZRANGE', order, 0, 0, 'WITHSCORES')
    if not entry[1] or not (i <= extra or ttl > 0 and tonumber(entry[2]) <= oldest) then return 0 end
    local scope, id = entry[1]:match('(%d+):(%d+)')
    redis.call('HDEL', base .. scope, id)
    redis.call('ZREM', order, entry[1])
end
return 1";

const CLEAR: &str = "
local order, base, scope = KEYS[1], ARGV[1], ARGV[2]
for _, id in ipairs(redis.call('HKEYS', base .. scope)) do
    redis.call('ZREM', order, scope .. ':' .. id)
end
redis.call('UNLINK', base .. scope)
return 0";

/// The entries of one projection in Redis.
///
/// Each guild, or channel for messages, is a hash from ID to bytes in a compact format. With a limit or a time, a sorted set
/// remembers when each entry was written.
pub struct RedisStore<P> {
    link: Link,
    base: Arc<str>,
    policy: Policy,
    near: Option<Arc<Near<P>>>,
}

impl<P> fmt::Debug for RedisStore<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisStore").finish_non_exhaustive()
    }
}

/// One hash of a store.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Scope {
    base: Arc<str>,
    /// Whether there is a sorted set.
    timed: bool,
    scope: u64,
}

impl Scope {
    /// Commands that delete all of its entries.
    pub fn clear(&self) -> Vec<Cmd> {
        let Self { base, timed, scope } = self;
        if *timed {
            let mut clear = script(CLEAR, base);
            clear.arg(scope);
            return vec![clear];
        }
        let (mut unlink, mut forget) = (cmd("UNLINK"), cmd("SREM"));
        unlink.arg(format!("{base}{scope}"));
        forget.arg(format!("{base}scopes")).arg(scope);
        vec![unlink, forget]
    }
}

fn script(code: &str, base: &str) -> Cmd {
    let mut command = cmd("EVAL");
    command.arg(code).arg(1).arg(format!("{base}order")).arg(base);
    command
}

impl<P: Projection> RedisStore<P> {
    pub(crate) fn new(link: Link, prefix: &str, policy: Policy, held: Option<&Held>) -> Self {
        let timed = if is_timed(&policy) { "timed:" } else { "" };
        let base = format!("{prefix}:{}:{timed}", std::any::type_name::<P>()).into();
        let near = held.and_then(|held| held.open(&link, &base, policy));
        Self { link, base, policy, near }
    }

    /// Reads an entry from Redis.
    async fn fetch(&self, key: Key) -> Option<Arc<P>> {
        let mut get = cmd("HGET");
        get.arg(self.hash(key.scope)).arg(key.id);
        if self.policy.ttl.is_none() {
            return parse(&read::<Option<Vec<u8>>>(self.link.ask(vec![get]).await?.pop())?);
        }
        let mut score = cmd("ZSCORE");
        score.arg(format!("{}order", self.base)).arg(format!("{}:{}", key.scope, key.id));
        let mut answers = self.link.ask(vec![get, score, cmd("TIME")]).await?;
        let (seconds, micros): (u64, u64) = read(answers.pop());
        let written: Option<f64> = read(answers.pop());
        let age = (seconds * 1_000_000 + micros).saturating_sub(written? as u64);
        if age >= self.ttl() * 1000 {
            return None;
        }
        parse(&read::<Option<Vec<u8>>>(answers.pop())?)
    }

    fn scope(&self, scope: u64) -> Scope {
        Scope { base: self.base.clone(), timed: is_timed(&self.policy), scope }
    }

    fn hash(&self, scope: u64) -> String {
        format!("{}{scope}", self.base)
    }

    fn ttl(&self) -> u64 {
        // Zero would mean that there is no limit.
        self.policy.ttl.map_or(0, |ttl| (ttl.as_millis() as u64).max(1))
    }

    /// The command that writes entries which are not too many for one.
    fn write(&self, entries: &[(Key, Vec<u8>)]) -> Vec<Cmd> {
        if is_timed(&self.policy) {
            let mut write = script(WRITE, &self.base);
            write.arg(self.ttl());
            for (key, entry) in entries {
                write.arg(key.scope).arg(key.id).arg(entry);
            }
            return vec![write, self.trim()];
        }
        let mut hashes = HashMap::new();
        for (key, entry) in entries {
            let new = || {
                let mut set = cmd("HSET");
                set.arg(self.hash(key.scope));
                set
            };
            hashes.entry(key.scope).or_insert_with(new).arg(key.id).arg(entry);
        }
        let mut remember = cmd("SADD");
        remember.arg(format!("{}scopes", self.base)).arg(hashes.keys().collect::<Vec<_>>());
        hashes.into_values().chain([remember]).collect()
    }

    fn trim(&self) -> Cmd {
        self.trim_to(self.policy.limit.map_or(-1, |limit| limit as i64))
    }

    fn trim_to(&self, limit: i64) -> Cmd {
        let mut trim = script(TRIM, &self.base);
        trim.arg(self.ttl()).arg(limit);
        trim
    }

    /// Every scope with entries. Only without a limit or a time.
    async fn scopes(&self) -> Vec<u64> {
        let mut scopes = cmd("SMEMBERS");
        scopes.arg(format!("{}scopes", self.base));
        read(self.link.ask(vec![scopes]).await.and_then(|mut answers| answers.pop()))
    }

    /// Asks after everything that is too old is gone.
    async fn ask_trimmed(&self, question: Cmd) -> Option<Value> {
        if !is_timed(&self.policy) {
            return self.link.ask(vec![question]).await?.pop();
        }
        loop {
            let mut answers = self.link.ask(vec![self.trim(), question.clone()]).await?;
            let answer = answers.pop();
            if answers.pop() != Some(Value::Int(1)) {
                return answer;
            }
        }
    }
}

fn is_timed(policy: &Policy) -> bool {
    policy.limit.is_some() || policy.ttl.is_some()
}

/// Reads an answer. Errors are a miss and a line in the log.
fn read<T: FromRedisValue + Default>(answer: Option<Value>) -> T {
    let Some(answer) = answer else { return T::default() };
    from_redis_value(answer).unwrap_or_else(|error| {
        tracing::warn!(%error, "Redis did not answer as expected");
        T::default()
    })
}

fn parse<P: Projection>(entry: &[u8]) -> Option<Arc<P>> {
    compact::read(entry)
        .inspect_err(|error| {
            let projection = std::any::type_name::<P>();
            tracing::debug!(%error, projection, "skipped a cache entry in an unknown shape, probably from an older version");
        })
        .ok()
        .map(Arc::new)
}

impl<P: Projection> Store<P> for RedisStore<P> {
    async fn get(&self, key: Key) -> Option<Arc<P>> {
        let Some(near) = &self.near else { return self.fetch(key).await };
        if let Some(entry) = near.get(key) {
            return Some(entry);
        }
        let before = near.before(key);
        let entry = self.fetch(key).await?;
        near.hold(key, &entry, before);
        Some(entry)
    }

    async fn set(&self, entries: Vec<(Key, Arc<P>)>) {
        let written = entries.iter().filter_map(|(key, value)| match compact::write(&**value) {
            Ok(entry) => Some((*key, entry)),
            Err(error) => {
                tracing::error!(%error, projection = std::any::type_name::<P>(), "cannot write this type");
                None
            }
        });
        let written: Vec<_> = written.collect();
        for entries in written.chunks(CHUNK) {
            let mut scopes: Vec<u64> = entries.iter().map(|(key, _)| key.scope).collect();
            scopes.dedup();
            let changed = scopes.into_iter().map(|scope| self.scope(scope)).collect();
            self.link.tell(self.write(entries), changed).await;
        }
        // After the change, or others could read the old entry again.
        if let Some(near) = &self.near {
            self.link.tell(near.set(&entries), Vec::new()).await;
        }
    }

    async fn remove(&self, keys: Vec<Key>) {
        let mut commands = Vec::new();
        for key in &keys {
            let mut delete = cmd("HDEL");
            delete.arg(self.hash(key.scope)).arg(key.id);
            commands.push(delete);
            if is_timed(&self.policy) {
                let mut forget = cmd("ZREM");
                forget.arg(format!("{}order", self.base)).arg(format!("{}:{}", key.scope, key.id));
                commands.push(forget);
            }
        }
        if !commands.is_empty() {
            self.link.tell(commands, keys.iter().map(|key| self.scope(key.scope)).collect()).await;
        }
        if let Some(near) = &self.near {
            self.link.tell(near.remove(&keys), Vec::new()).await;
        }
    }

    async fn list(&self, scope: u64) -> Vec<(u64, Arc<P>)> {
        let mut all = cmd("HGETALL");
        all.arg(self.hash(scope));
        let entries: Vec<(u64, Vec<u8>)> = read(self.ask_trimmed(all).await);
        entries.into_iter().filter_map(|(id, entry)| Some((id, parse(&entry)?))).collect()
    }

    async fn ids(&self, scope: u64) -> Vec<u64> {
        let mut ids = cmd("HKEYS");
        ids.arg(self.hash(scope));
        read(self.ask_trimmed(ids).await)
    }

    async fn get_many(&self, scope: u64, ids: Vec<u64>) -> Vec<(u64, Arc<P>)> {
        if ids.is_empty() {
            return Vec::new();
        }
        let mut get = cmd("HMGET");
        get.arg(self.hash(scope)).arg(&ids);
        let entries: Vec<Option<Vec<u8>>> = read(self.ask_trimmed(get).await);
        ids.into_iter().zip(entries).filter_map(|(id, entry)| Some((id, parse(&entry?)?))).collect()
    }

    async fn clear(&self, scope: u64) {
        let entries = self.scope(scope);
        self.link.tell(entries.clear(), vec![entries]).await;
        if let Some(near) = &self.near {
            self.link.tell(vec![near.clear(Some(scope))], Vec::new()).await;
        }
    }

    async fn clear_all(&self) {
        if is_timed(&self.policy) {
            // The script deletes a part at a time and returns 1 while there is more.
            while self.link.ask(vec![self.trim_to(0)]).await.is_some_and(|answers| answers == [Value::Int(1)]) {}
        } else {
            for scopes in self.scopes().await.chunks(CHUNK) {
                let scopes: Vec<_> = scopes.iter().map(|&scope| self.scope(scope)).collect();
                self.link.tell(scopes.iter().flat_map(Scope::clear).collect(), scopes).await;
            }
        }
        if let Some(near) = &self.near {
            self.link.tell(vec![near.clear(None)], Vec::new()).await;
        }
    }

    async fn count(&self) -> usize {
        if is_timed(&self.policy) {
            let mut count = cmd("ZCARD");
            count.arg(format!("{}order", self.base));
            return read(self.ask_trimmed(count).await);
        }
        let mut entries = 0;
        for scopes in self.scopes().await.chunks(CHUNK) {
            let lengths = scopes.iter().map(|&scope| {
                let mut length = cmd("HLEN");
                length.arg(self.hash(scope));
                length
            });
            let lengths = self.link.ask(lengths.collect()).await.unwrap_or_default();
            entries += lengths.into_iter().map(|length| read::<usize>(Some(length))).sum::<usize>();
        }
        entries
    }

    async fn flush(&self) {
        self.link.ask(Vec::new()).await;
    }
}

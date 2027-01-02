use kido_core::Error;
use kido_core::model::Timestamp;
use kido_core::storage::{Record, Storage};
use redis::cmd;

use crate::Redis;
use crate::hub::script;

/// A table is a hash from key to record, and a sorted set with the keys that have a time.
const SWAP: &str = "
local old = redis.call('HGET', KEYS[1], ARGV[1])
if (old or '') ~= ARGV[2] then return 0 end
if ARGV[3] == '' then redis.call('HDEL', KEYS[1], ARGV[1]) else redis.call('HSET', KEYS[1], ARGV[1], ARGV[3]) end
if ARGV[4] == '' then redis.call('ZREM', KEYS[2], ARGV[1]) else redis.call('ZADD', KEYS[2], ARGV[4], ARGV[1]) end
return 1";

const DUE: &str = "
local found = {}
for _, key in ipairs(redis.call('ZRANGE', KEYS[2], 0, ARGV[1] - 1)) do
    found[#found + 1] = key
    found[#found + 1] = redis.call('HGET', KEYS[1], key)
end
return found";

/// `time|text`, and nothing for no record.
fn write(record: Option<&Record>) -> String {
    record.map_or_else(String::new, |record| format!("{}|{}", time(Some(record)), record.text))
}

fn time(record: Option<&Record>) -> String {
    record.and_then(|record| record.at).map_or_else(String::new, |at| at.as_millis().to_string())
}

fn read(text: &str) -> Option<Record> {
    let (at, text) = text.split_once('|')?;
    Some(Record { text: text.to_owned(), at: at.parse().ok().map(Timestamp::from_millis) })
}

impl Redis {
    fn storage_keys(&self, table: &str) -> [String; 2] {
        let prefix = &self.prefix;
        [format!("{prefix}:storage:{table}"), format!("{prefix}:storage-due:{table}")]
    }
}

/// Remembers tasks, jobs and settings in Redis, for all processes. Pass it to
/// [`ClientBuilder::storage`](kido_core::client::ClientBuilder::storage).
///
/// Redis itself has to write to disk for this, which is its setting `appendonly`. It must not delete keys when its
/// memory is full either, so `maxmemory-policy` has to be `noeviction`, as it is by default.
impl Storage for Redis {
    async fn get(&self, table: &str, key: &str) -> Result<Option<Record>, Error> {
        let [table, _] = self.storage_keys(table);
        let mut get = cmd("HGET");
        get.arg(table).arg(key);
        Ok(self.run::<Option<String>>(get).await?.as_deref().and_then(read))
    }

    async fn swap(&self, table: &str, key: &str, old: Option<&Record>, new: Option<&Record>) -> Result<bool, Error> {
        let mut swap = script(SWAP, &self.storage_keys(table));
        swap.arg(key).arg(write(old)).arg(write(new)).arg(time(new));
        Ok(self.run(swap).await?)
    }

    async fn due(&self, table: &str, most: usize) -> Result<Vec<(String, Record)>, Error> {
        let mut due = script(DUE, &self.storage_keys(table));
        due.arg(most);
        let found: Vec<(String, String)> = self.run(due).await?;
        Ok(found.into_iter().filter_map(|(key, text)| Some((key, read(&text)?))).collect())
    }

    async fn list(&self, table: &str) -> Result<Vec<(String, Record)>, Error> {
        let [table, _] = self.storage_keys(table);
        let mut all = cmd("HGETALL");
        all.arg(table);
        let found: Vec<(String, String)> = self.run(all).await?;
        Ok(found.into_iter().filter_map(|(key, text)| Some((key, read(&text)?))).collect())
    }
}

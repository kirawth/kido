use std::time::Duration;

use kido_core::Error;
use kido_core::stash::StashStore;
use redis::cmd;

use crate::Redis;

impl Redis {
    fn stash_key(&self, key: &str) -> String {
        format!("{}:stash:{key}", self.prefix)
    }
}

/// Keeps stashed values in Redis, for all processes and also after a restart. Pass it to
/// [`ClientBuilder::stash`](kido_core::client::ClientBuilder::stash).
impl StashStore for Redis {
    async fn put(&self, key: &str, text: String, time: Duration) -> Result<(), Error> {
        let mut set = cmd("SET");
        set.arg(self.stash_key(key)).arg(text).arg("PX").arg(time.as_millis().clamp(1, 1 << 52) as u64);
        Ok(self.run(set).await?)
    }

    async fn get(&self, key: &str) -> Result<Option<String>, Error> {
        let mut get = cmd("GET");
        get.arg(self.stash_key(key));
        Ok(self.run(get).await?)
    }

    async fn remove(&self, key: &str) -> Result<(), Error> {
        let mut remove = cmd("UNLINK");
        remove.arg(self.stash_key(key));
        self.run::<u32>(remove).await?;
        Ok(())
    }
}

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::task::spawn_blocking;

use super::{Cache, InMemory, Key, MemoryStore, Policy, Projection, Store};
use crate::model::Timestamp;

impl InMemory {
    /// Writes the entries into files of a directory when the bot stops, and reads them when it starts again.
    ///
    /// The bot then knows at once what Discord does not send at the start, such as messages and most members of
    /// large guilds. If the bot crashes, it begins with an empty cache.
    ///
    /// The files have whatever you keep, which may be private. Each process needs a directory of its own.
    ///
    /// ```
    /// use kido_core::cache::{Caching, InMemory, Policy};
    /// use kido_core::model::Message;
    ///
    /// let cache = Caching::new(InMemory::saved_in("cache")).keep::<Message>(Policy::new().limit(10_000));
    /// ```
    pub fn saved_in(directory: impl Into<PathBuf>) -> SavedInMemory {
        SavedInMemory { directory: directory.into() }
    }
}

/// A cache in memory that outlives the bot, from [`InMemory::saved_in`].
#[derive(Clone, Debug)]
pub struct SavedInMemory {
    directory: PathBuf,
}

impl Cache for SavedInMemory {
    type Store<P: Projection> = SavedStore<P>;

    fn open<P: Projection>(&self, policy: Policy) -> SavedStore<P> {
        let name = std::any::type_name::<P>();
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let store = SavedStore { memory: MemoryStore::new(policy), file: self.directory.join(format!("{name}.jsonl")) };
        if let Err(error) = store.load()
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, file = %store.file.display(), "could not read the saved cache");
        }
        store
    }
}

/// The entries of one projection in memory, and the file they are saved in.
#[derive(Debug)]
pub struct SavedStore<P> {
    memory: MemoryStore<P>,
    file: PathBuf,
}

impl<P: Projection> SavedStore<P> {
    fn load(&self) -> io::Result<()> {
        let now = Timestamp::now().as_millis();
        for line in BufReader::new(File::open(&self.file)?).lines() {
            // Another version of the bot may have kept other fields.
            let Ok((scope, id, written, entry)) = serde_json::from_str::<(u64, u64, i64, P)>(&line?) else { continue };
            let age = Duration::from_millis(u64::try_from(now - written).unwrap_or_default());
            self.memory.restore(Key { scope, id }, Arc::new(entry), age);
        }
        // After a crash, it would be too old.
        fs::remove_file(&self.file)
    }

    async fn save(&self) -> io::Result<()> {
        #[derive(Serialize)]
        struct Line<'a, P>(u64, u64, i64, &'a P);

        let (file, unfinished) = (self.file.clone(), self.file.with_extension("unfinished"));
        let path = unfinished.clone();
        let mut out = blocking(move || {
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            create_private(&path)
        })
        .await?;
        let now = Timestamp::now().as_millis();
        for part in 0..self.memory.parts() {
            let mut lines = Vec::new();
            self.memory.visit(part, |key, entry, age| {
                let start = lines.len();
                let line = Line(key.scope, key.id, now - age.as_millis() as i64, entry);
                match serde_json::to_writer(&mut lines, &line) {
                    Ok(()) => lines.push(b'\n'),
                    Err(_) => lines.truncate(start),
                }
            });
            out = blocking(move || out.write_all(&lines).map(|()| out)).await?;
        }
        blocking(move || {
            out.sync_all()?;
            drop(out);
            fs::rename(unfinished, file)
        })
        .await
    }
}

/// Creates a file that other users of the machine cannot read.
pub(crate) fn create_private(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    spawn_blocking(work).await.map_err(io::Error::other)?
}

impl<P: Projection> Store<P> for SavedStore<P> {
    async fn get(&self, key: Key) -> Option<Arc<P>> {
        self.memory.get(key).await
    }

    async fn set(&self, entries: Vec<(Key, Arc<P>)>) {
        self.memory.set(entries).await;
    }

    async fn remove(&self, keys: Vec<Key>) {
        self.memory.remove(keys).await;
    }

    async fn list(&self, scope: u64) -> Vec<(u64, Arc<P>)> {
        self.memory.list(scope).await
    }

    async fn ids(&self, scope: u64) -> Vec<u64> {
        self.memory.ids(scope).await
    }

    async fn clear(&self, scope: u64) {
        self.memory.clear(scope).await;
    }

    async fn clear_all(&self) {
        self.memory.clear_all().await;
    }

    async fn count(&self) -> usize {
        self.memory.count().await
    }

    async fn flush(&self) {
        if let Err(error) = self.save().await {
            tracing::warn!(%error, file = %self.file.display(), "could not save the cache");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::conformance::{self, Note};

    #[tokio::test]
    async fn entries_outlive_the_bot_once() {
        let directory = std::env::temp_dir().join(format!("kido-cache-{}", std::process::id()));
        let cache = InMemory::saved_in(&directory);
        conformance::check(&cache).await;
        let key = |id: u64| Key { scope: id % 3, id };
        for policy in [Policy::new(), Policy::new().limit(50).ttl(Duration::from_millis(400))] {
            let store = cache.open::<Note>(policy);
            store.set((0..50).map(|id| (key(id), Arc::new(Note::new(id)))).collect()).await;
            store.flush().await;
            let again = cache.open::<Note>(policy);
            assert_eq!((again.count().await, again.get(key(7)).await), (50, Some(Arc::new(Note::new(7)))));
            assert_eq!(cache.open::<Note>(policy).count().await, 0, "the file is used once");
            if policy.ttl.is_some() {
                again.set(vec![(key(50), Arc::new(Note::new(50)))]).await;
                assert_eq!(again.get(key(0)).await, None, "the oldest made room");
                tokio::time::sleep(Duration::from_millis(200)).await;
                again.flush().await;
                tokio::time::sleep(Duration::from_millis(250)).await;
                assert_eq!(cache.open::<Note>(policy).get(key(7)).await, None, "the time goes on while the bot is off");
            }
        }
        fs::remove_dir_all(directory).unwrap();
    }
}

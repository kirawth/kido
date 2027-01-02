use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::{Record, Storage, Tables};
use crate::Result;
use crate::cache::create_private;
use crate::model::Timestamp;

/// Keeps everything in memory and in one file, for a bot that runs as one process.
///
/// Each change is added to the end of the file before anybody hears of it, so nothing is lost if the bot crashes.
/// If the computer itself loses power, the last moments may be missing.
pub struct FileStorage {
    inner: Mutex<Inner>,
    path: PathBuf,
    /// Locked as long as this lives.
    _lock: File,
}

impl fmt::Debug for FileStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileStorage").field("path", &self.path).finish_non_exhaustive()
    }
}

struct Inner {
    tables: Tables,
    /// Closed after a failure, and made new with the next change.
    file: Option<File>,
    lines: usize,
}

/// One change. Without a record, it was deleted.
#[derive(Serialize, Deserialize)]
struct Line {
    table: String,
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

impl Line {
    fn new(table: &str, key: &str, record: Option<&Record>) -> Self {
        let at = record.and_then(|record| record.at).map(Timestamp::as_millis);
        Self { table: table.to_owned(), key: key.to_owned(), at, text: record.map(|record| record.text.clone()) }
    }

    fn write(&self) -> io::Result<Vec<u8>> {
        let mut line = serde_json::to_vec(self)?;
        line.push(b'\n');
        Ok(line)
    }
}

impl FileStorage {
    /// Opens a file, or makes a new one.
    ///
    /// # Errors
    ///
    /// If it cannot be read or written, or if another process has it open.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let explain = |error: io::Error| format!("cannot open the storage `{}`: {error}", path.display());
        let lock = create_private(&path.with_added("lock")).map_err(explain)?;
        if lock.try_lock().is_err() {
            return Err(format!("the storage `{}` is open in another process", path.display()).into());
        }
        let mut tables = Tables::default();
        match File::open(&path) {
            Ok(file) => {
                for line in BufReader::new(file).split(b'\n') {
                    let line = line.map_err(explain)?;
                    // The last one may be cut off after a crash. Nobody was told that it is stored.
                    let Ok(Line { table, key, at, text }) = serde_json::from_slice(&line) else { continue };
                    let at = at.map(Timestamp::from_millis);
                    tables.put(&table, &key, text.map(|text| Record { text, at }));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(explain(error).into()),
        }
        let mut inner = Inner { tables, file: None, lines: 0 };
        inner.rewrite(&path).map_err(explain)?;
        Ok(Self { inner: Mutex::new(inner), path, _lock: lock })
    }

    fn with<T>(&self, work: impl FnOnce(&mut Inner) -> T) -> T {
        work(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// `bot.data` with `lock` is `bot.data.lock`.
trait WithAdded {
    fn with_added(&self, extension: &str) -> PathBuf;
}

impl WithAdded for Path {
    fn with_added(&self, extension: &str) -> PathBuf {
        let mut name = self.as_os_str().to_owned();
        name.push(".");
        name.push(extension);
        name.into()
    }
}

impl Inner {
    fn records(&self) -> usize {
        self.tables.0.values().map(|table| table.records.len()).sum()
    }

    /// Writes a file with what is there now, without what was there before.
    fn rewrite(&mut self, path: &Path) -> io::Result<()> {
        let new = path.with_added("new");
        let mut out = io::BufWriter::new(create_private(&new)?);
        for (name, table) in &self.tables.0 {
            for (key, record) in &table.records {
                out.write_all(&Line::new(name, key, Some(record)).write()?)?;
            }
        }
        out.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
        // Windows does not replace a file that is open.
        self.file = None;
        fs::rename(&new, path)?;
        self.file = Some(File::options().append(true).open(path)?);
        self.lines = self.records();
        Ok(())
    }

    fn write(&mut self, path: &Path, line: &Line) -> io::Result<()> {
        if self.file.is_none() || self.lines > 2 * self.records() + 1_000 {
            self.rewrite(path)?;
        }
        let line = line.write()?;
        let Some(file) = &mut self.file else { return Err(io::ErrorKind::NotConnected.into()) };
        if let Err(error) = file.write_all(&line) {
            // Half a line may be there.
            self.file = None;
            return Err(error);
        }
        self.lines += 1;
        Ok(())
    }
}

impl Storage for FileStorage {
    async fn get(&self, table: &str, key: &str) -> Result<Option<Record>> {
        Ok(self.with(|inner| inner.tables.get(table, key).cloned()))
    }

    // Adding a line takes some microseconds, which is less than handing it to another thread.
    async fn swap(&self, table: &str, key: &str, old: Option<&Record>, new: Option<&Record>) -> Result<bool> {
        self.with(|inner| {
            if inner.tables.get(table, key) != old {
                return Ok(false);
            }
            if old != new {
                inner.write(&self.path, &Line::new(table, key, new))?;
                inner.tables.put(table, key, new.cloned());
            }
            Ok(true)
        })
    }

    async fn due(&self, table: &str, most: usize) -> Result<Vec<(String, Record)>> {
        Ok(self.with(|inner| inner.tables.due(table, most)))
    }

    async fn list(&self, table: &str) -> Result<Vec<(String, Record)>> {
        Ok(self.with(|inner| inner.tables.list(table)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::conformance;

    #[tokio::test]
    async fn a_file_outlives_the_bot() {
        let directory = std::env::temp_dir().join(format!("kido-storage-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("bot.data");
        conformance::check(&FileStorage::open(&path).unwrap()).await;
        fs::remove_file(&path).unwrap();

        let storage = FileStorage::open(&path).unwrap();
        assert!(FileStorage::open(&path).is_err(), "only one process at a time");
        let record = |number: u32| Record::new(number.to_string()).at(Timestamp::from_secs(number.into()));
        let mut old = None;
        for number in 0..5_000 {
            let new = record(number);
            assert!(storage.swap("t", "x", old.as_ref(), Some(&new)).await.unwrap());
            old = Some(new);
        }
        assert!(storage.swap("t", "gone", None, Some(&record(1))).await.unwrap());
        assert!(storage.swap("t", "gone", Some(&record(1)), None).await.unwrap());
        assert!(storage.with(|inner| inner.lines) < 1_100, "old lines are cleaned up");
        drop(storage);

        // A crash cut off the last line.
        File::options().append(true).open(&path).unwrap().write_all(br#"{"table":"t","key":"ha"#).unwrap();
        for _ in 0..2 {
            let storage = FileStorage::open(&path).unwrap();
            assert_eq!(storage.list("t").await.unwrap(), [("x".to_owned(), record(4_999))]);
            assert_eq!(storage.due("t", 5).await.unwrap().len(), 1);
        }
        fs::remove_dir_all(directory).unwrap();
    }
}

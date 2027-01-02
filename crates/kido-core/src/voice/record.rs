//! Writes what is said to files, of those who agreed to it.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kodecs_opus::{Application, Encoder};
use tokio::fs::File;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, MissedTickBehavior, interval};

use super::call::Call;
use super::listen::{Heard, Listener, UserAudio};
use super::lock;
use super::source::{RATE, SAMPLES};
use crate::model::UserId;

const BITRATE: u32 = 64_000;
/// How long a mixed recording waits for sound that is late.
const DELAY: Duration = Duration::from_secs(1);
/// Packets in one page of the file, one second.
const PAGE: usize = 50;
/// What the encoder adds at the beginning, in samples.
const LEAD: u16 = 312;
/// Pieces of sound that wait for the disk.
const WAITING: usize = 1_024;

/// Writes what is said in a call to files. From [`Call::record`] and [`Call::record_mixed`].
///
/// Nobody is in it until [`Recording::allow`] says that they agreed. It ends with [`Recording::stop`], with the call, or
/// when it is dropped.
pub struct Recording {
    allowed: Arc<Mutex<BTreeSet<UserId>>>,
    stop: watch::Sender<bool>,
    writer: JoinHandle<io::Result<Vec<PathBuf>>>,
}

impl fmt::Debug for Recording {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recording").field("allowed", &self.allowed()).finish_non_exhaustive()
    }
}

enum Target {
    /// A file for each person, in this folder.
    Each(PathBuf),
    Mixed(PathBuf),
}

/// A piece of what somebody said.
struct Piece {
    user: UserId,
    /// Since the recording began, in samples per side.
    at: u64,
    samples: Vec<i16>,
}

impl Call {
    /// Records each person to a file of their own in this folder, such as `80351110224678912.opus`. All of them begin
    /// with the recording, so they fit together.
    ///
    /// ```no_run
    /// # async fn example(call: kido_core::voice::Call, user: kido_core::model::UserId) -> kido_core::Result {
    /// let recording = call.record("meeting");
    /// // For everybody who clicked on "I agree":
    /// recording.allow(user);
    /// // Later:
    /// let files = recording.stop().await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The bot listens while it records, which ends a [`Listener`] that is there.
    pub fn record(&self, folder: impl Into<PathBuf>) -> Recording {
        Recording::start(self, Target::Each(folder.into()))
    }

    /// Records everybody together to one file.
    pub fn record_mixed(&self, file: impl Into<PathBuf>) -> Recording {
        Recording::start(self, Target::Mixed(file.into()))
    }
}

impl Recording {
    fn start(call: &Call, target: Target) -> Self {
        let allowed = Arc::<Mutex<BTreeSet<_>>>::default();
        let stop = watch::Sender::new(false);
        let writer = tokio::spawn(record(call.listen(), target, allowed.clone(), stop.subscribe()));
        Self { allowed, stop, writer }
    }

    /// Records this person from now on. Only call this if they agreed.
    pub fn allow(&self, user: impl Into<UserId>) {
        lock(&self.allowed).insert(user.into());
    }

    /// Records this person no longer. What was recorded until now stays.
    pub fn forbid(&self, user: impl Into<UserId>) {
        lock(&self.allowed).remove(&user.into());
    }

    /// Who is recorded when they speak.
    pub fn allowed(&self) -> Vec<UserId> {
        lock(&self.allowed).iter().copied().collect()
    }

    /// Ends the recording and returns its files. If nobody who was allowed said anything, there are none.
    pub async fn stop(mut self) -> io::Result<Vec<PathBuf>> {
        self.stop.send_replace(true);
        (&mut self.writer).await.unwrap_or_else(|error| Err(io::Error::other(error)))
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        // The writer still closes its files.
        self.stop.send_replace(true);
    }
}

fn samples(time: Duration) -> u64 {
    (time.as_micros() * u128::from(RATE) / 1_000_000) as u64
}

async fn record(
    mut listener: Listener,
    target: Target,
    allowed: Arc<Mutex<BTreeSet<UserId>>>,
    mut stop: watch::Receiver<bool>,
) -> io::Result<Vec<PathBuf>> {
    let start = Instant::now();
    let (sender, mut pieces) = mpsc::channel(WAITING);
    let mut people = JoinSet::new();
    let mut files = Files { target, open: HashMap::new(), mix: Mix::default() };
    let mut ticks = interval(Duration::from_millis(200));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut is_listening = true;
    loop {
        tokio::select! {
            // It only ever changes once.
            _ = stop.changed() => break,
            audio = listener.next(), if is_listening => match audio {
                Some(audio) => _ = people.spawn(follow(audio, start, allowed.clone(), sender.clone())),
                // The call is over, but what was said last may still be on its way.
                None => is_listening = false,
            },
            Some(piece) = pieces.recv() => files.add(piece).await?,
            Some(_) = people.join_next() => {}
            _ = ticks.tick() => {
                files.write_until(samples(start.elapsed().saturating_sub(DELAY))).await?;
                if !is_listening && people.is_empty() && pieces.is_empty() {
                    break;
                }
            }
        }
    }
    people.shutdown().await;
    while let Ok(piece) = pieces.try_recv() {
        files.add(piece).await?;
    }
    files.finish().await
}

/// Passes on what one person says, while that is allowed.
async fn follow(
    mut audio: UserAudio,
    start: Instant,
    allowed: Arc<Mutex<BTreeSet<UserId>>>,
    pieces: mpsc::Sender<Piece>,
) {
    let (user, mut offset) = (audio.user(), None);
    while let Some(Heard { at, samples: heard }) = audio.next().await {
        // `at` counts from their first word.
        let offset = *offset.get_or_insert_with(|| samples(start.elapsed().saturating_sub(at)));
        if !lock(&allowed).contains(&user) {
            continue;
        }
        if pieces.send(Piece { user, at: offset + samples(at), samples: heard }).await.is_err() {
            return;
        }
    }
}

struct Files {
    target: Target,
    /// Of each person, or of user 0 for everybody.
    open: HashMap<u64, Writer>,
    mix: Mix,
}

impl Files {
    async fn add(&mut self, piece: Piece) -> io::Result<()> {
        match &self.target {
            Target::Mixed(_) => {
                self.mix.add(&piece);
                Ok(())
            }
            Target::Each(folder) => {
                let writer = match self.open.entry(piece.user.get()) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        tokio::fs::create_dir_all(folder).await?;
                        entry.insert(Writer::create(&folder.join(format!("{}.opus", piece.user))).await?)
                    }
                };
                writer.fill(piece.at).await?;
                let samples = piece.samples.iter().map(|&sample| f32::from(sample) / 32_768.0);
                // Somebody whose clock is a little fast must not push their own words back further and further.
                let late = usize::try_from(writer.length.saturating_sub(piece.at)).unwrap_or(0);
                writer.write(samples.skip(if late > SAMPLES { late * 2 } else { 0 })).await
            }
        }
    }

    /// Writes the mix up to here. Nothing that belongs before this comes anymore.
    async fn write_until(&mut self, end: u64) -> io::Result<()> {
        let Target::Mixed(path) = &self.target else { return Ok(()) };
        if self.mix.is_empty && self.open.is_empty() {
            return Ok(());
        }
        let writer = match self.open.entry(0) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(Writer::create(path).await?),
        };
        let samples = self.mix.take_until(end);
        writer.write(samples.into_iter()).await
    }

    async fn finish(mut self) -> io::Result<Vec<PathBuf>> {
        self.write_until(self.mix.start + self.mix.samples.len() as u64 / 2).await?;
        let mut paths = Vec::new();
        for writer in self.open.into_values() {
            paths.push(writer.finish().await?);
        }
        paths.sort();
        Ok(paths)
    }
}

/// Adds up what everybody says.
struct Mix {
    /// Where `samples` begin.
    start: u64,
    samples: VecDeque<f32>,
    is_empty: bool,
}

impl Default for Mix {
    fn default() -> Self {
        Self { start: 0, samples: VecDeque::new(), is_empty: true }
    }
}

impl Mix {
    fn add(&mut self, piece: &Piece) {
        self.is_empty = false;
        // What is later than `DELAY` goes to where the mix is now.
        let Ok(from) = usize::try_from(piece.at.saturating_sub(self.start) * 2) else { return };
        if self.samples.len() < from + piece.samples.len() {
            self.samples.resize(from + piece.samples.len(), 0.0);
        }
        for (sum, sample) in self.samples.iter_mut().skip(from).zip(&piece.samples) {
            *sum += f32::from(*sample) / 32_768.0;
        }
    }

    fn take_until(&mut self, end: u64) -> Vec<f32> {
        let count = usize::try_from(end.saturating_sub(self.start) * 2).unwrap_or(0);
        self.start = self.start.max(end);
        let mut taken: Vec<f32> = self.samples.drain(..count.min(self.samples.len())).collect();
        taken.resize(count, 0.0);
        taken.iter_mut().for_each(|sample| *sample = sample.clamp(-1.0, 1.0));
        taken
    }
}

/// An Ogg file with Opus in it, after RFC 7845.
struct Writer {
    path: PathBuf,
    file: BufWriter<File>,
    encoder: Encoder,
    /// What does not fill a packet yet.
    rest: Vec<f32>,
    packets: Vec<Vec<u8>>,
    /// Samples per side so far.
    length: u64,
    /// How many of them are in packets.
    encoded: u64,
    serial: u32,
    page: u32,
}

impl Writer {
    async fn create(path: &Path) -> io::Result<Self> {
        let mut encoder = Encoder::new(RATE, 2, Application::Audio).map_err(io::Error::other)?;
        encoder.set_bitrate(BITRATE).map_err(io::Error::other)?;
        let file = BufWriter::new(File::create(path).await?);
        let (rest, packets, serial) = (Vec::new(), Vec::new(), fastrand::u32(..));
        let mut writer =
            Self { path: path.into(), file, encoder, rest, packets, length: 0, encoded: 0, serial, page: 0 };
        let mut head = b"OpusHead\x01\x02".to_vec();
        head.extend(LEAD.to_le_bytes());
        head.extend(RATE.to_le_bytes());
        head.extend([0; 3]);
        writer.write_page(&[head], 0, 2).await?;
        writer.write_page(&[b"OpusTags\x04\0\0\0kido\0\0\0\0".to_vec()], 0, 0).await?;
        Ok(writer)
    }

    /// Adds silence until this time.
    async fn fill(&mut self, until: u64) -> io::Result<()> {
        while self.length < until {
            let missing = usize::try_from((until - self.length) * 2).unwrap_or(usize::MAX).min(SAMPLES);
            self.write(std::iter::repeat_n(0.0, missing)).await?;
        }
        Ok(())
    }

    async fn write(&mut self, samples: impl Iterator<Item = f32>) -> io::Result<()> {
        let before = self.rest.len();
        self.rest.extend(samples);
        self.length += (self.rest.len() - before) as u64 / 2;
        let rest = std::mem::take(&mut self.rest);
        let (frames, rest) = rest.as_chunks::<SAMPLES>();
        for frame in frames {
            self.encode(frame).await?;
        }
        self.rest = rest.to_vec();
        Ok(())
    }

    async fn encode(&mut self, frame: &[f32]) -> io::Result<()> {
        let mut packet = vec![0; 1_275];
        let length = self.encoder.encode_float(frame, &mut packet).map_err(io::Error::other)?;
        packet.truncate(length);
        self.packets.push(packet);
        self.encoded += SAMPLES as u64 / 2;
        if self.packets.len() == PAGE {
            let packets = std::mem::take(&mut self.packets);
            self.write_page(&packets, self.encoded + u64::from(LEAD), 0).await?;
        }
        Ok(())
    }

    async fn write_page(&mut self, packets: &[Vec<u8>], end: u64, flags: u8) -> io::Result<()> {
        let mut sizes = Vec::new();
        for packet in packets {
            sizes.extend(std::iter::repeat_n(255, packet.len() / 255));
            sizes.push((packet.len() % 255) as u8);
        }
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend(end.to_le_bytes());
        page.extend(self.serial.to_le_bytes());
        page.extend(self.page.to_le_bytes());
        page.extend([0; 4]);
        page.push(sizes.len() as u8);
        page.extend(sizes);
        page.extend(packets.iter().flatten());
        let sum = checksum(&page).to_le_bytes();
        if let Some(place) = page.get_mut(22..26) {
            place.copy_from_slice(&sum);
        }
        self.page += 1;
        self.file.write_all(&page).await
    }

    async fn finish(mut self) -> io::Result<PathBuf> {
        let end = self.length + u64::from(LEAD);
        if !self.rest.is_empty() {
            let mut rest = std::mem::take(&mut self.rest);
            rest.resize(SAMPLES, 0.0);
            self.encode(&rest).await?;
        }
        let packets = std::mem::take(&mut self.packets);
        self.write_page(&packets, end, 4).await?;
        self.file.flush().await?;
        Ok(self.path)
    }
}

/// The CRC-32 of Ogg.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |sum, &byte| {
        (0..8).fold(sum ^ (u32::from(byte) << 24), |sum, _| (sum << 1) ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_what_comes_at_the_same_time() {
        let mut mix = Mix::default();
        let piece = |at, sample| Piece { user: 1.into(), at, samples: vec![sample; 4] };
        mix.add(&piece(2, 8_192));
        mix.add(&piece(3, 8_192));
        assert_eq!(mix.take_until(4), [0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5]);
        // Too late for its place.
        mix.add(&piece(0, 16_384));
        assert_eq!(mix.take_until(7), [0.75, 0.75, 0.5, 0.5, 0.0, 0.0]);
    }

    #[test]
    fn computes_the_checksum_of_ogg() {
        // What lists of checksums give as the example for this one.
        assert_eq!(checksum(b""), 0);
        assert_eq!(checksum(b"123456789"), 0x89a1_897f);
    }
}

//! Plays one track after the other, one frame every 20 ms.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kodecs_opus::{Application, Encoder};
use serde::{Deserialize, Serialize};
use thread_priority::ThreadPriority;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::call::{Call, Shared};
use super::dave::SILENCE;
use super::filters::Filters;
use super::lock;
use super::queue::{Entry, Queue, Repeat, Turn};
use super::source::{Decoder, FRAME_TIME, Frame, Origin, RATE, Source, SourceError};

/// Frames that are read ahead, one second.
const AHEAD: usize = 50;
/// Fading takes at most this long, because all of it is read ahead.
const LONGEST_FADE: Duration = Duration::from_secs(15);
/// Discord asks for silence at the end, or the last sound is stretched.
const TAIL: u8 = 5;
/// After a connection, others in the call may not be known at once.
const ARRIVAL: Duration = Duration::from_secs(1);
/// If the computer was busy or asleep for longer than this, there is no point in catching up.
const HOPELESS: Duration = Duration::from_millis(200);
/// How long a track that goes on after a restart looks for its place.
const LOOKING: Duration = Duration::from_secs(10);
const BITRATE: u32 = 96_000;
const LARGEST_PACKET: usize = 1_275;

/// Something that plays, or waits for its turn. From [`Call::play`]. Clones are the same track.
#[derive(Clone)]
pub struct Track(pub(super) Arc<Shape>);

pub(super) struct Shape {
    player: Arc<Player>,
    /// How it ended.
    pub end: watch::Sender<Option<Result<(), SourceError>>>,
    /// Whether to read ahead.
    pub wanted: watch::Sender<bool>,
    pub seek: watch::Sender<Seek>,
    pub can_seek: bool,
    name: Option<Arc<str>>,
    /// Where it comes from, if it can be played again.
    origin: Option<Origin>,
    pub started: AtomicBool,
    pub paused: AtomicBool,
    /// Bits of an `f32`.
    volume: AtomicU32,
    /// In milliseconds.
    pub position: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Seek {
    /// Frames from before a seek have a lower number.
    pub number: u32,
    pub to: Duration,
    /// Goes to the start if nothing comes from there. A radio station has no such place.
    pub or_start: bool,
}

/// Where a track is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrackState {
    /// Others play before it.
    Queued,
    /// It is its turn.
    Playing,
    /// It is its turn, but it was paused.
    Paused,
    /// It is over.
    Ended,
}

impl PartialEq for Track {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Track {}

impl fmt::Debug for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Track").field("state", &self.state()).field("position", &self.position()).finish()
    }
}

impl Track {
    /// Where it is in its life.
    pub fn state(&self) -> TrackState {
        if self.0.end.borrow().is_some() {
            TrackState::Ended
        } else if !self.0.started.load(Ordering::Relaxed) {
            TrackState::Queued
        } else if self.0.paused.load(Ordering::Relaxed) {
            TrackState::Paused
        } else {
            TrackState::Playing
        }
    }

    /// The name from [`Source::named`].
    pub fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    /// How far it has played.
    pub fn position(&self) -> Duration {
        Duration::from_millis(self.0.position.load(Ordering::Relaxed))
    }

    /// Stops the sound until [`Track::resume`].
    pub fn pause(&self) {
        self.0.paused.store(true, Ordering::Relaxed);
        self.0.player.wake();
    }

    /// Goes on after [`Track::pause`].
    pub fn resume(&self) {
        self.0.paused.store(false, Ordering::Relaxed);
        self.0.player.wake();
    }

    /// Ends it, or takes it out of the queue if it has not begun. It is not repeated.
    pub fn stop(&self) {
        self.0.player.change(|queue| queue.stop(self));
    }

    /// Gives it another place in the queue. At 0 it is the next one. What is playing stays.
    pub fn move_to(&self, place: usize) {
        self.0.player.change(|queue| {
            if let Some(from) = queue.entries.iter().position(|entry| entry.track == *self).filter(|&from| from > 0)
                && let Some(entry) = queue.entries.remove(from)
            {
                queue.entries.insert(place.saturating_add(1).min(queue.entries.len()), entry);
            }
        });
    }

    /// Jumps to a point in time. After the end of the sound, the track is over. Readers cannot do this.
    pub fn seek(&self, to: Duration) -> Result<(), SourceError> {
        if !self.0.can_seek {
            return Err(SourceError::CannotSeek);
        }
        self.0.seek.send_modify(|seek| *seek = Seek { number: seek.number.wrapping_add(1), to, or_start: false });
        self.0.position.store(to.as_millis() as u64, Ordering::Relaxed);
        Ok(())
    }

    /// Makes it quieter or louder. 1 is the original, 0 is silent, and 2 is the most.
    ///
    /// At 1, sound that is Opus already goes out without any loss.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_nan() { 1.0 } else { volume.clamp(0.0, 2.0) };
        self.0.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    /// The volume from [`Track::set_volume`].
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.0.volume.load(Ordering::Relaxed))
    }

    /// Waits until it is over, because it was played to the end or stopped. The error says why it could not be
    /// played.
    pub async fn ended(&self) -> Result<(), SourceError> {
        match self.0.end.subscribe().wait_for(Option::is_some).await.as_deref() {
            Ok(Some(result)) => result.clone(),
            // The sender lives as long as this handle.
            _ => Ok(()),
        }
    }
}

/// How well sound goes out. From [`Call::stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Stats {
    /// Frames of 20 ms that were sent.
    pub sent: u64,
    /// Frames that were sent more than 20 ms too late, because the computer was too busy.
    pub late: u64,
    /// Frames that were missing, because the source was too slow.
    pub missing: u64,
    /// Frames that the network refused.
    pub refused: u64,
}

pub(super) struct Player {
    queue: Mutex<Queue>,
    /// The queue or one of its tracks changed.
    changed: Condvar,
    runtime: Handle,
    pub bitrate: AtomicU32,
    sent: AtomicU64,
    late: AtomicU64,
    missing: AtomicU64,
    refused: AtomicU64,
}

pub(super) struct Chunk {
    /// Of the seek that it belongs to.
    pub seek: u32,
    /// `None` at the end.
    pub frame: Option<Frame>,
    /// Where the track is after it.
    pub position: Duration,
}

impl Player {
    pub fn new(runtime: Handle) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::default(),
            changed: Condvar::new(),
            runtime,
            bitrate: AtomicU32::new(BITRATE),
            sent: AtomicU64::new(0),
            late: AtomicU64::new(0),
            missing: AtomicU64::new(0),
            refused: AtomicU64::new(0),
        })
    }

    fn wake(&self) {
        // With the lock, this cannot come between the thread's last look and its sleep.
        let _queue = lock(&self.queue);
        self.changed.notify_all();
    }

    /// Changes something about the queue, and lets the thread see it.
    pub fn change<T>(&self, change: impl FnOnce(&mut Queue) -> T) -> T {
        let mut queue = lock(&self.queue);
        let result = change(&mut queue);
        queue.prepare();
        self.changed.notify_all();
        result
    }

    /// Ends every track and the thread.
    pub fn close(&self) {
        let entries = self.change(Queue::close);
        for entry in entries {
            entry.track.0.end.send_replace(Some(Err(SourceError::CallEnded)));
        }
    }

    pub fn tracks(&self) -> Vec<Track> {
        lock(&self.queue).entries.iter().map(|entry| entry.track.clone()).collect()
    }

    pub fn stats(&self) -> Stats {
        let read = |number: &AtomicU64| number.load(Ordering::Relaxed);
        Stats {
            sent: read(&self.sent),
            late: read(&self.late),
            missing: read(&self.missing),
            refused: read(&self.refused),
        }
    }

    /// Adds a track, where `place` puts it.
    fn add(self: &Arc<Self>, call: &Arc<Shared>, source: Source, place: impl FnOnce(&mut Queue, Entry)) -> Track {
        let track = Track(Arc::new(Shape {
            player: self.clone(),
            end: watch::Sender::new(None),
            wanted: watch::Sender::new(false),
            seek: watch::Sender::default(),
            can_seek: source.can_seek(),
            name: source.name(),
            origin: source.origin(),
            started: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            position: AtomicU64::new(0),
        }));
        let (sender, chunks) = mpsc::channel(AHEAD);
        let mut reader = JoinSet::new();
        reader.spawn_on(read_ahead(source, track.clone(), sender), &self.runtime);
        let mut queue = lock(&self.queue);
        if !queue.is_closed && !queue.has_thread {
            let call = call.clone();
            match std::thread::Builder::new().name("kido-voice".into()).spawn(move || Sender::new(call).run()) {
                Ok(_) => queue.has_thread = true,
                Err(error) => {
                    track.0.end.send_replace(Some(Err(error.into())));
                    return track;
                }
            }
        }
        if queue.is_closed {
            track.0.end.send_replace(Some(Err(SourceError::CallEnded)));
            return track;
        }
        place(&mut queue, Entry::new(track.clone(), chunks, reader));
        queue.prepare();
        self.changed.notify_all();
        track
    }
}

/// Opens a source, and reads until there is sound.
async fn begin(source: &mut Source, at: Duration) -> Result<(Decoder, Option<Frame>), SourceError> {
    let mut decoder = source.open(at).await?;
    let first = decoder.next().await?;
    Ok((decoder, first))
}

/// What a call plays and how, so that another process can go on with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Playing {
    tracks: Vec<Saved>,
    repeat: Repeat,
    filters: Filters,
    fade: usize,
    background: f32,
    pauses_alone: bool,
    leave_after: Option<Duration>,
    bitrate: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    origin: Origin,
    name: Option<Arc<str>>,
    is_paused: bool,
    volume: f32,
    position: Duration,
}

impl Playing {
    /// Whether only the positions are others.
    pub fn has_same_queue(&self, other: &Self) -> bool {
        let without = |playing: &Self| {
            let mut playing = playing.clone();
            playing.tracks.iter_mut().for_each(|track| track.position = Duration::ZERO);
            playing
        };
        without(self) == without(other)
    }
}

/// Reads a source and keeps some frames ready. Starts again after each seek, until the entry is dropped.
async fn read_ahead(mut source: Source, track: Track, chunks: mpsc::Sender<Chunk>) {
    let (mut seeks, mut wanted) = (track.0.seek.subscribe(), track.0.wanted.subscribe());
    loop {
        if wanted.wait_for(|&wanted| wanted).await.is_err() {
            return;
        }
        let Seek { number: seek, mut to, or_start } = *seeks.borrow_and_update();
        let reading = async {
            let mut opening = Box::pin(async { begin(&mut source, to).await });
            let begun = if or_start { timeout(LOOKING, &mut opening).await } else { Ok(opening.as_mut().await) };
            drop(opening);
            let (mut decoder, mut first) = match begun {
                Ok(begun) => begun?,
                Err(_) => {
                    to = Duration::ZERO;
                    begin(&mut source, to).await?
                }
            };
            let mut position = to;
            while let Some(frame) = match first.take() {
                Some(frame) => Some(frame),
                None => decoder.next().await?,
            } {
                position += FRAME_TIME;
                if chunks.send(Chunk { seek, frame: Some(frame), position }).await.is_err() {
                    break;
                }
            }
            Ok::<_, SourceError>(position)
        };
        let result = tokio::select! {
            biased;
            Ok(()) = seeks.changed() => continue,
            Ok(_) = wanted.wait_for(|wanted| !wanted) => continue,
            result = reading => result,
        };
        let position = result.unwrap_or_else(|error| {
            tracing::debug!("a track cannot go on: {error}");
            track.0.end.send_replace(Some(Err(error)));
            track.position()
        });
        let _ = chunks.send(Chunk { seek, frame: None, position }).await;
        // What is still waiting may be heard after a jump back, or when it is played again.
        if seeks.changed().await.is_err() {
            return;
        }
    }
}

/// The thread that sends. A thread of its own keeps the pace however busy the others are.
struct Sender {
    call: Arc<Shared>,
    /// When the next frame is due. `None` after a rest.
    due: Option<Instant>,
    /// When the last frame was due.
    last: Option<Instant>,
    /// How much silence is still to be sent before a rest.
    tail: u8,
    encoder: Option<(Encoder, u32)>,
    packet: Vec<u8>,
}

impl Sender {
    fn new(call: Arc<Shared>) -> Self {
        Self { call, due: None, last: None, tail: 0, encoder: None, packet: Vec::new() }
    }

    fn run(mut self) {
        // It works for less than a millisecond at a time. Not every system allows this, and it works without.
        if let Err(error) = thread_priority::set_current_thread_priority(ThreadPriority::Max) {
            tracing::debug!("the thread that sends sound has no higher priority: {error}");
        }
        let player = self.call.player.clone();
        loop {
            let ready = self.is_ready();
            let (turn, events) = {
                let mut queue = lock(&player.queue);
                (queue.turn(ready), std::mem::take(&mut queue.events))
            };
            for event in events {
                let _ = self.call.events.send(event);
            }
            let payload = match turn {
                Turn::Leave => return,
                Turn::Play(frame) => {
                    self.tail = TAIL;
                    self.encode(frame)
                }
                Turn::Rest if self.tail == 0 => {
                    self.speak(false);
                    self.due = None;
                    let queue = lock(&player.queue);
                    if queue.is_resting() {
                        drop(player.changed.wait(queue).unwrap_or_else(PoisonError::into_inner));
                    }
                    continue;
                }
                Turn::Hold => {
                    self.speak(true);
                    None
                }
                turn => {
                    if matches!(turn, Turn::Starve { has_begun: true }) {
                        player.missing.fetch_add(1, Ordering::Relaxed);
                    }
                    let silence = self.tail > 0;
                    self.tail = self.tail.saturating_sub(1);
                    silence.then(|| SILENCE.to_vec())
                }
            };
            let is_late = self.wait();
            if let Some(payload) = payload {
                if is_late {
                    player.late.fetch_add(1, Ordering::Relaxed);
                }
                self.send(payload);
            }
        }
    }

    fn speak(&self, speaking: bool) {
        self.call.wants.send_if_modified(|wants| std::mem::replace(&mut wants.speaking, speaking) != speaking);
    }

    /// Whether sound would arrive. Alone in a channel, it plays on for nobody.
    fn is_ready(&self) -> bool {
        let since = match &*lock(&self.call.output) {
            Some(output) if output.announced => output.since,
            _ => return false,
        };
        self.call.keys.can_send() || since.elapsed() > ARRIVAL && lock(&self.call.users).present.is_empty()
    }

    /// Sleeps until the next frame is due. Returns whether that was long ago.
    fn wait(&mut self) -> bool {
        let due = self.due.unwrap_or_else(Instant::now);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let late = due.elapsed();
        let base = if late > HOPELESS { Instant::now() } else { due };
        self.due = Some(base + FRAME_TIME);
        late > FRAME_TIME
    }

    fn send(&mut self, mut payload: Vec<u8>) {
        let now = self.due.unwrap_or_else(Instant::now);
        let passed = self.last.replace(now).map_or(FRAME_TIME, |last| now.saturating_duration_since(last));
        let frames = (passed.as_micros() + FRAME_TIME.as_micros() / 2) / FRAME_TIME.as_micros();
        let player = &self.call.player;
        let mut output = lock(&self.call.output);
        let Some(output) = &mut *output else { return };
        output.sealer.skip(u32::try_from(frames).unwrap_or(u32::MAX).saturating_sub(1));
        if self.call.keys.encrypt(&mut payload).is_none() || output.sealer.seal(&payload, &mut self.packet).is_none() {
            output.sealer.skip(1);
            return;
        }
        let number = match output.socket.send(&self.packet) {
            Ok(_) => &player.sent,
            Err(_) => &player.refused,
        };
        number.fetch_add(1, Ordering::Relaxed);
    }

    fn encode(&mut self, frame: Frame) -> Option<Vec<u8>> {
        let mut samples = match frame {
            Frame::Opus(packet) => return Some(packet),
            Frame::Pcm(samples) => samples,
        };
        for sample in &mut samples {
            *sample = sample.clamp(-1.0, 1.0);
        }
        let bitrate = self.call.player.bitrate.load(Ordering::Relaxed);
        let (encoder, current) = match &mut self.encoder {
            Some(encoder) => encoder,
            none => none.insert((Encoder::new(RATE, 2, Application::Audio).ok()?, 0)),
        };
        if *current != bitrate {
            encoder.set_bitrate(bitrate).ok()?;
            *current = bitrate;
        }
        let mut packet = vec![0; LARGEST_PACKET];
        let length = encoder.encode_float(&samples, &mut packet).ok()?;
        packet.truncate(length);
        Some(packet)
    }
}

/// Playing sound.
impl Call {
    pub(super) fn playing(&self) -> Playing {
        let player = &self.0.player;
        let queue = lock(&player.queue);
        let tracks = queue.entries.iter().filter_map(|Entry { track, .. }| {
            Some(Saved {
                origin: track.0.origin.clone()?,
                name: track.0.name.clone(),
                is_paused: track.0.paused.load(Ordering::Relaxed),
                volume: track.volume(),
                position: track.position(),
            })
        });
        Playing {
            tracks: tracks.collect(),
            repeat: queue.repeat,
            filters: queue.filters.clone(),
            fade: queue.fade,
            background: queue.background,
            pauses_alone: queue.pauses_alone,
            leave_after: self.0.alone.borrow().leave_after,
            bitrate: player.bitrate.load(Ordering::Relaxed),
        }
    }

    /// Goes on with what a call played before.
    pub(super) fn play_again(&self, playing: Playing) {
        let Playing { tracks, repeat, filters, fade, background, pauses_alone, leave_after, bitrate } = playing;
        self.0.player.change(|queue| {
            (queue.repeat, queue.filters, queue.fade) = (repeat, filters, fade);
            (queue.background, queue.pauses_alone) = (background, pauses_alone);
        });
        self.leave_when_alone(leave_after);
        self.set_bitrate(bitrate);
        for Saved { origin, name, is_paused, volume, position } in tracks {
            let mut source = Source::from(origin);
            source.name = name;
            self.0.player.add(&self.0, source, |queue, entry| {
                let track = &entry.track;
                track.set_volume(volume);
                track.0.paused.store(is_paused, Ordering::Relaxed);
                track.0.position.store(position.as_millis() as u64, Ordering::Relaxed);
                let or_start = !position.is_zero();
                track.0.seek.send_modify(|seek| *seek = Seek { number: seek.number, to: position, or_start });
                queue.entries.push_back(entry);
            });
        }
    }

    /// Plays something, after everything that was added before.
    ///
    /// ```no_run
    /// # async fn example(call: kido_core::voice::Call) -> kido_core::Result {
    /// use kido_core::voice::Source;
    ///
    /// let track = call.play(Source::file("song.mp3"));
    /// track.set_volume(0.5);
    /// track.ended().await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Sound waits while the connection is being made. When the bot is alone in the channel, it plays on for nobody,
    /// unless [`Call::pause_when_alone`] or [`Call::leave_when_alone`] say otherwise.
    pub fn play(&self, source: Source) -> Track {
        self.0.player.add(&self.0, source, |queue, entry| queue.entries.push_back(entry))
    }

    /// Plays something next, before everything else that waits.
    pub fn play_next(&self, source: Source) -> Track {
        self.0.player.add(&self.0, source, |queue, entry| queue.entries.insert(1.min(queue.entries.len()), entry))
    }

    /// Plays something at once and together with the queue, such as speech or a sound effect. The queue is quieter
    /// until it is over, as [`Call::set_background`] says. Several of them are heard at the same time.
    pub fn play_over(&self, source: Source) -> Track {
        self.0.player.add(&self.0, source, |queue, entry| {
            entry.track.0.wanted.send_replace(true);
            queue.over.push(entry);
        })
    }

    /// What plays, and what comes after it. Without what was added with [`Call::play_over`].
    pub fn tracks(&self) -> Vec<Track> {
        self.0.player.tracks()
    }

    /// Goes on with the next track. With [`Repeat::All`], the current one comes again at the end of the queue.
    pub fn skip(&self) {
        self.0.player.change(|queue| queue.skip(1));
    }

    /// Goes on with this track, and leaves out everything before it. Does nothing if it is not in the queue.
    pub fn skip_to(&self, track: &Track) {
        self.0.player.change(|queue| {
            if let Some(place) = queue.entries.iter().position(|entry| entry.track == *track) {
                queue.skip(place);
            }
        });
    }

    /// Goes back to the track that was heard before this one, which comes after it once more. `None` if there is none
    /// that can be played again. Readers cannot.
    pub fn previous(&self) -> Option<Track> {
        self.0.player.change(Queue::previous)
    }

    /// The last 50 tracks that were heard, the latest at the end.
    pub fn history(&self) -> Vec<Track> {
        self.0.player.change(|queue| queue.history.iter().map(|entry| entry.track.clone()).collect())
    }

    /// Mixes everything that waits. What is playing stays.
    pub fn shuffle(&self) {
        self.0.player.change(|queue| {
            if let Some((_, waiting)) = queue.entries.make_contiguous().split_first_mut() {
                fastrand::shuffle(waiting);
            }
        });
    }

    /// Plays the current track or the whole queue again and again.
    pub fn set_repeat(&self, repeat: Repeat) {
        self.0.player.change(|queue| queue.repeat = repeat);
    }

    /// What [`Call::set_repeat`] has set.
    pub fn repeat(&self) -> Repeat {
        self.0.player.change(|queue| queue.repeat)
    }

    /// Changes how the queue sounds, from the next 20 ms on. Opus then no longer goes out as it is, but is encoded
    /// again. [`Filters::new`] takes everything back.
    pub fn set_filters(&self, filters: Filters) {
        self.0.player.change(|queue| queue.filters = filters);
    }

    /// What [`Call::set_filters`] has set.
    pub fn filters(&self) -> Filters {
        self.0.player.change(|queue| queue.filters.clone())
    }

    /// Lets each track fade into the next one in this time, up to 15 seconds. Zero, the default, does not.
    pub fn set_fade(&self, time: Duration) {
        let frames = time.min(LONGEST_FADE).as_millis() / FRAME_TIME.as_millis();
        self.0.player.change(|queue| queue.fade = frames as usize);
    }

    /// The volume of the queue while something from [`Call::play_over`] is heard, from 0 to 1. The default is 0.3.
    pub fn set_background(&self, volume: f32) {
        let volume = if volume.is_nan() { 1.0 } else { volume.clamp(0.0, 1.0) };
        self.0.player.change(|queue| queue.background = volume);
    }

    /// Lets the music wait while the bot is alone in the channel, and go on when somebody comes back. Other bots count as
    /// somebody.
    pub fn pause_when_alone(&self, pause: bool) {
        self.0.player.change(|queue| queue.pauses_alone = pause);
    }

    /// Leaves the channel when the bot has been alone in it for this long. `None`, the default, stays.
    pub fn leave_when_alone(&self, after: Option<Duration>) {
        self.0.alone.send_modify(|alone| alone.leave_after = after);
    }

    /// Ends every track. To go on with the next one, use [`Call::skip`].
    pub fn stop(&self) {
        self.0.player.change(Queue::stop_all);
    }

    /// Sets how much data sound may take, from 8,000 to 510,000 bits per second. The default is 96,000. More than
    /// the channel's own bitrate brings nothing.
    pub fn set_bitrate(&self, bitrate: u32) {
        self.0.player.bitrate.store(bitrate.clamp(8_000, 510_000), Ordering::Relaxed);
    }

    /// How well sound has gone out so far.
    pub fn stats(&self) -> Stats {
        self.0.player.stats()
    }
}

//! Decides what is heard in the next 20 ms.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use kodecs_opus::Decoder as OpusDecoder;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::call::CallEvent;
use super::filters::{Chain, Filters};
use super::player::{Chunk, Seek, Track};
use super::source::{Frame, LONGEST_PACKET, SAMPLES, opus_decoder};

/// Tracks that [`Call::previous`](super::Call::previous) can go back to.
const HISTORY: usize = 50;
/// How much the music gets quieter or louder in 20 ms when something is played over it.
const DUCKING: f32 = 0.1;

/// What happens with a track that has played to its end. For [`Call::set_repeat`](super::Call::set_repeat).
///
/// Readers can only be played once, so they are not repeated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Repeat {
    /// It is over, and the next one begins.
    #[default]
    Off,
    /// It begins again.
    One,
    /// It goes to the end of the queue.
    All,
}

pub(super) struct Queue {
    pub entries: VecDeque<Entry>,
    /// Played at the same time as the queue.
    pub over: Vec<Entry>,
    /// Fades out while the next one fades in.
    leaving: Option<Entry>,
    /// What has played, the latest at the end.
    pub history: VecDeque<Entry>,
    pub repeat: Repeat,
    pub filters: Filters,
    /// Frames in which one track goes over into the next.
    pub fade: usize,
    /// The volume of the queue while something else is played over it.
    pub background: f32,
    /// Where the volume of the queue is on its way there and back.
    ducked: f32,
    pub is_alone: bool,
    pub pauses_alone: bool,
    /// The thread runs from the first track until the end of the call.
    pub has_thread: bool,
    pub is_closed: bool,
    /// What happened and nobody knows yet.
    pub events: Vec<CallEvent>,
}

/// What to do for the next 20 ms.
pub(super) enum Turn {
    /// The call is over.
    Leave,
    /// Nothing plays.
    Rest,
    /// The connection is not ready.
    Hold,
    /// The source is too slow, or has only just begun to read.
    Starve {
        has_begun: bool,
    },
    Play(Frame),
}

/// Why a track leaves its place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    End,
    Skip,
    Stop,
}

pub(super) struct Entry {
    pub track: Track,
    chunks: mpsc::Receiver<Chunk>,
    /// Reads the source. Ends with the entry.
    reader: JoinSet<()>,
    /// Taken from `chunks` to see whether the end is near.
    ahead: VecDeque<Chunk>,
    /// Of the seek that everything here belongs to.
    seek: u32,
    decoder: Option<OpusDecoder>,
    chain: Option<Chain>,
    /// Samples that have gone through the filters.
    filtered: VecDeque<f32>,
    fade: Option<Fade>,
}

#[derive(Clone, Copy)]
struct Fade {
    done: usize,
    total: usize,
    is_out: bool,
}

enum Next {
    Frame(Frame),
    /// Nothing is there yet.
    Empty,
    End,
}

/// Sound of one track, and its volume at the beginning and the end. Only what goes out as it is, alone and with its own
/// volume, may still be Opus.
struct Layer {
    frame: Frame,
    volume: (f32, f32),
}

/// Puts everything together that is heard at the same time.
fn mix(mut layers: Vec<Layer>) -> Option<Frame> {
    if let [Layer { volume: (1.0, 1.0), .. }] = layers.as_slice() {
        return layers.pop().map(|layer| layer.frame);
    }
    let mut mixed = vec![0.0; SAMPLES];
    for Layer { frame, volume: (from, to) } in layers {
        let Frame::Pcm(samples) = frame else { continue };
        for (number, (sum, sample)) in mixed.iter_mut().zip(samples).enumerate() {
            *sum += sample * (from + (to - from) * number as f32 / SAMPLES as f32);
        }
    }
    Some(Frame::Pcm(mixed))
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            over: Vec::new(),
            leaving: None,
            history: VecDeque::new(),
            repeat: Repeat::Off,
            filters: Filters::default(),
            fade: 0,
            background: 0.3,
            ducked: 1.0,
            is_alone: false,
            pauses_alone: false,
            has_thread: false,
            is_closed: false,
            events: Vec::new(),
        }
    }
}

impl Entry {
    pub fn new(track: Track, chunks: mpsc::Receiver<Chunk>, reader: JoinSet<()>) -> Self {
        Self {
            track,
            chunks,
            reader,
            ahead: VecDeque::new(),
            seek: 0,
            decoder: None,
            chain: None,
            filtered: VecDeque::new(),
            fade: None,
        }
    }

    fn is_paused(&self) -> bool {
        self.track.0.paused.load(Ordering::Relaxed)
    }

    /// Lets it begin once more from the start, when it is its turn again.
    fn restart(&mut self) {
        let track = &self.track.0;
        track.seek.send_modify(|seek| *seek = Seek { number: seek.number.wrapping_add(1), ..Seek::default() });
        track.started.store(false, Ordering::Relaxed);
        track.paused.store(false, Ordering::Relaxed);
        track.position.store(0, Ordering::Relaxed);
        track.end.send_if_modified(|end| end.take().is_some());
        self.fade = None;
    }

    /// Takes at least this many frames from the reader, if they are there.
    fn look_ahead(&mut self, frames: usize) {
        let seek = self.track.0.seek.borrow().number;
        if self.seek != seek {
            self.seek = seek;
            self.ahead.clear();
            self.filtered.clear();
            self.chain = None;
        }
        while self.ahead.len() <= frames && self.ahead.back().is_none_or(|chunk| chunk.frame.is_some()) {
            match self.chunks.try_recv() {
                Ok(chunk) if chunk.seek == seek => self.ahead.push_back(chunk),
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.ahead.push_back(Chunk { seek, frame: None, position: self.track.position() });
                }
            }
        }
    }

    /// How many frames are left, if the end is known.
    fn left(&self) -> Option<usize> {
        self.ahead.back().filter(|chunk| chunk.frame.is_none()).map(|_| self.ahead.len() - 1)
    }

    fn take(&mut self) -> Next {
        // The end stays, so that asking again gives the same answer.
        match self.ahead.front() {
            None => return Next::Empty,
            Some(Chunk { frame: None, .. }) => return Next::End,
            Some(_) => {}
        }
        let Some(Chunk { frame: Some(frame), position, .. }) = self.ahead.pop_front() else { return Next::Empty };
        self.track.0.position.store(position.as_millis() as u64, Ordering::Relaxed);
        Next::Frame(frame)
    }

    fn next(&mut self, filters: &Filters, look: usize) -> Next {
        self.look_ahead(look);
        if filters.is_neutral() {
            self.chain = None;
            self.filtered.clear();
            return self.take();
        }
        if self.chain.as_ref().is_none_or(|chain| chain.filters != *filters) {
            self.chain = Some(Chain::new(filters));
        }
        loop {
            if self.filtered.len() >= SAMPLES {
                return Next::Frame(Frame::Pcm(self.filtered.drain(..SAMPLES).collect()));
            }
            self.look_ahead(look);
            match self.take() {
                Next::Frame(frame) => {
                    let samples = self.decode(frame);
                    if let Some(chain) = &mut self.chain {
                        chain.process(samples, &mut self.filtered);
                    }
                }
                Next::Empty => return Next::Empty,
                Next::End => {
                    if let Some(mut chain) = self.chain.take() {
                        chain.finish(&mut self.filtered);
                    }
                    if self.filtered.is_empty() {
                        return Next::End;
                    }
                    let mut rest: Vec<f32> = self.filtered.drain(..self.filtered.len().min(SAMPLES)).collect();
                    rest.resize(SAMPLES, 0.0);
                    return Next::Frame(Frame::Pcm(rest));
                }
            }
        }
    }

    fn decode(&mut self, frame: Frame) -> Vec<f32> {
        let packet = match frame {
            Frame::Pcm(samples) => return samples,
            Frame::Opus(packet) => packet,
        };
        let mut samples = vec![0.0; LONGEST_PACKET];
        let decoder = match &mut self.decoder {
            Some(decoder) => Some(decoder),
            none => opus_decoder().ok().map(|decoder| none.insert(decoder)),
        };
        // A damaged packet is a moment of silence.
        if decoder.is_none_or(|decoder| decoder.decode_float(&packet, &mut samples).is_err()) {
            samples.fill(0.0);
        }
        samples.truncate(SAMPLES);
        samples
    }

    fn layer(&mut self, frame: Frame, is_alone: bool) -> Layer {
        let volume = self.volume();
        let is_ready = is_alone && volume == (1.0, 1.0);
        Layer { frame: if is_ready { frame } else { Frame::Pcm(self.decode(frame)) }, volume }
    }

    /// Its volume at the beginning and the end of the next 20 ms.
    fn volume(&mut self) -> (f32, f32) {
        let volume = self.track.volume();
        let Some(fade) = &mut self.fade else { return (volume, volume) };
        let Fade { done, total, is_out } = *fade;
        // Both together are about as loud as one alone.
        let at = |done: usize| {
            let (sin, cos) = (done.min(total) as f32 / total.max(1) as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            volume * if is_out { cos } else { sin }
        };
        fade.done += 1;
        if fade.done >= total && !is_out {
            self.fade = None;
        }
        (at(done), at(done + 1))
    }
}

impl Queue {
    /// Reads ahead in the current track and the next, so that there is no gap between them.
    pub fn prepare(&self) {
        for (place, entry) in self.entries.iter().enumerate() {
            let track = &entry.track.0;
            if place < 2 {
                track.wanted.send_if_modified(|wanted| !std::mem::replace(wanted, true));
            } else if track.can_seek && track.wanted.send_if_modified(std::mem::take) {
                // It has to begin anew later, and what it has read until now must not come twice.
                track.seek.send_modify(|seek| seek.number = seek.number.wrapping_add(1));
            }
        }
    }

    /// Whether the thread may sleep until something changes.
    pub fn is_resting(&self) -> bool {
        !self.is_closed && self.events.is_empty() && !self.is_active()
    }

    /// Whether something wants to be heard.
    fn is_active(&self) -> bool {
        !(self.is_alone && self.pauses_alone)
            && (self.leaving.is_some()
                || self.entries.front().is_some_and(|entry| !entry.is_paused())
                || self.over.iter().any(|entry| !entry.is_paused()))
    }

    /// A track is over, or has to wait for its next turn.
    pub fn finish(&mut self, mut entry: Entry, why: Why) {
        let track = &entry.track.0;
        let has_failed = matches!(&*track.end.borrow(), Some(Err(_)));
        // A file without sound would be repeated without a pause.
        let has_played = track.position.load(Ordering::Relaxed) > 0;
        let may_repeat = track.can_seek && !has_failed && has_played;
        match (self.repeat, why) {
            (Repeat::One, Why::End) if may_repeat => {
                entry.restart();
                return self.entries.push_front(entry);
            }
            (Repeat::All, Why::End | Why::Skip) if may_repeat => {
                entry.restart();
                return self.entries.push_back(entry);
            }
            _ => {}
        }
        let was_heard = track.started.load(Ordering::Relaxed);
        self.announce_end(&entry.track);
        if was_heard {
            self.remember(entry);
        }
    }

    fn remember(&mut self, mut entry: Entry) {
        entry.track.0.wanted.send_replace(false);
        entry.ahead = VecDeque::new();
        entry.filtered = VecDeque::new();
        (entry.decoder, entry.chain, entry.fade) = (None, None, None);
        if !entry.track.0.can_seek {
            entry.reader.abort_all();
        }
        while entry.chunks.try_recv().is_ok() {}
        self.history.push_back(entry);
        if self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    /// Ends a track wherever it is.
    pub fn stop(&mut self, track: &Track) {
        if let Some(place) = self.entries.iter().position(|entry| entry.track == *track) {
            if let Some(entry) = self.entries.remove(place) {
                self.finish(entry, Why::Stop);
            }
        } else if self.leaving.as_ref().is_some_and(|entry| entry.track == *track) {
            self.end_leaving();
        } else if let Some(place) = self.over.iter().position(|entry| entry.track == *track) {
            self.over.remove(place);
            self.announce_end(track);
        }
        self.prepare();
    }

    fn announce_end(&mut self, track: &Track) {
        // An error is there already.
        track.0.end.send_if_modified(|end| {
            let is_new = end.is_none();
            end.get_or_insert(Ok(()));
            is_new
        });
        self.events.push(CallEvent::TrackEnded(track.clone()));
    }

    pub fn stop_all(&mut self) {
        while let Some(entry) = self.entries.pop_front() {
            self.finish(entry, Why::Stop);
        }
        self.end_leaving();
        for entry in std::mem::take(&mut self.over) {
            self.announce_end(&entry.track);
        }
    }

    /// Goes on with the track at this place.
    pub fn skip(&mut self, count: usize) {
        self.end_leaving();
        for _ in 0..count.min(self.entries.len()) {
            if let Some(entry) = self.entries.pop_front() {
                self.finish(entry, Why::Skip);
            }
        }
        self.prepare();
    }

    /// Goes back to the track that was heard before this one.
    pub fn previous(&mut self) -> Option<Track> {
        let place = self.history.iter().rposition(|entry| entry.track.0.can_seek)?;
        let mut entry = self.history.remove(place)?;
        self.end_leaving();
        if let Some(current) = self.entries.front_mut()
            && current.track.0.can_seek
        {
            current.restart();
        }
        entry.restart();
        let track = entry.track.clone();
        self.entries.push_front(entry);
        self.prepare();
        Some(track)
    }

    fn end_leaving(&mut self) {
        if let Some(entry) = self.leaving.take() {
            // It does not come back to the front, because the next one has begun.
            let why = if self.repeat == Repeat::One { Why::Stop } else { Why::End };
            self.finish(entry, why);
            self.prepare();
        }
    }

    /// Everything that is not over yet, for the end of the call.
    pub fn close(&mut self) -> Vec<Entry> {
        self.is_closed = true;
        self.history.clear();
        let over = std::mem::take(&mut self.over);
        std::mem::take(&mut self.entries).into_iter().chain(self.leaving.take()).chain(over).collect()
    }

    /// Decides about the next 20 ms.
    pub fn turn(&mut self, ready: bool) -> Turn {
        if self.is_closed {
            return Turn::Leave;
        }
        if !self.is_active() {
            return Turn::Rest;
        }
        self.start();
        if !ready {
            return Turn::Hold;
        }
        let (mut layers, mut starving) = (Vec::new(), None);
        if let Some(mut entry) = self.leaving.take() {
            let is_done = entry.fade.is_none_or(|fade| fade.done >= fade.total);
            match entry.next(&self.filters, 0) {
                Next::Frame(frame) if !is_done => {
                    layers.push(entry.layer(frame, false));
                    self.leaving = Some(entry);
                }
                _ => {
                    self.leaving = Some(entry);
                    self.end_leaving();
                }
            }
        }
        self.take_front(&mut layers, &mut starving);
        self.duck(&mut layers);
        self.take_over(&mut layers, &mut starving);
        match (layers.is_empty(), starving) {
            (false, _) => mix(layers).map_or(Turn::Rest, Turn::Play),
            (true, Some(has_begun)) => Turn::Starve { has_begun },
            // Everything ended just now.
            (true, None) => Turn::Rest,
        }
    }

    /// Says that it is the turn of whatever is heard for the first time.
    fn start(&mut self) {
        for entry in self.entries.front().into_iter().chain(&self.over).filter(|entry| !entry.is_paused()) {
            if !entry.track.0.started.swap(true, Ordering::Relaxed) {
                self.events.push(CallEvent::TrackStarted(entry.track.clone()));
            }
        }
    }

    fn take_front(&mut self, layers: &mut Vec<Layer>, starving: &mut Option<bool>) {
        loop {
            let is_alone = self.leaving.is_none() && self.ducked == 1.0 && !self.is_covered();
            let has_next = self.repeat != Repeat::One && self.entries.get(1).is_some_and(|next| !next.is_paused());
            let Some(entry) = self.entries.front_mut().filter(|entry| !entry.is_paused()) else { return };
            match entry.next(&self.filters, self.fade) {
                Next::Frame(frame) => {
                    let left = entry.left().filter(|&left| left > 0 && left < self.fade && has_next);
                    let Some(total) = left.filter(|_| self.leaving.is_none()) else {
                        layers.push(entry.layer(frame, is_alone));
                        return;
                    };
                    entry.fade = Some(Fade { done: 0, total, is_out: true });
                    layers.push(entry.layer(frame, false));
                    self.leaving = self.entries.pop_front();
                    if let Some(next) = self.entries.front_mut() {
                        next.fade = Some(Fade { done: 0, total, is_out: false });
                    }
                    self.prepare();
                    self.start();
                }
                Next::Empty => {
                    *starving = Some(entry.track.0.position.load(Ordering::Relaxed) > 0);
                    return;
                }
                Next::End => {
                    if let Some(entry) = self.entries.pop_front() {
                        self.finish(entry, Why::End);
                    }
                    self.prepare();
                    self.start();
                }
            }
        }
    }

    /// Whether something is played over the queue.
    fn is_covered(&self) -> bool {
        self.over.iter().any(|entry| !entry.is_paused())
    }

    /// Makes the queue quieter while something is played over it.
    fn duck(&mut self, layers: &mut [Layer]) {
        let wanted = if self.is_covered() { self.background } else { 1.0 };
        let before = self.ducked;
        self.ducked =
            if (wanted - before).abs() <= DUCKING { wanted } else { before + DUCKING.copysign(wanted - before) };
        for layer in layers {
            layer.volume.0 *= before;
            layer.volume.1 *= self.ducked;
        }
    }

    fn take_over(&mut self, layers: &mut Vec<Layer>, starving: &mut Option<bool>) {
        let neutral = Filters::default();
        let is_alone = layers.is_empty() && self.over.len() == 1;
        for mut entry in std::mem::take(&mut self.over) {
            if entry.is_paused() {
                self.over.push(entry);
                continue;
            }
            match entry.next(&neutral, 0) {
                Next::Frame(frame) => {
                    layers.push(entry.layer(frame, is_alone));
                    self.over.push(entry);
                }
                Next::Empty => {
                    starving.get_or_insert(false);
                    self.over.push(entry);
                }
                Next::End => self.announce_end(&entry.track),
            }
        }
    }
}

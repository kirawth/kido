//! Hears the others in a call.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::time::Duration;

use kodecs_opus::Decoder as OpusDecoder;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::call::Call;
use super::lock;
use super::source::{LONGEST_PACKET, RATE, SAMPLES, opus_decoder};
use super::udp::FRAME;
use crate::model::UserId;

/// Packets that wait for a handler, about five seconds.
const QUEUE: usize = 256;
/// People who begin to speak while nobody takes their stream.
const MOST_NEW: usize = 64;
/// How many later packets, or how much time, prove that one is lost.
const DEPTH: usize = 3;
const PATIENCE: Duration = Duration::from_millis(60);
/// Longer gaps are pauses, which are not filled.
const MOST_LOST: u64 = 5;
/// A jump this far is a new count.
const NEW_COUNT: i16 = 1_000;

/// Receives what others say. From [`Call::listen`].
///
/// When it is dropped, the bot is deafened again.
pub struct Listener {
    call: Call,
    number: u64,
    streams: mpsc::Receiver<UserAudio>,
}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").field("call", &self.call).finish_non_exhaustive()
    }
}

/// What one person says.
pub struct UserAudio {
    user: UserId,
    packets: mpsc::Receiver<Packet>,
    order: Order,
    decoder: Option<OpusDecoder>,
    ssrc: Option<u32>,
    clock: Clock,
}

impl fmt::Debug for UserAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserAudio").field("user", &self.user).finish_non_exhaustive()
    }
}

/// A piece of what somebody said, mostly 20 ms.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Heard {
    /// When it was said, counted from the first piece. Pauses between two pieces show here.
    pub at: Duration,
    /// Samples in 48 kHz, left and right in turn.
    pub samples: Vec<i16>,
}

impl fmt::Debug for Heard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Heard").field("at", &self.at).field("samples", &self.samples.len()).finish()
    }
}

/// Sound as it arrived, decrypted.
#[derive(Debug)]
pub(super) struct Packet {
    pub ssrc: u32,
    pub sequence: u16,
    pub timestamp: u32,
    pub opus: Vec<u8>,
}

/// Where received sound goes.
pub(super) struct Ears {
    number: u64,
    new: mpsc::Sender<UserAudio>,
    users: HashMap<UserId, mpsc::Sender<Packet>>,
}

impl Ears {
    pub fn hear(&mut self, user: UserId, packet: Packet) {
        let sender = self.users.entry(user).or_insert_with(|| {
            let (sender, packets) = mpsc::channel(QUEUE);
            let stream = UserAudio {
                user,
                packets,
                order: Order::default(),
                decoder: None,
                ssrc: None,
                clock: Clock::default(),
            };
            // Without room, the stream is dropped, and this person is not heard.
            let _ = self.new.try_send(stream);
            sender
        });
        // Whoever reads too slowly misses something, like in a real call.
        let _ = sender.try_send(packet);
    }

    pub fn left(&mut self, user: UserId) {
        self.users.remove(&user);
    }
}

impl Call {
    /// Begins to listen. The bot is no longer deafened, so everybody can see it.
    ///
    /// ```no_run
    /// # async fn example(call: kido_core::voice::Call) {
    /// let mut listener = call.listen();
    /// while let Some(mut audio) = listener.next().await {
    ///     tokio::spawn(async move {
    ///         while let Some(heard) = audio.next().await {
    ///             println!("{} said {} samples at {:?}", audio.user(), heard.samples.len(), heard.at);
    ///         }
    ///     });
    /// }
    /// # }
    /// ```
    ///
    /// **Ask everybody for their consent before you record them.** Discord's Developer Policy demands it, and so does
    /// the law in many countries.
    ///
    /// There is one listener per call. A new one ends the one before.
    pub fn listen(&self) -> Listener {
        let (new, streams) = mpsc::channel(MOST_NEW);
        let number = {
            let mut ears = lock(&self.0.ears);
            let number = ears.as_ref().map_or(0, |ears| ears.number + 1);
            *ears = Some(Ears { number, new, users: HashMap::new() });
            number
        };
        if self.has_ended() {
            *lock(&self.0.ears) = None;
        }
        self.0.wants.send_modify(|wants| wants.listening = true);
        Listener { call: self.clone(), number, streams }
    }
}

impl Listener {
    /// The next person who speaks for the first time. `None` after the end of the call.
    ///
    /// Drop their stream if you do not want to hear them.
    pub async fn next(&mut self) -> Option<UserAudio> {
        self.streams.recv().await
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let mut ears = lock(&self.call.0.ears);
        // Another listener may have taken over.
        if ears.as_ref().is_some_and(|ears| ears.number == self.number) {
            *ears = None;
            self.call.0.wants.send_modify(|wants| wants.listening = false);
        }
    }
}

impl UserAudio {
    /// Who speaks.
    pub fn user(&self) -> UserId {
        self.user
    }

    /// The next piece. Nothing comes while they are silent, and `None` when they left or the call is over.
    ///
    /// Packets are put in order, and short gaps are filled. That takes up to 60 ms when one is late.
    pub async fn next(&mut self) -> Option<Heard> {
        loop {
            if let Some(next) = self.order.next(false) {
                return self.decode(next);
            }
            let packet = if self.order.is_empty() {
                self.packets.recv().await?
            } else {
                match timeout(PATIENCE, self.packets.recv()).await {
                    Ok(Some(packet)) => packet,
                    // Late or never. Go on with what is there.
                    Ok(None) | Err(_) => match self.order.next(true) {
                        Some(next) => return self.decode(next),
                        None => continue,
                    },
                }
            };
            if self.ssrc.replace(packet.ssrc) != Some(packet.ssrc) {
                // After a new connection, everything is counted anew.
                self.order = Order::default();
                self.decoder = None;
                self.clock.restart();
            }
            self.order.add(packet);
        }
    }

    fn decode(&mut self, next: Next) -> Option<Heard> {
        let decoder = match &mut self.decoder {
            Some(decoder) => decoder,
            none => none.insert(opus_decoder().ok()?),
        };
        let mut samples = vec![0.0; LONGEST_PACKET];
        let conceal = |decoder: &mut OpusDecoder, samples: &mut Vec<f32>| {
            samples.truncate(SAMPLES);
            decoder.decode_float(&[], samples).unwrap_or(FRAME)
        };
        let (length, timestamp) = match next {
            Next::Packet(packet) => {
                let length = decoder.decode_float(&packet.opus, &mut samples);
                (length.unwrap_or_else(|_| conceal(decoder, &mut samples)), Some(packet.timestamp))
            }
            Next::Lost => (conceal(decoder, &mut samples), None),
        };
        let at = self.clock.at(timestamp, length);
        let samples = samples.into_iter().take(length * 2);
        let samples = samples.map(|sample| (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16).collect();
        Some(Heard { at, samples })
    }
}

/// Follows the timestamps of packets, which wrap around.
#[derive(Default)]
struct Clock {
    /// The last timestamp, and how many samples came before it.
    last: Option<u32>,
    samples: u64,
    /// Samples of the last piece.
    length: u64,
}

impl Clock {
    fn restart(&mut self) {
        self.last = None;
    }

    fn at(&mut self, timestamp: Option<u32>, length: usize) -> Duration {
        let passed = match (self.last, timestamp) {
            // Nobody is silent for a day. Backwards makes no sense either.
            (Some(last), Some(now)) => match now.wrapping_sub(last) {
                passed if passed < 1 << 31 => passed.into(),
                _ => self.length,
            },
            _ => self.length,
        };
        self.last = timestamp.or(self.last.map(|last| last.wrapping_add(passed as u32)));
        self.samples += passed;
        self.length = length as u64;
        Duration::from_micros(self.samples * 1_000_000 / u64::from(RATE))
    }
}

#[derive(Debug)]
enum Next {
    Packet(Packet),
    Lost,
}

/// Puts packets in order.
#[derive(Default)]
struct Order {
    waiting: BTreeMap<u64, Packet>,
    /// The number that comes next. Numbers go on beyond 16 bits here.
    next: Option<u64>,
}

impl Order {
    fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    fn add(&mut self, packet: Packet) {
        const START: u64 = 1 << 32;
        let next = *self.next.get_or_insert(START + u64::from(packet.sequence));
        let distance = packet.sequence.wrapping_sub(next as u16) as i16;
        if distance.saturating_abs() > NEW_COUNT {
            self.waiting.clear();
            self.next = Some(START + u64::from(packet.sequence));
            self.waiting.insert(START + u64::from(packet.sequence), packet);
        } else if distance >= 0 {
            // A copy changes nothing. What comes too late is not needed anymore.
            self.waiting.entry(next + distance.unsigned_abs() as u64).or_insert(packet);
        }
    }

    /// The next one, or that it is lost. `None` if it may still come, unless there is no more time.
    fn next(&mut self, hurry: bool) -> Option<Next> {
        let next = self.next?;
        let (&first, _) = self.waiting.first_key_value()?;
        if first != next && !hurry && self.waiting.len() < DEPTH {
            return None;
        }
        if first != next && first - next <= MOST_LOST {
            self.next = Some(next + 1);
            return Some(Next::Lost);
        }
        self.next = Some(first + 1);
        self.waiting.pop_first().map(|(_, packet)| Next::Packet(packet))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(sequence: u16) -> Packet {
        Packet { ssrc: 1, sequence, timestamp: u32::from(sequence) * 960, opus: vec![0xf8, 0xff, 0xfe] }
    }

    /// Numbers in the order they come out, 0 for a lost one.
    fn order(sequences: &[u16]) -> Vec<u16> {
        let (mut order, mut out) = (Order::default(), Vec::new());
        let number = |next| match next {
            Next::Packet(packet) => packet.sequence,
            Next::Lost => 0,
        };
        for &sequence in sequences {
            order.add(packet(sequence));
            out.extend(std::iter::from_fn(|| order.next(false)).map(number));
        }
        out.extend(std::iter::from_fn(|| order.next(true)).map(number));
        out
    }

    #[test]
    fn puts_packets_in_order() {
        assert_eq!(order(&[1, 2, 3]), [1, 2, 3]);
        assert_eq!(order(&[1, 3, 2, 2, 1, 4]), [1, 2, 3, 4]);
        assert_eq!(order(&[1, 3, 4, 5, 2, 6]), [1, 0, 3, 4, 5, 6]);
        assert_eq!(order(&[65_534, 65_535, 1, 2]), [65_534, 65_535, 0, 1, 2]);
        assert_eq!(order(&[1, 100, 101]), [1, 100, 101], "a pause is not filled");
        assert_eq!(order(&[5_000, 5_001, 10, 11]), [5_000, 5_001, 10, 11]);
    }

    #[test]
    fn tells_the_time() {
        let mut clock = Clock::default();
        let millis = Duration::from_millis;
        assert_eq!(clock.at(Some(u32::MAX - 959), 960), millis(0));
        assert_eq!(clock.at(Some(0), 960), millis(20));
        assert_eq!(clock.at(None, 960), millis(40));
        assert_eq!(clock.at(Some(1_920), 960), millis(60));
        assert_eq!(clock.at(Some(48_000 + 1_920), 960), millis(1_060));
        clock.restart();
        assert_eq!(clock.at(Some(7), 960), millis(1_080));
    }

    #[tokio::test(start_paused = true)]
    async fn streams_what_arrives() {
        let (new, mut streams) = mpsc::channel(1);
        let mut ears = Ears { number: 0, new, users: HashMap::new() };
        for sequence in [1, 2, 4] {
            ears.hear(7.into(), packet(sequence));
        }
        let mut audio = streams.recv().await.unwrap();
        assert_eq!(audio.user().get(), 7);
        for at in [0, 20, 40, 60] {
            let heard = audio.next().await.unwrap();
            assert_eq!((heard.at, heard.samples.len()), (Duration::from_millis(at), SAMPLES));
        }
        ears.left(7.into());
        assert!(audio.next().await.is_none());
    }
}

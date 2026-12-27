//! Encrypts each frame of sound for the others in the call.

use std::collections::BTreeMap;
use std::time::Duration;

use aes_gcm::AesGcm;
use aes_gcm::aead::consts::{U8, U12};
use aes_gcm::aead::{AeadInOut, KeyInit};
use ring::hkdf;
use tokio::time::Instant;

/// AES-128 with an authentication tag cut to 8 bytes.
type Cipher = AesGcm<aes_gcm::aes::Aes128, U12, U8>;

/// Marks the end of an encrypted frame.
const MARKER: [u8; 2] = [0xfa, 0xfa];
const TAG: usize = 8;
/// Discord sends this on its own when somebody is muted.
pub(in crate::voice) const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];
/// How long keys count after newer ones arrived.
pub(super) const KEEP: Duration = Duration::from_secs(10);
/// Frames share a key until their number needs more bits than this.
const FRAMES_PER_KEY: u32 = 24;
/// How many keys a sender may be ahead. One lasts for days.
const MOST_KEYS_AHEAD: u64 = 2;

/// HKDF-Expand of MLS (RFC 9420, section 8). `None` if the output would be far too long.
fn expand(secret: &[u8], label: &str, context: &[u8], out: &mut [u8]) -> Option<()> {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let label = [b"MLS 1.0 ", label.as_bytes()].concat();
    let info = [
        &u16::try_from(out.len()).ok()?.to_be_bytes()[..],
        &[u8::try_from(label.len()).ok()?],
        &label,
        &[u8::try_from(context.len()).ok()?],
        context,
    ];
    let secret = hkdf::Prk::new_less_safe(hkdf::HKDF_SHA256, secret);
    secret.expand(&info, Length(out.len())).ok()?.fill(out).ok()
}

/// Keys of one sender in one epoch, each made from the last (RFC 9420, section 9.1).
struct Ratchet {
    secret: Vec<u8>,
    generation: u64,
}

impl Ratchet {
    fn new(secret: &[u8]) -> Self {
        Self { secret: secret.to_vec(), generation: 0 }
    }

    /// The next key. Earlier ones cannot be made again.
    fn next(&mut self) -> Option<Box<Cipher>> {
        let generation = u32::try_from(self.generation).ok()?.to_be_bytes();
        let (mut key, mut secret) = ([0; 16], vec![0; 32]);
        expand(&self.secret, "key", &generation, &mut key)?;
        expand(&self.secret, "secret", &generation, &mut secret)?;
        self.secret = secret;
        self.generation += 1;
        Some(Box::new(Cipher::new(&key.into())))
    }
}

fn nonce(number: u32) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce.iter_mut().skip(8).zip(number.to_le_bytes()).for_each(|(to, from)| *to = from);
    nonce
}

/// Encrypts our own frames in one epoch.
pub(super) struct Encryptor {
    ratchet: Ratchet,
    cipher: Box<Cipher>,
    next: u64,
}

impl Encryptor {
    pub fn new(secret: &[u8]) -> Option<Self> {
        let mut ratchet = Ratchet::new(secret);
        let cipher = ratchet.next()?;
        Some(Self { ratchet, cipher, next: 0 })
    }

    /// Encrypts a frame in place.
    pub fn encrypt(&mut self, frame: &mut Vec<u8>) -> Option<()> {
        while self.ratchet.generation <= self.next >> FRAMES_PER_KEY {
            self.cipher = self.ratchet.next()?;
        }
        let number = self.next as u32;
        self.next += 1;
        let tag = self.cipher.encrypt_inout_detached(&nonce(number).into(), &[], frame.as_mut_slice().into()).ok()?;
        let end = frame.len();
        frame.extend_from_slice(&tag);
        let mut rest = number;
        while rest >= 0x80 {
            frame.push(0x80 | rest as u8);
            rest >>= 7;
        }
        frame.push(rest as u8);
        let extra = frame.len() - end + 1 + MARKER.len();
        frame.push(extra as u8);
        frame.extend_from_slice(&MARKER);
        Some(())
    }
}

/// An encrypted frame, taken apart.
struct Parts {
    /// What is encrypted, without gaps.
    data: Vec<u8>,
    /// What is not encrypted, but protected.
    plain: Vec<u8>,
    /// Where the latter belongs: start and length of each piece.
    ranges: Vec<(usize, usize)>,
    tag: [u8; TAG],
    number: u32,
}

fn read_number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..63).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

impl Parts {
    /// `None` if the frame is not an encrypted one.
    fn read(frame: &[u8]) -> Option<Self> {
        let (&extra, before) = frame.strip_suffix(&MARKER)?.split_last()?;
        let end = frame.len().checked_sub(usize::from(extra))?;
        let (body, footer) = before.split_at_checked(end)?;
        let (tag, mut footer) = footer.split_first_chunk()?;
        let number = u32::try_from(read_number(&mut footer)?).ok()?;
        let (mut data, mut plain, mut ranges, mut at) = (Vec::with_capacity(body.len()), Vec::new(), Vec::new(), 0);
        while !footer.is_empty() {
            let start = usize::try_from(read_number(&mut footer)?).ok()?;
            let length = usize::try_from(read_number(&mut footer)?).ok()?;
            data.extend_from_slice(body.get(at..start)?);
            at = start.checked_add(length)?;
            plain.extend_from_slice(body.get(start..at)?);
            ranges.push((start, length));
        }
        data.extend_from_slice(body.get(at..)?);
        Some(Self { data, plain, ranges, tag: *tag, number })
    }

    /// The frame as it was before it was encrypted.
    fn join(self) -> Vec<u8> {
        if self.ranges.is_empty() {
            return self.data;
        }
        let (mut data, mut plain) = (self.data.into_iter(), self.plain.into_iter());
        let mut frame = Vec::with_capacity(data.len() + plain.len());
        for (start, length) in self.ranges {
            let gap = start.saturating_sub(frame.len());
            frame.extend(data.by_ref().take(gap));
            frame.extend(plain.by_ref().take(length));
        }
        frame.extend(data);
        frame
    }
}

/// Whether a frame looks like an encrypted one.
pub(super) fn is_encrypted(frame: &[u8]) -> bool {
    Parts::read(frame).is_some()
}

/// Decrypts the frames of one sender in one epoch.
pub(super) struct Decryptor {
    ratchet: Ratchet,
    /// Keys by generation, with the time after which the older ones go.
    keys: BTreeMap<u64, (Box<Cipher>, Option<Instant>)>,
    /// The highest number so far, and which of the 128 up to it arrived.
    newest: Option<(u64, u128)>,
}

impl Decryptor {
    pub fn new(secret: &[u8]) -> Self {
        Self { ratchet: Ratchet::new(secret), keys: BTreeMap::new(), newest: None }
    }

    /// `None` if the frame is not from this sender and epoch, or was there already.
    pub fn decrypt(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let mut parts = Parts::read(frame)?;
        let number = self.whole_number(parts.number);
        if self.was_there(number) {
            return None;
        }
        let generation = number >> FRAMES_PER_KEY;
        self.make_keys(generation)?;
        let (cipher, _) = self.keys.get(&generation)?;
        let data = parts.data.as_mut_slice().into();
        cipher.decrypt_inout_detached(&nonce(parts.number).into(), &parts.plain, data, &parts.tag.into()).ok()?;
        self.note(number);
        Some(parts.join())
    }

    /// Frames carry only the lower half of their number. The upper half is whatever comes closest to the last.
    fn whole_number(&self, number: u32) -> u64 {
        const WRAP: u64 = 1 << 32;
        let newest = self.newest.map_or(0, |(newest, _)| newest);
        let near = newest - newest % WRAP + u64::from(number);
        if near + WRAP / 2 < newest {
            near + WRAP
        } else if near > newest + WRAP / 2 && near >= WRAP {
            near - WRAP
        } else {
            near
        }
    }

    /// Frames so old that nobody knows count as if they had been there.
    fn was_there(&self, number: u64) -> bool {
        self.newest.is_some_and(|(newest, seen)| {
            newest.checked_sub(number).is_some_and(|age| age >= 128 || seen & (1 << age) != 0)
        })
    }

    fn make_keys(&mut self, generation: u64) -> Option<()> {
        let now = Instant::now();
        self.keys.retain(|_, (_, until)| until.is_none_or(|until| until > now));
        let newest = self.newest.map_or(0, |(newest, _)| newest >> FRAMES_PER_KEY);
        if generation > newest + MOST_KEYS_AHEAD {
            return None;
        }
        while self.ratchet.generation <= generation {
            let made = self.ratchet.generation;
            self.keys.insert(made, (self.ratchet.next()?, None));
        }
        Some(())
    }

    fn note(&mut self, number: u64) {
        self.newest = Some(match self.newest {
            None => (number, 1),
            Some((newest, seen)) if number > newest => {
                let moved = u32::try_from(number - newest).ok().and_then(|by| seen.checked_shl(by)).unwrap_or(0);
                (number, moved | 1)
            }
            Some((newest, seen)) => (newest, seen | 1 << (newest - number).min(127)),
        });
        let current = number >> FRAMES_PER_KEY;
        let until = Instant::now() + KEEP;
        for (_, (_, end)) in self.keys.range_mut(..current) {
            end.get_or_insert(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
    }

    fn pair() -> (Encryptor, Decryptor) {
        (Encryptor::new(&[5; 16]).unwrap(), Decryptor::new(&[5; 16]))
    }

    fn encrypted(encryptor: &mut Encryptor, text: &[u8]) -> Vec<u8> {
        let mut frame = text.to_vec();
        encryptor.encrypt(&mut frame).unwrap();
        frame
    }

    /// From the test vectors of the MLS working group, crypto-basics.json and secret-tree.json, cipher suite 2.
    #[test]
    fn derives_secrets_as_the_standard_says() {
        let secret = bytes("62db8a06300e98dbfd2c831e18544873cec3a2c1ba852fcee8423ff3c08e397e");
        let mut out = [0; 32];
        expand(&secret, "DeriveTreeSecret", &2_694_881_440u32.to_be_bytes(), &mut out).unwrap();
        assert_eq!(out.to_vec(), bytes("298ab27d2e621d9fc079126d9ffce5259fa0d58697267b40bfadf805b01d0d3c"));
    }

    #[test]
    fn makes_each_key_from_the_last() {
        let (tree, mut secret) =
            (bytes("6b515cda44afd822fa67039d5811207ae3fea146b2a82b508dc3e8792da619ff"), vec![0; 32]);
        expand(&tree, "application", &[], &mut secret).unwrap();
        let mut ratchet = Ratchet::new(&secret);
        let ciphers: Vec<_> = (0..16).map(|_| ratchet.next().unwrap()).collect();
        for (generation, key) in [(0, "a598ce7c177fb480bfaf14ebe987abbe"), (15, "5785ed5a700bae1becd1c756aa271a8f")] {
            let expected = Cipher::new(&<[u8; 16]>::try_from(bytes(key)).unwrap().into());
            let tag = |cipher: &Cipher| cipher.encrypt_inout_detached(&nonce(1).into(), b"x", (&mut [][..]).into());
            assert_eq!(tag(&ciphers[generation]).unwrap(), tag(&expected).unwrap());
        }
    }

    #[test]
    fn only_the_right_keys_open_a_frame_and_only_once() {
        let (mut encryptor, mut decryptor) = pair();
        let (one, two) = (encrypted(&mut encryptor, b"one"), encrypted(&mut encryptor, b"two"));
        assert_eq!(one.len(), 3 + 8 + 1 + 1 + 2);
        assert!(is_encrypted(&one) && !one.starts_with(b"one") && !is_encrypted(b"one"));
        assert_eq!(Decryptor::new(&[6; 16]).decrypt(&one), None);
        assert_eq!(decryptor.decrypt(&two).unwrap(), b"two", "frames may overtake each other");
        assert_eq!(decryptor.decrypt(&one).unwrap(), b"one");
        assert_eq!(decryptor.decrypt(&one), None, "somebody plays it back");

        let mut changed = encrypted(&mut encryptor, b"three");
        changed[0] ^= 1;
        assert_eq!(decryptor.decrypt(&changed), None);
        changed[0] ^= 1;
        assert_eq!(decryptor.decrypt(&changed).unwrap(), b"three", "a false copy does not spoil the real one");
    }

    #[test]
    fn remembers_what_was_there() {
        let (mut encryptor, mut decryptor) = pair();
        let frames: Vec<_> = (0..300u16).map(|number| encrypted(&mut encryptor, &number.to_be_bytes())).collect();
        for index in [0, 100, 50, 150, 299] {
            assert!(decryptor.decrypt(&frames[index]).is_some(), "{index}");
        }
        for index in [0, 50, 100, 150, 299, 171] {
            assert!(decryptor.decrypt(&frames[index]).is_none(), "{index}");
        }
        assert!(decryptor.decrypt(&frames[172]).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn changes_keys_in_long_calls() {
        let (mut encryptor, mut decryptor) = pair();
        encryptor.next = (1 << 24) - 2;
        let last = encrypted(&mut encryptor, b"last");
        let late = encrypted(&mut encryptor, b"late");
        let first = encrypted(&mut encryptor, b"first");
        assert_eq!(decryptor.decrypt(&last).unwrap(), b"last");
        assert_eq!(decryptor.decrypt(&first).unwrap(), b"first");
        assert_eq!(decryptor.decrypt(&late).unwrap(), b"late", "the old key still counts");
        assert_eq!(decryptor.keys.len(), 2);
        tokio::time::advance(KEEP * 2).await;
        decryptor.decrypt(&encrypted(&mut encryptor, b"next")).unwrap();
        assert_eq!(decryptor.keys.len(), 1);

        // Years later, the number in the frame starts again.
        let (mut encryptor, mut decryptor) = pair();
        while encryptor.ratchet.generation < 256 {
            encryptor.cipher = encryptor.ratchet.next().unwrap();
            decryptor.make_keys(decryptor.ratchet.generation.min(2));
        }
        encryptor.next = (1 << 32) - 1;
        while decryptor.ratchet.generation < 255 {
            decryptor.ratchet.next();
        }
        decryptor.newest = Some(((1 << 32) - 5, 0));
        let (last, first) = (encrypted(&mut encryptor, b"last"), encrypted(&mut encryptor, b"first"));
        assert_eq!(decryptor.decrypt(&first).unwrap(), b"first");
        assert_eq!(decryptor.newest.unwrap().0, 1 << 32);
        assert_eq!(decryptor.decrypt(&last).unwrap(), b"last");
    }

    #[test]
    fn puts_plain_parts_back() {
        let (mut data, plain) = (*b"heoorld", *b"ll w");
        let mut ratchet = Ratchet::new(&[5; 16]);
        let tag =
            ratchet.next().unwrap().encrypt_inout_detached(&nonce(200).into(), &plain, (&mut data[..]).into()).unwrap();
        // "he|ll|o| w|orld" with the parts between the lines at 2 and 5.
        let body = [&data[..2], b"ll", &data[2..3], b" w", &data[3..]].concat();
        let frame = [&body, &tag[..], &[0xc8, 1, 2, 2, 5, 2, 8 + 2 + 4 + 3], &MARKER].concat();
        assert_eq!(Decryptor::new(&[5; 16]).decrypt(&frame).unwrap(), b"hello world");
    }

    #[test]
    fn anything_may_arrive() {
        let (mut encryptor, mut decryptor) = pair();
        let good = encrypted(&mut encryptor, &[1; 40]);
        for _ in 0..50_000 {
            let mut frame = good.clone();
            // The numbers at the end decide how the frame is read.
            for _ in 0..fastrand::usize(1..4) {
                let index = frame.len() - 3 - fastrand::usize(..10);
                frame[index] = fastrand::u8(..);
            }
            if frame != good {
                assert_eq!(decryptor.decrypt(&frame), None);
            }
            decryptor.decrypt(&frame[fastrand::usize(1..frame.len())..]);
        }
        assert_eq!(decryptor.decrypt(&good).unwrap(), [1; 40]);
    }
}

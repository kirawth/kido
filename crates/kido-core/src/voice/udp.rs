//! The connection that carries the sound: finding our own address, and packets with their encryption.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use tokio::net::UdpSocket;
use tokio::time::timeout;

use super::protocol::Key;

/// Samples per channel in each packet, 20 ms at 48 kHz.
pub(super) const FRAME: usize = 960;
const HEADER: usize = 12;
const TAG: usize = 16;
/// The counter at the end of a packet.
const COUNTER: usize = 4;
/// Packets on the internet are smaller than this.
pub(super) const LARGEST: usize = 1_500;
/// Payload type that Discord uses for Opus.
const OPUS: u8 = 0x78;

/// How packets are encrypted between Discord and the bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Aes256Gcm,
    XChaCha20Poly1305,
}

impl Mode {
    /// The best one that both sides know. Every server has the second.
    pub fn choose(offered: &[String]) -> Option<Self> {
        [Self::Aes256Gcm, Self::XChaCha20Poly1305]
            .into_iter()
            .find(|mode| offered.iter().any(|name| name == mode.name()))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Aes256Gcm => "aead_aes256_gcm_rtpsize",
            Self::XChaCha20Poly1305 => "aead_xchacha20_poly1305_rtpsize",
        }
    }
}

enum Cipher {
    Aes(Box<Aes256Gcm>),
    ChaCha(XChaCha20Poly1305),
}

impl Cipher {
    fn new(mode: Mode, key: &Key) -> Self {
        match mode {
            Mode::Aes256Gcm => Self::Aes(Box::new(Aes256Gcm::new(&key.0.into()))),
            Mode::XChaCha20Poly1305 => Self::ChaCha(XChaCha20Poly1305::new(&key.0.into())),
        }
    }

    /// `None` if the data is far too long, which it never is.
    fn encrypt(&self, counter: [u8; COUNTER], header: &[u8], data: &mut [u8]) -> Option<[u8; TAG]> {
        let tag = match self {
            Self::Aes(cipher) => cipher.encrypt_inout_detached(&pad(counter).into(), header, data.into()),
            Self::ChaCha(cipher) => cipher.encrypt_inout_detached(&pad(counter).into(), header, data.into()),
        };
        tag.ok().map(Into::into)
    }

    fn decrypt(&self, counter: [u8; COUNTER], header: &[u8], data: &mut [u8], tag: [u8; TAG]) -> bool {
        let tag = Tag::from(tag);
        match self {
            Self::Aes(cipher) => {
                let nonce: Nonce<_> = pad(counter).into();
                cipher.decrypt_inout_detached(&nonce, header, data.into(), &tag)
            }
            Self::ChaCha(cipher) => {
                let nonce: XNonce = pad(counter).into();
                cipher.decrypt_inout_detached(&nonce, header, data.into(), &tag)
            }
        }
        .is_ok()
    }
}

/// The counter comes first, then zeros.
fn pad<const N: usize>(counter: [u8; COUNTER]) -> [u8; N] {
    let mut nonce = [0; N];
    nonce.iter_mut().zip(counter).for_each(|(to, from)| *to = from);
    nonce
}

/// Makes packets of one voice session.
pub(super) struct Sealer {
    cipher: Cipher,
    ssrc: u32,
    counter: u32,
    sequence: u16,
    timestamp: u32,
}

impl Sealer {
    pub fn new(mode: Mode, key: &Key, ssrc: u32) -> Self {
        // RFC 3550 asks for random starting points.
        let (sequence, timestamp) = (fastrand::u16(..), fastrand::u32(..));
        Self { cipher: Cipher::new(mode, key), ssrc, counter: 0, sequence, timestamp }
    }

    /// Writes the packet for one frame. `None` once every counter was used, because none may be used twice.
    pub fn seal(&mut self, frame: &[u8], packet: &mut Vec<u8>) -> Option<()> {
        let next = self.counter.checked_add(1)?;
        packet.clear();
        packet.extend_from_slice(&[0x80, OPUS]);
        packet.extend_from_slice(&self.sequence.to_be_bytes());
        packet.extend_from_slice(&self.timestamp.to_be_bytes());
        packet.extend_from_slice(&self.ssrc.to_be_bytes());
        packet.extend_from_slice(frame);
        let counter = self.counter.to_be_bytes();
        let (header, data) = packet.split_at_mut_checked(HEADER)?;
        let tag = self.cipher.encrypt(counter, header, data)?;
        packet.extend_from_slice(&tag);
        packet.extend_from_slice(&counter);
        self.counter = next;
        self.sequence = self.sequence.wrapping_add(1);
        self.skip(1);
        Some(())
    }

    /// Lets the time of some frames pass without a packet.
    pub fn skip(&mut self, frames: u32) {
        self.timestamp = self.timestamp.wrapping_add(frames.wrapping_mul(FRAME as u32));
    }
}

/// A packet from somebody else, without the encryption between Discord and the bot.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Packet<'a> {
    pub ssrc: u32,
    pub sequence: u16,
    pub timestamp: u32,
    pub payload: &'a [u8],
}

/// Reads packets of one voice session.
pub(super) struct Opener(Cipher);

impl Opener {
    pub fn new(mode: Mode, key: &Key) -> Self {
        Self(Cipher::new(mode, key))
    }

    /// Decrypts a packet in place. `None` for everything that is not sound from Discord.
    pub fn open<'a>(&self, packet: &'a mut [u8]) -> Option<Packet<'a>> {
        let &[flags, kind, s0, s1, t0, t1, t2, t3, c0, c1, c2, c3] = packet.first_chunk()?;
        if flags >> 6 != 2 || kind & 0x7f != OPUS {
            return None;
        }
        // The encryption leaves out the header, the list of contributors and the start of the extension.
        let has_extension = flags & 0x10 != 0;
        let start = HEADER + usize::from(flags & 0x0f) * 4 + usize::from(has_extension) * 4;
        let (header, rest) = packet.split_at_mut_checked(start)?;
        let (rest, counter) = rest.split_last_chunk_mut()?;
        let (data, tag) = rest.split_last_chunk_mut()?;
        if !self.0.decrypt(*counter, header, data, *tag) {
            return None;
        }

        let extension = match header.last_chunk::<2>() {
            Some(words) if has_extension => usize::from(u16::from_be_bytes(*words)) * 4,
            _ => 0,
        };
        let mut payload = data.get(extension..)?;
        if flags & 0x20 != 0 {
            let padding = usize::from(*payload.last()?);
            payload = payload.get(..payload.len().checked_sub(padding)?)?;
        }
        Some(Packet {
            ssrc: u32::from_be_bytes([c0, c1, c2, c3]),
            sequence: u16::from_be_bytes([s0, s1]),
            timestamp: u32::from_be_bytes([t0, t1, t2, t3]),
            payload,
        })
    }
}

/// Discord did not say which address the bot has.
#[derive(Debug, thiserror::Error)]
pub(super) enum DiscoveryError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Discord did not answer over UDP. A firewall may block it")]
    NoAnswer,
}

/// Opens a socket to the server and asks how it looks from outside.
pub(super) async fn connect(server: SocketAddr, ssrc: u32) -> Result<(UdpSocket, SocketAddr), DiscoveryError> {
    let any: IpAddr = if server.is_ipv4() { [0; 4].into() } else { [0; 16].into() };
    let socket = UdpSocket::bind((any, 0)).await?;
    socket.connect(server).await?;
    let mut request = [0; 74];
    let head = [&1u16.to_be_bytes()[..], &70u16.to_be_bytes(), &ssrc.to_be_bytes()].concat();
    request.iter_mut().zip(head).for_each(|(to, from)| *to = from);
    // Packets may get lost.
    for _ in 0..5 {
        socket.send(&request).await?;
        // Discord's servers were seen to stay silent, however often they are asked, until another packet follows.
        socket.send(&[0; 8]).await?;
        let answer = async {
            let mut answer = [0; LARGEST];
            loop {
                let length = receive(&socket, &mut answer).await?;
                if let Some(address) = answer.get(..length).and_then(|answer| read_discovery(answer, ssrc)) {
                    return Ok::<_, DiscoveryError>(address);
                }
                tracing::debug!(length, "expected the answer with the address, but something else came");
            }
        };
        match timeout(Duration::from_secs(1), answer).await {
            Ok(address) => return Ok((socket, address?)),
            Err(_) => tracing::debug!(%server, "no answer over UDP yet"),
        }
    }
    Err(DiscoveryError::NoAnswer)
}

/// Receives a packet. Windows reports here that an earlier one could not be delivered, which says nothing about
/// the next.
pub(super) async fn receive(socket: &UdpSocket, packet: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match socket.recv(packet).await {
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
            result => return result,
        }
    }
}

fn read_discovery(answer: &[u8], ssrc: u32) -> Option<SocketAddr> {
    let answer: &[u8; 74] = answer.try_into().ok()?;
    let (head, rest) = answer.split_first_chunk::<8>()?;
    let (address, port) = rest.split_last_chunk::<2>()?;
    if head != [&[0, 2, 0, 70], &ssrc.to_be_bytes()[..]].concat().as_slice() {
        return None;
    }
    let address = std::str::from_utf8(address.split(|&byte| byte == 0).next()?).ok()?;
    Some(SocketAddr::new(address.parse().ok()?, u16::from_be_bytes(*port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Key = Key([7; 32]);
    const MODES: [Mode; 2] = [Mode::Aes256Gcm, Mode::XChaCha20Poly1305];

    #[test]
    fn prefers_aes_and_ignores_what_it_does_not_know() {
        let offer = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect::<Vec<_>>();
        let [aes, chacha] = MODES.map(Mode::name);
        assert_eq!(Mode::choose(&offer(&["xsalsa20_poly1305", chacha, aes])), Some(Mode::Aes256Gcm));
        assert_eq!(Mode::choose(&offer(&[chacha])), Some(Mode::XChaCha20Poly1305));
        assert_eq!(Mode::choose(&offer(&["xsalsa20_poly1305"])), None);
    }

    #[test]
    fn packets_arrive_as_they_were_sent() {
        for mode in MODES {
            let (mut sealer, opener) = (Sealer::new(mode, &KEY, 42), Opener::new(mode, &KEY));
            let (mut one, mut two) = (Vec::new(), Vec::new());
            sealer.seal(b"sound", &mut one).unwrap();
            sealer.skip(1);
            sealer.seal(b"more", &mut two).unwrap();
            assert!(!one.windows(5).any(|part| part == b"sound"));
            let mut changed = one.clone();
            changed[1] |= 0x80;
            assert_eq!(opener.open(&mut changed), None, "the header is protected too");

            let (one, two) = (opener.open(&mut one).unwrap(), opener.open(&mut two).unwrap());
            assert_eq!((one.ssrc, one.payload, two.payload), (42, &b"sound"[..], &b"more"[..]));
            assert_eq!(two.sequence, one.sequence.wrapping_add(1));
            assert_eq!(two.timestamp, one.timestamp.wrapping_add(2 * FRAME as u32));
        }
    }

    #[test]
    fn removes_extensions_contributors_and_padding() {
        for mode in MODES {
            // Two contributors, an extension of two words and three bytes of padding.
            let mut header = vec![0x80 | 0x20 | 0x10 | 2, OPUS, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3];
            header.extend_from_slice(&[9; 8]);
            header.extend_from_slice(&[0xbe, 0xde, 0, 2]);
            let mut data = [&[1; 8][..], b"sound", &[0, 0, 3]].concat();
            let counter = [0, 0, 0, 5];
            let tag = Cipher::new(mode, &KEY).encrypt(counter, &header, &mut data).unwrap();
            let mut packet = [&header[..], &data, &tag, &counter].concat();
            let read = Opener::new(mode, &KEY).open(&mut packet).unwrap();
            assert_eq!(read, Packet { ssrc: 3, sequence: 1, timestamp: 2, payload: b"sound" });
        }
    }

    #[test]
    fn anything_may_arrive() {
        let (mut sealer, opener) = (Sealer::new(Mode::Aes256Gcm, &KEY, 1), Opener::new(Mode::Aes256Gcm, &KEY));
        let mut packet = Vec::new();
        sealer.seal(b"sound", &mut packet).unwrap();
        for length in 0..packet.len() {
            assert_eq!(opener.open(&mut packet.clone()[..length]), None);
        }
        for _ in 0..20_000 {
            let mut noise: Vec<u8> = (0..fastrand::usize(..80)).map(|_| fastrand::u8(..)).collect();
            if let [flags, kind, ..] = &mut noise[..] {
                (*flags, *kind) = (0x80 | *flags & 0x3f, OPUS);
            }
            assert_eq!(opener.open(&mut noise), None);
        }
    }

    #[test]
    fn no_counter_is_used_twice() {
        let mut sealer = Sealer::new(Mode::Aes256Gcm, &KEY, 1);
        sealer.counter = u32::MAX - 1;
        assert!(sealer.seal(b"sound", &mut Vec::new()).is_some());
        assert!(sealer.seal(b"sound", &mut Vec::new()).is_none());
    }

    #[tokio::test]
    async fn learns_its_address() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let answer = async {
            let mut request = [0; 100];
            // The first one gets lost with the packet after it, the second gets a wrong answer first.
            for length in [74, 8] {
                assert_eq!(server.recv_from(&mut request).await.unwrap().0, length);
            }
            let (length, from) = server.recv_from(&mut request).await.unwrap();
            assert_eq!((length, &request[..8]), (74, &[0, 1, 0, 70, 0, 0, 0, 9][..]));
            server.send_to(b"nonsense", from).await.unwrap();
            let mut answer = [0; 74];
            answer[..8].copy_from_slice(&[0, 2, 0, 70, 0, 0, 0, 9]);
            answer[8..19].copy_from_slice(b"203.0.113.7");
            answer[72..].copy_from_slice(&4321u16.to_be_bytes());
            server.send_to(&answer, from).await.unwrap();
        };
        let (found, ()) = tokio::join!(connect(address, 9), answer);
        assert_eq!(found.unwrap().1, "203.0.113.7:4321".parse().unwrap());
    }
}

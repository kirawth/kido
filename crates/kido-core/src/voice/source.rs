//! Where sound comes from.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::io::{Cursor, SeekFrom};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use kodecs_opus::{Decoder as OpusDecoder, Mapping};
use serde::{Deserialize, Serialize};
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};
use tokio::task::JoinSet;

use super::public::{download, is_public};
use super::udp::FRAME;

/// Samples in one frame, left and right in turn.
pub(super) const SAMPLES: usize = FRAME * 2;
pub(super) const FRAME_TIME: Duration = Duration::from_millis(20);
/// Sampling rate of everything that Discord carries.
pub(super) const RATE: u32 = 48_000;
/// The longest Opus packet has 120 ms.
pub(super) const LONGEST_PACKET: usize = 5_760 * 2;
/// How much of a source is looked at to find out what it is.
const PREFIX: usize = 4_096;
/// Opus packets are far smaller. More would only fill the memory.
const LARGEST_PACKET: usize = 1 << 17;
/// What may be in a file or stream. Playlists and scripts are left out, because they could name other files.
const FORMATS: &str = "aac,ac3,aiff,amr,ape,asf,au,avi,caf,dsf,eac3,flac,flv,mka,matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,\
                       mp3,mpeg,mpegts,ogg,tta,w64,wav,wv";

type Input = Box<dyn AsyncRead + Send + Unpin>;

/// Why a source could not be played, or stopped in the middle.
#[derive(Clone, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SourceError {
    /// It cannot be opened or read.
    #[error("could not read the sound: {0}")]
    Io(#[source] Arc<std::io::Error>),
    /// Everything except Opus in Ogg and 48 kHz WAV files goes through FFmpeg.
    #[error("this sound needs FFmpeg, which is not installed or not in PATH")]
    NoFfmpeg,
    /// FFmpeg cannot play it. This is what it says.
    #[error("FFmpeg cannot play this: {0}")]
    Ffmpeg(String),
    /// A [`Source::public_url`] leads into a private network.
    #[error("this address is not on the public internet")]
    Private,
    /// It is damaged.
    #[error("the sound cannot be played: {0}")]
    Invalid(&'static str),
    /// Only files and addresses can jump to another point in time.
    #[error("a reader cannot seek")]
    CannotSeek,
    /// The call was over first.
    #[error("the call has ended")]
    CallEnded,
}

impl From<std::io::Error> for SourceError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(Arc::new(error))
    }
}

/// Something to play with [`Call::play`](super::Call::play).
///
/// Ogg files with Opus, which is what Discord itself uses, go out as they are. Together with WAV files in 48 kHz they
/// need nothing else. For all other formats, [FFmpeg](https://ffmpeg.org) has to be installed on the machine.
pub struct Source {
    kind: Kind,
    pub(super) name: Option<Arc<str>>,
}

enum Kind {
    File(PathBuf),
    Url(String),
    PublicUrl(String),
    Reader(Input),
    Pcm(Input),
    /// A reader that was played, or is playing.
    Spent,
}

/// What can be played again, also by another process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Origin {
    File(PathBuf),
    Url(String),
    PublicUrl(String),
}

impl From<Origin> for Source {
    fn from(origin: Origin) -> Self {
        Self::new(match origin {
            Origin::File(path) => Kind::File(path),
            Origin::Url(url) => Kind::Url(url),
            Origin::PublicUrl(url) => Kind::PublicUrl(url),
        })
    }
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            Kind::File(path) => f.debug_tuple("File").field(path).finish(),
            // Addresses often have a key in them.
            Kind::Url(_) | Kind::PublicUrl(_) => f.write_str("Url(..)"),
            Kind::Reader(_) | Kind::Spent => f.write_str("Reader(..)"),
            Kind::Pcm(_) => f.write_str("Pcm(..)"),
        }
    }
}

impl Source {
    fn new(kind: Kind) -> Self {
        Self { kind, name: None }
    }

    /// Gives it a name, such as the title of a song. [`Track::name`](super::Track::name) returns it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into().into());
        self
    }

    pub(super) fn name(&self) -> Option<Arc<str>> {
        self.name.clone()
    }

    /// `None` for readers, which are gone once they were played.
    pub(super) fn origin(&self) -> Option<Origin> {
        match &self.kind {
            Kind::File(path) => Some(Origin::File(path.clone())),
            Kind::Url(url) => Some(Origin::Url(url.clone())),
            Kind::PublicUrl(url) => Some(Origin::PublicUrl(url.clone())),
            Kind::Reader(_) | Kind::Pcm(_) | Kind::Spent => None,
        }
    }

    /// A sound file, or the sound of a video file.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::new(Kind::File(path.into()))
    }

    /// A file or radio station at an `http` or `https` address. Needs FFmpeg.
    ///
    /// Do not pass on addresses from users. They could lead into the network that the bot runs in.
    /// [`Source::public_url`] is made for that.
    pub fn url(url: impl Into<String>) -> Self {
        Self::new(Kind::Url(url.into()))
    }

    /// A file or radio station at an address from a user. Fails with [`SourceError::Private`] if the address, or one that
    /// the server sends to, is not on the public internet.
    ///
    /// Kido downloads it, and only hands the content to FFmpeg, if it needs that at all. Playlists (`.m3u8`) do not work,
    /// and seeking downloads the beginning once more.
    pub fn public_url(url: impl Into<String>) -> Self {
        Self::new(Kind::PublicUrl(url.into()))
    }

    /// Whatever a reader delivers, in the same formats as files. It is read while it plays, and cannot seek.
    pub fn reader(reader: impl AsyncRead + Send + Unpin + 'static) -> Self {
        Self::new(Kind::Reader(Box::new(reader)))
    }

    /// Plain samples: 48 kHz, 16-bit signed little-endian, left and right in turn. For sound that the bot makes
    /// itself, such as speech. It cannot seek.
    pub fn pcm(reader: impl AsyncRead + Send + Unpin + 'static) -> Self {
        Self::new(Kind::Pcm(Box::new(reader)))
    }

    pub(super) fn can_seek(&self) -> bool {
        matches!(self.kind, Kind::File(_) | Kind::Url(_) | Kind::PublicUrl(_))
    }

    /// Starts to read from a point in time.
    pub(super) async fn open(&mut self, at: Duration) -> Result<Decoder, SourceError> {
        match &mut self.kind {
            Kind::File(path) => {
                let mut file = File::open(&*path).await?;
                let prefix = read_prefix(&mut file).await?;
                match look_at(&prefix) {
                    Found::Wav(wav) => {
                        file.seek(SeekFrom::Start(wav.start.saturating_add(wav.offset(at)))).await?;
                        let left = wav.length.saturating_sub(wav.offset(at));
                        Ok(Decoder::Pcm(Pcm::new(Box::new(file.take(left)), wav.format, wav.channels)))
                    }
                    Found::Opus => {
                        file.rewind().await?;
                        let mut ogg = Ogg::new(Box::new(file));
                        ogg.skip(at).await?;
                        Ok(Decoder::Ogg(Box::new(ogg)))
                    }
                    Found::Other => {
                        let mut input = OsString::from("file:");
                        input.push(&*path);
                        Ok(Decoder::Ffmpeg(Ffmpeg::start(&["-protocol_whitelist", "file"], FORMATS, input, at, None)?))
                    }
                }
            }
            Kind::Url(url) => {
                let scheme = url.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase());
                if !matches!(scheme.as_deref(), Some("http" | "https")) {
                    return Err(SourceError::Invalid("the address does not begin with http:// or https://"));
                }
                let options = [
                    &["-protocol_whitelist", "http,https,tcp,tls,crypto"][..],
                    &["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"],
                ];
                let formats = format!("{FORMATS},hls");
                Ok(Decoder::Ffmpeg(Ffmpeg::start(&options.concat(), &formats, url.as_str().into(), at, None)?))
            }
            Kind::PublicUrl(url) => open_reader(Box::new(download(url, is_public).await?), at).await,
            Kind::Pcm(_) | Kind::Reader(_) | Kind::Spent => match std::mem::replace(&mut self.kind, Kind::Spent) {
                Kind::Pcm(reader) => Ok(Decoder::Pcm(Pcm::new(reader, Format::Int16, 2))),
                Kind::Reader(reader) => open_reader(reader, at).await,
                _ => Err(SourceError::Invalid("a reader can only be played once")),
            },
        }
    }
}

async fn open_reader(mut reader: Input, at: Duration) -> Result<Decoder, SourceError> {
    let prefix = read_prefix(&mut reader).await?;
    let found = look_at(&prefix);
    let mut whole: Input = Box::new(Cursor::new(prefix).chain(reader));
    match found {
        Found::Wav(wav) => {
            let skipped = wav.offset(at).min(wav.length);
            tokio::io::copy(&mut (&mut whole).take(wav.start.saturating_add(skipped)), &mut tokio::io::sink()).await?;
            Ok(Decoder::Pcm(Pcm::new(Box::new(whole.take(wav.length - skipped)), wav.format, wav.channels)))
        }
        Found::Opus => {
            let mut ogg = Ogg::new(whole);
            ogg.skip(at).await?;
            Ok(Decoder::Ogg(Box::new(ogg)))
        }
        Found::Other => {
            let options = ["-protocol_whitelist", "pipe"];
            Ok(Decoder::Ffmpeg(Ffmpeg::start(&options, FORMATS, "pipe:0".into(), at, Some(whole))?))
        }
    }
}

/// 20 ms of sound.
pub(super) enum Frame {
    /// Ready to be sent.
    Opus(Vec<u8>),
    /// [`SAMPLES`] numbers from -1 to 1.
    Pcm(Vec<f32>),
}

pub(super) enum Decoder {
    Pcm(Pcm),
    Ogg(Box<Ogg>),
    Ffmpeg(Box<Ffmpeg>),
}

impl Decoder {
    /// The next frame, or `None` at the end.
    pub async fn next(&mut self) -> Result<Option<Frame>, SourceError> {
        match self {
            Self::Pcm(pcm) => Ok(pcm.next().await?.map(Frame::Pcm)),
            Self::Ogg(ogg) => ogg.next().await,
            Self::Ffmpeg(ffmpeg) => ffmpeg.next().await,
        }
    }
}

async fn read_prefix(input: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut prefix = Vec::with_capacity(PREFIX);
    input.take(PREFIX as u64).read_to_end(&mut prefix).await?;
    Ok(prefix)
}

enum Found {
    Wav(Wav),
    Opus,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Int16,
    Float32,
}

impl Format {
    fn bytes(self) -> usize {
        match self {
            Self::Int16 => 2,
            Self::Float32 => 4,
        }
    }
}

/// A WAV file in a format that needs no conversion.
#[derive(Debug, PartialEq, Eq)]
struct Wav {
    format: Format,
    channels: usize,
    /// Where the samples begin.
    start: u64,
    length: u64,
}

impl Wav {
    fn offset(&self, at: Duration) -> u64 {
        let samples = u64::try_from(at.as_micros() * u128::from(RATE) / 1_000_000).unwrap_or(u64::MAX);
        samples.saturating_mul((self.format.bytes() * self.channels) as u64)
    }
}

fn look_at(prefix: &[u8]) -> Found {
    // The first page of an Ogg stream has one packet. The bytes checked last are the volume and the kind of
    // channels, where only the usual ones need no conversion.
    if prefix.starts_with(b"OggS")
        && let Some(head) = prefix.get(28..47)
        && head.starts_with(b"OpusHead")
        && head.ends_with(&[0, 0, 0])
    {
        return Found::Opus;
    }
    read_wav(prefix).map_or(Found::Other, Found::Wav)
}

fn read_wav(prefix: &[u8]) -> Option<Wav> {
    let mut chunks = prefix.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WAVE")?;
    let mut format = None;
    loop {
        let (name, rest) = chunks.split_first_chunk::<4>()?;
        let (size, rest) = rest.split_first_chunk()?;
        let size = u32::from_le_bytes(*size);
        match name {
            b"fmt " => {
                let number = |at: usize| Some(u16::from_le_bytes(*rest.get(at..)?.first_chunk()?));
                let rate = u32::from_le_bytes(*rest.get(4..)?.first_chunk()?);
                let kind = match number(0)? {
                    0xfffe => number(24)?,
                    kind => kind,
                };
                format = match (kind, number(14)?, usize::from(number(2)?), rate) {
                    (1, 16, channels @ 1..=2, 48_000) => Some((Format::Int16, channels)),
                    (3, 32, channels @ 1..=2, 48_000) => Some((Format::Float32, channels)),
                    _ => return None,
                };
            }
            b"data" => {
                let (format, channels) = format?;
                // Programs that write to a pipe do not know the length.
                let length = if matches!(size, 0 | u32::MAX) { u64::MAX } else { size.into() };
                return Some(Wav { format, channels, start: (prefix.len() - rest.len()) as u64, length });
            }
            _ => {}
        }
        let size = usize::try_from(size).ok()?;
        chunks = rest.get(size.checked_add(size % 2)?..)?;
    }
}

/// Samples as they are.
pub(super) struct Pcm {
    input: BufReader<Input>,
    format: Format,
    channels: usize,
    bytes: Vec<u8>,
}

impl Pcm {
    fn new(input: Input, format: Format, channels: usize) -> Self {
        let bytes = vec![0; FRAME * channels * format.bytes()];
        Self { input: BufReader::new(input), format, channels, bytes }
    }

    async fn next(&mut self) -> std::io::Result<Option<Vec<f32>>> {
        let mut filled = 0;
        while let Some(rest) = self.bytes.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            match self.input.read(rest).await? {
                0 => break,
                read => filled += read,
            }
        }
        let bytes = self.bytes.get(..filled).unwrap_or_default();
        let read: Vec<f32> = match self.format {
            Format::Int16 => {
                bytes.as_chunks().0.iter().map(|&two| f32::from(i16::from_le_bytes(two)) / 32_768.0).collect()
            }
            Format::Float32 => bytes.as_chunks().0.iter().map(|&four| f32::from_le_bytes(four)).collect(),
        };
        if read.is_empty() {
            return Ok(None);
        }
        let mut samples = match self.channels {
            1 => read.into_iter().flat_map(|sample| [sample; 2]).collect(),
            _ => read,
        };
        samples.resize(SAMPLES, 0.0);
        Ok(Some(samples))
    }
}

/// Opus packets in the container of RFC 3533 and RFC 7845.
pub(super) struct Ogg {
    input: BufReader<Input>,
    /// The stream that is read. Others in the same file are ignored.
    serial: Option<u32>,
    packets: VecDeque<Vec<u8>>,
    /// A packet that goes on in the next page.
    partial: Vec<u8>,
    /// Splits packets that do not have the usual 20 ms.
    splitter: Option<Splitter>,
}

struct Splitter {
    decoder: OpusDecoder,
    samples: VecDeque<f32>,
}

/// Samples per channel in an Opus packet, from RFC 6716.
pub(super) fn duration(packet: &[u8]) -> Option<usize> {
    let &first = packet.first()?;
    let config = usize::from(first >> 3);
    let each = match config {
        0..12 => [480, 960, 1_920, 2_880].get(config % 4)?,
        12..16 => [480, 960].get(config % 2)?,
        _ => [120, 240, 480, 960].get(config % 4)?,
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(packet.get(1)? & 0x3f),
    };
    Some(each * count)
}

pub(super) fn opus_decoder() -> Result<OpusDecoder, SourceError> {
    let failed = |_| SourceError::Invalid("the Opus decoder did not start");
    OpusDecoder::new(RATE, &Mapping::family0(2).map_err(failed)?).map_err(failed)
}

impl Ogg {
    fn new(input: Input) -> Self {
        Self {
            input: BufReader::new(input),
            serial: None,
            packets: VecDeque::new(),
            partial: Vec::new(),
            splitter: None,
        }
    }

    /// Reads one page. `false` at the end.
    async fn page(&mut self) -> Result<bool, SourceError> {
        let mut head = [0; 27];
        match self.input.read_exact(&mut head).await {
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            read => read?,
        };
        let [b'O', b'g', b'g', b'S', _, flags, _, _, _, _, _, _, _, _, s0, s1, s2, s3, .., count] = head else {
            return Err(SourceError::Invalid("the Ogg file is damaged"));
        };
        let serial = u32::from_le_bytes([s0, s1, s2, s3]);
        let mut sizes = vec![0; count.into()];
        self.input.read_exact(&mut sizes).await?;
        let mut data = vec![0; sizes.iter().map(|&size| usize::from(size)).sum()];
        self.input.read_exact(&mut data).await?;
        let begins = flags & 2 != 0;
        if begins && data.starts_with(b"OpusHead") {
            // Radio stations send a new stream for each song.
            self.serial = Some(serial);
            self.partial.clear();
        }
        if self.serial != Some(serial) {
            return Ok(true);
        }
        let mut rest = data.as_slice();
        for size in sizes {
            let (part, after) = rest.split_at_checked(size.into()).unwrap_or((rest, &[]));
            rest = after;
            self.partial.extend_from_slice(part);
            if self.partial.len() > LARGEST_PACKET {
                return Err(SourceError::Invalid("the Ogg file is damaged"));
            }
            if size < 255 {
                let packet = std::mem::take(&mut self.partial);
                if !packet.is_empty() && !packet.starts_with(b"OpusHead") && !packet.starts_with(b"OpusTags") {
                    self.packets.push_back(packet);
                }
            }
        }
        Ok(true)
    }

    async fn packet(&mut self) -> Result<Option<Vec<u8>>, SourceError> {
        while self.packets.is_empty() {
            if !self.page().await? {
                return Ok(None);
            }
        }
        Ok(self.packets.pop_front())
    }

    async fn skip(&mut self, time: Duration) -> Result<(), SourceError> {
        let mut left = time;
        while !left.is_zero() {
            let Some(packet) = self.packet().await? else { return Ok(()) };
            let samples = duration(&packet).unwrap_or(FRAME);
            left = left.saturating_sub(Duration::from_micros(samples as u64 * 1_000 / 48));
        }
        Ok(())
    }

    async fn next(&mut self) -> Result<Option<Frame>, SourceError> {
        loop {
            if let Some(splitter) = &mut self.splitter
                && splitter.samples.len() >= SAMPLES
            {
                return Ok(Some(Frame::Pcm(splitter.samples.drain(..SAMPLES).collect())));
            }
            let Some(packet) = self.packet().await? else { break };
            if self.splitter.is_none() && duration(&packet) == Some(FRAME) {
                return Ok(Some(Frame::Opus(packet)));
            }
            let splitter = match &mut self.splitter {
                Some(splitter) => splitter,
                none => none.insert(Splitter { decoder: opus_decoder()?, samples: VecDeque::new() }),
            };
            let mut samples = vec![0.0; LONGEST_PACKET];
            // A damaged packet is no reason to stop.
            if let Ok(length) = splitter.decoder.decode_float(&packet, &mut samples) {
                splitter.samples.extend(samples.into_iter().take(length * 2));
            }
        }
        let rest = self.splitter.take().map(|splitter| splitter.samples).unwrap_or_default();
        if rest.is_empty() {
            return Ok(None);
        }
        let mut rest = Vec::from(rest);
        rest.resize(SAMPLES, 0.0);
        Ok(Some(Frame::Pcm(rest)))
    }
}

/// A process that turns everything into samples. It ends when this is dropped.
pub(super) struct Ffmpeg {
    _child: Child,
    output: Pcm,
    /// Feeds it, and collects what it complains about.
    helpers: JoinSet<Option<String>>,
    has_played: bool,
}

impl Ffmpeg {
    fn start(
        options: &[&str],
        formats: &str,
        input: OsString,
        at: Duration,
        reader: Option<Input>,
    ) -> Result<Box<Self>, SourceError> {
        let mut command = Command::new("ffmpeg");
        command.args(["-hide_banner", "-loglevel", "error"]).args(options).args(["-format_whitelist", formats]);
        if reader.is_none() {
            command.arg("-nostdin");
        }
        if !at.is_zero() {
            command.args(["-ss", &format!("{:.3}", at.as_secs_f64())]);
        }
        command.arg("-i").arg(input).args(["-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]);
        command.stdin(if reader.is_some() { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // No console window, if the bot has none.
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => SourceError::NoFfmpeg,
            _ => error.into(),
        })?;

        let mut helpers = JoinSet::new();
        if let (Some(mut reader), Some(mut stdin)) = (reader, child.stdin.take()) {
            helpers.spawn(async move {
                // It stops to read when it has enough, which is no error.
                if let Err(error) = tokio::io::copy(&mut reader, &mut stdin).await {
                    tracing::debug!("a source was not read to its end: {error}");
                }
                None
            });
        }
        if let Some(mut stderr) = child.stderr.take() {
            helpers.spawn(async move {
                let mut start = Vec::new();
                let _ = (&mut stderr).take(500).read_to_end(&mut start).await;
                // The rest has to be read, or it would wait forever.
                let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
                Some(String::from_utf8_lossy(&start).trim().to_owned())
            });
        }
        let output: Option<ChildStdout> = child.stdout.take();
        let output = output.ok_or(SourceError::Invalid("FFmpeg has no output"))?;
        let output = Pcm::new(Box::new(output), Format::Float32, 2);
        Ok(Box::new(Self { _child: child, output, helpers, has_played: false }))
    }

    async fn next(&mut self) -> Result<Option<Frame>, SourceError> {
        if let Some(samples) = self.output.next().await? {
            self.has_played = true;
            return Ok(Some(Frame::Pcm(samples)));
        }
        while let Some(helper) = self.helpers.join_next().await {
            let Ok(Some(complaint)) = helper else { continue };
            if !complaint.is_empty() {
                if !self.has_played {
                    return Err(SourceError::Ffmpeg(complaint));
                }
                tracing::debug!("FFmpeg said while playing: {complaint}");
            }
            // The other helper may wait for more to read.
            break;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(kind: u16, bits: u16, channels: u16, rate: u32, data: &[u8]) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVEJUNK\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        file.extend_from_slice(&kind.to_le_bytes());
        file.extend_from_slice(&channels.to_le_bytes());
        file.extend_from_slice(&rate.to_le_bytes());
        file.extend_from_slice(&[0; 6]);
        file.extend_from_slice(&bits.to_le_bytes());
        file.extend_from_slice(b"data");
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(data);
        file
    }

    fn page(flags: u8, packets: &[&[u8]]) -> Vec<u8> {
        let mut sizes = Vec::new();
        for packet in packets {
            sizes.extend(std::iter::repeat_n(255, packet.len() / 255));
            sizes.push((packet.len() % 255) as u8);
        }
        let mut page = [b"OggS\0".as_slice(), &[flags], &[0; 8], &[7, 0, 0, 0], &[0; 8], &[sizes.len() as u8]].concat();
        page.extend(sizes);
        page.extend(packets.concat());
        page
    }

    fn ogg(packets: &[&[u8]]) -> Vec<u8> {
        let head = page(2, &[b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0"]);
        [head, page(0, &[b"OpusTags"]), page(0, packets)].concat()
    }

    async fn play(mut source: Source, at: Duration) -> Result<Vec<Frame>, SourceError> {
        let (mut decoder, mut frames) = (source.open(at).await?, Vec::new());
        while let Some(frame) = decoder.next().await? {
            frames.push(frame);
        }
        Ok(frames)
    }

    fn samples(frames: &[Frame]) -> Vec<f32> {
        let pcm = |frame: &Frame| match frame {
            Frame::Pcm(samples) => samples.clone(),
            Frame::Opus(_) => panic!("not decoded"),
        };
        frames.iter().flat_map(pcm).collect()
    }

    #[tokio::test]
    async fn plays_simple_wav_files_without_help() {
        let data: Vec<u8> = (0..1_000i16).flat_map(i16::to_le_bytes).collect();
        let frames = play(Source::reader(Cursor::new(wav(1, 16, 1, 48_000, &data))), Duration::ZERO).await.unwrap();
        let samples = samples(&frames);
        assert_eq!((frames.len(), samples.len()), (2, SAMPLES * 2));
        assert_eq!(samples[2..6], [1.0 / 32_768.0, 1.0 / 32_768.0, 2.0 / 32_768.0, 2.0 / 32_768.0]);
        assert_eq!(samples[2_000..], [0.0; SAMPLES * 2 - 2_000]);

        assert!(read_wav(&wav(3, 32, 2, 48_000, b"")).is_some_and(|wav| wav.format == Format::Float32));
        assert!(read_wav(&wav(1, 16, 2, 44_100, b"")).is_none());
        assert!(read_wav(&wav(1, 24, 2, 48_000, b"")).is_none());
        for length in 0..=56 {
            read_wav(&wav(1, 16, 2, 48_000, b"")[..length]);
        }
    }

    #[tokio::test]
    async fn passes_opus_on_and_splits_long_packets() {
        // 20 ms, then 60 ms: three frames of 20 ms in one packet.
        let (short, long) = ([0xfc, 1, 2], [0xff, 3, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe]);
        let big = [&[0xfc], [5; 600].as_slice()].concat();
        let frames = play(Source::reader(Cursor::new(ogg(&[&short, &big]))), Duration::ZERO).await.unwrap();
        let [Frame::Opus(first), Frame::Opus(second)] = frames.as_slice() else { panic!() };
        assert_eq!((first.as_slice(), second.as_slice()), (&short[..], &big[..]));

        assert_eq!((duration(&short), duration(&long), duration(&[])), (Some(960), Some(2_880), None));
        let frames = play(Source::reader(Cursor::new(ogg(&[&long]))), Duration::ZERO).await.unwrap();
        assert_eq!(samples(&frames).len(), SAMPLES * 3);

        let damaged = [ogg(&[&short]), b"no page at all, but long enough for one".to_vec()].concat();
        assert!(matches!(
            play(Source::reader(Cursor::new(damaged)), Duration::ZERO).await,
            Err(SourceError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn seeks_in_files() {
        let folder = std::env::temp_dir().join(format!("kido-seek-{}", fastrand::u64(..)));
        std::fs::create_dir(&folder).unwrap();
        let (one, two) = (folder.join("one.wav"), folder.join("two.ogg"));
        let data: Vec<u8> = (0..4_800i16).flat_map(|sample| [sample.to_le_bytes(); 2].concat()).collect();
        std::fs::write(&one, wav(1, 16, 2, 48_000, &data)).unwrap();
        std::fs::write(&two, ogg(&[&[0xfc, 0], &[0xfc, 1], &[0xfc, 2]])).unwrap();
        let frames = play(Source::file(one), Duration::from_millis(40)).await.unwrap();
        assert_eq!((frames.len(), samples(&frames)[0]), (3, 1_920.0 / 32_768.0));
        let frames = play(Source::file(two), Duration::from_millis(40)).await.unwrap();
        assert!(matches!(frames.as_slice(), [Frame::Opus(packet)] if *packet == [0xfc, 2]));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(matches!(play(Source::file(folder.join("one.wav")), Duration::ZERO).await, Err(SourceError::Io(_))));
    }

    #[tokio::test]
    async fn uses_ffmpeg_for_the_rest() {
        let (half, silence) = ([0.5f32.to_le_bytes(); 2].concat(), Duration::ZERO);
        let sound = wav(3, 32, 2, 96_000, &half.repeat(96_000));
        let frames = match play(Source::reader(Cursor::new(sound.clone())), silence).await {
            // Not every machine has it.
            Err(SourceError::NoFfmpeg) => return,
            frames => frames.unwrap(),
        };
        assert_eq!(frames.len(), 50);
        assert!((samples(&frames)[SAMPLES * 20] - 0.5).abs() < 0.01);

        let folder = std::env::temp_dir().join(format!("kido-ffmpeg-{}", fastrand::u64(..)));
        std::fs::create_dir(&folder).unwrap();
        let (path, list) = (folder.join("-i 100% odd.wav"), folder.join("list.txt"));
        std::fs::write(&path, sound).unwrap();
        assert_eq!(play(Source::file(&path), Duration::from_millis(500)).await.unwrap().len(), 25);

        // A playlist could make the bot read other files.
        std::fs::write(&list, format!("ffconcat version 1.0\nfile '{}'\n", path.display())).unwrap();
        std::fs::write(folder.join("list.m3u8"), "#EXTM3U\n#EXTINF:1,\n-i 100% odd.wav\n#EXT-X-ENDLIST\n").unwrap();
        for list in [list, folder.join("list.m3u8")] {
            assert!(matches!(play(Source::file(list), Duration::ZERO).await, Err(SourceError::Ffmpeg(_))));
        }
        std::fs::remove_dir_all(&folder).unwrap();
        let file = Source::url("file:///etc/passwd");
        assert!(matches!(play(file, Duration::ZERO).await, Err(SourceError::Invalid(_))));
    }
}

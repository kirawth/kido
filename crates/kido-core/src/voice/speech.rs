//! Connects services that speak and understand speech.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::call::Call;
use super::listen::{Listener, UserAudio};
use super::player::Track;
use super::source::{RATE, Source};
use crate::Error;
use crate::model::UserId;

/// A pause that ends a sentence.
const PAUSE: Duration = Duration::from_millis(800);
/// Whatever is shorter is a cough or a click.
const SHORTEST: usize = RATE as usize * 2 * 3 / 10;
/// Long speeches come in parts.
const LONGEST: usize = RATE as usize * 2 * 30;

/// Something that turns text into speech: a program on your machine or a service. Kido brings none.
///
/// ```no_run
/// use kido_core::voice::{Source, Speaker};
///
/// /// Runs [Piper](https://github.com/OHF-Voice/piper1-gpl), which works without the internet.
/// struct Piper;
///
/// impl Speaker for Piper {
///     async fn speak(&self, text: &str) -> kido_core::Result<Source> {
///         let file = std::env::temp_dir().join("speech.wav");
///         let arguments = ["-m", "en_US-lessac-medium", "-f"];
///         tokio::process::Command::new("piper").args(arguments).arg(&file).arg("--").arg(text).status().await?;
///         Ok(Source::file(file))
///     }
/// }
/// ```
pub trait Speaker: Send + Sync {
    /// The sound of a text.
    fn speak(&self, text: &str) -> impl Future<Output = crate::Result<Source>> + Send;
}

/// Something that turns speech into text. Kido brings none.
pub trait Transcriber: Send + Sync + 'static {
    /// What was said. Empty text is left out.
    fn transcribe(&self, speech: Speech) -> impl Future<Output = crate::Result<String>> + Send;
}

/// What one person said until they paused.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Speech {
    /// Who said it.
    pub user: UserId,
    /// Samples in 48 kHz, left and right in turn.
    pub samples: Vec<i16>,
}

impl fmt::Debug for Speech {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speech").field("user", &self.user).field("length", &self.length()).finish()
    }
}

impl Speech {
    /// How long it is.
    pub fn length(&self) -> Duration {
        Duration::from_millis(self.samples.len() as u64 * 1_000 / (u64::from(RATE) * 2))
    }

    /// One side in 16 kHz, which is what most programs for speech want.
    pub fn mono_16khz(&self) -> Vec<i16> {
        // Three times two samples become one, which also takes out what is too high for 16 kHz.
        self.samples
            .as_chunks::<6>()
            .0
            .iter()
            .map(|six| (six.iter().map(|&one| i32::from(one)).sum::<i32>() / 6) as i16)
            .collect()
    }

    /// The same as a WAV file, ready to be uploaded.
    pub fn wav(&self) -> Vec<u8> {
        let samples = self.mono_16khz();
        let size = samples.len() as u32 * 2;
        let mut file = b"RIFF".to_vec();
        file.extend((size + 36).to_le_bytes());
        // 16 bytes of format: plain samples, 1 side, 16,000 per second with 2 bytes each.
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data");
        file.extend(size.to_le_bytes());
        file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        file
    }
}

/// What somebody said, as text.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Transcript {
    /// Who said it.
    pub user: UserId,
    /// The text.
    pub text: String,
}

impl fmt::Debug for Transcript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // What people say does not belong in a log.
        f.debug_struct("Transcript").field("user", &self.user).finish_non_exhaustive()
    }
}

/// Turns what is said in a call into text. From [`Call::transcribe`].
pub struct Transcripts {
    results: mpsc::Receiver<Result<Transcript, Error>>,
    /// Ends with this.
    _listening: JoinSet<()>,
}

impl fmt::Debug for Transcripts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transcripts").finish_non_exhaustive()
    }
}

impl Transcripts {
    /// The next sentence, or why it could not be understood. `None` after the end of the call.
    pub async fn next(&mut self) -> Option<Result<Transcript, Error>> {
        self.results.recv().await
    }
}

impl Call {
    /// Says something, over the music if there is any.
    pub async fn say(&self, speaker: &impl Speaker, text: &str) -> crate::Result<Track> {
        Ok(self.play_over(speaker.speak(text).await?))
    }

    /// Turns what is said into text, one sentence after the other. `may` says who agreed to that: nobody else is heard.
    ///
    /// The bot listens meanwhile, which ends a [`Listener`] that is there.
    pub fn transcribe(
        &self,
        transcriber: impl Transcriber,
        may: impl Fn(UserId) -> bool + Send + Sync + 'static,
    ) -> Transcripts {
        let (sender, results) = mpsc::channel(64);
        let mut listening = JoinSet::new();
        listening.spawn(listen(self.listen(), Arc::new(transcriber), Arc::new(may), sender));
        Transcripts { results, _listening: listening }
    }
}

async fn listen(
    mut listener: Listener,
    transcriber: Arc<impl Transcriber>,
    may: Arc<impl Fn(UserId) -> bool + Send + Sync + 'static>,
    results: mpsc::Sender<Result<Transcript, Error>>,
) {
    let mut people = JoinSet::new();
    while let Some(mut audio) = listener.next().await {
        while people.try_join_next().is_some() {}
        let (transcriber, may, results) = (transcriber.clone(), may.clone(), results.clone());
        people.spawn(async move {
            let user = audio.user();
            while let Some(samples) = sentence(&mut audio, || may(user)).await {
                let result = transcriber.transcribe(Speech { user, samples }).await;
                let result = match result.map(|text| text.trim().to_owned()) {
                    Ok(text) if text.is_empty() => continue,
                    result => result.map(|text| Transcript { user, text }),
                };
                if results.send(result).await.is_err() {
                    return;
                }
            }
        });
    }
    while people.join_next().await.is_some() {}
}

/// Everything until the next pause.
async fn sentence(audio: &mut UserAudio, may: impl Fn() -> bool) -> Option<Vec<i16>> {
    let mut samples = Vec::new();
    loop {
        let next: Pin<Box<dyn Future<Output = _> + Send>> = if samples.is_empty() {
            Box::pin(async { Ok(audio.next().await) })
        } else {
            Box::pin(timeout(PAUSE, audio.next()))
        };
        match next.await {
            Ok(Some(heard)) if may() => samples.extend(heard.samples),
            Ok(Some(_)) => samples.clear(),
            Ok(None) | Err(_) if samples.len() >= SHORTEST => return Some(samples),
            Ok(None) => return None,
            Err(_) => samples.clear(),
        }
        if samples.len() >= LONGEST {
            return Some(samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_files_for_programs_that_understand_speech() {
        let samples = (0..48_000).flat_map(|at| [(at % 100) as i16; 2]).collect();
        let speech = Speech { user: 1.into(), samples };
        assert_eq!((speech.length(), speech.mono_16khz().len()), (Duration::from_secs(1), 16_000));
        assert_eq!(speech.mono_16khz()[..3], [1, 4, 7]);
        let wav = speech.wav();
        assert_eq!(wav.len(), 44 + 32_000);
        assert_eq!(
            (&wav[..4], &wav[36..40], u32::from_le_bytes(wav[24..28].try_into().unwrap())),
            (&b"RIFF"[..], &b"data"[..], 16_000)
        );
    }
}

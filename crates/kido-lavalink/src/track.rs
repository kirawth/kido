use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Something that can be played. From [`Lavalink::search`](crate::Lavalink::search).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Track {
    /// How the server knows it. It can be kept and played later. It may be different for the same track, so compare
    /// [`TrackInfo::identifier`] instead.
    pub encoded: String,
    /// What it is.
    pub info: TrackInfo,
    /// What plugins of the server add, such as the album.
    #[serde(default)]
    pub plugin_info: Value,
    /// Anything of your own, such as who asked for it. Set it with [`Track::with_data`].
    #[serde(default)]
    pub user_data: Value,
}

impl Track {
    /// Puts something of your own on it, such as who asked for it.
    #[must_use]
    pub fn with_data(mut self, data: impl Serialize) -> Self {
        self.user_data = serde_json::to_value(data).unwrap_or_default();
        self
    }

    /// What [`Track::with_data`] has put on it, if it is of this type.
    pub fn data<T: for<'a> Deserialize<'a>>(&self) -> Option<T> {
        T::deserialize(&self.user_data).ok()
    }
}

/// What a track is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct TrackInfo {
    /// Its name at the source.
    pub identifier: String,
    /// Whether it can jump to another point in time.
    pub is_seekable: bool,
    /// Who made it.
    pub author: String,
    /// How long it is. Nothing useful for live streams.
    #[serde(with = "millis")]
    pub length: Duration,
    /// Whether it is a live stream.
    pub is_stream: bool,
    /// Its title.
    pub title: String,
    /// Where it is on the web.
    #[serde(default)]
    pub uri: Option<String>,
    /// Address of a picture.
    #[serde(default)]
    pub artwork_url: Option<String>,
    /// Number of the recording that is the same everywhere.
    #[serde(default)]
    pub isrc: Option<String>,
    /// Where the server found it, such as `soundcloud`.
    #[serde(default)]
    pub source_name: String,
}

pub(crate) mod millis {
    use super::*;

    pub fn serialize<S: Serializer>(time: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(time.as_millis() as u64)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        // Live streams have the largest number of Java, and some sources say -1.
        Ok(Duration::from_millis(i64::deserialize(deserializer)?.max(0) as u64))
    }
}

/// What the server found. Empty if there was nothing.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Found {
    /// The tracks: one for an address, several for a search or a playlist.
    pub tracks: Vec<Track>,
    /// Name of the playlist, if it is one. Then you probably want to play all of them.
    pub playlist: Option<String>,
    /// The track of the playlist that the address points to.
    pub selected: Option<usize>,
}

/// The words of a song. From [`Player::lyrics`](crate::Player::lyrics).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Lyrics {
    /// Where the server found the song.
    #[serde(default)]
    pub source_name: String,
    /// Who has the words.
    #[serde(default)]
    pub provider: Option<String>,
    /// All of it.
    #[serde(default)]
    pub text: Option<String>,
    /// Each line with its time.
    #[serde(default)]
    pub lines: Vec<LyricsLine>,
}

impl fmt::Debug for Lyrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lyrics").field("provider", &self.provider).field("lines", &self.lines.len()).finish()
    }
}

/// A line of [`Lyrics`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct LyricsLine {
    /// When it is sung.
    #[serde(with = "millis", rename = "timestamp")]
    pub at: Duration,
    /// The words.
    #[serde(rename = "line")]
    pub text: String,
}

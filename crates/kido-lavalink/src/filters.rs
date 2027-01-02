use std::time::Duration;

use serde_json::{Map, Value, json};

/// Changes how a player sounds. For [`Player::set_filters`](crate::Player::set_filters).
///
/// ```
/// use kido_lavalink::Filters;
///
/// let strong_bass = Filters::new().equalizer([0.25, 0.2, 0.15, 0.1]);
/// let nightcore = Filters::new().speed(1.25).pitch(1.25);
/// # let _ = (strong_bass, nightcore);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters(pub(crate) Map<String, Value>);

impl Filters {
    /// Changes nothing.
    pub fn new() -> Self {
        Self::default()
    }

    fn set(mut self, name: &str, key: &str, value: impl Into<Value>) -> Self {
        let filter = self.0.entry(name).or_insert_with(|| json!({}));
        if let Some(filter) = filter.as_object_mut() {
            filter.insert(key.into(), value.into());
        }
        self
    }

    /// Makes up to 15 bands louder or quieter, from 25 Hz to 16 kHz. Each number goes from -0.25, which is silent, over 0
    /// to 1.
    pub fn equalizer(mut self, gains: impl IntoIterator<Item = f64>) -> Self {
        let bands = gains.into_iter().take(15).enumerate();
        self.0.insert("equalizer".into(), bands.map(|(band, gain)| json!({ "band": band, "gain": gain })).collect());
        self
    }

    /// Plays faster or slower without changing how high it sounds. 1 is normal.
    pub fn speed(self, speed: f64) -> Self {
        self.set("timescale", "speed", speed)
    }

    /// Makes everything sound higher or lower. 1 is normal.
    pub fn pitch(self, pitch: f64) -> Self {
        self.set("timescale", "pitch", pitch)
    }

    /// Lets the sound go around the head once in this time, which people call 8D.
    pub fn rotate(self, round: Duration) -> Self {
        self.set("rotation", "rotationHz", 1.0 / round.as_secs_f64().max(0.1))
    }

    /// Takes the voice out of songs, as far as that is possible. 1 takes out the most.
    pub fn karaoke(self, level: f64) -> Self {
        self.set("karaoke", "level", level).set("karaoke", "monoLevel", 1.0).set("karaoke", "filterBand", 220.0).set(
            "karaoke",
            "filterWidth",
            100.0,
        )
    }

    /// Lets the volume go up and down this many times in a second, by this share from 0 to 1.
    pub fn tremolo(self, frequency: f64, depth: f64) -> Self {
        self.set("tremolo", "frequency", frequency).set("tremolo", "depth", depth)
    }

    /// The same for how high it sounds.
    pub fn vibrato(self, frequency: f64, depth: f64) -> Self {
        self.set("vibrato", "frequency", frequency).set("vibrato", "depth", depth)
    }

    /// Takes out high sounds. The more above 1, the more of them.
    pub fn low_pass(self, smoothing: f64) -> Self {
        self.set("lowPass", "smoothing", smoothing)
    }

    /// Any filter as [Lavalink's documentation](https://lavalink.dev/api/rest#filters) describes it, also of plugins.
    pub fn raw(mut self, name: impl Into<String>, settings: Value) -> Self {
        self.0.insert(name.into(), settings);
        self
    }
}

//! Changes sound on its way: equalizer, speed, pitch and so on. Everything here works on 48 kHz stereo.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_4, TAU};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::source::RATE;

/// How loud [`Filters::even_loudness`] makes everything: -18 dB below the loudest possible, as an average.
const TARGET: f32 = 0.126;
/// Samples per side that are put together at once when sound is stretched, and how many of them overlap.
const SEQUENCE: usize = 1_920;
const OVERLAP: usize = 480;
/// How far to look for a place that fits.
const SEARCH: usize = 480;

/// Changes how everything in a call sounds. For [`Call::set_filters`](super::Call::set_filters).
///
/// ```
/// use std::time::Duration;
///
/// use kido_core::voice::Filters;
///
/// let strong_bass = Filters::new().bass(8.0);
/// let nightcore = Filters::new().speed(1.25).pitch(1.25);
/// let around_the_head = Filters::new().rotate(Duration::from_secs(8));
/// let own = Filters::new().band(200.0, -4.0).band(3_000.0, 3.0).even_loudness();
/// # let _ = (strong_bass, nightcore, around_the_head, own);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filters {
    bass: f32,
    treble: f32,
    /// Frequency and decibels.
    bands: Vec<(f32, f32)>,
    speed: f32,
    pitch: f32,
    rotation: Option<Duration>,
    even: bool,
}

impl Default for Filters {
    fn default() -> Self {
        Self { bass: 0.0, treble: 0.0, bands: Vec::new(), speed: 1.0, pitch: 1.0, rotation: None, even: false }
    }
}

/// Numbers from users may be anything.
fn within(value: f32, least: f32, most: f32, normal: f32) -> f32 {
    if value.is_nan() { normal } else { value.clamp(least, most) }
}

impl Filters {
    /// Changes nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes low sounds louder, or quieter with a number below 0. In decibels, from -24 to 24.
    pub fn bass(mut self, decibels: f32) -> Self {
        self.bass = within(decibels, -24.0, 24.0, 0.0);
        self
    }

    /// The same for high sounds.
    pub fn treble(mut self, decibels: f32) -> Self {
        self.treble = within(decibels, -24.0, 24.0, 0.0);
        self
    }

    /// Makes the sounds around a frequency louder or quieter. Several of them are an equalizer.
    pub fn band(mut self, hertz: f32, decibels: f32) -> Self {
        self.bands.push((within(hertz, 20.0, 20_000.0, 1_000.0), within(decibels, -24.0, 24.0, 0.0)));
        self
    }

    /// Plays faster or slower without changing how high it sounds, from 0.25 to 4.
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = within(speed, 0.25, 4.0, 1.0);
        self
    }

    /// Makes everything sound higher or lower without changing how long it takes, from 0.25 to 4. An octave up is 2.
    pub fn pitch(mut self, pitch: f32) -> Self {
        self.pitch = within(pitch, 0.25, 4.0, 1.0);
        self
    }

    /// Lets the sound go around the head once in this time, which people call 8D.
    pub fn rotate(mut self, round: Duration) -> Self {
        self.rotation = Some(round.max(Duration::from_millis(100)));
        self
    }

    /// Makes quiet songs louder and loud ones quieter.
    pub fn even_loudness(mut self) -> Self {
        self.even = true;
        self
    }

    /// Whether sound stays as it is.
    pub(super) fn is_neutral(&self) -> bool {
        *self == Self::default()
    }
}

/// Applies [`Filters`] to one track.
pub(super) struct Chain {
    pub filters: Filters,
    /// One after the other, for the left and the right side.
    equalizer: Vec<(Curve, [Memory; 2])>,
    resampler: Option<Resampler>,
    stretcher: Option<Stretcher>,
    angle: f32,
    level: Level,
}

impl Chain {
    pub fn new(filters: &Filters) -> Self {
        let Filters { bass, treble, bands, speed, pitch, .. } = filters;
        let mut curves = Vec::new();
        if *bass != 0.0 {
            curves.push(Curve::shelf(120.0, *bass, true));
        }
        if *treble != 0.0 {
            curves.push(Curve::shelf(6_000.0, *treble, false));
        }
        curves.extend(bands.iter().map(|&(hertz, decibels)| Curve::peak(hertz, decibels)));
        // Sound that is read faster is higher and shorter. Then only the length has to be corrected.
        let tempo = speed / pitch;
        Self {
            equalizer: curves.into_iter().map(|curve| (curve, Default::default())).collect(),
            resampler: (*pitch != 1.0).then(|| Resampler { step: (*pitch).into(), at: 0.0, last: [0.0; 2] }),
            stretcher: ((tempo - 1.0).abs() > 0.001).then(|| Stretcher::new(tempo.into())),
            angle: 0.0,
            level: Level::default(),
            filters: filters.clone(),
        }
    }

    pub fn process(&mut self, mut samples: Vec<f32>, out: &mut VecDeque<f32>) {
        for (curve, memories) in &mut self.equalizer {
            for pair in samples.as_chunks_mut::<2>().0 {
                for (sample, memory) in pair.iter_mut().zip(memories.iter_mut()) {
                    *sample = curve.apply(*sample, memory);
                }
            }
        }
        if let Some(resampler) = &mut self.resampler {
            samples = resampler.process(&samples);
        }
        if let Some(stretcher) = &mut self.stretcher {
            samples = stretcher.process(&samples);
        }
        if let Some(round) = self.filters.rotation {
            let step = TAU / (round.as_secs_f32() * RATE as f32);
            for [left, right] in samples.as_chunks_mut::<2>().0 {
                // At 0 it is all left, at a quarter of a round all right. Both ends stay a little audible.
                let place = (self.angle.sin() * 0.9 + 1.0) * FRAC_PI_4;
                let middle = (*left + *right) * 0.5 * std::f32::consts::SQRT_2;
                (*left, *right) = (middle * place.cos(), middle * place.sin());
                self.angle = (self.angle + step) % TAU;
            }
        }
        if self.filters.even {
            self.level.process(&mut samples);
        }
        out.extend(samples);
    }

    /// Hands over what was held back at the end of the sound.
    pub fn finish(&mut self, out: &mut VecDeque<f32>) {
        if let Some(stretcher) = &mut self.stretcher {
            // A little silence pushes it out.
            let silence = [0.0; (SEQUENCE + SEARCH) * 2];
            out.extend(stretcher.process(&silence));
        }
    }
}

/// A filter with two poles and two zeros, after the cookbook of Robert Bristow-Johnson.
struct Curve {
    b: [f32; 3],
    a: [f32; 2],
}

/// The last values of one side.
#[derive(Clone, Copy, Default)]
struct Memory([f32; 2]);

impl Curve {
    fn new(b: [f32; 3], [a0, a1, a2]: [f32; 3]) -> Self {
        Self { b: b.map(|b| b / a0), a: [a1 / a0, a2 / a0] }
    }

    fn peak(hertz: f32, decibels: f32) -> Self {
        let gain = 10f32.powf(decibels / 40.0);
        let (sin, cos) = (TAU * hertz / RATE as f32).sin_cos();
        // About an octave wide.
        let alpha = sin / (2.0 * 1.4);
        Self::new(
            [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
            [1.0 + alpha / gain, -2.0 * cos, 1.0 - alpha / gain],
        )
    }

    fn shelf(hertz: f32, decibels: f32, is_low: bool) -> Self {
        let gain = 10f32.powf(decibels / 40.0);
        let (sin, cos) = (TAU * hertz / RATE as f32).sin_cos();
        let slope = 2.0 * gain.sqrt() * sin / std::f32::consts::SQRT_2;
        // The one for high sounds is the mirror image.
        let side = if is_low { 1.0 } else { -1.0 };
        let (up, down) = (gain + 1.0, gain - 1.0);
        Self::new(
            [
                gain * (up - side * down * cos + slope),
                side * 2.0 * gain * (down - side * up * cos),
                gain * (up - side * down * cos - slope),
            ],
            [up + side * down * cos + slope, side * -2.0 * (down + side * up * cos), up + side * down * cos - slope],
        )
    }

    fn apply(&self, sample: f32, Memory([one, two]): &mut Memory) -> f32 {
        let ([b0, b1, b2], [a1, a2]) = (self.b, self.a);
        let out = b0 * sample + *one;
        *one = b1 * sample - a1 * out + *two;
        *two = b2 * sample - a2 * out;
        out
    }
}

/// Reads sound faster or slower, which makes it higher or lower.
struct Resampler {
    step: f64,
    /// Where the next sample is, between `last` at 0 and the first new one at 1.
    at: f64,
    last: [f32; 2],
}

impl Resampler {
    fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity((samples.len() as f64 / self.step) as usize + 4);
        for &next in samples.as_chunks::<2>().0 {
            while self.at < 1.0 {
                let share = self.at as f32;
                out.extend(self.last.iter().zip(next).map(|(last, next)| last + (next - last) * share));
                self.at += self.step;
            }
            self.at -= 1.0;
            self.last = next;
        }
        out
    }
}

/// Makes sound shorter or longer: takes pieces out of it and joins them where they look alike.
struct Stretcher {
    tempo: f64,
    input: Vec<f32>,
    /// The end of the last piece, which goes over into the next.
    tail: Vec<f32>,
    /// What is left of a sample that cannot be split.
    rest: f64,
}

impl Stretcher {
    fn new(tempo: f64) -> Self {
        Self { tempo, input: Vec::new(), tail: Vec::new(), rest: 0.0 }
    }

    fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        self.input.extend_from_slice(samples);
        let advance = (SEQUENCE - OVERLAP) as f64 * self.tempo;
        let needed = (SEQUENCE + SEARCH).max(advance as usize + 1) * 2;
        let mut out = Vec::new();
        while self.input.len() >= needed {
            let start = if self.tail.is_empty() { 0 } else { self.fitting_place() * 2 };
            let piece = self.input.get(start..start + SEQUENCE * 2).unwrap_or_default();
            let (body, tail) = piece.split_at_checked((SEQUENCE - OVERLAP) * 2).unwrap_or_default();
            for (number, (pair, old)) in body
                .as_chunks::<2>()
                .0
                .iter()
                .zip(self.tail.as_chunks::<2>().0.iter().map(Some).chain(std::iter::repeat(None)))
                .enumerate()
            {
                match old {
                    Some(old) => {
                        let share = number as f32 / OVERLAP as f32;
                        out.extend(pair.iter().zip(old).map(|(new, old)| old + (new - old) * share));
                    }
                    None => out.extend_from_slice(pair),
                }
            }
            self.tail = tail.to_vec();
            self.rest += advance;
            let whole = self.rest as usize;
            self.rest -= whole as f64;
            self.input.drain(..whole * 2);
        }
        out
    }

    /// Where the input looks most like the end of the last piece.
    fn fitting_place(&self) -> usize {
        // Every fourth sample of one side is enough to find it, first roughly and then exactly.
        let likeness = |place: usize| {
            let input = self.input.get(place * 2..).unwrap_or_default();
            let (mut product, mut power) = (0.0, 1e-6);
            for (old, new) in self.tail.iter().step_by(8).zip(input.iter().step_by(8)) {
                product += old * new;
                power += new * new;
            }
            product / f32::sqrt(power)
        };
        let best = |places: &mut dyn Iterator<Item = usize>| {
            places
                .map(|place| (likeness(place), place))
                .max_by(|one, two| one.0.total_cmp(&two.0))
                .map_or(0, |best| best.1)
        };
        let rough = best(&mut (0..SEARCH).step_by(8));
        best(&mut (rough.saturating_sub(7)..(rough + 8).min(SEARCH)))
    }
}

/// Follows how loud a track is, and corrects it slowly.
#[derive(Default)]
struct Level {
    /// The average of the last seconds.
    power: Option<f32>,
    gain: Option<f32>,
}

impl Level {
    fn process(&mut self, samples: &mut [f32]) {
        let count = samples.len().max(1) as f32;
        let now = samples.iter().map(|sample| sample * sample).sum::<f32>() / count;
        // Silence says nothing about how loud a song is.
        if now > 1e-6 {
            // After about three seconds, two thirds are new.
            let share = count / (RATE as f32 * 2.0 * 3.0);
            self.power = Some(self.power.map_or(now, |power| power + (now - power) * share.min(1.0)));
        }
        let wanted = self.power.map_or(1.0, |power| (TARGET / power.sqrt()).clamp(0.2, 5.0));
        let before = self.gain.replace(wanted).unwrap_or(wanted);
        for (number, sample) in samples.iter_mut().enumerate() {
            *sample *= before + (wanted - before) * number as f32 / count;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE as usize;

    fn tone(hertz: f32, loudness: f32) -> Vec<f32> {
        (0..SECOND * 2).flat_map(|at| [(at as f32 * hertz * TAU / RATE as f32).sin() * loudness; 2]).collect()
    }

    /// Two seconds through the filters, in pieces of 20 ms. Only the middle is kept, where they have settled.
    fn apply(filters: &Filters, samples: &[f32]) -> (usize, Vec<f32>) {
        let (mut chain, mut out) = (Chain::new(filters), VecDeque::new());
        samples.chunks(1_920).for_each(|piece| chain.process(piece.to_vec(), &mut out));
        chain.finish(&mut out);
        let length = out.len() / 2;
        (length, out.into_iter().skip(length / 2 * 2).take(length / 4 * 2).collect())
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// How often the left side goes up through zero in a second.
    fn hertz(samples: &[f32]) -> f32 {
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let ups = left.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count();
        ups as f32 * RATE as f32 / left.len() as f32
    }

    #[test]
    fn the_equalizer_only_changes_what_it_should() {
        let change = |filters: Filters, hertz: f32| {
            let sound = tone(hertz, 0.1);
            20.0 * (loudness(&apply(&filters, &sound).1) / loudness(&sound)).log10()
        };
        let near = |change: f32, expected: f32| assert!((change - expected).abs() < 0.6, "{change} is not {expected}");
        near(change(Filters::new().bass(8.0), 30.0), 8.0);
        near(change(Filters::new().bass(8.0), 3_000.0), 0.0);
        near(change(Filters::new().treble(-8.0), 15_000.0), -8.0);
        near(change(Filters::new().treble(-8.0), 200.0), 0.0);
        near(change(Filters::new().band(1_000.0, 6.0), 1_000.0), 6.0);
        near(change(Filters::new().band(1_000.0, 6.0), 100.0), 0.0);
    }

    #[test]
    fn speed_and_pitch_do_not_change_each_other() {
        let sound = tone(440.0, 0.5);
        for (speed, pitch) in [(1.25, 1.0), (0.8, 1.0), (1.0, 1.5), (1.0, 0.7), (1.25, 1.25), (3.0, 1.0), (0.5, 2.0)] {
            let (length, out) = apply(&Filters::new().speed(speed).pitch(pitch), &sound);
            let expected = sound.len() as f32 / 2.0 / speed;
            // What is held back at the end is a few hundredths of a second.
            assert!(
                (length as f32 - expected).abs() < 6_000.0,
                "speed {speed}, pitch {pitch}: {length}, not {expected}"
            );
            let heard = hertz(&out);
            assert!((heard - 440.0 * pitch).abs() < 6.0, "speed {speed}, pitch {pitch}: {heard} Hz");
            assert!((loudness(&out) - loudness(&sound)).abs() < 0.03, "speed {speed}, pitch {pitch}");
        }
    }

    #[test]
    fn goes_around_the_head() {
        let (mut chain, mut out) = (Chain::new(&Filters::new().rotate(Duration::from_secs(2))), VecDeque::new());
        chain.process(tone(440.0, 0.5), &mut out);
        let out: Vec<f32> = out.into();
        let side = |second: f32, side: usize| {
            let start = (second * RATE as f32) as usize * 2;
            loudness(&out[start + side..start + 4_800].iter().step_by(2).copied().collect::<Vec<_>>())
        };
        assert!(side(0.5, 1) > side(0.5, 0) * 5.0);
        assert!(side(1.5, 0) > side(1.5, 1) * 5.0);
    }

    #[test]
    fn makes_everything_about_as_loud() {
        for loud in [0.05, 0.9] {
            let (_, out) = apply(&Filters::new().even_loudness(), &tone(440.0, loud));
            assert!((loudness(&out) - TARGET).abs() < 0.02, "{loud} became {}", loudness(&out));
        }
        let (_, silence) = apply(&Filters::new().even_loudness(), &vec![0.0; SECOND * 2]);
        assert!(silence.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn takes_any_number() {
        let odd = Filters::new().bass(f32::NAN).speed(f32::INFINITY).pitch(-1.0).band(0.0, 900.0);
        let (_, out) = apply(&odd.rotate(Duration::ZERO).even_loudness(), &tone(440.0, 1.0));
        assert!(out.iter().all(|sample| sample.is_finite()));
    }
}

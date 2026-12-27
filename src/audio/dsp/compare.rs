//! The sound without the equalizer and the enhancer, as loud as with
//! them: the louder of two sounds seems the better one, and the enhancer
//! moves the loudness from -1.2 dB (loud metal) to +3.8 (quiet music), so
//! its switch alone compares the loudness. The sound before the two stages
//! waits here as long as the enhancer holds its own; the loudness of both
//! is measured the same way (BS.1770's weighting, the mean of the last
//! seconds), and the unprocessed one is played at their ratio.
use std::collections::VecDeque;

use super::biquad::Biquad;
use super::loudness::{channel_weights, k_weighting};

/// The time constant of the loudness compared, in seconds: longer than a
/// bar, so the unprocessed sound keeps its own dynamics.
const LOUDNESS_S: f64 = 3.0;
/// The time constant of the change from one to the other.
const CHANGE_S: f64 = 0.02;
/// The most the unprocessed sound is raised or lowered: 24 dB (the
/// enhancer raises a quiet passage by up to about 18).
const MOST: f64 = 16.0;

/// The weighted energy of a sound, a mean that forgets.
struct Loudness {
    weights: Vec<f32>,
    filters: Vec<[Biquad; 2]>,
    energy: f64,
}

impl Loudness {
    fn new(rate: u32, channels: usize) -> Loudness {
        let (pre, rlb) = k_weighting(rate);
        Loudness {
            weights: channel_weights(channels),
            filters: (0..channels)
                .map(|_| [Biquad::new(pre), Biquad::new(rlb)])
                .collect(),
            energy: 0.0,
        }
    }

    fn feed(&mut self, frame: impl Iterator<Item = f32>, forget: f64) {
        let mut now = 0.0;
        for ((x, [pre, rlb]), w) in frame.zip(&mut self.filters).zip(&self.weights) {
            let y = f64::from(rlb.run(pre.run(x)));
            now += f64::from(*w) * y * y;
        }
        self.energy += (now - self.energy) * forget;
    }
}

pub struct Compare {
    rate: u32,
    channels: usize,
    delay: usize,
    on: bool,
    /// How much of the unprocessed sound is heard, 0 to 1.
    mix: f64,
    /// The gain it is as loud with.
    level: f64,
    change: f64,
    forget: f64,
    /// The unprocessed sound waiting for the processed one.
    waiting: VecDeque<f32>,
    dry: Loudness,
    wet: Loudness,
}

impl Compare {
    /// `delay`: the frames the processed sound is late by.
    pub fn new(rate: u32, channels: usize, delay: usize) -> Compare {
        let k = |seconds: f64| 1.0 - (-1.0 / (f64::from(rate) * seconds)).exp();
        let mut waiting = VecDeque::with_capacity((delay + rate as usize / 10) * channels);
        waiting.resize(delay * channels, 0.0);
        Compare {
            rate,
            channels,
            delay,
            on: false,
            mix: 0.0,
            level: 1.0,
            change: k(CHANGE_S),
            forget: k(LOUDNESS_S),
            waiting,
            dry: Loudness::new(rate, channels),
            wet: Loudness::new(rate, channels),
        }
    }

    pub fn set(&mut self, on: bool) {
        self.on = on;
    }

    /// The unprocessed sound is heard, or is still fading.
    pub fn active(&self) -> bool {
        self.on || self.mix > 0.0
    }

    /// The sound held dropped (another track, a seek); which of the two is
    /// heard, and how loud, stays.
    pub fn reset(&mut self) {
        let (on, mix, level) = (self.on, self.mix, self.level);
        *self = Compare::new(self.rate, self.channels, self.delay);
        (self.on, self.mix, self.level) = (on, mix, level);
    }

    /// The sound about to be processed.
    pub fn before(&mut self, samples: &[f32]) {
        self.waiting.extend(samples);
    }

    /// The same frames processed, replaced by the unprocessed ones while
    /// those are heard; `processing`: the two differ.
    pub fn after(&mut self, samples: &mut [f32], processing: bool) {
        if !processing {
            self.dry.energy = 0.0;
            self.wet.energy = 0.0;
        }
        let to = if self.on { 1.0 } else { 0.0 };
        for frame in samples.chunks_exact_mut(self.channels) {
            if processing {
                let dry = self.waiting.iter().copied().take(self.channels);
                self.dry.feed(dry, self.forget);
                self.wet.feed(frame.iter().copied(), self.forget);
            }
            let level = if self.dry.energy > 1e-9 && self.wet.energy > 1e-9 {
                (self.wet.energy / self.dry.energy)
                    .sqrt()
                    .clamp(1.0 / MOST, MOST)
            } else {
                1.0
            };
            self.level += (level - self.level) * self.change;
            if (self.mix - to).abs() > 1e-5 {
                self.mix += (to - self.mix) * self.change;
            } else {
                self.mix = to;
            }
            for x in frame {
                let dry = self.waiting.pop_front().unwrap_or(0.0);
                if self.mix > 0.0 {
                    let dry = f64::from(dry) * self.level;
                    *x = (f64::from(*x) + self.mix * (dry - f64::from(*x))) as f32;
                }
            }
        }
    }
}

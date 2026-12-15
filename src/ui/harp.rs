//! Harp: a string per band of the analyzer across the display, the bass
//! on the left, each held at both ends between a soundboard rising to
//! the right and a curved neck, so the bass strings are long and the
//! treble ones short. A string is plucked when its band rises sharply
//! over its recent mean (a note starting, not a level held), at a place
//! of its own, and rings as a string does: its first three modes, each
//! as the pluck's place excites it, the long strings slower and ringing
//! longer; a band held loud keeps its string shimmering. A spark marks
//! where it was plucked and travels to both ends. The soundboard
//! carries a pulse from bass to treble on a beat.
//! Paused, all stands; stopped, the strings ring out and the harp goes.
//!
//! While the tempo is sure (`BeatInfo::locked`) the pulse comes on the
//! beats of the bar (`BeatInfo::hit`) and crosses the soundboard in one
//! beat, by the phase, reaching the treble as the next beat comes.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, vec2};

use crate::audio::analysis::onset::ONSET_FROM;
use crate::audio::analysis::{BeatInfo, Pulse};
use super::scene::{Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use super::draw::{Rng, ellipse, glow, ribbon};
use crate::palette;
use crate::settings::Visual;

/// A string every `PITCH` points, `FEWEST` to `MOST` of them.
const PITCH: f32 = 20.0;
const FEWEST: usize = 10;
const MOST: usize = 32;
/// A string swings `HZ_LONG` times a second on the bass to `HZ_SHORT`
/// on the treble and rings out in `RING_LONG` to `RING_SHORT` seconds.
const HZ_LONG: f32 = 2.6;
const HZ_SHORT: f32 = 8.0;
const RING_LONG: f32 = 0.78;
const RING_SHORT: f32 = 0.29;
/// A pluck at full strength swings `SWING` spacings; a band held at full
/// level shimmers `SHIMMER` of that.
const SWING: f32 = 0.32;
const SHIMMER: f32 = 0.15;
/// The modes rung.
const MODES: usize = 3;
/// A spark fades in `SPARK_S`.
const SPARK_S: f32 = 0.32;
const SWEEP_S: f32 = 0.46;
/// Points along a string.
const SEGMENTS: usize = 28;
/// Under this a string is still.
const STILL: f32 = 0.01;

#[derive(Clone, Copy, Default)]
struct Wire {
    /// The band's level now (over `ONSET_FROM`, 0–1).
    level: f32,
    /// Seconds since the last pluck, its place along the string (0: the
    /// soundboard) and the swing left of it.
    age: f32,
    at: f32,
    swing: f32,
    spark: f32,
}

pub struct Harp {
    wires: Vec<Wire>,
    /// The notes started in each band since the frame before, set by
    /// the visualizer before each feed (`Analysis::starts`).
    pub starts: Vec<f32>,
    /// The beat heard, and the tempo and the beats of the bar, set by the
    /// visualizer before each feed (`Analysis::pulse`, `Analysis::rhythm`).
    pub beat: Pulse,
    pub rhythm: BeatInfo,
    sweep: f32,
    pulse: f32,
    rng: Rng,
    /// Something was heard since the strings last went still.
    shown: bool,
}

impl Default for Harp {
    fn default() -> Self {
        Self::new()
    }
}

impl Harp {
    pub fn new() -> Harp {
        Harp {
            wires: Vec::new(),
            starts: Vec::new(),
            beat: Pulse::default(),
            rhythm: BeatInfo::default(),
            sweep: 0.0,
            pulse: 0.0,
            rng: Rng::default(),
            shown: false,
        }
    }

    /// How many strings a display `width` points wide holds: the bands of
    /// the levels fed.
    pub fn strings(width: f32) -> usize {
        ((width / PITCH) as usize).clamp(FEWEST, MOST)
    }

    /// Moves on with `heard`: the levels heard now (one a string) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the strings ring out for
    /// `dt` seconds. `width` is the display's.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
        let n = Self::strings(width);
        if self.wires.len() != n {
            self.wires = vec![Wire::default(); n];
        }
        let (levels, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.shown = true;
                (Some(levels), seconds)
            }
            None if self.shown => (None, dt),
            None => return,
        };
        let mut plucks = std::mem::take(&mut self.starts);
        plucks.resize(n, 0.0);
        let r = self.rhythm;
        if r.locked && levels.is_some() {
            self.sweep = r.phase;
            if let Some(strength) = r.hit {
                self.pulse = strength;
            }
        } else {
            self.sweep += seconds / SWEEP_S;
            if let Some(strength) = self.beat.struck {
                self.sweep = 0.0;
                self.pulse = strength;
            }
        }
        for (k, &strength) in plucks.iter().enumerate() {
            let place = k as f32 / (n - 1) as f32;
            let w = &mut self.wires[k];
            w.age += seconds;
            w.swing *= (-seconds / lerp(RING_LONG, RING_SHORT, place)).exp();
            w.spark *= (-seconds / 0.19).exp();
            let raw = levels.and_then(|l| l.get(k)).copied().unwrap_or(0.0);
            w.level = ((raw - ONSET_FROM) / (1.0 - ONSET_FROM)).clamp(0.0, 1.0);
            // A broad attack has one bright centre. The strings either
            // side resonate more softly, leaving room between the sparks.
            if strength > 0.0 {
                let strongest = (k == 0 || plucks[k - 1] < strength)
                    && (k + 1 == n || plucks[k + 1] <= strength);
                let gain = if strongest { strength } else { strength * 0.32 };
                w.swing = w.swing.max(gain);
                w.age = 0.0;
                w.at = self.rng.between(0.2, 0.8);
                w.spark = gain;
            }
        }
        if levels.is_none() && self.wires.iter().all(|w| w.swing < STILL && w.spark < STILL) {
            *self = Harp::new();
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.shown
    }

    /// How far string `k` stands off its rest at `s` along it (0: the
    /// soundboard, 1: the neck), in spacings: its modes as its last pluck
    /// excited them, ringing; the shimmer of a band held loud.
    fn offset(&self, k: usize, s: f32) -> f32 {
        let w = &self.wires[k];
        let place = k as f32 / (self.wires.len() - 1).max(1) as f32;
        let hz = lerp(HZ_LONG, HZ_SHORT, place);
        let at = if w.at == 0.0 { 0.5 } else { w.at };
        let excite = |m: f32| (m * PI * at).sin() / (m * m);
        let norm = (1..=MODES)
            .map(|m| excite(m as f32) * (m as f32 * PI * at).sin())
            .sum::<f32>()
            .max(0.2);
        let shape: f32 = (1..=MODES)
            .map(|m| {
                let m = m as f32;
                excite(m) * (m * PI * s).sin() * (TAU * m * hz * w.age).cos()
            })
            .sum::<f32>()
            / norm;
        let amount = w.swing + SHIMMER * w.level * w.level;
        SWING * amount * shape
    }

    /// A glint runs up to the neck and down to the soundboard.
    fn pulses(w: &Wire) -> [f32; 2] {
        let travel = (w.age / SPARK_S).min(1.0);
        [w.at * (1.0 - travel), w.at + (1.0 - w.at) * travel]
    }

    fn sweep_at(&self, place: f32) -> f32 {
        self.pulse * (1.0 - ((self.sweep - place) / 0.18).abs()).max(0.0).powi(2)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let n = self.wires.len();
        if !self.shown || n < 2 || rect.width() < 32.0 || rect.height() < 24.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Harp);
        let dark = colours.is_dark();
        let size = rect.size();
        let scale = (size.y / 86.0).sqrt().clamp(0.6, 1.4);
        let spacing = (size.x / n as f32).min(size.y * 0.35);
        let point = |x, y| rect.min + size * vec2(x, y);
        // The strings fan out from a double-curved neck. The ends
        // stay on their pegs even while the soundboard lights up.
        let foot = |t: f32| point(0.027 + 0.946 * t, 0.92 - 0.18 * t * t);
        let head = |t: f32| point(0.083 + 0.864 * t,
            0.10 + 0.30 * t + 0.075 * (TAU * t - 0.7).sin());
        let mut mesh = Mesh::default();

        // Warm metal, a fine edge and a pulse travelling along the lower rail.
        for bottom in [false, true] {
            let path: Vec<Pos2> = (0..=96).map(|i| {
                let t = i as f32 / 96.0;
                if bottom { foot(t) } else { head(t) }
            }).collect();
            let metal = |i: usize, _: Pos2| {
                let t = i as f32 / 96.0;
                let lit = if bottom { self.sweep_at(t) } else { 0.0 };
                colours.at(0.5 + 0.5 * lit, t).lerp_to_gamma(colours.peak(t), 0.6 * lit)
            };
            ribbon(&mut mesh, &path, |_| 2.2 * scale, |i, p| metal(i, p).gamma_multiply(0.52), false);
            ribbon(&mut mesh, &path, |_| 0.55 * scale, metal, false);
            if bottom {
                ribbon(&mut mesh, &path, |_| 10.0 * scale, |i, _| {
                    let t = i as f32 / 96.0;
                    glow(colours.at(1.0, t), self.sweep_at(t) * 0.68, dark)
                }, true);
            }
        }
        let pillar: Vec<_> = (0..=24).map(|i| {
            let t = i as f32 / 24.0;
            let left = foot(0.0).lerp(point(0.003, 0.17), t);
            let right = point(0.003, 0.17).lerp(head(0.0), t);
            left.lerp(right, t)
        }).collect();
        let bronze = colours.at(0.65, 0.13);
        ribbon(&mut mesh, &pillar, |_| 2.2 * scale, |_, _| bronze.gamma_multiply(0.65), false);
        ribbon(&mut mesh, &pillar, |_| 0.5 * scale, |_, _| bronze, false);
        for (p, place) in [(head(0.0), 0.0), (foot(0.0), 0.0), (head(1.0), 1.0), (foot(1.0), 1.0)] {
            ellipse(&mut mesh, p, vec2(5.5, 5.5) * scale, colours.at(1.0, place));
            ellipse(&mut mesh, p, vec2(2.6, 2.6) * scale, colours.peak(place));
        }

        for (k, w) in self.wires.iter().enumerate() {
            let place = (k as f32 + 0.5) / n as f32;
            let (a, b) = (foot(place), head(place));
            let hit = self.sweep_at(place);
            let ringing = (w.swing + 0.38 * w.level * w.level + 0.32 * hit).min(1.0);
            let peak = colours.peak(place);
            let tint = colours.at(0.6 + 0.4 * ringing, place);
            let at = |s: f32| a + (b - a) * s + vec2(self.offset(k, s) * spacing, 0.0);
            let points: Vec<_> = (0..=SEGMENTS).map(|i| at(i as f32 / SEGMENTS as f32)).collect();
            let sparks = Self::pulses(w);
            let light = |i: usize| {
                let s = i as f32 / SEGMENTS as f32;
                let distance = (sparks[0] - s).abs().min((sparks[1] - s).abs());
                (1.0 - 4.0 * distance).max(0.0) * w.spark
            };
            // A soft halo around a fine core. The strongest part travels
            // along the vibrating string.
            ribbon(&mut mesh, &points, |i| scale * (3.0 + 5.0 * ringing + 4.0 * light(i)),
                |i, _| glow(tint, 0.33 * ringing * ringing + 0.56 * light(i), dark), true);
            ribbon(&mut mesh, &points, |_| scale * (0.32 + 0.44 * ringing),
                |i, _| tint.lerp_to_gamma(peak, (0.38 * ringing + light(i)).min(1.0))
                    .gamma_multiply(0.44 + 0.56 * ringing), false);
            for end in [a, b] {
                ellipse(&mut mesh, end, vec2(3.0, 3.0) * scale, peak.gamma_multiply(0.6 + 0.4 * ringing));
            }
            ellipse(&mut mesh, a, vec2(10.0, 7.0) * scale, glow(tint, 0.48 * ringing + hit, dark));
            if w.spark > 0.05 {
                for s in sparks {
                    glint(&mut mesh, at(s), scale, w.spark, tint, peak, dark);
                }
            }
        }
        painter.add(mesh);
    }
}

fn glint(mesh: &mut Mesh, p: Pos2, scale: f32, power: f32, tint: Color32, peak: Color32, dark: bool) {
    let r = scale * power.sqrt();
    ellipse(mesh, p, vec2(12.0, 10.0) * r, glow(tint, 0.7 * power, dark));
    ellipse(mesh, p, vec2(10.0, 1.6) * r, glow(peak, power, dark));
    ellipse(mesh, p, vec2(3.4, 3.4) * r, peak.gamma_multiply(power.sqrt()));
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Scene for Harp {
    fn needs(&self, size: egui::Vec2) -> Needs {
        let _ = size;
        Needs {
            onsets: Some(OnsetLayout::bands(Harp::strings(size.x))),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        let strings = Harp::strings(size.x);
        self.beat = sound.pulse();
        self.rhythm = sound.rhythm();
        self.starts = sound.starts(strings);
        let levels = sound.levels_heard(strings);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Harp::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Harp::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Harp> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (beat, starts) = self.driver.hear(levels, seconds, heard.map_or(Harp::strings(width), |h| h.0.len()));
                    self.scene.beat = beat;
                    self.scene.starts = starts;
                }
            }
            self.scene.feed(heard, dt, width);
        }
    }


    const WIDTH: f32 = 400.0;

    fn quiet() -> Vec<f32> {
        vec![0.4; Harp::strings(WIDTH)]
    }

    #[test]
    fn a_band_rising_plucks_its_string_once() {
        let mut h = Driven::new(Harp::new());
        for _ in 0..30 {
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        }
        assert!(h.wires.iter().all(|w| w.swing < STILL));
        let mut note = quiet();
        note[5] = 0.9;
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert!(h.wires[5].swing > 0.4);
        assert!(
            h.wires
                .iter()
                .enumerate()
                .all(|(k, w)| k == 5 || w.swing < STILL)
        );
        // Held: not plucked again, it rings out.
        let first = h.wires[5].swing;
        for _ in 0..50 {
            h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        }
        assert!(h.wires[5].swing < first * 0.6, "{}", h.wires[5].swing);
        // Paused: all stands.
        let age = h.wires[5].age;
        h.feed(Some((&note, 0.0)), 0.5, WIDTH);
        assert_eq!(h.wires[5].age, age);
    }

    #[test]
    fn a_string_is_held_at_both_ends_and_swings_between() {
        let mut h = Driven::new(Harp::new());
        let mut note = quiet();
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        note[0] = 1.0;
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert_eq!(h.wires[0].age, 0.0);
        // As plucked: out the most at the pluck's place.
        let w = h.wires[0];
        let full = SWING * (w.swing + SHIMMER * w.level * w.level);
        assert!((h.offset(0, w.at) - full).abs() < 1e-3);
        for s in [0.0, 1.0] {
            assert!(h.offset(0, s).abs() < 1e-4);
        }
        // Half a swing later it is on the other side.
        h.feed(Some((&note, 0.5 / HZ_LONG)), 0.0, WIDTH);
        assert!(h.offset(0, 0.5) < 0.0, "{}", h.offset(0, 0.5));
    }

    #[test]
    fn a_pluck_splits_along_the_string_and_a_beat_lights_the_bridge_in_order() {
        let mut h = Driven::new(Harp::new());
        h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        let mut note = quiet();
        note[..3].fill(1.0);
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        let at = h.wires[0].at;
        assert_eq!(Harp::pulses(&h.wires[0]), [at, at]);
        assert!(h.sweep_at(0.0) > 0.0 && h.sweep_at(0.5) == 0.0);
        h.feed(Some((&note, SWEEP_S / 2.0)), 0.02, WIDTH);
        let [lo, hi] = Harp::pulses(&h.wires[0]);
        assert!(lo < at && hi > at);
        assert!(h.sweep_at(0.0) == 0.0 && h.sweep_at(0.5) > 0.0);
        h.feed(Some((&note, SWEEP_S / 2.0)), 0.02, WIDTH);
        assert_eq!(Harp::pulses(&h.wires[0]), [0.0, 1.0]);
        assert!(h.sweep_at(1.0) > 0.0);
    }

    #[test]
    fn the_bridge_is_lit_on_the_beats_of_the_bar_and_crosses_in_a_beat() {
        let mut h = Harp::new();
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..100usize {
            let struck = frame % 25 == 0;
            let rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.4 + 0.1 * (frame / 25) as f32),
                ..BeatInfo::default()
            };
            h.rhythm = rhythm;
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
            assert_eq!(h.sweep, rhythm.phase);
            if struck {
                assert_eq!(h.pulse, rhythm.hit.unwrap());
                assert!(h.sweep_at(0.0) > 0.0 && h.sweep_at(0.5) == 0.0);
            }
            if frame % 25 == 24 {
                assert!(h.sweep_at(1.0) > 0.0 && h.sweep_at(0.5) == 0.0, "{frame}");
            }
        }
    }

    #[test]
    fn stopped_the_strings_ring_out_and_the_harp_goes() {
        let mut h = Harp::new();
        let mut note = quiet();
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        note.fill(1.0);
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert!(h.active());
        for _ in 0..200 {
            h.feed(None, 0.05, WIDTH);
        }
        assert!(!h.active());
    }
}

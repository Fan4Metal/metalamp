//! The waveform (`Visual::Waveform`): the sound rolling in from the right
//! in columns of `COLUMN_S` as a body of light turned about the middle
//! line, in three layers of their own colours, the bass outside, the
//! middle and the treble within, each as wide as its band's peak in the
//! column (the bands split by two-pole filters as the samples come), in a
//! faint haze of the whole sound's peak. Threads of light wind along each
//! layer, those in front bright and those behind dim, so the body is seen
//! to turn, faster the louder. A beat (the analysis's, `Pulse::struck`)
//! lights its column up and leaves a ring about the body, which widens as
//! it rolls away; the body narrows into the distance on the left and
//! fades. Scaled to the loudest column in sight (at most `GAIN` times), so
//! a quiet track fills the display too. Paused, it stands; stopped,
//! silence rolls in until it is empty.

use std::collections::VecDeque;

use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use crate::palette;
use super::draw::{columns, ellipse, glow, ribbon, smoothed};
use super::scene::{Scene, Sound};
use crate::settings::Visual;

/// The time of a column, and its width in points.
pub const COLUMN_S: f32 = 0.02;
pub const PITCH: f32 = 2.0;
/// The bass is under `LOW_HZ`, the treble over `HIGH_HZ`, the middle
/// between them, each band through two poles a side (subtracting filtered
/// sound from the whole leaked half a kick into the middle: the filters
/// shift the phase).
const LOW_HZ: f32 = 250.0;
const HIGH_HZ: f32 = 2500.0;
/// The loudest column in sight fills this share of the half height, the
/// sound raised at most `GAIN` times for it; each band's loudest in sight
/// fills its share of `BAND_FILL`, raised at most `BAND_GAIN` times, so
/// the layers stand one inside another whatever the music (a fixed gain
/// per band let the treble of one track cover the rest).
const FILL: f32 = 0.92;
const GAIN: f32 = 3.0;
const BAND_FILL: [f32; 3] = [0.92, 0.7, 0.45];
const BAND_GAIN: f32 = 8.0;
/// The scale follows the loudest in sight in about this long.
const GAIN_S: f32 = 0.5;
/// The share of the width on the left over which the oldest columns fade,
/// and how wide the body is at the left end, narrowing over `FAR` of the
/// display.
const FADE: f32 = 0.2;
const NARROW: f32 = 0.45;
const FAR: f32 = 0.75;
/// Each layer's threads, how far they wind in a column (radians, the
/// middle's the other way) and how fast they turn beside the body.
const THREADS: [usize; 3] = [7, 6, 4];
const WIND: [f32; 3] = [0.07, -0.1, 0.14];
const TURN: [f32; 3] = [1.0, -1.35, 1.9];
/// The body's turn, in radians a second, in silence and more at full
/// level.
const SPIN: f32 = 0.5;
const SPIN_LOUD: f32 = 1.6;
/// A beat's ring widens for this many columns and is gone.
const RING_COLUMNS: f32 = 55.0;
/// A kick's light fades by `KICK_FADE` a column and mixes the colours
/// this far to the peaks'.
const KICK_FADE: f32 = 0.7;
const KICK_LIGHT: f32 = 0.7;

/// A column: the whole sound's peak and RMS, the bands' peaks (the bass,
/// the middle, the treble), all 0 to 1, and a kick's strength.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    pub peak: f32,
    pub rms: f32,
    pub bands: [f32; 3],
    pub kick: f32,
}

impl Column {
    /// The whole sound's peak (0), the bands' (1 to 3).
    fn layer(&self, k: usize) -> f32 {
        if k == 0 { self.peak } else { self.bands[k - 1] }
    }
}

#[derive(Default)]
pub struct Waveform {
    /// Oldest first.
    pub columns: VecDeque<Column>,
    /// The column being gathered (`rms` its sum of squares) and its
    /// frames.
    gathering: Column,
    frames: usize,
    /// The filters' one-pole low-passes: the bass's two; the middle's two
    /// taken away (a high-pass each) and two; the treble's two taken away.
    poles: [f32; 8],
    /// The share of the next column gathered (or of silence owed).
    part: f32,
    idle: f32,
    /// The columns ever closed: a thread's place on the body goes by them,
    /// so it rolls with the sound.
    closed: u32,
    /// How far the body has turned, and the scales of the whole and of the
    /// bands (0: not known yet).
    turn: f32,
    gains: [f32; 4],
}

impl Waveform {
    /// Moves on with the `new` samples heard at a rate (`None`: nothing
    /// is heard: silence rolls in by the clock, `dt` seconds, while
    /// anything shows, then it goes), keeping `cap` columns; `beat`: a
    /// beat heard since the frame before, its strength and how many seconds
    /// before the last sample.
    pub fn feed(&mut self, heard: Option<(&[f32], u32)>, dt: f32, cap: usize, beat: Option<(f32, f32)>) {
        match heard {
            Some((new, rate)) => {
                self.idle = 0.0;
                let per = ((rate as f32 * COLUMN_S) as usize).max(1);
                let pole = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp();
                let (low, high) = (pole(LOW_HZ), pole(HIGH_HZ));
                for &x in new {
                    let p = &mut self.poles;
                    // A one-pole low-pass of `input` with state `s` and
                    // coefficient `a`; a high-pass is the input less it.
                    let lp = |s: &mut f32, a: f32, input: f32| {
                        *s += a * (input - *s);
                        *s
                    };
                    let bass = {
                        let once = lp(&mut p[0], low, x);
                        lp(&mut p[1], low, once)
                    };
                    let middle = {
                        let once = x - lp(&mut p[2], low, x);
                        let twice = once - lp(&mut p[3], low, once);
                        let cut = lp(&mut p[4], high, twice);
                        lp(&mut p[5], high, cut)
                    };
                    let treble = {
                        let once = x - lp(&mut p[6], high, x);
                        once - lp(&mut p[7], high, once)
                    };
                    let bands = [bass, middle, treble];
                    let g = &mut self.gathering;
                    g.peak = g.peak.max(x.abs());
                    g.rms += x * x;
                    for (b, v) in g.bands.iter_mut().zip(bands) {
                        *b = b.max(v.abs());
                    }
                    self.frames += 1;
                    if self.frames >= per {
                        self.close();
                    }
                }
                self.part = self.frames as f32 / per as f32;
                self.settle(new.len() as f32 / rate as f32);
                if let Some((strength, before)) = beat {
                    self.strike(strength, (before * rate as f32) as usize, per);
                }
            }
            None => {
                // A partial column and the filters' tails must not put
                // a kick from the previous track into the next one.
                self.gathering = Column::default();
                self.frames = 0;
                self.poles.fill(0.0);
                if !self.columns.iter().any(|c| c.peak > 0.0) {
                    self.columns.clear();
                    self.part = 0.0;
                    return;
                }
                self.idle += dt / COLUMN_S;
                while self.idle >= 1.0 {
                    self.idle -= 1.0;
                    self.columns.push_back(Column::default());
                    self.closed = self.closed.wrapping_add(1);
                }
                self.part = self.idle;
            }
        }
        while self.columns.len() > cap {
            self.columns.pop_front();
        }
    }

    /// Lights the column `back` samples before the last with a beat of
    /// `strength` (columns of `per` samples).
    fn strike(&mut self, strength: f32, back: usize, per: usize) {
        let column = if back < self.frames {
            Some(&mut self.gathering)
        } else {
            // Columns back from the newest closed.
            let ago = (back - self.frames) / per;
            let n = self.columns.len();
            n.checked_sub(ago + 1).and_then(|k| self.columns.get_mut(k))
        };
        if let Some(c) = column {
            c.kick = c.kick.max(strength);
        }
    }

    /// The column gathered is done: its RMS.
    fn close(&mut self) {
        let mut c = std::mem::take(&mut self.gathering);
        c.rms = (c.rms / self.frames.max(1) as f32).sqrt().min(1.0);
        c.peak = c.peak.min(1.0);
        for b in &mut c.bands {
            *b = b.min(1.0);
        }
        self.columns.push_back(c);
        self.closed = self.closed.wrapping_add(1);
        self.frames = 0;
    }

    /// Turns the body and moves the scales on by `dt` seconds heard.
    fn settle(&mut self, dt: f32) {
        let loud = self.columns.back().map_or(0.0, |c| (c.rms * 3.0).min(1.0));
        self.turn = (self.turn + (SPIN + SPIN_LOUD * loud) * dt).rem_euclid(TAU * 20.0);
        for (k, gain) in self.gains.iter_mut().enumerate() {
            let most = self.columns.iter().map(|c| c.layer(k)).fold(0.0, f32::max);
            let (fill, highest) = if k == 0 { (FILL, GAIN) } else { (BAND_FILL[k - 1], BAND_GAIN) };
            let wanted = if most > 0.0 { (fill / most).min(highest) } else { 1.0 };
            // Down at once: nothing is cut off at the display's edge.
            *gain = if *gain == 0.0 || wanted < *gain {
                wanted
            } else {
                *gain + (wanted - *gain) * (1.0 - (-dt / GAIN_S).exp())
            };
        }
    }

    pub fn active(&self) -> bool {
        !self.columns.is_empty()
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let cy = rect.center().y;
        let half = rect.height() / 2.0 - 1.0;
        let n = self.columns.len();
        if n == 0 || half < 1.0 {
            painter.hline(rect.x_range(), cy, Stroke::new(1.0, palette::line()));
            return;
        }
        let colours = palette::visual_for(Visual::Waveform);
        let dark = colours.is_dark();
        let shift = self.part * PITCH;
        let x_of = |i: usize| rect.right() - shift - PITCH * (n - 1 - i) as f32;
        // The columns in sight.
        let from = (0..n).find(|&i| x_of(i) >= rect.left() - PITCH).unwrap_or(n - 1);
        let xs: Vec<f32> = (from..n).map(x_of).collect();
        let across = |x: f32| (x - rect.left()) / rect.width();
        let fade: Vec<f32> = xs.iter().map(|&x| (across(x) / FADE).clamp(0.0, 1.0)).collect();
        let near: Vec<f32> = xs
            .iter()
            .map(|&x| {
                let t = (across(x) / FAR).clamp(0.0, 1.0);
                NARROW + (1.0 - NARROW) * t * (2.0 - t)
            })
            .collect();
        // A kick's light, fading over the columns after it.
        let mut light = 0.0f32;
        let lights: Vec<f32> = self
            .columns
            .range(from..)
            .map(|c| {
                light = (light * KICK_FADE).max(c.kick);
                light
            })
            .collect();
        let mut mesh = Mesh::default();
        // From the back: the whole sound's haze, the bass, the middle, the
        // treble.
        for layer in 0..4 {
            let place = [0.0, 0.0, 0.5, 1.0][layer];
            // Each column's level, rounded off by its neighbours but for
            // the attacks, and its half height.
            let raw: Vec<f32> = self
                .columns
                .range(from..)
                .map(|c| (c.layer(layer) * self.gains[layer]).min(1.0))
                .collect();
            let levels: Vec<f32> =
                smoothed(&raw).iter().zip(&raw).map(|(s, r)| s.max(0.72 * r)).collect();
            let high: Vec<f32> =
                levels.iter().zip(&near).map(|(l, near)| (l * half * near).max(0.4)).collect();
            let colour = |k: usize| {
                let c = colours.at(if colours.by_level() { levels[k] } else { 0.95 }, place);
                c.lerp_to_gamma(colours.peak(place), lights[k] * KICK_LIGHT)
            };
            // The body: clear along the middle, denser towards its rim.
            let (rim, core) = if layer == 0 { (0.16, 0.02) } else { (0.28, 0.03) };
            let base = mesh.vertices.len() as u32;
            for (k, &x) in xs.iter().enumerate() {
                let c = colour(k);
                let more = 1.0 + 1.2 * lights[k];
                let edge = glow(c, rim * fade[k] * more, dark);
                mesh.colored_vertex(pos2(x, cy - high[k]), edge);
                mesh.colored_vertex(pos2(x, cy), glow(c, core * fade[k] * more, dark));
                mesh.colored_vertex(pos2(x, cy + high[k]), edge);
            }
            for k in 0..xs.len() as u32 - 1 {
                let (a, b) = (base + 3 * k, base + 3 * k + 3);
                for v in 0..2 {
                    mesh.add_triangle(a + v, a + v + 1, b + v + 1);
                    mesh.add_triangle(a + v, b + v + 1, b + v);
                }
            }
            if layer == 0 {
                continue;
            }
            // Lines crowded into a narrow body would burn it white.
            let threads = THREADS[layer - 1];
            let thin = (half / 40.0).clamp(0.6, 1.0);
            let room: Vec<f32> =
                high.iter().map(|h| (h / (1.6 * threads as f32)).clamp(0.12, 1.0)).collect();
            // The rim: a line of light about its outline.
            for side in [-1.0, 1.0] {
                let line: Vec<Pos2> =
                    xs.iter().zip(&high).map(|(&x, h)| pos2(x, cy + side * h)).collect();
                ribbon(
                    &mut mesh,
                    &line,
                    |_| 1.3 * thin,
                    |k, _| glow(colour(k), 0.75 * thin * room[k].sqrt() * fade[k], dark),
                    true,
                );
            }
            // The threads wound about it.
            let b = layer - 1;
            let first = self.closed.wrapping_sub((n - from) as u32);
            for j in 0..threads {
                let start = TAU * j as f32 / threads as f32 + self.turn * TURN[b];
                let angle = |k: usize| {
                    // Within a turn: the count has no end.
                    let wound = (f64::from(first.wrapping_add(k as u32)) * f64::from(WIND[b]))
                        .rem_euclid(std::f64::consts::TAU);
                    start + wound as f32
                };
                let (line, front): (Vec<Pos2>, Vec<f32>) = xs
                    .iter()
                    .enumerate()
                    .map(|(k, &x)| {
                        let (sin, cos) = angle(k).sin_cos();
                        (pos2(x, cy + high[k] * sin), 0.5 + 0.5 * cos)
                    })
                    .unzip();
                ribbon(
                    &mut mesh,
                    &line,
                    |k| (0.7 + 0.7 * front[k]) * thin,
                    |k, _| {
                        let c = colour(k).lerp_to_gamma(colours.peak(place), 0.35 * front[k]);
                        glow(c, (0.1 + 0.6 * front[k] * front[k]) * room[k] * fade[k], dark)
                    },
                    true,
                );
            }
        }
        // The beats' rings about the body, widening as they roll away.
        for (k, c) in self.columns.range(from..).enumerate().filter(|(_, c)| c.kick > 0.0) {
            let age = (xs.len() - 1 - k) as f32 + self.part;
            let left = 1.0 - age / RING_COLUMNS;
            if left <= 0.0 {
                continue;
            }
            let wide = (c.peak * self.gains[0]).clamp(0.35, 1.0) * half * near[k];
            let radii = vec2(3.0 + 0.5 * half * (1.0 - left), wide * (1.2 - 0.3 * left));
            let ink = colours.peak(0.0).lerp_to_gamma(colours.at(1.0, 0.0), 1.0 - left);
            let at = pos2(xs[k], cy);
            hoop(&mut mesh, at, radii, 2.4, glow(ink, 1.3 * c.kick * left, dark));
            let halo = glow(colours.at(1.0, 0.0), 0.45 * c.kick * left.powi(4), dark);
            ellipse(&mut mesh, at, vec2(half * 0.55, half), halo);
        }
        // Where the sound comes in: a light as wide as it is loud.
        if let Some(c) = self.columns.back() {
            let level = (c.peak * self.gains[0]).min(1.0);
            let at = pos2(rect.right(), cy);
            let ink = colours.at(1.0, 0.0).lerp_to_gamma(colours.peak(0.0), 0.5);
            ellipse(&mut mesh, at, vec2(half * 0.4, level * half).max(Vec2::splat(1.0)), glow(ink, 0.7 * level, dark));
        }
        painter.add(mesh);
    }
}

/// A hoop seen aslant: an ellipse's outline, `half` its light's width
/// either side, the near side of it brighter than the far.
fn hoop(mesh: &mut Mesh, centre: Pos2, radii: Vec2, half: f32, colour: Color32) {
    const SIDES: usize = 36;
    let points: Vec<Pos2> = (0..=SIDES)
        .map(|i| centre + Vec2::angled(TAU * i as f32 / SIDES as f32) * radii)
        .collect();
    let ink = |_: usize, p: Pos2| {
        colour.gamma_multiply(if p.x < centre.x { 1.0 } else { 0.45 })
    };
    ribbon(mesh, &points, |_| half, ink, true);
}

impl Scene for Waveform {
    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        let p = sound.pulse();
        self.feed(sound.fresh(), sound.clock.dt, columns(size.x, PITCH), p.struck.map(|s| (s, p.since())));
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Waveform::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Waveform::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(hz: f32, amplitude: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amplitude * (TAU * hz * i as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn the_bands_take_their_tones() {
        for (hz, band) in [(60.0, 0), (800.0, 1), (8000.0, 2)] {
            let mut w = Waveform::default();
            w.feed(Some((&tone(hz, 0.5, 48_000), 48_000)), 0.0, 1000, None);
            let c = w.columns[w.columns.len() - 1];
            let loudest = (0..3).max_by(|&a, &b| c.bands[a].total_cmp(&c.bands[b])).unwrap();
            assert_eq!(loudest, band, "{hz} Hz: {:?}", c.bands);
        }
    }

    /// A beat lights the column it was heard in: 50 ms before the end, two
    /// columns back from the last; the column still gathering when it is
    /// heard just now, which keeps it when done.
    #[test]
    fn a_beat_lights_the_column_it_is_heard_in() {
        let mut w = Waveform::default();
        w.feed(Some((&tone(60.0, 0.5, 4800), 48_000)), 0.0, 1000, Some((0.8, 0.05)));
        let kicks: Vec<f32> = w.columns.iter().map(|c| c.kick).collect();
        assert_eq!(kicks, [0.0, 0.0, 0.8, 0.0, 0.0]);
        w.feed(Some((&tone(60.0, 0.5, 100), 48_000)), 0.0, 1000, Some((0.6, 0.0)));
        w.feed(Some((&tone(60.0, 0.5, 960), 48_000)), 0.0, 1000, None);
        assert_eq!(w.columns.len(), 6);
        assert_eq!(w.columns[5].kick, 0.6);
        assert_eq!(w.gathering.kick, 0.0);
        // Older than every column: none lit.
        let mut w = Waveform::default();
        w.feed(Some((&tone(60.0, 0.5, 960), 48_000)), 0.0, 1000, Some((0.8, 0.5)));
        assert!(w.columns.iter().all(|c| c.kick == 0.0));
    }
    /// Played through the analysis, looking ahead as the visualizer does,
    /// the made-up music's kicks (every 0.48 s) light their own columns.
    #[test]
    fn the_analysis_beats_light_the_kicks_columns() {
        use crate::audio::analysis::music::music;
        use crate::audio::analysis::{AHEAD_S, Analysis, FETCH, Needs};
        use crate::audio::vis::Heard;
        let sound: Vec<f32> = (0..48_000 * 6).map(music).collect();
        let ahead = (AHEAD_S * 48_000.0) as usize;
        let (mut a, mut w) = (Analysis::new(), Waveform::default());
        let step = 800;
        let mut last = FETCH;
        for end in (FETCH..sound.len() - ahead).step_by(step) {
            let heard = Heard { rate: 48_000, end: end as u64 };
            a.feed_ahead(Some((&sound[end - FETCH..end + ahead], heard)), ahead, step as f32 / 48_000.0, Needs::default());
            let p = a.pulse();
            w.feed(Some((&sound[last..end], 48_000)), 0.0, 1000, p.struck.map(|s| (s, p.since())));
            last = end;
        }
        // The columns start at `FETCH`, a kick at a multiple of 0.48 s: in
        let lit: Vec<f32> = w.columns.iter().enumerate().filter(|(_, c)| c.kick > 0.0).map(|(i, _)| FETCH as f32 / 48_000.0 + i as f32 * COLUMN_S).collect();
        // its column or the one before (the beat struck within 20 ms of
        // it), past the first, which teaches the beat's gain.
        assert!(lit.len() >= 10, "{lit:?}");
        for t in lit.iter().filter(|&&t| t > 0.5) {
            let into = (0.48 - t.rem_euclid(0.48)).rem_euclid(0.48);
            assert!(into < 2.0 * COLUMN_S + 0.001, "{t}: {into}");
        }
    }

    #[test]
    fn stopping_discards_a_partial_kick() {
        let mut w = Waveform::default();
        w.feed(Some((&tone(60.0, 0.8, 480), 48_000)), 0.0, 1000, None);
        w.feed(None, 0.02, 1000, None);
        w.feed(Some((&[0.0; 960], 48_000)), 0.0, 1000, None);
        assert_eq!(w.columns[0], Column::default());
    }

    #[test]
    fn stopped_it_rolls_silence_then_goes() {
        let mut w = Waveform::default();
        w.feed(Some((&tone(440.0, 0.5, 9600), 48_000)), 0.0, 100, None);
        assert_eq!(w.columns.len(), 10);
        // Nothing heard: silence rolls in, the sound rolls out.
        for _ in 0..60 {
            w.feed(None, 0.05, 100, None);
        }
        assert!(w.columns.iter().all(|c| c.peak == 0.0));
        w.feed(None, 0.05, 100, None);
        assert!(!w.active());
    }
}

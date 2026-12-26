//! Liquid marble (`Visual::Marble`): paints flowing in a bath, as on
//! marbled paper or in a poured acrylic. The paint is a field of noise
//! warped by itself twice (domain warping): its value is the tone, from
//! the deep paint to the pale, the warps' streaks the place across the
//! colours, a thin vein where the value passes a level, the slope a gloss.
//!
//! The bath flows: a `map` on a grid of nodes says where the paint at each
//! node came from, and each frame it is carried along by the current (the
//! curl of a slowly changing noise, so nothing is lost or gained), so the
//! paint moves and stretches as a liquid does rather than changing in
//! place. Where it would stretch too thin it is drawn back towards where it
//! lay at rest. The current runs faster with the level and surges on each
//! beat; a note starting in a band sets an eddy turning at its place (the
//! bass on the left), which winds the paint round and dies away. A beat
//! also lets a drop fall (`Pour`): it opens where it fell, pushing the
//! paint round it aside, in a colour of its own that the current then
//! carries off and the bath takes up.
//!
//! The colours play over the folds (iridescence): the place across the
//! colours moves with the tone, so each fold carries bands of colour, and
//! the bands run on along a phase, slowly, faster with the level, and with
//! a push on each beat. The veins are lit by the band playing at their
//! place across.

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{Rng, level_at};
use super::noise::{fbm, fbm_seen};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::{palette, settings::Visual};

pub const BANDS: usize = 16;
/// The noise's first octave has `SCALE` cells a display height.
const SCALE: f32 = 0.85;
/// How far the warps reach, in cells.
const WARP: f32 = 2.0;
/// The warps' own time a second: calm, and what the level adds.
const MORPH: f32 = 0.04;
const MORPH_LOUD: f32 = 0.05;
/// The map's nodes a display height, and the nodes it reaches beyond each
/// edge, out of sight, where the paint flowing in from beyond (at rest)
/// meets what the map holds.
const ROWS: usize = 24;
const MARGIN: usize = 4;
const DOWN: usize = ROWS + 1 + 2 * MARGIN;
/// The current's mean speed (heights a second), calm and loud, the level
/// followed within `FOLLOW_S`; its eddies `EDDY` a height, changing at
/// `EDDY_DRIFT` of the noise a second.
const CALM: f32 = 0.07;
const LOUD: f32 = 0.17;
const FOLLOW_S: f32 = 0.6;
/// A beat makes the current up to `SURGE` times faster still, coming on
/// within `SURGE_RISE` and spent within `SURGE_S`.
const SURGE: f32 = 1.6;
const SURGE_RISE: f32 = 0.05;
const SURGE_S: f32 = 0.22;
const EDDY: f32 = 0.7;
const EDDY_DRIFT: f32 = 0.05;
/// The whole bath drifts to the right at this share of the current's speed.
const DRIFT: f32 = 0.3;
/// The paint stretched beyond `STRETCH` is drawn back to where it lay at
/// rest at `RELAX` a second for each unit more; all of it at `REST`.
const STRETCH: f32 = 1.3;
const RELAX: f32 = 1.1;
const REST: f32 = 0.015;
/// The rate is spread over `SPREAD` nodes each way, twice; by the edges
/// the paint is drawn back at up to `SPONGE` a second, out to
/// `SPONGE_REACH` nodes inside the display.
const SPREAD: usize = 3;
const SPONGE: f32 = 3.0;
const SPONGE_REACH: usize = 3;
/// An eddy of a note: its turn at the middle (radians a second), its reach
/// (heights), how fast it turns up and dies away (seconds); the most at
/// once, the least start that sets one, and the time between two.
const SPIN: f32 = 2.4;
const SPIN_REACH: f32 = 0.32;
const SPIN_RISE: f32 = 0.2;
const SPIN_FADE: f32 = 1.1;
const SPIN_LIFE: f32 = 5.0;
const EDDIES: usize = 8;
const NOTE_FROM: f32 = 0.4;
const NOTE_GAP_S: f32 = 0.25;
/// A drop on a beat: it opens from `POUR_FROM` to at most `POUR_TO`
/// (heights) within some four `POUR_S`, pushing the paint aside out to
/// `POUR_REACH`; the time between two, and how long its place is kept
/// clear of the next.
const POUR_FROM: f32 = 0.045;
const POUR_TO: f32 = 0.23;
const POUR_S: f32 = 0.13;
const POUR_REACH: f32 = 1.1;
const POUR_GAP_S: f32 = 0.32;
const POUR_LIFE: f32 = 2.5;
/// Its colour: how far it moves the place across the colours (of the 2
/// there and back) and the field's value, to the pale in deep paint and
/// to the deep in pale, taken up by the bath within `DYE_S`.
const DYE: f32 = 0.8;
const DYE_TONE: f32 = 0.42;
const DYE_S: f32 = 2.2;
/// The play of colour over the folds: the place across the colours moves
/// by `SHIMMER` for each unit of tone, and on by the phase, which runs
/// `HUE_CALM` a second and `HUE_LOUD` more with the level; a beat pushes it
/// on by `HUE_PUSH` (a bar's first beat the most), spent within about
/// `HUE_PUSH_S`, at most `HUE_PUSH_MOST` waiting. The place goes there and
/// back across the colours in a phase of 2.
const SHIMMER: f32 = 1.6;
const HUE_CALM: f32 = 0.04;
const HUE_LOUD: f32 = 0.08;
const HUE_PUSH: f32 = 0.3;
const HUE_PUSH_S: f32 = 0.35;
const HUE_PUSH_MOST: f32 = 0.6;
/// The tone from the field's value; the levels of the vein and of a
/// fainter one, how wide they are there, and at least and at most (in
/// heights: a vein is neither ragged where the paint is steep nor a blot
/// where it is flat).
const TONE: f32 = 1.05;
const VEIN: f32 = 0.2;
const FAINT: f32 = -0.16;
const VEIN_WIDTH: f32 = 0.03;
const VEIN_LEAST: f32 = 0.0085;
const VEIN_MOST: f32 = 0.02;
/// The veins' light follows its band within `LIT_S`, up at once.
const LIT_S: f32 = 0.25;
/// How steep the tone stands as a surface for the gloss (heights).
const RELIEF: f32 = 0.022;
/// The warps are worked out at `FINE` points a node of the map.
const FINE: usize = 3;
/// The picture's most pixels.
const PIXELS: f32 = 140_000.0;

/// An eddy turning at `at` (heights from the top left), `spin` signed.
struct Eddy {
    at: Vec2,
    spin: f32,
    age: f32,
}

impl Eddy {
    /// The turn now at the middle, radians a second.
    fn spin(&self) -> f32 {
        self.spin * (1.0 - (-self.age / SPIN_RISE).exp()) * (-self.age / SPIN_FADE).exp()
    }

    fn velocity(&self, p: Vec2) -> Vec2 {
        let off = p - self.at;
        let d2 = off.length_sq() / (SPIN_REACH * SPIN_REACH);
        if d2 > 9.0 {
            return Vec2::ZERO;
        }
        vec2(-off.y, off.x) * (self.spin() * (-d2).exp())
    }
}

/// A drop fallen at `at` (heights from the top left), opening to `to`.
struct Pour {
    at: Vec2,
    to: f32,
    /// Pale (1) or deep (-1).
    pale: f32,
    age: f32,
}

impl Pour {
    /// How far it has opened (0 to 1) and how fast that goes on a second.
    fn opened(&self) -> (f32, f32) {
        let t = self.age / POUR_S;
        (1.0 - (1.0 + t) * (-t).exp(), t * (-t).exp() / POUR_S)
    }

    fn radius(&self) -> f32 {
        POUR_FROM + (self.to - POUR_FROM) * self.opened().0
    }

    /// The paint within goes out with the edge; that round it makes way,
    /// less the further off, so that as much paint is left there.
    fn velocity(&self, p: Vec2) -> Vec2 {
        let off = p - self.at;
        let d2 = off.length_sq();
        if d2 > POUR_REACH * POUR_REACH || self.age > 10.0 * POUR_S {
            return Vec2::ZERO;
        }
        let (radius, edge) = (self.radius(), (self.to - POUR_FROM) * self.opened().1);
        let far = 1.0 - d2 / (POUR_REACH * POUR_REACH);
        off * (edge * radius / d2.max(radius * radius) * far)
    }

    /// The colour it lays at `p` (0 to 1).
    fn dye(&self, p: Vec2) -> f32 {
        let radius = self.radius();
        self.opened().0 * (2.0 * (1.0 - (p - self.at).length_sq() / (radius * radius))).clamp(0.0, 1.0)
    }
}

pub struct Marble {
    /// The beat heard and the tempo, and the notes started in each band
    /// (`Analysis::starts`), set before each feed.
    pub beat: Beat,
    pub starts: Vec<f32>,
    /// Where the paint at each node came from (heights), `cols` nodes a
    /// row, `DOWN` rows, a node a `1 / ROWS` height apart.
    map: Vec<Vec2>,
    /// The drops' colour in the bath at each node, -1 (deep) to 1 (pale).
    dye: Vec<f32>,
    cols: usize,
    /// The warps' time, the eddies' noise's time, the level (0 to 1)
    /// followed, the picture's light.
    time: f32,
    drift: f32,
    /// How far the bath has drifted (heights).
    flowed: f32,
    loud: f32,
    light: f32,
    eddies: Vec<Eddy>,
    pours: Vec<Pour>,
    /// The beat's surge of the current, and what of it is still to come.
    surge: f32,
    coming: f32,
    /// The veins' light in each band.
    lit: Vec<f32>,
    /// The play of colour's phase (0 to 2), and the beats' push not spent.
    hue: f32,
    push: f32,
    /// Seconds since the last eddy, and the last drop.
    since_note: f32,
    since_pour: f32,
    seed: u32,
    /// Where in the noise the bath lies (heights): another picture there.
    origin: Vec2,
    /// The display's width in heights.
    aspect: f32,
    texture: Option<TextureHandle>,
    drawn: Option<(palette::VisualPalette, Color32, [usize; 2])>,
}

const CELL: f32 = 1.0 / ROWS as f32;

impl Marble {
    /// A bath of its own each time (`new`'s is always the same).
    pub fn poured() -> Marble {
        Marble::seeded(Rng::from_clock().next() as u32)
    }

    fn seeded(seed: u32) -> Marble {
        let mut marble = Marble::new();
        // Xorshift stays at 0 from 0.
        marble.seed = seed | 1;
        marble.origin = vec2(marble.random(), marble.random()) * 300.0;
        marble
    }

    fn new() -> Marble {
        Marble {
            beat: Beat::new(),
            starts: Vec::new(),
            map: Vec::new(),
            dye: Vec::new(),
            cols: 0,
            time: 0.0,
            drift: 0.0,
            flowed: 0.0,
            loud: 0.0,
            light: 0.0,
            eddies: Vec::new(),
            pours: Vec::new(),
            surge: 0.0,
            coming: 0.0,
            lit: vec![0.0; BANDS],
            hue: 0.0,
            push: 0.0,
            since_note: 0.0,
            since_pour: 0.0,
            seed: 0x9e37_79b9,
            origin: Vec2::ZERO,
            aspect: 1.0,
            texture: None,
            drawn: None,
        }
    }

    pub fn active(&self) -> bool {
        self.light > 0.0
    }

    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }

    fn node(i: usize, j: usize) -> Vec2 {
        (vec2(i as f32, j as f32) - Vec2::splat(MARGIN as f32)) * CELL
    }

    /// Where the paint at `p` would lie had it only drifted.
    fn rest(&self, p: Vec2) -> Vec2 {
        p - vec2(self.flowed, 0.0)
    }

    /// The map covers a display `aspect` heights wide: columns added at
    /// the right lie at rest, those beyond it go.
    fn fit(&mut self, aspect: f32) {
        self.aspect = aspect;
        let cols = (aspect / CELL).ceil() as usize + 1 + 2 * MARGIN;
        if cols == self.cols {
            return;
        }
        let old = std::mem::take(&mut self.map);
        self.map = (0..DOWN)
            .flat_map(|j| (0..cols).map(move |i| (i, j)))
            .map(|(i, j)| if i < self.cols { old[j * self.cols + i] } else { self.rest(Self::node(i, j)) })
            .collect();
        let old = std::mem::take(&mut self.dye);
        self.dye = (0..DOWN)
            .flat_map(|j| (0..cols).map(move |i| (i, j)))
            .map(|(i, j)| if i < self.cols { old[j * self.cols + i] } else { 0.0 })
            .collect();
        self.cols = cols;
    }

    /// Moves on with the `BANDS` levels heard and the seconds heard since
    /// the frame before (0: paused, all stands); nothing heard, by the
    /// frame's `dt` while it fades out.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
        let (levels, seconds) = match heard {
            Some((levels, seconds)) => (Some(levels), seconds),
            None if self.active() => (None, dt),
            None => return,
        };
        if seconds <= 0.0 {
            return;
        }
        self.drawn = None;
        self.fit((size.x / size.y.max(1.0)).max(0.5));
        self.beat.follow(levels.is_some(), seconds);
        for eddy in &mut self.eddies {
            eddy.age += seconds;
        }
        self.eddies.retain(|e| e.age < SPIN_LIFE);
        // The push spent as it would be in small steps: the same at any
        // frame rate.
        let spent = self.push * (1.0 - (-seconds / HUE_PUSH_S).exp());
        self.push -= spent;
        self.hue = (self.hue + spent + seconds * (HUE_CALM + HUE_LOUD * self.loud)).rem_euclid(2.0);
        self.since_note += seconds;
        self.since_pour += seconds;
        let kept = (-seconds / LIT_S).exp();
        for (k, lit) in self.lit.iter_mut().enumerate() {
            let level = levels.map_or(0.0, |l| level_at(l, k as f32 / (BANDS - 1) as f32));
            *lit = (*lit * kept).max(((level - 0.25) / 0.65).clamp(0.0, 1.0));
        }
        let mut starts = std::mem::take(&mut self.starts);
        match levels.filter(|l| !l.is_empty()) {
            Some(levels) => {
                let mean = levels.iter().sum::<f32>() / levels.len() as f32;
                let peak = levels.iter().copied().fold(0.0, f32::max);
                let loud = ((mean - 0.2) / 0.6).clamp(0.0, 1.0);
                self.loud += (loud - self.loud) * (1.0 - (-seconds / FOLLOW_S).exp());
                self.light = (peak * 4.0).min(1.0).max(self.light - seconds / 1.5);
                if let Some(strength) = self.beat.struck() {
                    let strength = if self.beat.downbeat() { 1.0 } else { 0.75 * strength.min(1.0) };
                    self.push = (self.push + HUE_PUSH * strength).min(HUE_PUSH_MOST);
                    self.coming = strength;
                    self.pour(strength);
                }
                starts.resize(BANDS, 0.0);
                self.note(&starts);
            }
            None => {
                self.light = (self.light - seconds / 0.45).max(0.0);
                if !self.active() {
                    *self = Marble::seeded(self.seed);
                    return;
                }
            }
        }
        self.time += seconds * (MORPH + MORPH_LOUD * self.loud);
        self.drift += seconds * EDDY_DRIFT * (0.5 + self.loud);
        // Small steps: a long gap between frames is no jump.
        let steps = (seconds / 0.05).ceil().clamp(1.0, 10.0);
        for _ in 0..steps as usize {
            self.advect(seconds / steps);
        }
    }

    /// A drop falls, clear of those just fallen.
    fn pour(&mut self, strength: f32) {
        if self.since_pour < POUR_GAP_S {
            return;
        }
        self.since_pour = 0.0;
        let mut best = (Vec2::ZERO, -1.0);
        for _ in 0..5 {
            let at = vec2((0.06 + 0.88 * self.random()) * self.aspect, 0.2 + 0.6 * self.random());
            let clear = self.pours.iter().map(|p| (p.at - at).length()).fold(f32::MAX, f32::min);
            if clear > best.1 {
                best = (at, clear);
            }
        }
        let [ux, uy, _] = self.taken_from(best.0);
        self.pours.push(Pour {
            at: best.0,
            pale: if fbm(ux, uy, 3) < 0.05 { 1.0 } else { -1.0 },
            to: POUR_TO * (0.55 + 0.45 * strength),
            age: 0.0,
        });
    }

    /// The strongest note started sets an eddy turning at its band's
    /// place, the bands in turn each way.
    fn note(&mut self, starts: &[f32]) {
        if self.since_note < NOTE_GAP_S {
            return;
        }
        let Some((band, &hit)) = starts
            .iter()
            .enumerate()
            .filter(|(_, s)| **s >= NOTE_FROM)
            .max_by(|a, b| a.1.total_cmp(b.1))
        else {
            return;
        };
        self.since_note = 0.0;
        let place = band as f32 / (BANDS - 1) as f32;
        let x = (0.06 + 0.88 * place + 0.08 * (self.random() - 0.5)).clamp(0.04, 0.96);
        let y = 0.25 + 0.5 * self.random();
        let sign = if band % 2 == 0 { 1.0 } else { -1.0 };
        self.eddies.push(Eddy {
            at: vec2(x * self.aspect, y),
            spin: sign * SPIN * (0.5 + 0.5 * hit.min(1.0)),
            age: 0.0,
        });
        let extra = self.eddies.len().saturating_sub(EDDIES);
        self.eddies.drain(..extra);
    }

    /// The current at each node: the curl of a noise, scaled to the mean
    /// speed, and the eddies.
    fn current(&self) -> Vec<Vec2> {
        let (cols, rows) = (self.cols, DOWN);
        let t = self.drift;
        let stream: Vec<f32> = (0..rows * cols)
            .map(|k| {
                let p = Self::node(k % cols, k / cols) * EDDY;
                fbm(p.x + 0.7 * t, p.y - 0.5 * t, 2)
            })
            .collect();
        let at = |i: usize, j: usize| stream[j * cols + i];
        let mut current: Vec<Vec2> = (0..rows * cols)
            .map(|k| {
                let (i, j) = (k % cols, k / cols);
                let (l, r) = (i.saturating_sub(1), (i + 1).min(cols - 1));
                let (u, d) = (j.saturating_sub(1), (j + 1).min(rows - 1));
                let dx = (at(r, j) - at(l, j)) / ((r - l) as f32 * CELL);
                let dy = (at(i, d) - at(i, u)) / ((d - u) as f32 * CELL);
                vec2(dy, -dx)
            })
            .collect();
        let mean = current.iter().map(|v| v.length()).sum::<f32>() / current.len() as f32;
        let speed = self.speed();
        let scale = speed / mean.max(1e-6);
        for (k, v) in current.iter_mut().enumerate() {
            let p = Self::node(k % cols, k / cols);
            *v = *v * scale + vec2(DRIFT * speed, 0.0) + self.eddies.iter().fold(Vec2::ZERO, |v, e| v + e.velocity(p));
            *v = self.pours.iter().fold(*v, |v, d| v + d.velocity(p));
        }
        current
    }

    /// The current's mean speed now.
    fn speed(&self) -> f32 {
        (CALM + (LOUD - CALM) * self.loud) * (1.0 + SURGE * self.surge)
    }

    /// Carries the paint along the current for `dt` (each node takes the
    /// paint from where the current brought it, a midpoint step), then
    /// draws back what is stretched too thin towards where it would lie
    /// had it only drifted.
    fn advect(&mut self, dt: f32) {
        let coming = self.coming * (1.0 - (-dt / SURGE_RISE).exp());
        self.coming -= coming;
        self.surge = (self.surge * (-dt / SURGE_S).exp() + coming).min(1.0);
        for pour in &mut self.pours {
            pour.age += dt;
        }
        self.pours.retain(|p| p.age < POUR_LIFE);
        let current = self.current();
        let fade = (-dt / DYE_S).exp();
        let next = (0..self.map.len()).map(|k| {
            let x = Self::node(k % self.cols, k / self.cols);
            let mid = x - current[k] * (0.5 * dt);
            let back = x - self.sample(&current, mid).0 * dt;
            let dye = self.sample(&self.dye, back).0 * fade;
            // Laid while the drop opens; then the bath has it.
            let opening = self.pours.iter().filter(|p| p.age < 4.0 * POUR_S);
            let laid = opening.fold(dye, |dye, p| {
                let laid = p.dye(x);
                if laid > (dye * p.pale).max(0.0) { laid * p.pale } else { dye }
            });
            (self.taken(back), laid)
        });
        (self.map, self.dye) = next.collect();
        self.flowed += DRIFT * self.speed() * dt;
        let (cols, flowed) = (self.cols, self.flowed);
        // Drawn back as fast across a few nodes: a rate changing from one
        // node to the next would fold the paint.
        let mut rate: Vec<f32> = (0..self.map.len())
            .map(|k| {
                let s = self.stretch(k % cols, k / cols);
                RELAX * ((s - STRETCH).max(0.0) + (1.0 / STRETCH - s).max(0.0))
            })
            .collect();
        for _ in 0..2 {
            blur(&mut rate, cols, DOWN, SPREAD);
        }
        let edge = (MARGIN + SPONGE_REACH) as f32;
        for (k, m) in self.map.iter_mut().enumerate() {
            let (i, j) = (k % cols, k / cols);
            let near = i.min(j).min(cols - 1 - i).min(DOWN - 1 - j) as f32;
            let sponge = SPONGE * (1.0 - near / edge).max(0.0).powi(2);
            let rest = Self::node(i, j) - vec2(flowed, 0.0);
            *m += (rest - *m) * (1.0 - (-(rate[k] + REST + sponge) * dt).exp());
        }
    }

    /// How far the paint at a node is stretched: 1 moved or turned whole,
    /// more drawn out.
    fn stretch(&self, i: usize, j: usize) -> f32 {
        let (cols, rows) = (self.cols, DOWN);
        let at = |i: usize, j: usize| self.map[j * cols + i];
        let (l, r) = (i.saturating_sub(1), (i + 1).min(cols - 1));
        let (u, d) = (j.saturating_sub(1), (j + 1).min(rows - 1));
        let a = (at(r, j) - at(l, j)) / ((r - l) as f32 * CELL);
        let b = (at(i, d) - at(i, u)) / ((d - u) as f32 * CELL);
        (a.length_sq() + b.length_sq()) * 0.5
    }

    /// The grid's values at `p` (heights) between the four nodes round
    /// it, and whether the grid reaches `p` (else the nearest it does).
    fn sample<T>(&self, grid: &[T], p: Vec2) -> (T, bool)
    where
        T: Copy + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>,
    {
        let g = p / CELL + Vec2::splat(MARGIN as f32);
        let most = vec2((self.cols - 1) as f32, (DOWN - 1) as f32);
        let c = g.clamp(Vec2::ZERO, most);
        let (i, j) = ((c.x as usize).min(self.cols - 2), (c.y as usize).min(DOWN - 2));
        let (tx, ty) = (c.x - i as f32, c.y - j as f32);
        let at = |i: usize, j: usize| grid[j * self.cols + i];
        let top = at(i, j) * (1.0 - tx) + at(i + 1, j) * tx;
        let bottom = at(i, j + 1) * (1.0 - tx) + at(i + 1, j + 1) * tx;
        (top * (1.0 - ty) + bottom * ty, c == g)
    }

    /// Where the paint at `p` (heights) came from; beyond the grid, the
    /// paint at rest.
    fn taken(&self, p: Vec2) -> Vec2 {
        match self.sample(&self.map, p) {
            (m, true) => m,
            _ => self.rest(p),
        }
    }

    /// The warp of the paint from `s` (heights): the second warp's offset
    /// (cells) and the place across, the two warps' streaks.
    fn warp_at(&self, s: Vec2) -> [f32; 3] {
        let (u, t) = (s * SCALE, self.time);
        let q = vec2(
            fbm(u.x + 0.3 * t, u.y + 0.1 * t, 3),
            fbm(u.x + 5.2 - 0.12 * t, u.y + 1.3 + 0.21 * t, 3),
        );
        let a = u + WARP * q;
        let r = vec2(
            fbm(a.x + 1.7 + 0.17 * t, a.y + 9.2, 3),
            fbm(a.x + 8.3, a.y + 2.8 - 0.13 * t, 3),
        );
        [WARP * r.x, WARP * r.y, 0.4 * q.x + 0.6 * r.y]
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if !self.active() || self.map.is_empty() || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let colours = palette::visual_for(Visual::Marble);
        let ground = palette::list_bg();
        let size = pixels_for(rect.size() * painter.ctx().pixels_per_point());
        if self.drawn != Some((colours, ground, size)) {
            let image = self.picture(size, colours);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture =
                        Some(painter.ctx().load_texture("marble", image, TextureOptions::LINEAR))
                }
            }
            self.drawn = Some((colours, ground, size));
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), rect, uv, Color32::WHITE.gamma_multiply(self.light));
        }
    }

    /// The map and the drops' colour at `p` (heights), smooth across the
    /// nodes (a cubic B-spline: between them straight, the folds had corners).
    fn smooth(&self, p: Vec2) -> (Vec2, f32) {
        let g = p / CELL + Vec2::splat(MARGIN as f32);
        let (i, j) = (g.x.floor().max(1.0) as usize, g.y.floor().max(1.0) as usize);
        let weights = |t: f32| {
            let (s, t2, t3) = (1.0 - t, t * t, t * t * t);
            [s * s * s, 3.0 * t3 - 6.0 * t2 + 4.0, 3.0 * (t + t2 - t3) + 1.0, t3].map(|w| w / 6.0)
        };
        let (across, down) = (weights(g.x - i as f32), weights(g.y - j as f32));
        let (mut from, mut dye) = (Vec2::ZERO, 0.0);
        for (b, wy) in down.iter().enumerate() {
            let row = (j + b - 1).min(DOWN - 1) * self.cols;
            for (a, wx) in across.iter().enumerate() {
                let k = row + (i + a - 1).min(self.cols - 1);
                from += self.map[k] * (wx * wy);
                dye += self.dye[k] * (wx * wy);
            }
        }
        (from, dye)
    }

    /// Where in the noise the paint at `p` (heights) is, the warps' streak
    /// there.
    fn taken_from(&self, p: Vec2) -> [f32; 3] {
        let from = self.origin + self.smooth(p).0;
        let warp = self.warp_at(from);
        [from.x * SCALE + warp[0], from.y * SCALE + warp[1], warp[2]]
    }

    /// The field's value and the place across the colours of each pixel,
    /// row by row, the rows shared among the cores.
    fn fields(&self, size: [usize; 2]) -> Vec<[f32; 2]> {
        let [w, h] = size;
        // Where in the noise the paint is taken from, the place across and
        // the drops' colour, at points finer than the map's nodes.
        let step = CELL / FINE as f32;
        let across = (w as f32 / h as f32 / step).ceil() as usize + 2;
        let mut points = vec![[0.0f32; 4]; across * (ROWS * FINE + 2)];
        points.par_chunks_mut(across).enumerate().for_each(|(j, row)| {
            for (i, point) in row.iter_mut().enumerate() {
                let p = vec2(i as f32, j as f32) * step;
                let ([ux, uy, streak], dye) = (self.taken_from(p), self.smooth(p).1);
                *point = [ux, uy, 1.3 * streak + DYE * dye.abs(), DYE_TONE * dye];
            }
        });
        let pixel = 1.0 / (h as f32 * step);
        let mut fields = vec![[0.0; 2]; w * h];
        fields.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let v = (y as f32 + 0.5) * pixel;
            let (j, tv) = (v as usize, v.fract());
            let (top, bottom) = (&points[j * across..], &points[(j + 1) * across..]);
            for (x, field) in row.iter_mut().enumerate() {
                let u = (x as f32 + 0.5) * pixel;
                let (i, tu) = (u as usize, u.fract());
                let [ux, uy, streak, dye]: [f32; 4] = std::array::from_fn(|k| {
                    let a = top[i][k] + (top[i + 1][k] - top[i][k]) * tu;
                    let b = bottom[i][k] + (bottom[i + 1][k] - bottom[i][k]) * tu;
                    a + (b - a) * tv
                });
                // How much of the noise a pixel takes in.
                let far = |a: &[f32; 4], b: &[f32; 4]| (a[0] - b[0]).hypot(a[1] - b[1]);
                let wide = far(&top[i], &top[i + 1]).max(far(&top[i], &bottom[i])) * pixel;
                let f = fbm_seen(ux, uy, 3, wide) + dye;
                // There and back across the colours: bands along the folds,
                // running on with the phase.
                let on = (0.5 + streak + SHIMMER * tone(f) + self.hue).rem_euclid(2.0);
                *field = [f, if on > 1.0 { 2.0 - on } else { on }];
            }
        });
        fields
    }

    fn picture(&self, size: [usize; 2], colours: palette::VisualPalette) -> ColorImage {
        let [w, h] = size;
        let fields = self.fields(size);
        let lut = Shades::new(colours);
        // The light from the upper left, the eye straight above.
        let light = {
            let l = [-0.45f32, -0.6, 0.66];
            let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            l.map(|v| v / n)
        };
        let half = {
            let l = [light[0], light[1], light[2] + 1.0];
            let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            l.map(|v| v / n)
        };
        let steep = RELIEF * TONE * h as f32;
        let (least, most) = (VEIN_LEAST * h as f32, VEIN_MOST * h as f32);
        let lit: Vec<f32> = (0..w).map(|x| level_at(&self.lit, x as f32 / (w - 1) as f32)).collect();
        let mut image = ColorImage::filled(size, Color32::BLACK);
        image.pixels.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (up, down) = (y.saturating_sub(1) * w, (y + 1).min(h - 1) * w);
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let (left, right) = (y * w + x.saturating_sub(1), y * w + (x + 1).min(w - 1));
                let gx = (fields[right][0] - fields[left][0]) * 0.5;
                let gy = (fields[down + x][0] - fields[up + x][0]) * 0.5;
                let (sx, sy) = (gx * steep, gy * steep);
                let n = 1.0 / (1.0 + sx * sx + sy * sy).sqrt();
                let normal = [-sx * n, -sy * n, n];
                let dot = |v: [f32; 3]| normal[0] * v[0] + normal[1] * v[1] + normal[2] * v[2];
                let shade = 1.0 + 0.45 * (dot(light) - light[2]);
                let sheen = 0.22 * dot(half).max(0.0).powi(24);
                let [f, place] = fields[i];
                let (base, white) = lut.at(tone(f), place);
                // How far the vein is, in pixels, and as wide as the paint
                // is flat there (the steeper side counts: on a crest the
                // vein would break into dashes).
                let steeper = |a: usize, b: usize| (fields[a][0] - f).abs().max((fields[b][0] - f).abs());
                let slope = steeper(left, right).hypot(steeper(up + x, down + x)).max(1e-5);
                let wide = (VEIN_WIDTH / slope).clamp(least, most);
                let vein = |level: f32| bell((f - level) / (slope * wide));
                let halo = 0.4 * lit[x] * bell((f - VEIN) / (4.0 * VEIN_WIDTH));
                let v = ((0.5 + 0.5 * lit[x]) * vein(VEIN)).max(0.3 * vein(FAINT)).max(halo);
                let channel = |k: usize| {
                    let c = base[k] * shade;
                    (c + (white[k] - c) * v + 255.0 * sheen).clamp(0.0, 255.0) as u8
                };
                *pixel = Color32::from_rgb(channel(0), channel(1), channel(2));
            }
        });
        image
    }
}

/// The tone (0 to 1) of the field's value.
fn tone(f: f32) -> f32 {
    (0.5 + TONE * f).clamp(0.0, 1.0)
}

/// The picture's pixels for a display of `size` pixels.
fn pixels_for(size: Vec2) -> [usize; 2] {
    let scale = (PIXELS / (size.x * size.y).max(1.0)).sqrt().min(1.0);
    [size.x, size.y].map(|v| (v * scale).round().max(2.0) as usize)
}

/// The palette's colours at the tones and places, worked out once a
/// picture: the paint's, and the veins' (the peaks'). On a light theme the
/// paints are pastels up to white, the veins white: the palette's own,
/// darkened to be read on white, made a muddy bath.
struct Shades {
    paint: Vec<[f32; 3]>,
    veins: Vec<[f32; 3]>,
}

const TONES: usize = 33;
const PLACES: usize = 9;

impl Shades {
    fn new(colours: palette::VisualPalette) -> Shades {
        let rgb = |c: Color32| [c.r() as f32, c.g() as f32, c.b() as f32];
        let place = |j: usize| j as f32 / (PLACES - 1) as f32;
        let dark = colours.is_dark();
        let paint = |tone: f32, place: f32| {
            if dark {
                return rgb(colours.at(tone, place));
            }
            let white = 0.12 + 0.8 * tone;
            rgb(colours.at(0.3 + 0.35 * tone, place)).map(|c| c + (255.0 - c) * white)
        };
        Shades {
            paint: (0..TONES * PLACES)
                .map(|k| paint((k / PLACES) as f32 / (TONES - 1) as f32, place(k % PLACES)))
                .collect(),
            veins: (0..PLACES)
                .map(|j| if dark { rgb(colours.peak(place(j))) } else { [255.0; 3] })
                .collect(),
        }
    }

    fn at(&self, tone: f32, place: f32) -> ([f32; 3], [f32; 3]) {
        let t = tone.clamp(0.0, 1.0) * (TONES - 1) as f32;
        let p = place.clamp(0.0, 1.0) * (PLACES - 1) as f32;
        let (i, j) = ((t as usize).min(TONES - 2), (p as usize).min(PLACES - 2));
        let (ft, fp) = (t - i as f32, p - j as f32);
        let paint = |a: usize, b: usize| self.paint[(i + a) * PLACES + j + b];
        let (a, b, c, d) = (paint(0, 0), paint(0, 1), paint(1, 0), paint(1, 1));
        let base = std::array::from_fn(|k| {
            let low = a[k] + (b[k] - a[k]) * fp;
            low + (c[k] + (d[k] - c[k]) * fp - low) * ft
        });
        let (e, f) = (self.veins[j], self.veins[j + 1]);
        (base, std::array::from_fn(|k| e[k] + (f[k] - e[k]) * fp))
    }
}

/// The mean of `values` (`cols` a row, `rows` rows) over `reach` each way
/// across, then down.
fn blur(values: &mut [f32], cols: usize, rows: usize, reach: usize) {
    let mut out = vec![0.0; values.len()];
    for j in 0..rows {
        for i in 0..cols {
            let (a, b) = (i.saturating_sub(reach), (i + reach).min(cols - 1));
            out[j * cols + i] = values[j * cols + a..=j * cols + b].iter().sum::<f32>() / (b - a + 1) as f32;
        }
    }
    for j in 0..rows {
        let (a, b) = (j.saturating_sub(reach), (j + reach).min(rows - 1));
        for i in 0..cols {
            values[j * cols + i] = (a..=b).map(|r| out[r * cols + i]).sum::<f32>() / (b - a + 1) as f32;
        }
    }
}

fn bell(x: f32) -> f32 {
    1.0 / (1.0 + x * x)
}

impl Scene for Marble {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout::bands(BANDS)),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(BANDS);
        let levels = sound.levels_heard(BANDS);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Marble::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Marble::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{BeatInfo, Driven};

    const SIZE: Vec2 = vec2(760.0, 118.0);

    impl Driven<Marble> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (pulse, starts) = self.driver.hear(levels, seconds, BANDS);
                    self.scene.beat.pulse = pulse;
                    self.scene.starts = starts;
                }
            }
            self.scene.feed(heard, dt, size);
        }
    }

    fn bass(level: f32) -> Vec<f32> {
        let mut levels = vec![0.3; BANDS];
        levels[..3].fill(level);
        levels
    }

    /// The most the paint is stretched anywhere.
    fn most_stretch(scene: &Marble) -> f32 {
        (0..scene.map.len())
            .map(|k| (k % scene.cols, k / scene.cols))
            .filter(|&(i, j)| (MARGIN..scene.cols - MARGIN).contains(&i) && (MARGIN..DOWN - MARGIN).contains(&j))
            .map(|(i, j)| scene.stretch(i, j))
            .fold(0.0, f32::max)
    }

    #[test]
    fn noise_is_smooth_and_spans_its_range() {
        let values: Vec<f32> = (0..4000).map(|i| fbm(i as f32 * 0.037, i as f32 * 0.011, 4)).collect();
        let (low, high) = values.iter().fold((1.0f32, -1.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(low > -1.0 && high < 1.0 && low < -0.35 && high > 0.35, "{low} {high}");
        assert!(values.windows(2).all(|w| (w[0] - w[1]).abs() < 0.2));
    }

    #[test]
    fn the_paint_flows_faster_when_loud_and_never_tears() {
        // How far the paint at the nodes has come in two seconds.
        let moved = |level: f32| {
            let mut scene = Marble::new();
            scene.fit(SIZE.x / SIZE.y);
            let rest = scene.map.clone();
            let levels = vec![level; BANDS];
            for _ in 0..100 {
                scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
            }
            let mean = scene.map.iter().zip(&rest).map(|(a, b)| (*a - *b).length()).sum::<f32>()
                / rest.len() as f32;
            (mean, scene)
        };
        let (calm, _) = moved(0.2);
        let (loud, mut scene) = moved(0.9);
        assert!(calm > 0.02 && loud > 1.1 * calm && loud < 1.8 * calm, "{calm} {loud}");
        // A minute of loud music with notes: stretched, but held.
        let mut levels = vec![0.9; BANDS];
        for frame in 0..3000 {
            levels[frame % BANDS] = if frame % 7 == 0 { 1.0 } else { 0.9 };
            scene.starts = vec![0.0; BANDS];
            scene.starts[frame % BANDS] = if frame % 7 == 0 { 0.9 } else { 0.0 };
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
        }
        let most = most_stretch(&scene);
        assert!(most < 6.0, "{most}");
        assert!(scene.map.iter().all(|m| m.is_finite()));
    }

    #[test]
    fn a_long_gap_between_frames_moves_it_as_small_steps_do() {
        let run = |frames: usize| {
            let mut scene = Marble::new();
            let levels = vec![0.6; BANDS];
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
            for _ in 0..frames {
                scene.feed(Some((&levels, 0.2 / frames as f32)), 0.02, SIZE);
            }
            scene.map
        };
        let (one, ten) = (run(1), run(10));
        let worst = one.iter().zip(&ten).map(|(a, b)| (*a - *b).length()).fold(0.0, f32::max);
        assert!(worst < 0.01, "{worst}");
    }

    #[test]
    fn a_note_sets_an_eddy_turning_at_its_place_which_dies_away() {
        let mut scene = Driven::new(Marble::new());
        for _ in 0..40 {
            scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
        }
        assert!(scene.eddies.is_empty() && scene.push == 0.0);
        let mut levels = bass(0.3);
        levels[9] = 0.95;
        scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
        assert_eq!(scene.eddies.len(), 1);
        let at = scene.eddies[0].at.x / scene.aspect;
        assert!((at - (0.06 + 0.88 * 9.0 / 15.0)).abs() < 0.05, "{at}");
        // It turns up, then dies away.
        let mut eddy = Eddy { at: Vec2::ZERO, spin: 2.0, age: 0.0 };
        assert_eq!(eddy.spin(), 0.0);
        eddy.age = 1.0;
        assert!(eddy.spin() > 0.8);
        eddy.age = SPIN_LIFE;
        assert!(eddy.spin().abs() < 0.05);
        for _ in 0..(SPIN_LIFE / 0.02) as usize + 10 {
            scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
        }
        assert!(scene.eddies.is_empty());
    }

    #[test]
    fn a_beat_runs_the_colours_along_the_folds_and_lets_a_drop_open_in_the_paint() {
        // Two baths alike, a beat in one of them.
        let run = |beat: bool| {
            let mut scene = Driven::new(Marble::new());
            for _ in 0..40 {
                scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
            }
            assert_eq!(scene.push, 0.0);
            let hue = scene.hue;
            scene.feed(Some((&bass(if beat { 0.95 } else { 0.3 }), 0.02)), 0.02, SIZE);
            assert_eq!(scene.push > 0.0, beat);
            for _ in 0..25 {
                scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
            }
            (scene.hue - hue, scene.scene)
        };
        let (quiet, plain) = run(false);
        let (pushed, struck) = run(true);
        // Half a second on, most of the push is spent (the beat, not the
        // bar's first, pushes less than the whole); the calm alone runs the
        // colours little.
        assert!(quiet > 0.0 && quiet < 0.05, "{quiet}");
        assert!(pushed - quiet > 0.4 * HUE_PUSH, "{pushed} {quiet}");
        let size = [190, 30];
        let (a, b) = (plain.fields(size), struck.fields(size));
        let place = a.iter().zip(&b).map(|(a, b)| (a[1] - b[1]).abs()).sum::<f32>() / a.len() as f32;
        assert!(place > 0.1, "{place}");
        // The drop lies where it fell, in its own colour, as wide as it has
        // opened; the paint far off has none of it.
        assert!(plain.pours.is_empty() && plain.dye.iter().all(|d| *d == 0.0));
        let pour = &struck.pours[0];
        assert!(pour.radius() > 0.9 * pour.to, "{}", pour.radius());
        let dyed = |r: f32| {
            let nodes = (0..struck.dye.len()).filter(|k| {
                let far = (Marble::node(k % struck.cols, k / struck.cols) - pour.at).length() / pour.to;
                (r..r + 0.5).contains(&far)
            });
            let dyes: Vec<f32> = nodes.map(|k| struck.dye[k] * pour.pale).collect();
            dyes.iter().sum::<f32>() / dyes.len() as f32
        };
        assert!(dyed(0.0) > 0.5 && dyed(2.0).abs() < 0.02, "{} {}", dyed(0.0), dyed(2.0));
        // And the current ran faster for it, for a while.
        assert!(struck.flowed > 1.1 * plain.flowed && struck.surge < 0.3, "{}", struck.surge);
    }

    #[test]
    fn a_drop_makes_as_much_room_as_it_takes() {
        let mut pour = Pour { at: Vec2::ZERO, to: 0.2, pale: 1.0, age: 0.0 };
        assert!((pour.radius() - POUR_FROM).abs() < 1e-6 && pour.velocity(vec2(0.1, 0.0)) == Vec2::ZERO);
        pour.age = POUR_S;
        // Close round it the paint goes out as fast as the edge does, by the
        // radius over the distance; far off not at all.
        let edge = pour.velocity(vec2(pour.radius(), 0.0)).x;
        let twice = pour.velocity(vec2(2.0 * pour.radius(), 0.0)).x;
        assert!(edge > 0.1 && (0.4..0.5).contains(&(twice / edge)), "{edge} {twice}");
        assert_eq!(pour.velocity(vec2(0.0, 1.2)), Vec2::ZERO);
        pour.age = 6.0 * POUR_S;
        assert!(pour.radius() > 0.97 * pour.to && pour.velocity(vec2(0.2, 0.0)).x < 0.05);
    }

    #[test]
    fn the_veins_are_lit_by_their_band_and_go_out_after_it() {
        let mut scene = Marble::new();
        let mut levels = vec![0.2; BANDS];
        levels[12] = 0.9;
        scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
        assert!(scene.lit[12] > 0.95 && scene.lit[4] == 0.0);
        levels[12] = 0.2;
        for _ in 0..50 {
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
        }
        assert!(scene.lit[12] < 0.05, "{}", scene.lit[12]);
    }

    #[test]
    fn the_push_is_spent_alike_at_any_frame_rate() {
        let run = |frames: usize| {
            // Calm: the level adds nothing to the phase's run.
            let mut scene = Marble::new();
            let levels = vec![0.2; BANDS];
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
            scene.push = HUE_PUSH;
            for _ in 0..frames {
                scene.feed(Some((&levels, 0.6 / frames as f32)), 0.02, SIZE);
            }
            (scene.hue, scene.push)
        };
        let ((h1, p1), (h30, p30)) = (run(1), run(30));
        assert!((h1 - h30).abs() < 0.01 && (p1 - p30).abs() < 1e-4, "{h1} {h30} {p1} {p30}");
    }

    #[test]
    fn paused_it_stands_stopped_it_fades() {
        let mut scene = Driven::new(Marble::new());
        for _ in 0..20 {
            scene.feed(Some((&bass(0.6), 0.02)), 0.02, SIZE);
        }
        let (time, map, hue) = (scene.time, scene.map.clone(), scene.hue);
        scene.drawn = Some((palette::visual_for(Visual::Marble), Color32::BLACK, [2, 2]));
        scene.feed(Some((&bass(0.6), 0.0)), 0.02, SIZE);
        assert_eq!(scene.time, time);
        assert_eq!(scene.hue, hue);
        assert_eq!(scene.map, map);
        assert!(scene.drawn.is_some());
        for _ in 0..30 {
            scene.feed(None, 0.02, SIZE);
        }
        assert!(!scene.active());
    }

    #[test]
    fn the_tempo_sure_each_beat_of_the_bar_pushes_the_colours_the_first_the_most() {
        let mut scene = Marble::new();
        for frame in 0..100usize {
            let struck = frame % 25 == 0;
            scene.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            let before = scene.push;
            scene.feed(Some((&[0.5; BANDS], 0.02)), 0.02, SIZE);
            // The push added, less what this frame spent of the one before.
            let added = (scene.push - before * (-0.02 / HUE_PUSH_S).exp()) / HUE_PUSH;
            if struck {
                assert!(if frame == 0 { (added - 1.0).abs() < 1e-4 } else { added > 0.1 && added < 0.9 }, "{frame} {added}");
            } else {
                assert!(added.abs() < 1e-4, "{frame} {added}");
            }
        }
    }

    #[test]
    fn each_bath_is_another_picture() {
        let size = [60, 20];
        let picture = |seed: u32| {
            let mut scene = Marble::seeded(seed);
            scene.fit(3.0);
            scene.fields(size)
        };
        let (a, b) = (picture(1), picture(2));
        let apart = a.iter().zip(&b).map(|(a, b)| (a[0] - b[0]).abs()).sum::<f32>() / a.len() as f32;
        assert!(apart > 0.05, "{apart}");
        assert_eq!(a, picture(1));
    }

    #[test]
    fn the_map_follows_the_display_s_width() {
        let mut scene = Marble::new();
        scene.fit(4.0);
        let cols = scene.cols;
        scene.map[0] = vec2(9.0, 9.0);
        scene.fit(6.0);
        assert!(scene.cols > cols && scene.map.len() == scene.cols * DOWN);
        assert_eq!(scene.map[0], vec2(9.0, 9.0));
        assert_eq!(scene.map[scene.cols - 1], Marble::node(scene.cols - 1, 0));
        // Beyond the grid the paint lies at rest, drifted.
        scene.flowed = 0.25;
        assert_eq!(scene.taken(vec2(-0.5, 0.0)), vec2(-0.75, 0.0));
        assert_eq!(scene.taken(Marble::node(0, 0)), vec2(9.0, 9.0));
    }

    /// Frames of a few seconds of a beat with notes, drawn by hand into a
    /// PNG sheet to look at: `METALAMP_FRAMES=<file.png> cargo test
    /// marble_frames -- --ignored` (`METALAMP_THEME=light` for the light
    /// theme, `METALAMP_EVERY=<frames>` between those drawn, 40 by default).
    #[test]
    #[ignore]
    fn marble_frames() {
        let Ok(out) = std::env::var("METALAMP_FRAMES") else {
            panic!("METALAMP_FRAMES=<file.png>");
        };
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            palette::set(palette::Look {
                theme: palette::Theme::Light,
                ..Default::default()
            });
        }
        let every: usize = std::env::var("METALAMP_EVERY").ok().and_then(|e| e.parse().ok()).unwrap_or(40);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, SIZE);
        let mut scene = Driven::new(Marble::new());
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        let mut frames = Vec::new();
        let mut seed = 7u32;
        let mut notes = [0.0f32; BANDS];
        for frame in 0..(300 + 10 * every) {
            let t = frame as f32 * 0.02;
            let kick = (1.0 - (t % 0.5) / 0.12).max(0.0);
            for n in &mut notes {
                *n = (*n - 0.02 / 0.25).max(0.0);
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if seed >> 28 < 2 {
                notes[(seed >> 8) as usize % BANDS] = 0.9;
            }
            let levels: Vec<f32> = (0..BANDS)
                .map(|b| if b < 3 { 0.35 + 0.6 * kick } else { 0.45 }.max(notes[b]))
                .collect();
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
            if frame >= 300 && (frame - 300) % every == every - 1 {
                frames.push(renderer.frame(rect, palette::list_bg(), |p| scene.paint(p, rect)));
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(SIZE));
    }
}

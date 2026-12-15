//! Liquid marble (`Visual::Marble`): paints swirling in a bath, as on
//! marbled paper or in a poured acrylic. The paint is a field of noise
//! warped by itself twice (domain warping): its value is the tone, from
//! the deep paint to the pale, the first warp's the place across the
//! colours, a thin vein where the value passes a level, the slope a gloss.
//!
//! The sound moves it. The paint flows faster with the level and lurches on
//! each beat, the bass bends it further; a beat stirs it (`Stir`, a twist
//! about a point that turns up and dies away), a bar's first beat with a
//! pair turning against each other while the tempo is sure. A note starting
//! in a band drops paint (`Drop`): a disc of ink at the band's place
//! across that pushes the paint round it outwards into rings, as a drop on
//! a marbling bath does (Jaffer's drop: the area stays), and sinks away.

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::{palette, settings::Visual};

pub const BANDS: usize = 16;
/// The noise's first octave has `SCALE` cells a display height.
const SCALE: f32 = 0.85;
/// How far the warps reach, in cells: calm, and what the bass and the beat
/// add.
const WARP: f32 = 2.2;
const WARP_BASS: f32 = 1.4;
const WARP_KICK: f32 = 0.6;
/// The noise's time a second of sound: calm, and what the level and the
/// beat add.
const FLOW: f32 = 0.05;
const FLOW_LOUD: f32 = 0.22;
const FLOW_KICK: f32 = 0.45;
/// A stir: its turn at the middle (radians), its reach (heights), how fast
/// it turns up and how long it lasts (seconds).
const STIR_TURN: f32 = 2.4;
const STIR_REACH: f32 = 0.42;
const STIR_RISE: f32 = 0.14;
const STIR_LIFE: f32 = 3.6;
const STIRS: usize = 6;
/// A drop: its radius (heights) for the bass, how fast it spreads, how long
/// it lasts, the most at once and the least start that drops one.
const DROP_RADIUS: f32 = 0.24;
const DROP_RISE: f32 = 0.07;
const DROP_LIFE: f32 = 2.8;
const DROPS: usize = 8;
const DROP_FROM: f32 = 0.4;
/// The tone from the field's value, the vein's level and width there.
const TONE: f32 = 1.05;
const VEIN: f32 = 0.2;
const VEIN_WIDTH: f32 = 0.03;
/// How steep the tone stands as a surface for the gloss (heights).
const RELIEF: f32 = 0.022;
/// The picture's most pixels; the warps are worked out every `GRID`
/// pixels and drawn between.
const PIXELS: f32 = 100_000.0;
const GRID: usize = 4;

/// A twist of the paint about `at` (heights from the top left).
struct Stir {
    at: Vec2,
    turn: f32,
    reach: f32,
    age: f32,
}

impl Stir {
    /// The turn now at the middle.
    fn twist(&self) -> f32 {
        let x = (self.age / STIR_LIFE).min(1.0);
        self.turn * (1.0 - (-self.age / STIR_RISE).exp()) * (1.0 - x) * (1.0 - x)
    }
}

/// A drop of paint at `at`: `ink` its tone, `place` across the colours.
struct Drop {
    at: Vec2,
    radius: f32,
    ink: f32,
    place: f32,
    age: f32,
}

impl Drop {
    /// The radius now: spreading at once, sinking at the end.
    fn radius(&self) -> f32 {
        let x = self.age / DROP_LIFE;
        self.radius * (1.0 - (-self.age / DROP_RISE).exp()).sqrt() * (1.0 - smooth(0.6, 1.0, x))
    }

    /// How much of the ink still shows.
    fn alpha(&self) -> f32 {
        1.0 - smooth(0.45, 1.0, self.age / DROP_LIFE)
    }
}

/// A point of the display taken back to the paint before the stirs and the
/// drops: `at` in heights, and the ink over it (`ink` its share).
struct Bent {
    at: Vec2,
    ink: f32,
    tone: f32,
    place: f32,
}

pub struct Marble {
    /// The beat heard and the tempo, and the notes started in each band
    /// (`Analysis::starts`), set before each feed.
    pub beat: Beat,
    pub starts: Vec<f32>,
    /// The noise's time, the warps' reach, the level (0 to 1), smoothed.
    time: f32,
    warp: f32,
    loud: f32,
    light: f32,
    stirs: Vec<Stir>,
    drops: Vec<Drop>,
    turns: u32,
    seed: u32,
    /// The display's width in heights.
    aspect: f32,
    texture: Option<TextureHandle>,
    drawn: Option<(palette::VisualPalette, Color32, [usize; 2])>,
}

impl Default for Marble {
    fn default() -> Self {
        Self::new()
    }
}

impl Marble {
    pub fn new() -> Marble {
        Marble {
            beat: Beat::new(),
            starts: Vec::new(),
            time: 0.0,
            warp: WARP,
            loud: 0.0,
            light: 0.0,
            stirs: Vec::new(),
            drops: Vec::new(),
            turns: 0,
            seed: 0x9e37_79b9,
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

    /// Moves on with the `BANDS` levels heard and the seconds heard since
    /// the frame before (0: paused, all stands); nothing heard, by the
    /// frame's `dt` while it fades out.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
        let (levels, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                (Some(levels), seconds)
            }
            None if self.active() => (None, dt),
            None => return,
        };
        if seconds <= 0.0 {
            return;
        }
        self.drawn = None;
        self.aspect = (size.x / size.y.max(1.0)).max(0.5);
        self.beat.follow(levels.is_some(), seconds);
        for stir in &mut self.stirs {
            stir.age += seconds;
        }
        self.stirs.retain(|s| s.age < STIR_LIFE);
        for drop in &mut self.drops {
            drop.age += seconds;
        }
        self.drops.retain(|d| d.age < DROP_LIFE);
        let mut starts = std::mem::take(&mut self.starts);
        let Some(levels) = levels.filter(|l| !l.is_empty()) else {
            self.time += seconds * FLOW;
            self.light = (self.light - seconds / 0.45).max(0.0);
            if !self.active() {
                *self = Marble::new();
            }
            return;
        };
        let n = levels.len();
        let mean = |l: &[f32]| l.iter().sum::<f32>() / l.len().max(1) as f32;
        let peak = levels.iter().copied().fold(0.0, f32::max);
        let bass = ((mean(&levels[..n.div_ceil(4)]) - 0.25) / 0.6).clamp(0.0, 1.0);
        let loud = ((mean(levels) - 0.2) / 0.6).clamp(0.0, 1.0);
        self.loud += (loud - self.loud) * (1.0 - (-seconds / 0.3).exp());
        self.light = (peak * 4.0).min(1.0).max(self.light - seconds / 1.5);
        let kick = self.beat.kick();
        let warp = WARP + WARP_BASS * bass * bass + WARP_KICK * kick;
        self.warp += (warp - self.warp) * (1.0 - (-seconds / 0.25).exp());
        self.time += seconds * (FLOW + FLOW_LOUD * self.loud + FLOW_KICK * kick);

        if let Some(strength) = self.beat.struck() {
            self.stir(strength);
        }
        starts.resize(BANDS, 0.0);
        self.drop_paint(&starts);
    }

    /// A beat stirs the paint somewhere, each time the other way; the
    /// tempo sure, a bar's first beat with a pair turning against each
    /// other, which pushes the paint between them.
    fn stir(&mut self, strength: f32) {
        self.turns += 1;
        let sign = if self.turns.is_multiple_of(2) { 1.0 } else { -1.0 };
        let reach = STIR_REACH.min(0.3 * self.aspect);
        let x = (0.12 + 0.76 * self.random()) * self.aspect;
        let y = 0.3 + 0.4 * self.random();
        let turn = sign * STIR_TURN * strength.clamp(0.3, 1.0);
        if self.beat.downbeat() && self.aspect > 3.0 * reach {
            for side in [-1.0, 1.0] {
                self.stirs.push(Stir {
                    at: vec2(x + side * 0.9 * reach, y),
                    turn: turn * side,
                    reach: reach * 1.2,
                    age: 0.0,
                });
            }
        } else {
            self.stirs.push(Stir { at: vec2(x, y), turn, reach, age: 0.0 });
        }
        let extra = self.stirs.len().saturating_sub(STIRS);
        self.stirs.drain(..extra);
    }

    /// The strongest note started drops paint at its band's place, unless
    /// one has just fallen or the bath holds as many as it may.
    fn drop_paint(&mut self, starts: &[f32]) {
        let most = ((self.aspect * 1.2) as usize).clamp(2, DROPS);
        if self.drops.len() >= most || self.drops.iter().any(|d| d.age < 0.15) {
            return;
        }
        let Some((band, &hit)) = starts
            .iter()
            .enumerate()
            .filter(|(_, s)| **s >= DROP_FROM)
            .max_by(|a, b| a.1.total_cmp(b.1))
        else {
            return;
        };
        let place = band as f32 / (BANDS - 1) as f32;
        let x = (0.06 + 0.88 * place + 0.08 * (self.random() - 0.5)).clamp(0.04, 0.96);
        let y = 0.2 + 0.6 * self.random();
        let radius = DROP_RADIUS * (1.0 - 0.5 * place) * (0.6 + 0.4 * hit.min(1.0));
        self.drops.push(Drop {
            at: vec2(x * self.aspect, y),
            radius: radius.min(0.45),
            // The bands in turn drop the pale paint and the deep.
            ink: if band % 2 == 0 { 0.86 } else { 0.16 },
            place,
            age: 0.0,
        });
    }

    /// `p` (heights) taken back through the stirs, then the drops, the
    /// newest first; `pixel` is a pixel's size in heights.
    fn bent(&self, mut p: Vec2, pixel: f32) -> Bent {
        for stir in &self.stirs {
            let off = p - stir.at;
            let d2 = off.length_sq() / (stir.reach * stir.reach);
            if d2 < 9.0 {
                let (sin, cos) = (stir.twist() * (-d2).exp()).sin_cos();
                p = stir.at + vec2(off.x * cos - off.y * sin, off.x * sin + off.y * cos);
            }
        }
        // `keep`: the share of what lies under the inks seen so far.
        let (mut keep, mut tone, mut place) = (1.0f32, 0.0, 0.0);
        for drop in self.drops.iter().rev() {
            let r = drop.radius();
            if r <= 0.0 {
                continue;
            }
            let off = p - drop.at;
            let d2 = off.length_sq();
            if d2 > (r + pixel) * (r + pixel) {
                p = drop.at + off * (1.0 - r * r / d2).sqrt();
                continue;
            }
            let d = d2.sqrt();
            let cover = ((r - d) / pixel + 0.5).clamp(0.0, 1.0) * drop.alpha();
            // Paler or deeper at the middle, nearer the middle tone at the rim.
            let ink = drop.ink + (0.5 - drop.ink) * 0.5 * d2 / (r * r);
            tone += keep * cover * ink;
            place += keep * cover * drop.place;
            keep *= 1.0 - cover;
            p = if d > r { drop.at + off * (1.0 - r * r / d2).sqrt() } else { drop.at };
        }
        let ink = 1.0 - keep;
        let share = ink.max(1e-6);
        Bent { at: p, ink, tone: tone / share, place: place / share }
    }

    /// The warp at `s` (heights, already bent): the second warp's offset
    /// (cells) and the place across, the two warps' streaks.
    fn warp_at(&self, s: Vec2) -> [f32; 3] {
        let (u, t, w) = (s * SCALE, self.time, self.warp);
        let q = vec2(
            fbm(u.x + 0.3 * t, u.y + 0.1 * t, 3),
            fbm(u.x + 5.2 - 0.12 * t, u.y + 1.3 + 0.21 * t, 3),
        );
        let a = u + w * q;
        let r = vec2(
            fbm(a.x + 1.7 + 0.17 * t, a.y + 9.2, 3),
            fbm(a.x + 8.3, a.y + 2.8 - 0.13 * t, 3),
        );
        [w * r.x, w * r.y, 0.4 * q.x + 0.6 * r.y]
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if !self.active() || rect.width() < 8.0 || rect.height() < 8.0 {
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

    /// The tone, the place across and the vein of each pixel, row by row,
    /// the rows shared among the cores.
    fn fields(&self, size: [usize; 2]) -> Vec<[f32; 3]> {
        let [w, h] = size;
        let pixel = 1.0 / h as f32;
        let (gw, gh) = ((w - 1) / GRID + 2, (h - 1) / GRID + 2);
        let mut warps = vec![[0.0; 3]; gw * gh];
        warps.par_chunks_mut(gw).enumerate().for_each(|(gy, row)| {
            for (gx, warp) in row.iter_mut().enumerate() {
                let p = vec2((gx * GRID) as f32 + 0.5, (gy * GRID) as f32 + 0.5) * pixel;
                *warp = self.warp_at(self.bent(p, pixel).at);
            }
        });
        let mut fields = vec![[0.0; 3]; w * h];
        fields.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (gy, ty) = (y / GRID, (y % GRID) as f32 / GRID as f32);
            for (x, field) in row.iter_mut().enumerate() {
                let (gx, tx) = (x / GRID, (x % GRID) as f32 / GRID as f32);
                let at = |i: usize, j: usize| warps[(gy + j) * gw + gx + i];
                let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
                let warp: [f32; 3] = std::array::from_fn(|k| {
                    let top = a[k] + (b[k] - a[k]) * tx;
                    top + (c[k] + (d[k] - c[k]) * tx - top) * ty
                });
                let bent = self.bent(vec2(x as f32 + 0.5, y as f32 + 0.5) * pixel, pixel);
                let u = bent.at * SCALE + vec2(warp[0], warp[1]);
                let f = fbm(u.x, u.y, 3);
                let tone = (0.5 + TONE * f).clamp(0.0, 1.0);
                let place = (0.5 + 1.3 * warp[2]).clamp(0.0, 1.0);
                *field = [
                    tone + (bent.tone - tone) * bent.ink,
                    place + (bent.place - place) * bent.ink,
                    bell((f - VEIN) / VEIN_WIDTH) * (1.0 - bent.ink),
                ];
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
        let steep = RELIEF * h as f32 * 0.5;
        let mut image = ColorImage::filled(size, Color32::BLACK);
        image.pixels.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (up, down) = (y.saturating_sub(1) * w, (y + 1).min(h - 1) * w);
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let (left, right) = (y * w + x.saturating_sub(1), y * w + (x + 1).min(w - 1));
                let sx = (fields[right][0] - fields[left][0]) * steep;
                let sy = (fields[down + x][0] - fields[up + x][0]) * steep;
                let n = 1.0 / (1.0 + sx * sx + sy * sy).sqrt();
                let normal = [-sx * n, -sy * n, n];
                let dot = |v: [f32; 3]| normal[0] * v[0] + normal[1] * v[1] + normal[2] * v[2];
                let shade = 1.0 + 0.45 * (dot(light) - light[2]);
                let sheen = 0.22 * dot(half).max(0.0).powi(24);
                let [tone, place, vein] = fields[i];
                let (base, white) = lut.at(tone, place);
                let v = vein * 0.75;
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

/// The picture's pixels for a display of `size` pixels.
fn pixels_for(size: Vec2) -> [usize; 2] {
    let scale = (PIXELS / (size.x * size.y).max(1.0)).sqrt().min(1.0);
    [size.x, size.y].map(|v| (v * scale).round().max(2.0) as usize)
}

/// The palette's colours at the tones and places, worked out once a
/// picture: the paint's, and the veins' (the peaks').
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
        Shades {
            paint: (0..TONES * PLACES)
                .map(|k| rgb(colours.at((k / PLACES) as f32 / (TONES - 1) as f32, place(k % PLACES))))
                .collect(),
            veins: (0..PLACES).map(|j| rgb(colours.peak(place(j)))).collect(),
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

fn bell(x: f32) -> f32 {
    1.0 / (1.0 + x * x)
}

/// 0 below `a`, 1 above `b`, smooth between.
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A lattice point's value, -1 to 1.
fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (y as u32).wrapping_mul(0x1656_67b1);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h as f32 * (2.0 / u32::MAX as f32) - 1.0
}

/// Value noise: the lattice's values blended smoothly.
fn noise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let (ix, iy) = (fx as i32, fy as i32);
    let (u, v) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (a, b) = (hash(ix, iy), hash(ix.wrapping_add(1), iy));
    let (c, d) = (hash(ix, iy.wrapping_add(1)), hash(ix.wrapping_add(1), iy.wrapping_add(1)));
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

/// `octaves` of noise, each twice as fine as the last, turned, and half
/// its weight; about -1 to 1.
fn fbm(mut x: f32, mut y: f32, octaves: usize) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for _ in 0..octaves {
        sum += weight * noise(x, y);
        total += weight;
        (x, y) = (1.6 * x + 1.2 * y + 17.3, -1.2 * x + 1.6 * y + 3.1);
        weight *= 0.5;
    }
    sum / total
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

    #[test]
    fn noise_is_smooth_and_spans_its_range() {
        let values: Vec<f32> = (0..4000).map(|i| fbm(i as f32 * 0.037, i as f32 * 0.011, 4)).collect();
        let (low, high) = values.iter().fold((1.0f32, -1.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(low > -1.0 && high < 1.0 && low < -0.35 && high > 0.35, "{low} {high}");
        assert!(values.windows(2).all(|w| (w[0] - w[1]).abs() < 0.2));
    }

    #[test]
    fn a_drop_pushes_the_paint_out_keeping_its_area() {
        let mut scene = Marble::new();
        scene.drops.push(Drop {
            at: vec2(1.0, 0.5),
            radius: 0.2,
            ink: 0.9,
            place: 0.0,
            age: 1.0,
        });
        let r = scene.drops[0].radius();
        assert!(r > 0.19);
        let pixel = 0.01;
        // Outside, a ring at d came from one at the root of d² − r².
        for d in [0.25f32, 0.4, 0.8] {
            let bent = scene.bent(vec2(1.0 + d, 0.5), pixel);
            let from = (bent.at - vec2(1.0, 0.5)).length();
            assert!((from - (d * d - r * r).sqrt()).abs() < 1e-4, "{d}");
            assert_eq!(bent.ink, 0.0);
        }
        let inside = scene.bent(vec2(1.05, 0.5), pixel);
        assert!(inside.ink > 0.99 && inside.tone > 0.85);
        // It sinks away.
        scene.drops[0].age = DROP_LIFE * 0.999;
        assert!(scene.drops[0].radius() < 0.01 && scene.drops[0].alpha() < 0.01);
    }

    #[test]
    fn a_stir_turns_up_and_dies_away() {
        let mut stir = Stir { at: Vec2::ZERO, turn: 2.0, reach: 0.4, age: 0.0 };
        assert_eq!(stir.twist(), 0.0);
        stir.age = 0.5;
        assert!(stir.twist() > 1.0);
        stir.age = STIR_LIFE * 0.99;
        assert!(stir.twist().abs() < 0.01);
    }

    #[test]
    fn beats_stir_notes_drop_paint_and_both_go() {
        let mut scene = Driven::new(Marble::new());
        for _ in 0..40 {
            scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
        }
        assert!(scene.active() && scene.stirs.is_empty() && scene.drops.is_empty());
        scene.feed(Some((&bass(0.95), 0.02)), 0.02, SIZE);
        assert_eq!(scene.stirs.len(), 1);
        // The bass's own note drops paint at the left.
        assert!(scene.drops.iter().all(|d| d.place < 0.2));
        // A drop has just fallen: the next waits.
        for _ in 0..10 {
            scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
        }
        let before = scene.drops.len();
        let mut levels = bass(0.3);
        levels[9] = 0.95;
        for _ in 0..10 {
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
        }
        let places: Vec<f32> = scene.drops.iter().map(|d| d.place).collect();
        assert_eq!(scene.drops.len(), before + 1, "{places:?}");
        assert!((scene.drops[before].place - 9.0 / 15.0).abs() < 1e-6);
        for _ in 0..250 {
            scene.feed(Some((&bass(0.3), 0.02)), 0.02, SIZE);
        }
        assert!(scene.stirs.is_empty() && scene.drops.is_empty());
    }

    #[test]
    fn paused_it_stands_stopped_it_fades() {
        let mut scene = Driven::new(Marble::new());
        for _ in 0..20 {
            scene.feed(Some((&bass(0.6), 0.02)), 0.02, SIZE);
        }
        let time = scene.time;
        scene.drawn = Some((palette::visual_for(Visual::Marble), Color32::BLACK, [2, 2]));
        scene.feed(Some((&bass(0.6), 0.0)), 0.02, SIZE);
        assert_eq!(scene.time, time);
        assert!(scene.drawn.is_some());
        for _ in 0..30 {
            scene.feed(None, 0.02, SIZE);
        }
        assert!(!scene.active());
    }

    #[test]
    fn the_tempo_sure_a_bars_first_beat_stirs_a_pair() {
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
            let before = scene.stirs.len();
            scene.feed(Some((&[0.5; BANDS], 0.02)), 0.02, SIZE);
            let new = scene.stirs.len() - before.min(scene.stirs.len());
            match frame {
                0 => assert_eq!(new, 2),
                25 | 50 | 75 => assert_eq!(new, 1, "{frame}"),
                _ => assert_eq!(scene.stirs.iter().filter(|s| s.age == 0.0).count(), 0),
            }
        }
    }

    #[test]
    fn the_picture_fills_the_display_and_follows_a_stir() {
        let mut scene = Marble::new();
        scene.light = 1.0;
        let size = [190, 30];
        let tones = |scene: &Marble| scene.fields(size).iter().map(|f| f[0]).collect::<Vec<_>>();
        let plain = tones(&scene);
        assert!(plain.iter().all(|t| (0.0..=1.0).contains(t)));
        let spread = plain.iter().fold((1.0f32, 0.0f32), |(l, h), &t| (l.min(t), h.max(t)));
        assert!(spread.1 - spread.0 > 0.4, "{spread:?}");
        scene.stirs.push(Stir { at: vec2(1.0, 0.5), turn: 2.0, reach: 0.4, age: 1.0 });
        let stirred = tones(&scene);
        let changed = |x: usize| (0..30).any(|y| (plain[y * 190 + x] - stirred[y * 190 + x]).abs() > 0.02);
        assert!(changed(30));
        assert!(!changed(180));
    }

    /// Frames of a few seconds of a beat with notes, drawn by hand into a
    /// PNG sheet to look at: `METALAMP_FRAMES=<file.png> cargo test
    /// marble_frames -- --ignored` (`METALAMP_THEME=light` for the light
    /// theme).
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
        let rect = Rect::from_min_size(egui::Pos2::ZERO, SIZE);
        let mut scene = Driven::new(Marble::new());
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        let mut frames = Vec::new();
        let mut seed = 7u32;
        let mut notes = [0.0f32; BANDS];
        for frame in 0..400usize {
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
                .map(|b| if b < 3 { 0.35 + 0.6 * kick } else { 0.35 }.max(notes[b]))
                .collect();
            scene.feed(Some((&levels, 0.02)), 0.02, SIZE);
            if frame % 40 == 39 {
                frames.push(renderer.frame(rect, palette::list_bg(), |p| scene.paint(p, rect)));
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(SIZE));
    }
}

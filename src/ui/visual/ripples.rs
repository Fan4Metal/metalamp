//! Ripples: a pond at night seen from above its near shore, the moon and
//! the lights of paper lanterns afloat in it. Drops fall on it as notes
//! start in the analyzer's bands (`Analysis::starts`): the bass on the left,
//! its rings wide, slow and long-lived, the treble on the right, small and
//! quick. Each drop splashes and sends out a train of waves, circles
//! flattened by the view, smaller further back. The waves are added up at
//! each pixel, so where the rings of two drops cross they meet in bright
//! knots; their slopes turn what the water shows aside, so the moon and the
//! lanterns' lights break up and come together again as the rings pass. The
//! lanterns glow with the levels of their bands and ride the waves. A beat
//! sends one great wave in from under the near shore over the whole pond.
//! Paused, all stands; stopped, the rings run out and the pond goes dark.

use std::f32::consts::TAU;

use egui::{Color32, ColorImage, Mesh, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{Rng, blob, ellipse, glow, level_at, quad, ribbon, smoothstep, spot};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::palette;
use crate::settings::Visual;

/// The bands of the levels fed: the places drops fall at.
pub const BANDS: usize = 16;
/// The ellipses' height as a share of their width.
const SQUASH: f32 = 0.32;
/// A drop at the back is `BACK` as large and slow as one at the front.
const BACK: f32 = 0.55;
/// Drops fall between these shares of the height from the top.
const NEAREST: f32 = 0.9;
const FARTHEST: f32 = 0.3;
/// A drop's rings run `SPEED_BASS` to `SPEED_TREBLE` points a second,
/// `WAVE_BASS` to `WAVE_TREBLE` points apart, and fade in `LIFE_BASS`
/// to `LIFE_TREBLE` seconds.
const SPEED_BASS: f32 = 55.0;
const SPEED_TREBLE: f32 = 80.0;
const WAVE_BASS: f32 = 15.0;
const WAVE_TREBLE: f32 = 6.0;
const LIFE_BASS: f32 = 1.85;
const LIFE_TREBLE: f32 = 0.85;
/// The beat's single crest starts just below the near shore. At the
/// reference height it reaches the visible water in the first 20 ms.
const GREAT_FROM: f32 = 1.025;
const GREAT_SPEED: f32 = 440.0;
const GREAT_LIFE: f32 = 0.84;
/// The great wave's length, in points.
const GREAT_WAVE: f32 = 46.0;
/// A splash throws `BEADS` beads of water up to `SPLASH` points high at
/// full strength and falls in `SPLASH_S`.
const SPLASH: f32 = 13.0;
const SPLASH_S: f32 = 0.34;
const BEADS: u32 = 5;
/// Leave a splash room to open before another lands next to it.
const SEPARATION_S: f32 = 0.16;
/// A train of waves: from half a crest before the front to `CRESTS` behind
/// it, read from a table of `PARTS` parts to a crest.
const AHEAD: f32 = 0.5;
const CRESTS: f32 = 3.2;
const PARTS: f32 = 24.0;
/// A slope of 1 turns what is seen in the water `TURN` points aside.
const TURN: f32 = 15.0;
/// The water's own swell: its slope in silence, and more on a beat.
const SWELL: f32 = 0.05;
const SWELL_KICK: f32 = 0.1;
/// The moon in the water: its place (shares of the width and the height)
/// and its radius at the reference height, in points.
const MOON: [f32; 2] = [0.5, 0.36];
const MOON_RADIUS: f32 = 10.0;
/// A lantern to so many points of width, their size in points, their light
/// following their band's level within `LANTERN_S`.
const LANTERN_ROOM: f32 = 105.0;
const LANTERN: f32 = 9.0;
const LANTERN_S: f32 = 0.12;
/// The picture's pixels at most, and those of what the water shows to a
/// cell of it.
const PIXELS: f32 = 110_000.0;
const COARSE: usize = 2;
/// The light comes in `COME_S` and goes in `GO_S`.
const COME_S: f32 = 0.35;
const GO_S: f32 = 1.2;

#[derive(Clone, Copy)]
struct Drop {
    /// Where it fell: shares of the width and the height.
    x: f32,
    y: f32,
    /// Its band's place (0: the bass), its strength (0.4–1), its age.
    place: f32,
    strength: f32,
    age: f32,
    /// A beat's great wave.
    great: bool,
    /// Its splash is its own.
    seed: u32,
}

impl Drop {
    fn life(&self) -> f32 {
        if self.great {
            GREAT_LIFE
        } else {
            lerp(LIFE_BASS, LIFE_TREBLE, self.place)
        }
    }

    /// How large it is where it fell: 1 at the front.
    fn scale(&self) -> f32 {
        if self.great {
            1.0
        } else {
            lerp(BACK, 1.0, (self.y - FARTHEST) / (NEAREST - FARTHEST))
        }
    }

    /// How far out its first crest is, in points.
    fn front(&self) -> f32 {
        let speed =
            if self.great { GREAT_SPEED } else { lerp(SPEED_BASS, SPEED_TREBLE, self.place) };
        speed * self.age * self.scale()
    }

    /// From crest to crest, in points.
    fn length(&self) -> f32 {
        if self.great {
            GREAT_WAVE
        } else {
            lerp(WAVE_BASS, WAVE_TREBLE, self.place) * self.scale()
        }
    }

    /// How high its first crest stands (0 to 1).
    fn height(&self) -> f32 {
        let fade = (1.0 - self.age / self.life()).max(0.0);
        self.strength.sqrt() * fade * (self.front() / 3.0).min(1.0)
    }

    fn gone(&self) -> bool {
        self.age >= self.life()
    }
}

pub struct Ripples {
    drops: Vec<Drop>,
    /// The notes started in each band since the frame before, set by
    /// the visualizer before each feed (`Analysis::starts`).
    pub starts: Vec<f32>,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    rng: Rng,
    /// The sound heard, in seconds: the swell's clock.
    time: f32,
    /// The levels as the lanterns show them.
    levels: Vec<f32>,
    /// Something was heard since the pond last went.
    shown: bool,
    /// The light on it (0 to 1).
    lit: f32,
    texture: Option<TextureHandle>,
    /// What the texture shows (`None`: something has moved since).
    drawn: Option<(palette::VisualPalette, Color32, [usize; 2])>,
}

impl Default for Ripples {
    fn default() -> Self {
        Self::new()
    }
}

impl Ripples {
    pub fn new() -> Ripples {
        Ripples {
            drops: Vec::new(),
            starts: Vec::new(),
            beat: Beat::new(),
            rng: Rng::default(),
            time: 0.0,
            levels: vec![0.0; BANDS],
            shown: false,
            lit: 0.0,
            texture: None,
            drawn: None,
        }
    }

    /// Moves on with `heard`: the levels heard now (`BANDS`) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the rings run out for `dt`
    /// seconds.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
        let (levels, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.shown = true;
                self.lit = (self.lit + seconds / COME_S).min(1.0);
                (Some(levels), seconds)
            }
            None if self.shown => {
                if self.drops.is_empty() {
                    self.lit -= dt / GO_S;
                }
                (None, dt)
            }
            None => return,
        };
        self.drawn = None;
        let follow = 1.0 - (-seconds / LANTERN_S).exp();
        for (i, shown) in self.levels.iter_mut().enumerate() {
            let level = levels.map_or(0.0, |l| level_at(l, i as f32 / (BANDS - 1) as f32));
            *shown += (level - *shown) * follow;
        }
        self.time += seconds;
        for d in &mut self.drops {
            d.age += seconds;
        }
        self.drops.retain(|d| !d.gone());
        let mut starts = std::mem::take(&mut self.starts);
        starts.resize(BANDS, 0.0);
        // A drum often lights many adjacent bands over several frames.
        // Pick the strongest starts first, sharing space in a narrow bar.
        let gap = (68.0 / width.max(1.0)).clamp(0.13, 0.42);
        let limit = ((width / 30.0) as usize).clamp(6, 24);
        while let Some((band, &strength)) = starts.iter().enumerate()
            .filter(|(_, s)| **s > 0.0)
            .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)))
        {
            starts[band] = 0.0;
            let place = band as f32 / (BANDS - 1) as f32;
            if self.drops.iter().any(|d| !d.great && d.age < SEPARATION_S
                && (d.place - place).abs() < gap) {
                continue;
            }
            if self.drops.iter().filter(|d| !d.great).count() >= limit
                && let Some((i, _)) = self.drops.iter().enumerate().filter(|(_, d)| !d.great)
                    .max_by(|(_, a), (_, b)| (a.age / a.life()).total_cmp(&(b.age / b.life())))
            {
                self.drops.remove(i);
            }
            let x = 0.055 + 0.89 * place + self.rng.between(-0.02, 0.02);
            let y = self.rng.between(FARTHEST, NEAREST);
            self.drops.push(Drop { x, y, place, strength, age: 0.0, great: false, seed: self.rng.next() as u32 });
        }
        if let Some(strength) = self.beat.struck() {
            let x = self.rng.between(0.35, 0.65);
            self.drops.push(Drop {
                x,
                y: GREAT_FROM,
                place: 0.0,
                strength,
                age: 0.0,
                great: true,
                seed: 0,
            });
        }
        if levels.is_none() && self.lit <= 0.0 {
            *self = Ripples::new();
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.shown
    }

    /// The water, then on it the lanterns and the splashes, the ones further
    /// back first.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if !self.shown || rect.width() < 16.0 || rect.height() < 16.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Ripples);
        let ground = palette::list_bg();
        let light = smoothstep(self.lit);
        let lanterns = self.lanterns(rect.size());
        let size = pixels_for(rect.size() * painter.ctx().pixels_per_point());
        if self.drawn != Some((colours, ground, size)) {
            let image = self.water(rect.size(), size, &lanterns, colours, ground);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture =
                        Some(painter.ctx().load_texture("ripples", image, TextureOptions::LINEAR))
                }
            }
            self.drawn = Some((colours, ground, size));
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), rect, uv, Color32::WHITE.gamma_multiply(light));
        }
        let mut mesh = Mesh::default();
        let mut order: Vec<(f32, Floating)> = lanterns
            .iter()
            .map(|l| (l.y, Floating::Lantern(l)))
            .chain(
                self.drops
                    .iter()
                    .filter(|d| !d.great && d.age < SPLASH_S)
                    .map(|d| (d.y * rect.height(), Floating::Splash(d))),
            )
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, floating) in order {
            match floating {
                Floating::Lantern(l) => l.paint(&mut mesh, rect, colours, light),
                Floating::Splash(d) => splash(&mut mesh, d, rect, colours),
            }
        }
        painter.add(mesh);
    }

    /// The water's slope across and down, and its height, at a point of a
    /// display of `size` (points): the drops' waves there.
    fn at(&self, p: Vec2, size: Vec2) -> [f32; 3] {
        let scale = scale_of(size);
        let table = train();
        let mut sum = [0.0; 3];
        for d in &self.drops {
            let ring = Ring::of(d, size, scale);
            ring.add(p.x - ring.x, (p.y - ring.y) / SQUASH, &table, &mut sum);
        }
        sum
    }

    /// The lanterns afloat on a display of `size`, where the waves carry
    /// them.
    fn lanterns(&self, size: Vec2) -> Vec<Lantern> {
        let n = ((size.x / LANTERN_ROOM).round() as usize).clamp(2, 14);
        let scale = scale_of(size);
        let mut rng = Rng::default();
        (0..n)
            .map(|k| {
                let place = (k as f32 + 0.5 + rng.between(-0.32, 0.32)) / n as f32;
                // Near and far in turn, clear of the moon.
                let mut y = if k % 2 == 0 {
                    rng.between(0.2, 0.46)
                } else {
                    rng.between(0.54, 0.86)
                };
                if (place - MOON[0]).abs() * size.x < 40.0 * scale {
                    y = y.max(0.7);
                }
                let turn = self.time * rng.between(0.09, 0.17) + TAU * rng.unit();
                let still = vec2(
                    place * size.x + 9.0 * scale * turn.sin(),
                    y * size.y + 2.5 * scale * (1.3 * turn).cos(),
                );
                let [across, down, height] = self.at(still, size);
                let level = level_at(&self.levels, place);
                let flicker = 0.05 * (self.time * (5.0 + 2.0 * rng.unit()) + 7.0 * place).sin();
                let size = LANTERN * scale * lerp(0.7, 1.15, (y - 0.2) / 0.66);
                Lantern {
                    x: still.x + 4.0 * scale * across,
                    y: still.y + 3.0 * scale * down - 2.2 * scale * height,
                    tilt: (0.35 * across + 0.04 * turn.cos()).clamp(-0.5, 0.5),
                    place,
                    size,
                    light: (0.3 + 0.75 * smoothstep(1.25 * level - 0.15) + flicker).clamp(0.0, 1.0),
                }
            })
            .collect()
    }

    /// The water as a picture of `pixels` for a display of `size` points.
    fn water(
        &self,
        size: Vec2,
        pixels: [usize; 2],
        lanterns: &[Lantern],
        colours: palette::VisualPalette,
        ground: Color32,
    ) -> ColorImage {
        let [w, h] = pixels;
        let point = size.x / w as f32;
        let scale = scale_of(size);
        let shown = self.shown_in_it(size, pixels, lanterns, colours, ground);
        let dark = colours.is_dark();
        let table = train();
        let moon = vec2(MOON[0] * size.x, MOON[1] * size.y);
        let radius = MOON_RADIUS * scale;
        let moonlight = rgb(if dark { colours.peak(0.5) } else { Color32::WHITE });
        let rings: Vec<Ring> = self.drops.iter().map(|d| Ring::of(d, size, scale)).collect();
        // Across the picture: the crests' colour, and the brightest ones'.
        let dyes: Vec<[[f32; 3]; 2]> = (0..w)
            .map(|x| {
                let place = (x as f32 + 0.5) / w as f32;
                [ink(colours.at(1.0, place), dark), ink(colours.peak(place), dark)]
            })
            .collect();
        let swell = (SWELL + SWELL_KICK * self.beat.kick()) * TURN * scale;
        let (turn, t) = (TURN * scale, self.time);
        let mut out = vec![Color32::BLACK; w * h];
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let py = (y as f32 + 0.5) * size.y / h as f32;
            let mut waves = vec![[0.0f32; 3]; w];
            for ring in &rings {
                ring.add_row(py, point, &table, &mut waves);
            }
            // The swell: long waves aslant, flattened as the rings are.
            let far = py / SQUASH / scale;
            let (a, b, c) = (0.052 * far + 0.9 * t, 0.11 * far - 1.3 * t, 0.21 * far + 1.7 * t);
            for (x, (pixel, [across, down, height])) in row.iter_mut().zip(waves).enumerate() {
                let px = (x as f32 + 0.5) * point;
                let q = px / scale;
                let s1 = (0.031 * q + a).sin();
                let s2 = (b - 0.043 * q).sin();
                let s3 = (0.017 * q + c + 1.5 * s1).sin();
                let seen = vec2(
                    px + turn * across + swell * (0.6 * s1 - 0.8 * s2),
                    py + turn * SQUASH * 2.0 * down + swell * (0.5 * s2 + 0.9 * s3),
                );
                let mut c = shown.read(seen);
                let off = ((seen - moon) / radius).length();
                if off < 1.3 {
                    let disc = 0.95 * smoothstep((1.0 - off) * radius / point.max(1.0) * 0.4 + 0.5);
                    for k in 0..3 {
                        c[k] += (moonlight[k] - c[k]) * disc;
                    }
                }
                let [dye, peak] = &dyes[x];
                // A crest lit in its colour, the highest and the knots where
                // crests cross in the peaks'; a trough shows the dark below;
                // the sky's glow on the slopes that face it.
                let crest = height.max(0.0);
                let crown = (crest - 0.35).max(0.0);
                let facing = (-down).max(0.0);
                let lit = 0.42 * crest + 0.22 * facing;
                let deep = 1.0 - 0.36 * (-height).clamp(0.0, 1.0);
                for k in 0..3 {
                    if dark {
                        c[k] *= deep;
                    }
                    c[k] += dye[k] * lit + peak[k] * 0.75 * crown;
                }
                let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                *pixel = Color32::from_rgb(r, g, b);
            }
        });
        ColorImage::new([w, h], out)
    }

    /// What still water shows: the sky's glow, brighter far off, the moon
    /// with its path, and the lanterns' lights under them.
    fn shown_in_it(
        &self,
        size: Vec2,
        pixels: [usize; 2],
        lanterns: &[Lantern],
        colours: palette::VisualPalette,
        ground: Color32,
    ) -> Shown {
        let dark = colours.is_dark();
        let cells = pixels.map(|n| n.div_ceil(COARSE).max(2));
        let cell = vec2(size.x / cells[0] as f32, size.y / cells[1] as f32);
        let scale = scale_of(size);
        let paper = rgb(ground);
        let moon = vec2(MOON[0] * size.x, MOON[1] * size.y);
        let radius = MOON_RADIUS * scale;
        let kick = self.beat.kick();
        let moonlight = rgb(if dark { colours.at(1.0, 0.5) } else { Color32::WHITE });
        let skies: Vec<[f32; 3]> = (0..cells[0])
            .map(|x| ink(colours.at(0.75, (x as f32 + 0.5) / cells[0] as f32), dark))
            .collect();
        let lights: Vec<([f32; 3], [f32; 3])> = lanterns
            .iter()
            .map(|l| (ink(colours.at(1.0, l.place), dark), ink(colours.peak(l.place), dark)))
            .collect();
        let mut out = vec![[0.0f32; 3]; cells[0] * cells[1]];
        out.par_chunks_mut(cells[0]).enumerate().for_each(|(j, row)| {
            let y = (j as f32 + 0.5) * cell.y;
            let v = y / size.y;
            let sky = 0.1 + 0.26 * (1.0 - v) * (1.0 - v);
            for (i, c) in row.iter_mut().enumerate() {
                let x = (i as f32 + 0.5) * cell.x;
                *c = paper;
                let mut add = |dye: &[f32; 3], amount: f32| {
                    for k in 0..3 {
                        c[k] += dye[k] * amount;
                    }
                };
                add(&skies[i], sky);
                for (l, (dye, peak)) in lanterns.iter().zip(&lights) {
                    // A streak down from the lantern, and a glow about it.
                    let (dx, dy) = ((x - l.x) / l.size, (y - l.y) / l.size);
                    if dx.abs() > 5.0 || !(-3.0..8.0).contains(&dy) {
                        continue;
                    }
                    let streak = (-3.2 * dx * dx).exp() * bump(dy, 0.0, 7.5);
                    add(peak, 0.75 * l.light * streak * (-0.35 * dy.max(0.0)).exp());
                    add(dye, l.light * (0.55 * streak + 0.3 * (-0.22 * (dx * dx + 2.0 * dy * dy)).exp()));
                }
                // The moon's halo and its path towards the viewer.
                let (dx, dy) = ((x - moon.x) / radius, (y - moon.y) / radius);
                let off = dx * dx + dy * dy;
                let halo = 0.42 * (-0.2 * off).exp() + 0.14 * (-0.025 * off).exp();
                let path = 0.24 * (-0.6 * dx * dx).exp() * bump(dy, 0.0, (size.y - moon.y) / radius + 2.0);
                let amount = (halo + path) * (0.75 + 0.6 * kick);
                for k in 0..3 {
                    c[k] += (moonlight[k] - c[k]) * amount.min(1.0);
                }
            }
        });
        Shown { cells, cell, colours: out }
    }
}

/// What floats on the water or jumps from it.
enum Floating<'a> {
    Lantern(&'a Lantern),
    Splash(&'a Drop),
}

/// What still water shows, in cells of `cell` points.
struct Shown {
    cells: [usize; 2],
    cell: Vec2,
    colours: Vec<[f32; 3]>,
}

impl Shown {
    fn read(&self, p: Vec2) -> [f32; 3] {
        let [w, h] = self.cells;
        let x = (p.x / self.cell.x - 0.5).clamp(0.0, (w - 1) as f32);
        let y = (p.y / self.cell.y - 0.5).clamp(0.0, (h - 1) as f32);
        let (i, j) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
        let (u, v) = (x - i as f32, y - j as f32);
        let at = j * w + i;
        let (a, b) = (&self.colours[at], &self.colours[at + 1]);
        let (c, d) = (&self.colours[at + w], &self.colours[at + w + 1]);
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * u;
            let low = c[k] + (d[k] - c[k]) * u;
            top + (low - top) * v
        })
    }
}

/// A drop's waves on a display, in its points.
struct Ring {
    x: f32,
    y: f32,
    front: f32,
    /// Crests to a point.
    fine: f32,
    height: f32,
}

impl Ring {
    fn of(d: &Drop, size: Vec2, scale: f32) -> Ring {
        Ring {
            x: d.x * size.x,
            y: d.y * size.y,
            front: d.front() * scale,
            fine: 1.0 / (d.length() * scale).max(3.0),
            height: d.height(),
        }
    }

    /// The radii its waves lie between.
    fn reach(&self) -> (f32, f32) {
        ((self.front - CRESTS / self.fine).max(0.0), self.front + AHEAD / self.fine)
    }

    /// Adds its wave (slopes across and down, height) `dx` across and `dy`
    /// down from where it fell, the view's flattening undone.
    #[inline]
    fn add(&self, dx: f32, dy: f32, table: &[[f32; 2]], to: &mut [f32; 3]) {
        let r = (dx * dx + dy * dy).sqrt();
        let behind = ((self.front - r) * self.fine + AHEAD) * PARTS;
        if behind <= 0.0 {
            return;
        }
        let i = behind as usize;
        if i + 1 >= table.len() {
            return;
        }
        let t = behind - i as f32;
        let height = self.height * (table[i][0] + (table[i + 1][0] - table[i][0]) * t);
        let slope = self.height * (table[i][1] + (table[i + 1][1] - table[i][1]) * t);
        let out = slope / r.max(1.0);
        to[0] += out * dx;
        to[1] += out * dy;
        to[2] += height;
    }

    /// Adds it to a row of pixels `point` points wide, `y` points down.
    fn add_row(&self, y: f32, point: f32, table: &[[f32; 2]], row: &mut [[f32; 3]]) {
        let (inner, outer) = self.reach();
        let dy = (y - self.y) / SQUASH;
        if self.height < 0.01 || dy.abs() >= outer {
            return;
        }
        let half = (outer * outer - dy * dy).sqrt();
        let hole = (inner * inner - dy * dy).max(0.0).sqrt();
        let n = row.len();
        let pixel = |x: f32| ((x / point).max(0.0) as usize).min(n);
        for (from, to) in [(self.x - half, self.x - hole), (self.x + hole, self.x + half)] {
            for (i, wave) in row.iter_mut().enumerate().take(pixel(to)).skip(pixel(from)) {
                self.add((i as f32 + 0.5) * point - self.x, dy, table, wave);
            }
        }
    }
}

/// A train of waves from `AHEAD` before the front on: the height, and the
/// slope outwards in shares of the steepest.
fn train() -> Vec<[f32; 2]> {
    let height = |x: f32| {
        let grown = smoothstep((x + AHEAD) / (1.6 * AHEAD));
        let end = smoothstep((CRESTS - x) / 0.8);
        (TAU * x).cos() * grown * end * (-0.62 * x.max(0.0)).exp()
    };
    let n = ((AHEAD + CRESTS) * PARTS) as usize + 1;
    (0..n)
        .map(|i| {
            let x = i as f32 / PARTS - AHEAD;
            // Further out is less far behind the front.
            [height(x), (height(x - 0.01) - height(x + 0.01)) / 0.02 / TAU]
        })
        .collect()
}

/// A paper lantern afloat: its place in points, its tilt, its place across
/// (0 to 1), its size and its light.
struct Lantern {
    x: f32,
    y: f32,
    tilt: f32,
    place: f32,
    size: f32,
    light: f32,
}

impl Lantern {
    fn paint(&self, mesh: &mut Mesh, rect: Rect, colours: palette::VisualPalette, lit: f32) {
        let dark = colours.is_dark();
        let ground = palette::list_bg();
        let foot = rect.min + vec2(self.x, self.y);
        let up = Vec2::angled(self.tilt - TAU / 4.0) * self.size;
        let side = Vec2::angled(self.tilt) * self.size;
        let dye = colours.at(1.0, self.place);
        let peak = if dark { colours.peak(self.place) } else { Color32::WHITE };
        let light = self.light * lit;
        ellipse(mesh, foot + up * 0.6, Vec2::splat(self.size * 2.8), glow(dye, 0.45 * light, dark));
        let at = |x: f32, y: f32| foot + side * x + up * y;
        let shown = |c: Color32| ground.lerp_to_gamma(c, lit);
        // Its raft, then the paper: white low in the middle, where the flame
        // is, over to the dye at the sides and its shade at the top.
        let shade = if dark { Color32::BLACK } else { ground };
        blob(mesh, at(0.0, 0.0), vec2(0.6, 0.13) * self.size, self.tilt, shown(dye.lerp_to_gamma(Color32::BLACK, 0.6)));
        let bright = 0.45 + 0.55 * self.light;
        let paper = shown(shade.lerp_to_gamma(dye, bright));
        let heart = shown(shade.lerp_to_gamma(dye, bright).lerp_to_gamma(peak, 0.95 * self.light));
        let top = shown(shade.lerp_to_gamma(dye, 0.72 * bright));
        for s in [-1.0, 1.0] {
            quad(mesh, [at(0.0, 0.5), at(s * 0.47, 0.5), at(s * 0.4, 0.06), at(0.0, 0.06)], [heart, paper, paper, heart]);
            quad(mesh, [at(0.0, 1.3), at(s * 0.5, 1.22), at(s * 0.47, 0.5), at(0.0, 0.5)], [paper, top, paper, heart]);
            // A soft edge.
            let edge = [at(s * 0.4, 0.06), at(s * 0.47, 0.5), at(s * 0.5, 1.22), at(0.0, 1.3)];
            ribbon(mesh, &edge, |_| 0.6, |i, _| if i < 2 { paper } else { top }, true);
        }
    }
}

/// The splash of a drop that has just fallen: a flash, a jet and beads
/// thrown out of it.
fn splash(mesh: &mut Mesh, d: &Drop, rect: Rect, colours: palette::VisualPalette) {
    let dark = colours.is_dark();
    let scale = scale_of(rect.size()) * d.scale();
    let centre = rect.min + vec2(d.x * rect.width(), d.y * rect.height());
    let t = d.age / SPLASH_S;
    let (dye, peak) = (colours.at(1.0, d.place), colours.peak(d.place));
    let fade = 1.0 - t * t;
    let flash = (6.0 + 9.0 * d.strength) * scale;
    ellipse(mesh, centre, vec2(flash, flash * 0.55), glow(dye, 0.7 * (1.0 - t), dark));
    let high = SPLASH * scale * d.strength;
    // Up and down again, thrown out as they go.
    let arc = |up: f32| 4.0 * t * (1.0 - t) * up;
    let mut rng = d.seed;
    for k in 0..BEADS {
        rng = rng.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15);
        let own = (rng >> 16) as f32 / 65536.0;
        let way = TAU * (k as f32 + own) / BEADS as f32;
        let out = vec2(way.cos(), way.sin() * SQUASH) * (3.0 + 8.0 * own) * scale * t;
        let at = centre + out - vec2(0.0, arc(high * (0.35 + 0.5 * own)));
        spot(mesh, at, (1.0 + 0.9 * own) * scale.sqrt(), glow(peak, 0.9 * fade, dark));
    }
    let top = centre - vec2(0.0, arc(high));
    spot(mesh, top, (1.9 + 1.2 * d.strength) * scale.sqrt(), glow(peak, fade, dark));
    let foot = vec2(1.3 * scale, 0.0);
    let c = glow(peak, 0.7 * fade, dark);
    quad(mesh, [top, top, centre + foot, centre - foot], [c, c, Color32::TRANSPARENT, Color32::TRANSPARENT]);
}

/// How large all is on a display of `size`: 1 at a height of 88 points.
fn scale_of(size: Vec2) -> f32 {
    (size.y / 88.0).min(size.x / 360.0).clamp(0.38, 1.3)
}

/// The picture's size for a display of `size` pixels.
fn pixels_for(size: Vec2) -> [usize; 2] {
    let share = (PIXELS / (size.x * size.y).max(1.0)).sqrt().min(1.0);
    [size.x, size.y].map(|v| ((v * share).round() as usize).clamp(4, 4096))
}

fn rgb(c: Color32) -> [f32; 3] {
    [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0)
}

/// What a light of colour `c` adds to the ground: itself on a dark one, on
/// a light one what it takes away.
fn ink(c: Color32, dark: bool) -> [f32; 3] {
    if dark { rgb(c) } else { rgb(c).map(|v| 0.8 * (v - 1.0)) }
}

/// 1 between `from` and `to`, falling to 0 within a unit at either end.
fn bump(x: f32, from: f32, to: f32) -> f32 {
    smoothstep(x - from + 0.5) * smoothstep(to - x)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

impl Scene for Ripples {
    fn needs(&self, size: egui::Vec2) -> Needs {
        let _ = size;
        Needs {
            onsets: Some(OnsetLayout::bands(BANDS)),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(BANDS);
        let levels = sound.levels_heard(BANDS);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Ripples::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Ripples::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Ripples> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (beat, starts) = self.driver.hear(levels, seconds, BANDS);
                    self.scene.beat.pulse = beat;
                    self.scene.starts = starts;
                }
            }
            self.scene.feed(heard, dt, width);
        }
    }


    /// Under a beat's least bass: no great wave.
    fn quiet() -> Vec<f32> {
        vec![0.2; BANDS]
    }

    #[test]
    fn a_note_drops_where_its_band_lies() {
        let mut r = Driven::new(Ripples::new());
        for _ in 0..20 {
            r.feed(Some((&quiet(), 0.02)), 0.02, 760.0);
        }
        assert!(r.drops.is_empty());
        let mut notes = quiet();
        // Above the bands a beat listens to.
        notes[3] = 0.9;
        notes[BANDS - 2] = 0.9;
        r.feed(Some((&notes, 0.02)), 0.02, 760.0);
        assert_eq!(r.drops.len(), 2);
        let (bass, treble) = (r.drops[0], r.drops[1]);
        assert!(bass.x < 0.25 && treble.x > 0.8);
        assert!((FARTHEST..=NEAREST).contains(&bass.y));
        // The bass's rings spread wider and live longer.
        r.feed(Some((&notes, 0.5)), 0.5, 760.0);
        let gap = |d: &Drop| d.length() / d.scale();
        assert!(gap(&r.drops[0]) > gap(&r.drops[1]));
        assert!(r.drops[0].life() > r.drops[1].life());
        // Held: no more drops; paused: all stands.
        assert_eq!(r.drops.len(), 2);
        let age = r.drops[0].age;
        r.feed(Some((&notes, 0.0)), 0.5, 760.0);
        assert_eq!(r.drops[0].age, age);
    }

    #[test]
    fn compact_pond_separates_and_limits_simultaneous_drops() {
        let mut r = Driven::new(Ripples::new());
        for _ in 0..8 {
            for _ in 0..10 {
                r.feed(Some((&quiet(), 0.02)), 0.02, 164.0);
            }
            r.feed(Some((&[1.0; BANDS], 0.02)), 0.02, 164.0);
            let fresh: Vec<_> = r.drops.iter().filter(|d| !d.great && d.age == 0.0).collect();
            assert!((1..=3).contains(&fresh.len()));
            assert!(fresh.windows(2).all(|p| (p[0].place - p[1].place).abs() >= 0.4));
            assert!(r.drops.iter().filter(|d| !d.great).count() <= 6);
        }
    }

    #[test]
    fn a_beat_sends_a_great_wave() {
        let mut r = Driven::new(Ripples::new());
        for _ in 0..30 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, 760.0);
        }
        let mut kick = vec![0.3; BANDS];
        kick[..3].fill(0.95);
        r.feed(Some((&kick, 0.02)), 0.02, 760.0);
        r.feed(Some((&kick, 0.02)), 0.02, 760.0);
        let wave = r.drops.iter().find(|d| d.great).unwrap();
        assert!(wave.front() * SQUASH > (wave.y - 1.0) * 88.0 && wave.height() > 0.5);
    }

    #[test]
    fn a_drops_waves_follow_one_another_and_fade() {
        let size = vec2(760.0, 88.0);
        let mut r = Ripples::new();
        let d = Drop {
            x: 0.5,
            y: NEAREST,
            place: 0.0,
            strength: 1.0,
            age: 0.8,
            great: false,
            seed: 1,
        };
        r.drops.push(d);
        let centre = vec2(d.x * size.x, d.y * size.y);
        let out = |r: &Ripples, points: f32| r.at(centre + vec2(points, 0.0), size);
        let (front, long) = (d.front(), d.length());
        // The first crest, a trough behind it, a lower crest behind that.
        let [_, _, first] = out(&r, front);
        let [_, _, trough] = out(&r, front - 0.5 * long);
        let [_, _, second] = out(&r, front - long);
        assert!(first > 0.3 && trough < -0.1 && second > 0.1 && second < first);
        assert_eq!(out(&r, front + long), [0.0; 3]);
        // It falls away outwards, on either side.
        assert!(out(&r, front + 0.2 * long)[0] < -0.1 && out(&r, -front - 0.2 * long)[0] > 0.1);
        // The same waves by rows as at a point.
        let table = train();
        let mut row = vec![[0.0; 3]; 760];
        Ring::of(&d, size, 1.0).add_row(centre.y, 1.0, &table, &mut row);
        for (x, wave) in row.iter().enumerate() {
            let there = r.at(vec2(x as f32 + 0.5, centre.y), size);
            for k in 0..3 {
                assert!((wave[k] - there[k]).abs() < 0.02, "{x}: {wave:?} {there:?}");
            }
        }
        // Two drops' crests add up where they meet.
        r.drops.push(Drop { x: d.x + 2.0 * front / size.x, ..d });
        assert!((out(&r, front)[2] - 2.0 * first).abs() < 0.02);
        let old = Drop { age: 1.7, ..d };
        assert!(old.height() < 0.3 * d.height());
        assert!(Drop { age: 7.0, ..d }.gone());
    }

    #[test]
    fn the_lanterns_glow_with_their_bands_and_ride_the_waves() {
        let size = vec2(760.0, 118.0);
        let mut r = Ripples::new();
        let mut levels = [0.2; BANDS];
        levels[..4].fill(0.9);
        for _ in 0..40 {
            r.feed(Some((&levels, 0.02)), 0.02, size.x);
        }
        let still = r.lanterns(size);
        assert!((5..=9).contains(&still.len()));
        assert!(still[0].light > still[still.len() - 1].light + 0.3);
        for l in &still {
            assert!((0.0..size.x).contains(&l.x) && (0.1 * size.y..size.y).contains(&l.y));
        }
        // A great wave under it moves one.
        r.drops.push(Drop { x: 0.5, y: GREAT_FROM, place: 0.0, strength: 1.0, age: 0.25, great: true, seed: 0 });
        let moved = r.lanterns(size);
        assert!(still.iter().zip(&moved).any(|(a, b)| (a.y - b.y).abs() > 0.5));
        // The narrow bar's display has two.
        assert_eq!(r.lanterns(vec2(164.0, 36.0)).len(), 2);
    }

    #[test]
    fn stopped_the_rings_run_out_and_the_pond_goes() {
        let mut r = Driven::new(Ripples::new());
        r.feed(Some((&quiet(), 0.02)), 0.02, 760.0);
        r.feed(Some((&[1.0; BANDS], 0.02)), 0.02, 760.0);
        assert!(!r.drops.is_empty());
        for _ in 0..200 {
            r.feed(None, 0.05, 760.0);
        }
        assert!(!r.active());
    }
}

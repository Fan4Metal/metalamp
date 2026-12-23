//! Sound sand. Standing waves on a plate form a figure, as Chladni's:
//! grains drift to the still lines between the vibrating regions, which
//! glow. A beat runs over the plate as a wave and tosses the grains up as
//! it passes; they fall back into the same figure, or into the one of a
//! new chord, which spreads behind the wave. The louder the music, the
//! finer the figure, and its lines swell and shrink with the sound.
//! While the tempo is sure (`BeatInfo::locked`) the kicks are the beats of
//! the bar (`BeatInfo::hit`) and a new figure waits for every fourth.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use crate::audio::analysis::Needs;
use super::scene::{Beat, Scene, Sound};
use super::draw::{Rng, glow};
use crate::{palette, settings::Visual};

pub const BANDS: usize = 24;
/// The figure's nodes across and down a display's height: the field is
/// worked out at them once a figure, then read between them.
const ROWS: usize = 30;
const MAX_COLS: usize = 400;
/// How fine the figure is at each loudness.
const FINE: [f32; 3] = [0.75, 1.0, 1.25];
/// The mean level (over `LOUD_S`) from which the figure is a step finer,
/// and how far below it goes back.
const LOUD: [f32; 2] = [0.38, 0.6];
const LOUD_BACK: f32 = 0.06;
const LOUD_S: f32 = 2.0;
/// A figure's fineness changes no sooner than this after the last change.
const FINE_HELD_S: f32 = 4.0;
/// The wave of a beat, in heights a second.
const WAVE: f32 = 13.0;
/// The fall of a grain, in heights a second squared.
const FALL: f32 = 13.0;

/// The waves of a figure.
#[derive(Clone, Copy)]
enum Waves {
    /// A square plate's: two pairs of harmonics and their sign.
    Square(f32, f32, f32),
    /// Waves in this many directions evenly about: a star in the middle
    /// and a lace about it that never quite repeats.
    Star(usize, f32),
    /// Rings crossed by petals, a rosette repeated along a wide display.
    Rosette(f32, f32),
}

/// One figure per pitch class.
const FIGURES: [Waves; 12] = [
    Waves::Star(5, 4.6), Waves::Square(3., 1., -1.), Waves::Rosette(6., 4.2),
    Waves::Square(4., 2., 1.), Waves::Star(6, 4.6), Waves::Rosette(8., 5.0),
    Waves::Square(5., 1., 1.), Waves::Rosette(10., 4.4), Waves::Square(5., 3., -1.),
    Waves::Star(7, 5.0), Waves::Rosette(4., 3.6), Waves::Square(4., 1., -1.),
];

impl Waves {
    /// The displacement at `p` (in heights from the middle), about -1..1,
    /// the figure `fine` times as fine, on a plate `aspect` heights wide.
    fn at(self, p: Vec2, fine: f32, aspect: f32) -> f32 {
        match self {
            Waves::Square(a, b, sign) => {
                let (a, b) = (a * PI * fine, b * PI * fine);
                0.5 * ((a * p.x).cos() * (b * p.y).cos()
                    + sign * (b * p.x).cos() * (a * p.y).cos())
            }
            Waves::Star(n, k) => {
                let k = k * PI * fine;
                let sum: f32 = (0..n)
                    .map(|i| (k * Vec2::angled(PI * i as f32 / n as f32).dot(p)).cos())
                    .sum();
                1.6 * sum / n as f32 - 0.1
            }
            Waves::Rosette(petals, k) => {
                // An odd number of rosettes, one in the middle.
                let cells = 2.0 * ((aspect / 2.0 - 1.0) / 2.0).round().max(0.0) + 1.0;
                let wide = aspect / cells;
                let x = ((p.x / wide + 0.5).rem_euclid(1.0) - 0.5) * wide;
                let r = x.hypot(p.y);
                // The more petals, the farther out they open.
                let turn = (petals * p.y.atan2(x)).cos();
                0.6 * ((k * PI * fine * r).cos() + 0.75 * turn * (r * 21.0 / petals).min(1.0))
            }
        }
    }
}

/// A figure's displacement at the nodes of a grid over the display.
#[derive(Clone, Default)]
struct Field {
    root: usize,
    fine: usize,
    cols: usize,
    aspect: f32,
    /// Coarser on a low display, whose lines would run together (1: not).
    small: f32,
    at: Vec<f32>,
}

impl Field {
    fn new(root: usize, fine: usize, size: Vec2) -> Field {
        let (aspect, small) = (size.x / size.y, Self::small(size));
        let cols = ((ROWS as f32 * aspect) as usize).clamp(4, MAX_COLS);
        let waves = FIGURES[root];
        let mut at = Vec::with_capacity((cols + 1) * (ROWS + 1));
        for y in 0..=ROWS {
            for x in 0..=cols {
                let p = vec2(
                    (x as f32 / cols as f32 - 0.5) * aspect,
                    y as f32 / ROWS as f32 - 0.5,
                );
                at.push(waves.at(p, FINE[fine] * small, aspect));
            }
        }
        Field { root, fine, cols, aspect, small, at }
    }

    fn small(size: Vec2) -> f32 {
        (size.y / 80.0).clamp(0.6, 1.0)
    }

    /// The displacement at `pos` (shares of the display) and its slope,
    /// per height.
    fn read(&self, pos: Vec2) -> (f32, Vec2) {
        let fx = pos.x.clamp(0.0, 1.0) * self.cols as f32;
        let fy = pos.y.clamp(0.0, 1.0) * ROWS as f32;
        let (x, y) = ((fx as usize).min(self.cols - 1), (fy as usize).min(ROWS - 1));
        let (tx, ty) = (fx - x as f32, fy - y as f32);
        let i = y * (self.cols + 1) + x;
        let j = i + self.cols + 1;
        let (a, b, c, d) = (self.at[i], self.at[i + 1], self.at[j], self.at[j + 1]);
        let (top, low) = (a + (b - a) * tx, c + (d - c) * tx);
        let across = (b - a) * (1.0 - ty) + (d - c) * ty;
        (
            top + (low - top) * ty,
            vec2(across * self.cols as f32 / self.aspect, (low - top) * ROWS as f32),
        )
    }

    /// A step from `pos` towards a still line, in heights, and how far the
    /// plate swings there (0 on a line, about 1 at most). `swell` moves the
    /// lines apart or together.
    fn towards_line(&self, pos: Vec2, swell: f32) -> (Vec2, f32) {
        let (u, slope) = self.read(pos);
        let u = u - swell;
        let step = slope * (-u / (slope.length_sq() + 1.5));
        let long = step.length();
        (if long > 0.12 { step * (0.12 / long) } else { step }, u.abs())
    }
}

struct Grain {
    /// Position in shares of the display, velocity in heights per second.
    pos: Vec2,
    origin: Vec2,
    velocity: Vec2,
    /// Above the plate, in heights, and how fast it rises.
    up: f32,
    rise: f32,
    phase: f32,
    size: f32,
    /// Lighter or darker than the scheme's colour there, -1..1.
    tone: f32,
    /// How much farther than most it hops: a few light grains, dust,
    /// lie scattered between the lines.
    loose: f32,
    /// Half the speck's long diagonal, as a unit direction and the share
    /// of it the short one has: an irregular rhombus.
    corner: Vec2,
    narrow: f32,
    /// The light on the heap's side it lies on, -1..1.
    shade: f32,
}

/// A beat's wave running over the plate from two places as far either
/// side of the middle (or from the middle).
struct Wave {
    from: f32,
    age: f32,
    strength: f32,
    /// It brings the new figure.
    turns: bool,
}

impl Wave {
    /// How far `pos` is from where it started, in heights.
    fn distance(&self, pos: Vec2, aspect: f32) -> f32 {
        let x = ((pos.x - 0.5) * aspect).abs();
        (x - self.from * aspect).hypot(pos.y - 0.5)
    }
}

#[derive(Default)]
pub struct Sand {
    grains: Vec<Grain>,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    rng: Rng,
    pitch: [f32; 12],
    /// The figure's root and fineness; `field` is theirs, `last` the one
    /// before, still there ahead of the wave that `turns` it.
    mode: usize,
    fine: usize,
    field: Field,
    last: Field,
    waves: Vec<Wave>,
    beats: usize,
    /// Seconds since the last wave started.
    rested: f32,
    /// The grains lying at each node of the field: the heaps.
    heaps: Vec<f32>,
    held: f32,
    /// Seconds since the last kick.
    since_kick: f32,
    light: f32,
    treble: f32,
    /// The mean level now and over `LOUD_S`.
    body: f32,
    loud: f32,
    swell: f32,
    time: f32,
}

/// How well a chord on each root, major or minor, fits the classes'
/// powers: the root counts most, then the fifth, then the third.
fn chords(pitch: &[f32; 12]) -> [f32; 12] {
    std::array::from_fn(|r| {
        let at = |i: usize| pitch[(r + i) % 12];
        at(0) + 0.6 * at(7) + 0.5 * at(4).max(at(3))
    })
}

impl Sand {
    pub fn active(&self) -> bool {
        !self.grains.is_empty()
    }

    /// Sets the figure of `mode` at once, `fine` 0 to 2.
    #[cfg(test)]
    pub fn show(&mut self, mode: usize, fine: usize) {
        (self.mode, self.fine, self.held) = (mode, fine, 0.0);
        self.field = Field::new(mode, fine, vec2(100.0 * self.field.aspect, 100.0));
        self.waves.clear();
    }

    #[cfg(test)]
    pub fn loud(&self) -> f32 {
        self.loud
    }

    #[cfg(test)]
    pub fn figure(&self) -> (usize, f32) {
        (self.mode, self.since_kick)
    }

    pub fn feed(&mut self, heard: Option<(&[f32], &[f32; 12])>, dt: f32, size: Vec2) {
        if dt <= 0.0 {
            return;
        }
        let Some((levels, chroma)) = heard else {
            self.light = (self.light - dt / 0.55).max(0.0);
            if self.light == 0.0 && self.active() {
                *self = Self::default();
            }
            return;
        };

        // The figure follows the chord's root, not the loudest note, so a
        // melody over a chord keeps it; a new chord, once it wins clearly,
        // takes over on the next kick, which throws the grains into the new
        // figure (by itself when the music has no beat). A change of chord
        // changes the force on the grains, never their positions directly.
        self.time += dt;
        self.held += dt;
        self.beat.follow(true, dt);
        let locked = self.beat.locked();
        let kick = self.beat.struck();
        self.since_kick = if kick.is_some() { 0.0 } else { self.since_kick + dt };
        for (mean, &level) in self.pitch.iter_mut().zip(chroma) {
            *mean += (level * level - *mean) * (1.0 - (-dt / 0.3).exp());
        }
        let fit = chords(&self.pitch);
        let (best, &score) = fit.iter().enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        // Without a beat, arpeggios would turn it over every moment: a
        // figure then stays longer. The tempo sure, on every fourth beat.
        let due = if locked {
            self.beat.downbeat() && self.held >= 0.6
        } else if kick.is_some() {
            self.held >= 0.6
        } else {
            self.since_kick > 1.5 && self.held >= 1.5
        };
        let body = levels.iter().sum::<f32>() / levels.len().max(1) as f32;
        let first = !self.active();
        self.body += (body - self.body) * (1.0 - (-dt / 0.06).exp());
        let ease = if first { 1.0 } else { 1.0 - (-dt / LOUD_S).exp() };
        self.loud += (body - self.loud) * ease;
        let fine = LOUD.iter().enumerate()
            .filter(|&(i, &from)| {
                self.loud > if self.fine > i { from - LOUD_BACK } else { from }
            })
            .count();
        let (was, was_fine) = (self.mode, self.fine);
        if (first && score > 0.0) || (due && score > fit[self.mode] * 1.15 + 0.02) {
            self.mode = best;
            self.fine = fine;
        } else if due && self.held >= FINE_HELD_S {
            self.fine = fine;
        }
        let turned = (self.mode, self.fine) != (was, was_fine);
        if turned {
            self.held = 0.0;
        }
        // The lines swell with the sound, against its mean.
        let swell = (1.5 * (self.body - self.loud)).clamp(-0.22, 0.22) + 0.1 * self.beat.kick();
        self.swell += (swell - self.swell) * (1.0 - (-dt / 0.09).exp());
        let highs = levels[2 * BANDS / 3..].iter().copied().fold(0.0, f32::max);
        self.treble = highs.max(self.treble - dt * 4.0);
        let energy = levels.iter().copied().fold(0.0, f32::max);
        self.light = (energy * 1.7).min(1.0).max(self.light - dt);
        if self.light == 0.0 || size.x < 8.0 || size.y < 8.0 {
            return;
        }

        let aspect = size.x / size.y;
        if self.field.at.is_empty()
            || (self.field.aspect, self.field.small) != (aspect, Field::small(size))
        {
            self.field = Field::new(self.mode, self.fine, size);
            self.last = Field::default();
        } else if (self.field.root, self.field.fine) != (self.mode, self.fine) {
            let new = Field::new(self.mode, self.fine, size);
            self.last = std::mem::replace(&mut self.field, new);
        }
        self.run_waves(kick, turned && !first, aspect, dt);

        let area = (size.y * 0.11).clamp(5.0, 11.0);
        let count = ((size.x * size.y / area) as usize).clamp(320, 9000);
        self.grains.truncate(count);
        while self.grains.len() < count {
            let origin = vec2(self.rng.unit(), self.rng.unit());
            self.grains.push(Grain {
                pos: origin,
                origin,
                velocity: Vec2::ZERO,
                up: 0.0,
                rise: 0.0,
                phase: self.rng.unit() * TAU,
                size: self.rng.between(0.45, 1.0),
                tone: self.rng.between(-1.0, 1.0),
                loose: 1.0 + 7.0 * self.rng.unit().powi(2),
                corner: Vec2::angled(self.rng.unit() * TAU),
                narrow: self.rng.between(0.5, 0.95),
                shade: 0.0,
            });
        }
        self.move_grains(aspect, dt);
        self.heap_up(dt);
    }

    /// Moves the waves on, `kick` starting one: from the middle when it
    /// brings a new figure or starts a bar, else from either side.
    fn run_waves(&mut self, kick: Option<f32>, turned: bool, aspect: f32, dt: f32) {
        self.rested += dt;
        for w in &mut self.waves {
            w.age += dt;
        }
        let reach = 0.5 * aspect + 1.0;
        self.waves.retain(|w| w.age * WAVE < reach);
        if turned {
            // The one before has not run out: its figure is dropped.
            for w in &mut self.waves {
                w.turns = false;
            }
        }
        if kick.is_some() || turned {
            self.beats += 1;
            let middle = turned
                || if self.beat.locked() { self.beat.downbeat() } else { self.beats % 2 == 1 };
            // Beats close together toss it less, so it settles between
            // them; so does quiet music.
            let rested = (self.rested / 0.45).clamp(0.35, 1.0);
            let loud = (0.45 + 1.3 * self.body).min(1.0);
            self.rested = 0.0;
            self.waves.push(Wave {
                from: if middle { 0.0 } else { 0.27 },
                age: 0.0,
                strength: kick.unwrap_or(0.35) * rested * loud,
                turns: turned,
            });
        }
        if !self.waves.iter().any(|w| w.turns) {
            self.last.at.clear();
        }
    }

    fn move_grains(&mut self, aspect: f32, dt: f32) {
        let scale = vec2(1.0 / aspect, 1.0);
        let rate = 11.0 - 5.0 * self.beat.kick();
        let drag = (-dt * 10.0).exp();
        // A weak restoring force keeps grains spread across the plate
        // after many mode changes instead of collecting at crossings.
        let restore = 1.0 - (-dt * 0.45).exp();
        // The plate tosses the grains where it swings: those on a still
        // line lie, those off it hop at random, the more the louder, so a
        // line has a loose fringe and strays instead of a neat edge.
        let toss = (0.3 + 0.9 * self.light + 1.6 * self.body + 0.7 * self.treble) * dt.sqrt();
        let turning = self.waves.iter().position(|w| w.turns);
        for g in &mut self.grains {
            for w in &self.waves {
                let r = w.distance(g.pos, aspect);
                let front = w.age * WAVE;
                if r > front || (w.age > 0.0 && r <= front - dt * WAVE) {
                    continue;
                }
                // Most grains hardly leave the plate, so the figure stays
                // to be seen, a few leap high; the wave is spent on its way.
                let force = w.strength / (1.0 + 0.12 * r);
                let high = 0.15 + self.rng.unit().powi(3) * (1.6 - 0.6 * g.size);
                g.rise = g.rise.max(0.0) + 3.1 * force * high;
                let aside = if w.turns { 1.3 } else { 0.75 };
                g.velocity = Vec2::angled(self.rng.unit() * TAU)
                    * (force * aside * self.rng.between(0.3, 1.8));
            }
            if g.up > 0.0 || g.rise > 0.0 {
                g.rise -= FALL * dt;
                g.up += g.rise * dt;
                if g.up <= 0.0 {
                    (g.up, g.rise) = (0.0, 0.0);
                }
            }
            // Ahead of the wave the figure before still stands.
            let ahead = turning
                .map(|i| &self.waves[i])
                .is_some_and(|w| w.distance(g.pos, aspect) > w.age * WAVE);
            let field = if ahead && !self.last.at.is_empty() { &self.last } else { &self.field };
            let (pull, swing) = field.towards_line(g.pos, self.swell);
            // Heavier grains settle faster and hop less; one in the air
            // only drifts.
            let held = if g.up > 0.0 { 0.45 } else { 1.0 };
            let settle = 1.0 - (-dt * rate * held * (0.5 + 0.7 * g.size)).exp();
            let hop = toss * (0.4 + 2.6 * swing.min(1.0)) * (1.5 - g.size) * g.loose
                * (self.rng.unit() + self.rng.unit() - 1.0).abs();
            g.velocity += Vec2::angled(self.rng.unit() * TAU) * hop;
            g.pos += pull * scale * settle + (g.origin - g.pos) * restore
                + g.velocity * ((1.0 - drag) / 10.0) * scale;
            g.velocity *= drag;
            // Reflect at the edges, avoiding a bright rim of stuck grains.
            for c in [&mut g.pos.x, &mut g.pos.y] {
                *c = 1.0 - (1.0 - c.rem_euclid(2.0)).abs();
            }
        }
    }

    /// Counts the grains lying at each node and lights each by the side of
    /// the heap it is on, the light coming from the upper left.
    fn heap_up(&mut self, dt: f32) {
        let (cols, wide) = (self.field.cols, self.field.cols + 1);
        let mut count = vec![0.0f32; wide * (ROWS + 1)];
        let node = |pos: Vec2| {
            let x = (pos.x * cols as f32).round() as usize;
            let y = (pos.y * ROWS as f32).round() as usize;
            y.min(ROWS) * wide + x.min(cols)
        };
        for g in &self.grains {
            if g.up < 0.02 {
                count[node(g.pos)] += g.size;
            }
        }
        let mean = self.grains.len() as f32 / count.len() as f32;
        let keep = (-dt / 0.06).exp();
        if self.heaps.len() != count.len() {
            self.heaps = vec![0.0; count.len()];
        }
        for (h, c) in self.heaps.iter_mut().zip(&count) {
            *h = *h * keep + c / mean * (1.0 - keep);
        }
        let heap = |x: usize, y: usize| self.heaps[y * wide + x];
        for g in &mut self.grains {
            let x = ((g.pos.x * cols as f32).round() as usize).clamp(1, cols - 1);
            let y = ((g.pos.y * ROWS as f32).round() as usize).clamp(1, ROWS - 1);
            let across = heap(x + 1, y) - heap(x - 1, y)
                + 0.5 * (heap(x + 1, y + 1) - heap(x - 1, y - 1));
            let down = heap(x, y + 1) - heap(x, y - 1)
                + 0.5 * (heap(x + 1, y + 1) - heap(x - 1, y - 1));
            let lit = 0.11 * (0.55 * across + 0.85 * down);
            g.shade = lit / (1.0 + lit.abs());
        }
    }

    /// The plate under the sand: the regions that swing glow, one way and
    /// the other in turn, and the waves run over them.
    fn plate(&self, mesh: &mut Mesh, rect: Rect, colours: palette::VisualPalette) {
        let field = &self.field;
        if field.at.is_empty() {
            return;
        }
        let dark = colours.is_dark();
        let (cols, rows) = (field.cols.div_ceil(2), ROWS / 2);
        let base = mesh.vertices.len() as u32;
        let turn = (self.time * 5.0).sin();
        for y in 0..=rows {
            for x in 0..=cols {
                let pos = vec2(x as f32 / cols as f32, y as f32 / rows as f32);
                let mut u = field.read(pos).0;
                let mut front = 0.0f32;
                for w in &self.waves {
                    let past = w.distance(pos, field.aspect) - w.age * WAVE;
                    if w.turns && past > -0.4 && !self.last.at.is_empty() {
                        let before = self.last.read(pos).0;
                        u += (before - u) * (1.0 + past / 0.4).min(1.0);
                    }
                    // Steep in front, trailing behind.
                    let long = if past > 0.0 { 0.12 } else { 0.55 };
                    front += w.strength * (-(past / long).powi(2)).exp()
                        / (1.0 + 0.25 * w.age * WAVE);
                }
                let u = u - self.swell;
                let swing = (u.abs() - 0.08).clamp(0.0, 1.0);
                let way = if u > 0.0 { turn } else { -turn };
                let lit = swing * (0.16 + 0.75 * self.body) * (1.0 + 0.35 * way)
                    + 0.6 * front * (0.35 + swing);
                let colour = colours.at(0.12 * (1.0 + way * swing.min(1.0)), pos.x);
                let ink = glow(colour, lit * self.light, dark);
                mesh.colored_vertex(rect.min + pos * rect.size(), ink);
            }
        }
        let wide = cols as u32 + 1;
        for y in 0..rows as u32 {
            for x in 0..cols as u32 {
                let a = base + y * wide + x;
                mesh.add_triangle(a, a + 1, a + wide + 1);
                mesh.add_triangle(a, a + wide + 1, a + wide);
            }
        }
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.light <= 0.0 || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let colours = palette::visual_for(Visual::Sand);
        let mut mesh = Mesh::default();
        let scale = (rect.height() / 90.0).sqrt().clamp(0.85, 1.6);
        let dark = colours.is_dark();
        let shade = if dark { Color32::BLACK } else { Color32::WHITE };
        self.plate(&mut mesh, rect, colours);
        let height = rect.height();
        // The shadows first, under every grain.
        let shadow = Color32::from_black_alpha((self.light * if dark { 100.0 } else { 40.0 }) as u8);
        for g in self.grains.iter().filter(|g| g.up > 0.015) {
            let at = rect.min + g.pos * rect.size() + vec2(0.35, 0.2) * (g.up * height);
            grain(&mut mesh, at, g.corner * scale * (0.75 + 0.55 * g.size), g.narrow, shadow);
        }
        for g in &self.grains {
            let ground = rect.min + g.pos * rect.size();
            let at = pos2(ground.x, ground.y - g.up * height);
            let flash = ((self.time * 9.0 + g.phase).sin() - 0.85).max(0.0) * 6.0 * self.treble;
            // Each grain its own shade, as real sand is, and that of its
            // side of the heap; one in the air catches the light.
            let base = colours.at(0.45 + 0.55 * g.size, g.pos.x);
            let peak = colours.peak(g.pos.x);
            let tone = 0.3 * g.tone + 0.8 * g.shade + (2.2 * g.up).min(0.4);
            let colour = if tone < 0.0 {
                base.lerp_to_gamma(shade, (-0.75 * tone).min(0.7))
            } else {
                base.lerp_to_gamma(peak, (0.8 * tone).min(0.9))
            };
            let colour = if flash > 0.0 { colour.lerp_to_gamma(peak, flash.min(1.0)) } else { colour };
            // Opaque specks: a heap stays the colour of sand, only a
            // glint is added to the ground.
            let ink = colour.gamma_multiply(self.light * (0.8 + 0.2 * g.size));
            let ink = if flash > 0.0 { glow(ink, 1.0, dark) } else { ink };
            // Nearer the eye, it is larger.
            let r = scale * (0.75 + 0.55 * g.size + 0.3 * flash) * (1.0 + 1.6 * g.up);
            grain(&mut mesh, at, g.corner * r, g.narrow, ink);
        }
        painter.with_clip_rect(rect.intersect(painter.clip_rect())).add(mesh);
    }
}

/// A solid speck, a rhombus with its long half-diagonal `corner` and the
/// short one `narrow` of it across. A single mesh for the whole plate.
fn grain(mesh: &mut Mesh, p: Pos2, corner: Vec2, narrow: f32, ink: Color32) {
    let base = mesh.vertices.len() as u32;
    let across = corner.rot90() * narrow;
    for offset in [corner, across, -corner, -across] {
        mesh.colored_vertex(p + offset, ink);
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

impl Scene for Sand {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let levels = sound.levels(BANDS);
        let chroma = &sound.notes().chroma;
        self.beat.hear(sound);
        self.feed(levels.as_deref().map(|l| (l, chroma)), sound.clock.elapsed(), size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Sand::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Sand::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Sand> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], &[f32; 12])>, dt: f32, size: Vec2) {
            if dt > 0.0 {
                self.scene.beat.pulse = self.driver.hear(heard.map(|h| h.0), dt, 0).0;
            } else {
                self.scene.beat.pulse.struck = None;
            }
            self.scene.feed(heard, dt, size);
        }
    }


    #[test]
    fn grains_settle_scatter_change_in_time_and_fade() {
        let mut sand = Driven::new(Sand::default());
        let size = vec2(410.0, 100.0);
        let mut note = [0.0; 12];
        note[7] = 1.0;
        let mut levels = [0.2; BANDS];
        let distance = |s: &Sand| s.grains.iter()
            .map(|g| s.field.towards_line(g.pos, s.swell).1)
            .sum::<f32>() / s.grains.len() as f32;
        sand.feed(Some((&levels, &note)), 0.02, size);
        let initial = distance(&sand);
        for _ in 0..50 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert_eq!(sand.mode, 7);
        let settled = distance(&sand);
        assert!(settled < initial * 0.5);
        levels[..4].fill(0.96);
        // The beat's wave tosses the grains, those in the middle first.
        sand.feed(Some((&levels, &note)), 0.02, size);
        sand.feed(Some((&levels, &note)), 0.02, size);
        let up = |s: &Sand, side: bool| s.grains.iter()
            .filter(|g| ((g.pos.x - 0.5).abs() > 0.3) == side && g.up > 0.0)
            .count();
        assert!(up(&sand, false) > 20 && up(&sand, true) == 0);
        for _ in 0..8 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert!(up(&sand, true) > 20);
        let pos = sand.grains[0].pos;
        sand.feed(Some((&levels, &note)), 0.0, size);
        assert_eq!(sand.grains[0].pos, pos);
        // A new note waits for the next kick to show its figure.
        note.swap(7, 4);
        levels[..4].fill(0.2);
        for _ in 0..40 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert_eq!(sand.mode, 7);
        levels[..4].fill(0.96);
        sand.feed(Some((&levels, &note)), 0.02, size);
        assert_eq!(sand.mode, 4);
        // Without a beat it changes by itself.
        note.swap(7, 4);
        for _ in 0..100 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert_eq!(sand.mode, 7);
        assert!(sand.grains.iter().all(|g| g.pos.min_elem() >= 0.0 && g.pos.max_elem() <= 1.0));
        // The tempo sure: the beats of the bar scatter it, a new figure
        // only on every fourth.
        note.swap(7, 4);
        let locked = |count: u32, struck: bool| BeatInfo {
            bpm: 120.0,
            locked: true,
            struck,
            count,
            hit: struck.then_some(0.8),
            ..BeatInfo::default()
        };
        for count in 1..=3 {
            for _ in 0..20 {
                sand.scene.beat.rhythm = locked(count, false);
                sand.feed(Some((&levels, &note)), 0.02, size);
            }
            sand.scene.beat.rhythm = locked(count, true);
            sand.feed(Some((&levels, &note)), 0.02, size);
            assert_eq!((sand.mode, sand.since_kick), (7, 0.0), "{count}");
        }
        sand.scene.beat.rhythm = locked(4, true);
        sand.feed(Some((&levels, &note)), 0.02, size);
        assert_eq!(sand.mode, 4);
        // The new figure spreads behind the wave; ahead the old one stands.
        assert_eq!((sand.field.root, sand.last.root, sand.last.at.is_empty()), (4, 7, false));
        sand.scene.beat.rhythm = locked(4, false);
        for _ in 0..25 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert!(sand.last.at.is_empty());
        // Louder for some seconds: a finer figure, on a beat of the four.
        assert_eq!(sand.fine, 0);
        levels.fill(0.9);
        for _ in 0..250 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert_eq!(sand.fine, 0);
        sand.scene.beat.rhythm = locked(8, true);
        sand.feed(Some((&levels, &note)), 0.02, size);
        assert_eq!((sand.mode, sand.fine), (4, 2));
        sand.scene.beat.rhythm = BeatInfo::default();
        for _ in 0..30 {
            sand.feed(None, 0.02, Vec2::ZERO);
        }
        assert!(!sand.active());
    }
}

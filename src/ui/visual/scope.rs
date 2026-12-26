//! The oscilloscope (`Visual::Scope`): `SCOPE_S` of the wave heard on a
//! tube's screen. Each frame's sweep starts at a rising zero crossing, the
//! one whose sweep matches the last sweep best (`trigger`), so a tone
//! stands still and a chord does not jump between its crossings. The
//! height follows the loudness (the RMS) slowly (`FOLLOW_S`, at most
//! `MOST_GAIN` times), so a quiet passage fills the screen and the wave
//! between the kicks is not a flat line under them (following the peaks,
//! it was), and a peak over the knee is pressed softly to the edge
//! (`soft`), not cut.
//!
//! The picture is worked out as the phosphor has it (`beam`): the spot is
//! round and soft, each pixel is lit by as long as the spot stays on it,
//! so the trace is white hot where the beam turns and fine and faint
//! where it leaps, and a noise is a haze. Round it lies a bloom, and what
//! the beam drew before stays as an afterglow without lines of its own (in
//! cells of `CELL`, blurred): the sweeps before it as fading traces ran
//! together, which the user found noisy, as did the wave smoothed too
//! smooth. The afterglow goes the faster the more the wave departs from
//! it (`agree`). The graticule is engraved in the glass and lit by the
//! beam near it; a beat makes the beam flare. Paused, it stands; stopped,
//! the light fades.

use egui::{Color32, ColorImage, Mesh, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{ellipse, glow, ribbon};
use super::scene::{Beat, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// The sweep's time, and how far back from the end its start is looked
/// for.
pub const SCOPE_S: f32 = 0.025;
const TRIGGER_S: f32 = 0.02;
/// The crossings tried at most, nearest the end first; every `MATCH_STEP`
/// sample of a sweep compared with the last one.
const CANDIDATES: usize = 48;
const MATCH_STEP: usize = 4;
/// The afterglow follows the beam by e every `PERSIST_S`; stopped, all
/// the light goes in `GONE_S`.
const PERSIST_S: f32 = 0.10;
const GONE_S: f32 = 0.35;
/// The sweeps' RMS, followed over `FOLLOW_S`, stands at `FILL` of the half
/// height, the gain at most `MOST_GAIN` (silence's noise is not blown up);
/// over `KNEE` the trace is pressed softly towards the edge.
const FILL: f32 = 0.3;
const FOLLOW_S: f32 = 0.8;
const MOST_GAIN: f32 = 8.0;
const KNEE: f32 = 0.75;
/// The graticule's divisions across and up; the narrow player's has fewer
/// across, at least `DIVISION` points each.
const DIVISIONS: (usize, usize) = (10, 4);
const DIVISION: f32 = 36.0;
/// The spot's radius in points (a normal curve's sigma), and how much
/// wider a beat makes it.
const SPOT: f32 = 0.62;
const FLARE: f32 = 0.35;
/// The light shows by this power of the time the spot stays: a leap would
/// not be seen beside a turn.
const SHOWN: f32 = 0.42;
/// The bloom's and the afterglow's cells (points, on a display of the full
/// height; smaller on a low one), and how bright they are.
const CELL: f32 = 3.0;
const BLOOM: f32 = 0.95;
const AFTERGLOW: f32 = 1.0;
/// The picture's most pixels.
const PIXELS: f32 = 600_000.0;

#[derive(Default)]
pub struct Scope {
    /// The sweep shown (−1 to 1 up), a point a sample.
    trace: Vec<f32>,
    /// The last sweep's samples, for the next one to match.
    last: Vec<f32>,
    /// The loudness followed.
    level: f32,
    /// The beat heard (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The light left (1 while something is heard).
    light: f32,
    /// The seconds the afterglow has not been given yet, and how much of
    /// it the sweeps since have left.
    owed: f32,
    kept: f32,
    screen: Screen,
}

/// The phosphor as last drawn.
#[derive(Default)]
struct Screen {
    /// The trace has changed since.
    stale: bool,
    drawn: Option<(palette::VisualPalette, [usize; 2])>,
    trace: Option<TextureHandle>,
    fog: Option<TextureHandle>,
    /// The afterglow's cells, across and down, a row after another; and
    /// the bloom with it, as shown.
    cells: [usize; 2],
    after: Vec<f32>,
    shown: Vec<f32>,
}

impl Scope {
    /// Moves on by `dt` seconds with the `FETCH` samples heard now at a
    /// rate (`None`: nothing is heard, the light fades; `moved` false:
    /// paused, it stands).
    pub fn feed(&mut self, heard: Option<(&[f32], u32)>, moved: bool, dt: f32) {
        if heard.is_some() && !moved {
            return;
        }
        self.beat.follow(heard.is_some(), dt);
        let Some((samples, rate)) = heard else {
            self.light = (self.light - dt / GONE_S).max(0.0);
            if self.light <= 0.0 {
                *self = Scope::default();
            }
            return;
        };
        let span = ((rate as f32 * SCOPE_S) as usize).clamp(16, samples.len() / 2);
        let start = self.trigger(samples, rate, span);
        let sweep = &samples[start..start + span];
        let rms = (sweep.iter().map(|x| x * x).sum::<f32>() / span as f32).sqrt();
        self.level = if self.level == 0.0 {
            rms
        } else {
            self.level + (rms - self.level) * (dt / FOLLOW_S).min(1.0)
        };
        let gain = (FILL / self.level.max(FILL / MOST_GAIN)).min(MOST_GAIN);
        let trace: Vec<f32> = sweep.iter().map(|y| soft(y * gain)).collect();
        if self.light <= 0.0 {
            self.kept = 1.0;
        }
        self.kept *= agree(&self.trace, &trace);
        self.owed += dt;
        self.trace = trace;
        self.light = 1.0;
        self.screen.stale = true;
        self.last.clear();
        self.last.extend_from_slice(sweep);
    }

    /// Where the sweep starts in `samples`: among the rising zero
    /// crossings within `TRIGGER_S` of the end that leave a sweep after
    /// them, the one whose sweep is nearest the last one, else the one
    /// nearest the end, else the last sweep's place.
    fn trigger(&self, samples: &[f32], rate: u32, span: usize) -> usize {
        let latest = samples.len() - span;
        let reach = ((rate as f32 * TRIGGER_S) as usize).min(latest);
        let crossings: Vec<usize> = (latest - reach + 1..=latest)
            .rev()
            .filter(|&i| samples[i - 1] < 0.0 && samples[i] >= 0.0)
            .take(CANDIDATES)
            .collect();
        match crossings.as_slice() {
            [] => latest,
            [only] => *only,
            _ if self.last.len() != span => crossings[0],
            _ => *crossings
                .iter()
                .min_by(|&&a, &&b| {
                    let off = |c: usize| -> f32 {
                        (0..span)
                            .step_by(MATCH_STEP)
                            .map(|k| (samples[c + k] - self.last[k]).powi(2))
                            .sum()
                    };
                    off(a).total_cmp(&off(b))
                })
                .unwrap(),
        }
    }

    pub fn active(&self) -> bool {
        self.light > 0.0
    }

    /// Draws the trace on the phosphor, if it or the size has changed.
    fn draw(&mut self, painter: &Painter, size: Vec2, colours: palette::VisualPalette) {
        let scale = painter.ctx().pixels_per_point();
        let most = (PIXELS / (size.x * size.y * scale * scale)).sqrt().min(1.0);
        let scale = scale * most;
        let pixels = [size.x, size.y].map(|v| ((v * scale).round() as usize).max(8));
        if !self.screen.stale && self.screen.drawn == Some((colours, pixels)) {
            return;
        }
        let spot = SPOT * scale * (1.0 + FLARE * self.beat.kick());
        // The trace stays off the edges by the spot.
        let half = pixels[1] as f32 / 2.0 - 2.0 * scale;
        let lit = beam(&self.trace, pixels, half, spot);

        let cell = CELL * (size.y / 110.0).clamp(0.4, 1.0);
        let cells = [size.x, size.y].map(|v| (v / cell).ceil().max(2.0) as usize);
        self.screen.fog(&lit, pixels, cells, self.owed, self.kept);
        (self.owed, self.kept) = (0.0, 1.0);

        let shades = Shades::new(colours);
        let [w, h] = pixels;
        // Turned: a row of the texture is a column of the screen.
        let mut image = ColorImage::filled([h, w], Color32::TRANSPARENT);
        image.pixels.par_chunks_mut(h).enumerate().for_each(|(x, column)| {
            let place = x as f32 / (w - 1) as f32;
            let row = shades.row(place);
            for (pixel, &light) in column.iter_mut().zip(&lit[x * h..(x + 1) * h]) {
                if light > 1e-4 {
                    *pixel = row[(light.min(1.0).powf(SHOWN) * (SHADES - 1) as f32) as usize];
                }
            }
        });
        let [across, down] = cells;
        let mut fog = ColorImage::filled(cells, Color32::TRANSPARENT);
        for (row, lights) in fog.pixels.chunks_mut(across).zip(self.screen.shown.chunks(across)).take(down) {
            for (i, (pixel, &light)) in row.iter_mut().zip(lights).enumerate() {
                let place = i as f32 / (across - 1) as f32;
                *pixel = glow(colours.at(0.35 + 0.4 * light, place), light.min(0.75), colours.is_dark());
            }
        }
        let ctx = painter.ctx();
        for (kept, image, name) in [
            (&mut self.screen.trace, image, "scope trace"),
            (&mut self.screen.fog, fog, "scope glow"),
        ] {
            match kept {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => *kept = Some(ctx.load_texture(name, image, TextureOptions::LINEAR)),
            }
        }
        self.screen.drawn = Some((colours, pixels));
        self.screen.stale = false;
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Scope);
        let dark = colours.is_dark();
        if self.active() {
            self.draw(&painter, rect.size(), colours);
        }
        let mut glass = Mesh::default();
        if dark {
            // The phosphor glows a little all over, most in the middle.
            let light = 0.05 + 0.05 * self.light * (1.0 + self.beat.kick());
            for (share, part) in [(0.75, 0.6), (0.45, 0.4)] {
                let radii = vec2(rect.width() * share, rect.height() * (0.5 + share));
                ellipse(&mut glass, rect.center(), radii, glow(colours.at(0.3, 0.5), light * part, true));
            }
        }
        painter.add(glass);
        self.graticule(&painter, rect, colours);
        if self.active() {
            let tint = Color32::WHITE.gamma_multiply(self.light.powf(1.5));
            if let Some(t) = &self.screen.fog {
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                painter.image(t.id(), rect, uv, tint);
            }
            if let Some(t) = &self.screen.trace {
                let mut mesh = Mesh::with_texture(t.id());
                for (pos, uv) in [
                    (rect.left_top(), pos2(0.0, 0.0)),
                    (rect.right_top(), pos2(0.0, 1.0)),
                    (rect.right_bottom(), pos2(1.0, 1.0)),
                    (rect.left_bottom(), pos2(1.0, 0.0)),
                ] {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(mesh);
            }
        }
    }

    /// The graticule: faint divisions, the middle line and the middle
    /// column with their ticks, each lit by the beam's glow about it.
    fn graticule(&self, painter: &Painter, rect: Rect, colours: palette::VisualPalette) {
        let dark = colours.is_dark();
        let line = palette::line();
        let mut mesh = Mesh::default();
        let mut engrave = |from: Pos2, to: Pos2, strong: f32| {
            let n = ((to - from).length() / 6.0).ceil().max(1.0) as usize;
            let points: Vec<Pos2> = (0..=n).map(|i| from + (to - from) * (i as f32 / n as f32)).collect();
            ribbon(&mut mesh, &points, |_| 0.35, |_, _| line.gamma_multiply(strong), false);
            if dark && self.active() {
                let lit = |_: usize, p: Pos2| {
                    let at = (p - rect.min) / rect.size();
                    let light = self.screen.at(at) * self.light;
                    glow(colours.at(0.7, at.x), (0.9 * light).min(0.6) * (0.5 + 0.5 * strong), true)
                };
                ribbon(&mut mesh, &points, |_| 0.5, lit, false);
            }
        };
        let (centre, size) = (rect.center(), rect.size());
        let (across, up) = DIVISIONS;
        // An even number: a line in the middle.
        let across = across.min(((size.x / DIVISION / 2.0) as usize * 2).max(2));
        for k in 1..across {
            let x = rect.left() + size.x * k as f32 / across as f32;
            engrave(pos2(x, rect.top()), pos2(x, rect.bottom()), if 2 * k == across { 0.9 } else { 0.5 });
        }
        for k in 1..up {
            let y = rect.top() + size.y * k as f32 / up as f32;
            engrave(pos2(rect.left(), y), pos2(rect.right(), y), if 2 * k == up { 1.0 } else { 0.5 });
        }
        for k in (1..across * 5).filter(|k| k % 5 != 0) {
            let x = rect.left() + size.x * k as f32 / (across * 5) as f32;
            engrave(pos2(x, centre.y - 2.0), pos2(x, centre.y + 2.0), 1.0);
        }
        if size.y > 50.0 {
            for k in (1..up * 5).filter(|k| k % 5 != 0) {
                let y = rect.top() + size.y * k as f32 / (up * 5) as f32;
                engrave(pos2(centre.x - 2.0, y), pos2(centre.x + 2.0, y), 1.0);
            }
        }
        painter.add(mesh);
    }
}

impl Screen {
    /// The bloom of the beam `lit` on `pixels` and the afterglow after `dt`
    /// seconds more, `kept` of it left by the sweeps that came.
    fn fog(&mut self, lit: &[f32], pixels: [usize; 2], cells: [usize; 2], dt: f32, kept: f32) {
        let ([w, h], [across, down]) = (pixels, cells);
        let mut now = vec![0.0f32; across * down];
        // Each cell takes the light of its pixels, as it is shown.
        let share = (across * down) as f32 / (w * h) as f32;
        for (x, column) in lit.chunks(h).enumerate() {
            let i = x * across / w;
            for (y, light) in column.iter().enumerate().filter(|(_, l)| **l > 1e-3) {
                now[y * down / h * across + i] += light.sqrt() * share;
            }
        }
        for _ in 0..2 {
            blur(&mut now, across, down);
        }
        if self.cells != cells {
            self.cells = cells;
            self.after = vec![0.0; across * down];
        }
        let left = (-dt / PERSIST_S).exp();
        for (after, now) in self.after.iter_mut().zip(&now) {
            *after = *after * left * (0.55 + 0.45 * kept) + now * (1.0 - left);
        }
        let mut after = self.after.clone();
        blur(&mut after, across, down);
        self.shown = now.iter().zip(&after).map(|(now, after)| BLOOM * now + AFTERGLOW * after).collect();
    }

    /// The glow at a place (shares of the screen).
    fn at(&self, at: Vec2) -> f32 {
        let [across, down] = self.cells;
        if self.shown.is_empty() {
            return 0.0;
        }
        let cell = |v: f32, n: usize| ((v * n as f32).max(0.0) as usize).min(n - 1);
        self.shown[cell(at.y, down) * across + cell(at.x, across)]
    }
}

/// The light the beam leaves on `[w, h]` pixels along `trace`, a column
/// after another: 1 along the middle of a level line. A round soft spot
/// of the radius `spot` runs across at an even pace, `half` the height of
/// 1; each pixel's light is the time it stays there.
fn beam(trace: &[f32], pixels: [usize; 2], half: f32, spot: f32) -> Vec<f32> {
    let [w, h] = pixels;
    let mut lit = vec![0.0f32; w * h];
    let n = trace.len();
    if n < 2 {
        return lit;
    }
    // Between the samples a curve through them, straight pieces of it at
    // least two a pixel.
    let pieces = (n.div_ceil(w)).max(2);
    let y_at = |x: f32| {
        let at = (x / w as f32).clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (at as usize).min(n - 2);
        let t = at - i as f32;
        let of = |k: isize| trace[(i as isize + k).clamp(0, n as isize - 1) as usize];
        let (a, b, c, d) = (of(-1), of(0), of(1), of(2));
        let y = b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        h as f32 / 2.0 - y.clamp(-1.0, 1.0) * half
    };
    let steps = Steps::new();
    let mut rows = vec![0.0f32; w * h];
    let level = spot * std::f32::consts::TAU.sqrt() / pieces as f32;
    rows.par_chunks_mut(h).enumerate().for_each(|(x, column)| {
        let mut from = y_at(x as f32);
        for k in 1..=pieces {
            let to = y_at(x as f32 + k as f32 / pieces as f32);
            // Two ends of the piece, not nearer than the steps can tell.
            let (mid, reach) = (0.5 * (from + to), (0.5 * (to - from).abs()).max(0.2 * spot));
            let (a, b) = (mid - reach, mid + reach);
            let first = (a - 3.5 * spot).floor().max(0.0) as usize;
            let last = ((b + 3.5 * spot).ceil().max(0.0) as usize).min(h);
            for (y, light) in column.iter_mut().enumerate().take(last).skip(first) {
                let y = y as f32 + 0.5;
                *light += level * (steps.at((y - a) / spot) - steps.at((y - b) / spot)) / (2.0 * reach);
            }
            from = to;
        }
    });
    // The spot is as wide across.
    let reach = (2.5 * spot).ceil() as isize;
    let mut weights: Vec<f32> = (-reach..=reach).map(|k| (-0.5 * (k as f32 / spot).powi(2)).exp()).collect();
    let sum: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|v| *v /= sum);
    lit.par_chunks_mut(h).enumerate().for_each(|(x, column)| {
        for (k, weight) in weights.iter().enumerate() {
            let from = (x as isize + k as isize - reach).clamp(0, w as isize - 1) as usize;
            for (light, row) in column.iter_mut().zip(&rows[from * h..(from + 1) * h]) {
                *light += weight * row;
            }
        }
    });
    lit
}

/// The normal curve's running sum, 0 to 1, by a table.
struct Steps(Vec<f32>);

impl Steps {
    const FROM: f32 = 4.0;
    const EACH: f32 = 64.0;

    fn new() -> Steps {
        let count = (2.0 * Self::FROM * Self::EACH) as usize + 2;
        let mut sum = 0.0;
        let each = 1.0 / (Self::EACH * std::f32::consts::TAU.sqrt());
        Steps(
            (0..count)
                .map(|i| {
                    // Each step's middle.
                    let x = (i as f32 - 0.5) / Self::EACH - Self::FROM;
                    if i > 0 {
                        sum += (-0.5 * x * x).exp() * each;
                    }
                    sum
                })
                .collect(),
        )
    }

    fn at(&self, x: f32) -> f32 {
        let at = ((x + Self::FROM) * Self::EACH).clamp(0.0, (self.0.len() - 2) as f32);
        let i = (at as usize).min(self.0.len() - 2);
        self.0[i] + (self.0[i + 1] - self.0[i]) * (at - i as f32)
    }
}

/// The mean over two cells each way, across, then down.
pub(super) fn blur(values: &mut [f32], across: usize, down: usize) {
    const REACH: usize = 2;
    let mut line = Vec::with_capacity(across.max(down));
    let mut run = |from: usize, step: usize, n: usize, values: &mut [f32]| {
        line.clear();
        line.extend((0..n).map(|i| values[from + i * step]));
        for i in 0..n {
            let (a, b) = (i.saturating_sub(REACH), (i + REACH).min(n - 1));
            // Beyond the edge it is dark.
            values[from + i * step] = line[a..=b].iter().sum::<f32>() / (2 * REACH + 1) as f32;
        }
    };
    for j in 0..down {
        run(j * across, 1, across, values);
    }
    for i in 0..across {
        run(i, across, down, values);
    }
}

/// The beam's colours by its light, at places across.
pub(super) struct Shades(Vec<[Color32; SHADES]>);

pub(super) const SHADES: usize = 256;
const PLACES: usize = 33;

impl Shades {
    pub(super) fn new(colours: palette::VisualPalette) -> Shades {
        let dark = colours.is_dark();
        let row = |place: f32| {
            std::array::from_fn(|k| {
                let light = k as f32 / (SHADES - 1) as f32;
                // White hot where it stays.
                let hot = if dark { ((light - 0.72) / 0.28).clamp(0.0, 1.0) } else { 0.0 };
                let colour = colours.at(light, place).lerp_to_gamma(colours.peak(place), 0.85 * hot);
                glow(colour, (1.25 * light).min(1.0), dark)
            })
        };
        Shades((0..PLACES).map(|i| row(i as f32 / (PLACES - 1) as f32)).collect())
    }

    pub(super) fn row(&self, place: f32) -> &[Color32; SHADES] {
        &self.0[(place.clamp(0.0, 1.0) * (PLACES - 1) as f32 + 0.5) as usize]
    }
}

/// How much of the afterglow is kept as the sweep `new` comes after `old`:
/// 1 where they are alike, less the further apart they are against `new`'s
/// own swing, nothing when half as far apart as the swing.
fn agree(old: &[f32], new: &[f32]) -> f32 {
    if old.len() != new.len() || new.is_empty() {
        return 0.0;
    }
    let apart: f32 = old.iter().zip(new).map(|(a, b)| (a - b).abs()).sum();
    let swing: f32 = new.iter().map(|y| y.abs()).sum();
    (1.0 - 2.0 * apart / swing.max(1e-3)).clamp(0.0, 1.0)
}

/// `y` (1: the edge) as is up to `KNEE`, over it pressed softly towards
/// the edge.
fn soft(y: f32) -> f32 {
    let a = y.abs();
    let pressed = if a <= KNEE {
        a
    } else {
        KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh()
    };
    pressed.copysign(y)
}

impl Scene for Scope {
    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        self.beat.hear(sound);
        let heard = sound.heard.map(|(s, h)| (s, h.rate));
        self.feed(heard, sound.clock.moved(), sound.clock.dt_heard);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Scope::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Scope::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn wave(n: usize, offset: usize, f: impl Fn(f32) -> f32) -> Vec<f32> {
        (offset..offset + n).map(|i| f(i as f32 / 48_000.0)).collect()
    }

    #[test]
    fn a_sweep_starts_at_a_rising_zero_crossing() {
        let mut s = Scope::default();
        // 1 kHz: a period of 48 frames; started off its zero.
        let tone = wave(8192, 7, |t| 0.5 * (TAU * 1000.0 * t).sin());
        s.feed(Some((&tone, 48_000)), true, 0.02);
        assert!(s.trace[0] >= 0.0 && s.trace[0] < 0.15, "{}", s.trace[0]);
        assert!(s.trace[1] > s.trace[0]);
    }

    #[test]
    fn a_tone_stands_still() {
        let mut s = Scope::default();
        // A chord of 220 and 330 Hz: several rising crossings a period.
        let chord = |t: f32| 0.3 * (TAU * 220.0 * t).sin() + 0.25 * (TAU * 330.0 * t).sin();
        let mut first = None;
        for frame in 0..20 {
            let samples = wave(8192, frame * 937, chord);
            s.feed(Some((&samples, 48_000)), true, 0.02);
            match &first {
                None => first = Some(s.trace.clone()),
                // After the gain settles, the sweep is where it was.
                Some(f) if frame > 10 => {
                    let off = f.iter().zip(&s.trace).map(|(a, b)| (a - b).abs()).sum::<f32>() / f.len() as f32;
                    assert!(off < 0.05, "frame {frame}: {off}");
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_quiet_passage_fills_the_screen_and_a_loud_one_is_pressed() {
        let mut s = Scope::default();
        let quiet = wave(8192, 0, |t| 0.05 * (TAU * 440.0 * t).sin());
        for _ in 0..200 {
            s.feed(Some((&quiet, 48_000)), true, 0.02);
        }
        let top = |s: &Scope| s.trace.iter().fold(0.0f32, |m, y| m.max(y.abs()));
        assert!(top(&s) > 0.25, "{}", top(&s));
        // Suddenly loud: pressed under the edge at once.
        let loud = wave(8192, 0, |t| 0.9 * (TAU * 440.0 * t).sin());
        s.feed(Some((&loud, 48_000)), true, 0.02);
        assert!(top(&s) <= 1.0);
        for _ in 0..200 {
            s.feed(Some((&loud, 48_000)), true, 0.02);
        }
        // A sine's RMS at FILL: its peaks at √2 of it.
        assert!((top(&s) - FILL * 2f32.sqrt()).abs() < 0.05, "{}", top(&s));
    }

    #[test]
    fn stopped_the_light_fades_and_paused_it_stands() {
        let mut s = Scope::default();
        let tone = wave(8192, 0, |t| 0.5 * (TAU * 440.0 * t).sin());
        for _ in 0..5 {
            s.feed(Some((&tone, 48_000)), true, 0.02);
        }
        s.screen.stale = false;
        let trace = s.trace.clone();
        s.feed(Some((&tone, 48_000)), false, 0.02);
        assert!(s.trace == trace && !s.screen.stale && s.light == 1.0);
        s.feed(None, true, 0.02);
        assert!(s.active() && s.light < 1.0);
        for _ in 0..20 {
            s.feed(None, true, 0.02);
        }
        assert!(!s.active() && s.trace.is_empty());
    }

    #[test]
    fn the_beam_is_bright_where_it_stays_and_faint_where_it_leaps() {
        let size = [200, 100];
        let column = |lit: &[f32], x: usize| lit[x * 100..(x + 1) * 100].to_vec();
        // A level line: 1 along its middle, all its light within the spot.
        let level = beam(&vec![0.0; 500], size, 48.0, 1.5);
        let there = column(&level, 100);
        assert!((there[49] - 0.95).abs() < 0.03 && (there[49] - there[50]).abs() < 1e-3, "{}", there[49]);
        assert!(there[..42].iter().all(|l| *l < 1e-3));
        // A leap: far fainter, but its light is there all the way.
        let mut step = vec![-0.8; 250];
        step.extend(vec![0.8; 250]);
        let step = beam(&step, size, 48.0, 1.5);
        let light = |y: usize| (90..110).map(|x| step[x * 100 + y]).fold(0.0f32, f32::max);
        assert!(light(50) > 0.001 && light(50) < 0.1, "{}", light(50));
        // Never more than it was given: each column has the same light.
        let sum = |x: usize| column(&step, x).iter().sum::<f32>();
        assert!((sum(20) / sum(180) - 1.0).abs() < 0.01 && (sum(100) / sum(20) - 1.0).abs() < 0.05);
    }

    #[test]
    fn the_afterglow_stays_where_the_beam_was_and_goes() {
        let mut screen = Screen::default();
        let (pixels, cells) = ([90, 60], [30, 20]);
        let line = |y: f32| beam(&[y; 50], pixels, 28.0, 1.2);
        for _ in 0..20 {
            screen.fog(&line(0.5), pixels, cells, 0.02, 1.0);
        }
        // Then the beam elsewhere: a glow is left where it was.
        screen.fog(&line(-0.5), pixels, cells, 0.02, 1.0);
        let was = vec2(0.5, 0.25);
        let left = screen.at(was);
        assert!(left > 0.05 && screen.at(vec2(0.5, 0.75)) > left, "{left}");
        for _ in 0..40 {
            screen.fog(&line(-0.5), pixels, cells, 0.02, 1.0);
        }
        assert!(screen.at(was) < 0.05 * left);
    }

    #[test]
    fn a_wave_that_departs_leaves_less_of_the_afterglow() {
        let tone = wave(1200, 0, |t| 0.5 * (TAU * 440.0 * t).sin());
        let other = wave(1200, 0, |t| 0.5 * (TAU * 97.0 * t).sin().signum());
        assert!(agree(&tone, &tone) > 0.99);
        assert!(agree(&tone, &other) < 0.3);
        assert_eq!(agree(&tone, &other[..100]), 0.0);
    }

    #[test]
    fn soft_presses_over_the_knee() {
        assert_eq!(soft(0.5), 0.5);
        assert_eq!(soft(-0.5), -0.5);
        assert!(soft(3.0) <= 1.0 && soft(3.0) > 0.95);
        assert!(soft(-0.9) > -1.0 && soft(-0.9) < -KNEE);
    }
}

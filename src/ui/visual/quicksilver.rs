//! The logo as quicksilver, one of its effects (`logo`): it turns to a
//! mirror, melts, and its drops run together into one that quivers in the
//! middle; then they fly back out, each to its place, and set as the bolt
//! and the letters again. A field holds it all (`field`): the logo's own
//! shapes, softened, and the drops, each a hill of it; where it is over 1
//! there is metal, so what comes near runs together by itself. Its slopes
//! are the surface, in which a dusk sky is mirrored (`sky`).

use egui::{Color32, Mesh, Painter, Pos2, TextureHandle, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{Rng, lerp, smoothstep};
use super::logo::star;
use super::relief::{Relief, swapped};

/// How long it lasts.
pub const LASTS_S: f64 = 6.0;

// In seconds from its start; what goes from the logo's middle out takes
// `SPREAD` more at its ends:
const SPREAD: f32 = 0.40;
/// It turns to a mirror and back, from the left to the right.
const TURNS: (f32, f32) = (0.22, 0.90);
const TURNS_BACK: (f32, f32) = (4.65, 5.60);
const MELTS: f32 = 1.05;
const FLIES_S: f32 = 0.70;
const PARTS: f32 = 3.00;
const SETS_S: f32 = 0.30;

/// The picture reaches this far past the logo's ends, in its icon's sides.
pub const PAST: f32 = 1.4;
/// The one drop's radius, in them.
const DROP: f32 = 0.50;
/// The hill of a drop: over 1 within its radius, nothing at twice that.
const TOP: f32 = 1.0 / 0.5625;

/// A drop of a shape, and its way to the middle and back.
struct Bead {
    home: Pos2,
    radius: f32,
    /// How far its home is from the middle: 0 to 1 at the logo's end.
    far: f32,
    /// How much later than its place's it goes, and how its way bends.
    late: f32,
    bend: f32,
}

pub struct Quicksilver {
    relief: Relief,
    /// The logo's shapes as a field: as they are, and melting.
    set: Vec<f32>,
    soft: Vec<f32>,
    beads: Vec<Bead>,
    texture: Option<TextureHandle>,
    seed: f32,
}

/// A drop at a moment: a hill of the field.
struct Hill {
    at: Pos2,
    radius: f32,
}

/// The one in the middle: its radius and how it quivers.
struct Drop {
    at: Pos2,
    radius: f32,
    quiver: f32,
    s: f32,
}

impl Drop {
    fn field(&self, p: Pos2) -> f32 {
        let to = p - self.at;
        // Flattened a little, as it lies.
        let to = vec2(to.x, to.y * 1.12);
        let d = to.length_sq() / (4.0 * self.radius * self.radius).max(1e-3);
        if d >= 1.7 {
            return 0.0;
        }
        let angle = to.y.atan2(to.x);
        let q = self.quiver;
        let round = 1.0
            + q * (0.17 * (2.0 * angle).cos() * (self.s * 11.0).sin()
                + 0.08 * (3.0 * angle + 0.9 * self.s).cos() * (self.s * 17.0).cos()
                + 0.04 * (5.0 * angle - 1.6 * self.s).cos() * (self.s * 23.0).sin());
        hill(d / (round * round))
    }
}

/// `d`: the distance's square, 1 where the hill ends.
fn hill(d: f32) -> f32 {
    if d < 1.0 { TOP * (1.0 - d).powi(2) } else { 0.0 }
}

/// The dusk mirrored: by how high the mirrored way looks (-1 to 1).
fn sky(high: f32) -> [f32; 3] {
    const SKY: [(f32, [f32; 3]); 9] = [
        (-1.0, [0.10, 0.06, 0.20]),
        (-0.55, [0.22, 0.11, 0.40]),
        (-0.20, [0.50, 0.20, 0.60]),
        (-0.04, [1.0, 0.42, 0.62]),
        (0.0, [1.0, 0.94, 1.0]),
        (0.10, [0.86, 0.90, 1.0]),
        (0.38, [0.42, 0.62, 1.0]),
        (0.72, [0.20, 0.22, 0.62]),
        (1.0, [0.62, 0.66, 1.0]),
    ];
    let i = SKY.windows(2).position(|w| high <= w[1].0).unwrap_or(SKY.len() - 2);
    let ((a, ca), (b, cb)) = (SKY[i], SKY[i + 1]);
    let t = ((high - a) / (b - a)).clamp(0.0, 1.0);
    std::array::from_fn(|k| lerp(ca[k], cb[k], t))
}

/// How much the display's glow behind the logo is gone at `t` of the
/// effect (0 to 1).
pub fn down(t: f32) -> f32 {
    let s = t * LASTS_S as f32;
    0.8 * smoothstep((s - TURNS.0) / 0.7) * (1.0 - smoothstep((s - TURNS_BACK.0) / 0.9))
}

/// Seconds since the shapes `far` from the middle (0 to 1) began to melt,
/// and since their drops were back.
fn since(s: f32, far: f32) -> (f32, f32) {
    (s - MELTS - SPREAD * far, s - PARTS - SPREAD * far - FLIES_S)
}

/// How far the shapes `far` from the middle are the logo's own, sharp:
/// till they melt and as they set (the field's edge breaks thin strokes);
/// and how far there is nothing but them. Between, the drops grow out of
/// them and draw back into them: faded instead, they were ghosts.
fn whole(s: f32, far: f32) -> (f32, f32) {
    let (melts, sets) = since(s, far);
    (
        (1.0 - smoothstep((melts - 0.06) / 0.20)).max(smoothstep((sets - 0.06) / 0.20)),
        (1.0 - smoothstep(melts / 0.08)).max(smoothstep((sets - 0.46) / 0.12)),
    )
}

impl Quicksilver {
    pub fn new(relief: Relief, seed: f32) -> Quicksilver {
        let side = relief.shapes.side();
        let set = as_field(relief.blurred(0.012 * side), &relief.cover, 1.0);
        let soft = as_field(relief.blurred(0.040 * side), &relief.cover, 1.25);
        let mut quicksilver = Quicksilver { relief, set, soft, beads: Vec::new(), texture: None, seed };
        quicksilver.beads = quicksilver.beads_of();
        quicksilver
    }

    pub fn relief(&self) -> &Relief {
        &self.relief
    }

    /// The logo's middle and half its width, in the picture.
    fn middle(&self) -> (Pos2, f32) {
        let (left, right) = self.relief.shapes.ends();
        let place = self.relief.place;
        let y = self.relief.shapes.icon.center().y - place.top();
        (pos2((left + right) / 2.0 - place.left(), y), ((right - left) / 2.0).max(1.0))
    }

    /// The shapes as drops: at random places of them, none too near
    /// another, larger in the bolt than along a letter's strokes.
    fn beads_of(&self) -> Vec<Bead> {
        let side = self.relief.shapes.side();
        let (middle, half) = self.middle();
        let bolt = self.relief.shapes.icon.right() - self.relief.place.left();
        let mut rng = Rng::of(u64::from(self.seed.to_bits()) | 1 << 40);
        let mut places = self.relief.solid_places();
        rng.shuffle(&mut places);
        let mut beads: Vec<Bead> = Vec::new();
        for home in places {
            let radius = side * if home.x < bolt { 0.075 } else { 0.046 };
            let apart = (1.35 * radius).powi(2);
            if beads.iter().any(|b| (b.home - home).length_sq() < apart) {
                continue;
            }
            beads.push(Bead {
                home,
                radius,
                far: ((home.x - middle.x).abs() / half).min(1.0),
                late: 0.13 * rng.unit(),
                bend: rng.between(-1.0, 1.0),
            });
        }
        beads
    }

    /// The drops at `s`, and the one in the middle, as large as what has
    /// run into it.
    fn drops(&self, s: f32) -> (Vec<Hill>, Drop) {
        let side = self.relief.shapes.side();
        let (middle, _) = self.middle();
        let mut hills = Vec::new();
        let (mut inside, mut all) = (0.0, 0.0);
        for b in &self.beads {
            let leaves = MELTS + SPREAD * b.far + 0.12 + b.late;
            let returns = PARTS + SPREAD * b.far + b.late;
            let mass = b.radius * b.radius;
            all += mass;
            // Swelling out of its shape, and into it again.
            let grown = smoothstep((s - MELTS - SPREAD * b.far) / 0.28);
            let sets = returns + FLIES_S;
            let left = 1.0 - smoothstep((s - sets - 0.05) / SETS_S);
            let went = ((s - leaves) / FLIES_S).clamp(0.0, 1.0);
            let back = ((s - returns) / FLIES_S).clamp(0.0, 1.0);
            // Slow to leave, drawn in faster and faster; thrown back out,
            // past its place and home.
            let (away, sag) = if back <= 0.0 {
                (went.powf(2.2), 0.20 * (std::f32::consts::PI * went).sin())
            } else {
                let u = 1.0 - back;
                (u * u * (2.4 * u - 1.4), -0.10 * (std::f32::consts::PI * back).sin())
            };
            if away > 0.86 {
                inside += mass * smoothstep((away - 0.86) / 0.12);
            }
            let size = grown * left * (1.0 - smoothstep((away - 0.90) / 0.10));
            if size <= 0.02 {
                continue;
            }
            // Rounder drops on the way than along the strokes.
            let flying = (away * 6.0).clamp(0.0, 1.0);
            let bend = 0.30 * b.bend * (std::f32::consts::PI * away.clamp(0.0, 1.0)).sin();
            let shiver = 0.012 * (s * 19.0 + 40.0 * b.late).sin() * (1.0 - flying);
            hills.push(Hill {
                at: b.home + (middle - b.home) * away + vec2(0.0, (sag + bend + shiver) * side),
                radius: b.radius * size.sqrt() * lerp(1.0, 1.45, flying),
            });
        }
        let full = if all > 0.0 { (inside / all).clamp(0.0, 1.0) } else { 0.0 };
        // A few small ones that leap off it and fall back.
        let mut rng = Rng::of(u64::from(self.seed.to_bits()) | 1 << 41);
        for _ in 0..7 {
            let at = rng.between(MELTS + 0.9, PARTS - 0.1);
            let (angle, far) = (rng.between(0.0, std::f32::consts::TAU), rng.between(0.5, 0.95));
            let radius = side * rng.between(0.035, 0.075);
            let age = (s - at) / 0.75;
            if (0.0..1.0).contains(&age) && full > 0.5 {
                let out = 0.25 + far * (std::f32::consts::PI * age).sin();
                let way = vec2(1.5 * angle.cos(), 0.62 * angle.sin());
                // Not seen till it is out, else it was an eye in the drop.
                let radius = radius * smoothstep((out - 0.38) / 0.2);
                hills.push(Hill { at: middle + way * out * side, radius: radius.max(0.01) });
            }
        }
        // Struck by each that comes, it quivers, calmer as it waits.
        let quiver = lerp(1.0, 0.35, smoothstep((s - MELTS - 1.2) / 0.9)) + 1.1 * smoothstep((s - PARTS + 0.35) / 0.35);
        let drop = Drop { at: middle, radius: DROP * side * full.sqrt(), quiver, s };
        (hills, drop)
    }

    /// The field at `s` for each pixel of the picture.
    fn field(&self, s: f32) -> Vec<f32> {
        let [w, _] = self.relief.pixels();
        let scale = self.relief.scale();
        let (middle, half) = self.middle();
        let (hills, drop) = self.drops(s);
        // Of the shapes: how much is left and how soft they are at each x.
        let shapes: Vec<(f32, f32)> = (0..w)
            .map(|x| {
                let far = (((x as f32 + 0.5) / scale - middle.x).abs() / half).min(1.0);
                let (melts, sets) = since(s, far);
                let sets = sets - 0.12;
                let left = (1.0 - smoothstep((melts - 0.05) / 0.32)).max(smoothstep(sets / (SETS_S + 0.05)));
                let soft = smoothstep((melts + 0.25) / 0.35) * (1.0 - smoothstep((sets - 0.15) / 0.35));
                (left, soft)
            })
            .collect();
        let mut field = vec![0.0f32; self.set.len()];
        field.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let from = y * w;
            for (x, v) in row.iter_mut().enumerate() {
                let (left, soft) = shapes[x];
                if left > 0.0 {
                    *v = left * lerp(self.set[from + x], self.soft[from + x], soft);
                }
            }
            let py = (y as f32 + 0.5) / scale;
            let mut across = |at: Pos2, reach: f32, read: &dyn Fn(Pos2) -> f32| {
                let a = (((at.x - reach) * scale).max(0.0) as usize).min(w);
                let b = (((at.x + reach) * scale).max(0.0) as usize + 1).min(w);
                for (x, v) in row.iter_mut().enumerate().take(b).skip(a) {
                    *v += read(pos2((x as f32 + 0.5) / scale, py));
                }
            };
            for h in &hills {
                let reach = 2.0 * h.radius;
                if (py - h.at.y).abs() < reach {
                    let over = 1.0 / (reach * reach);
                    across(h.at, reach, &|p| hill((p - h.at).length_sq() * over));
                }
            }
            if drop.radius > 0.5 && (py - drop.at.y).abs() < 2.6 * drop.radius {
                across(drop.at, 2.6 * drop.radius, &|p| drop.field(p));
            }
        });
        field
    }

    pub fn paint(&mut self, painter: &Painter, t: f32) {
        let s = t * LASTS_S as f32;
        let relief = &self.relief;
        let side = relief.shapes.side();
        let [w, h] = relief.pixels();
        let (middle, half) = self.middle();
        let field = self.field(s);
        let swapped = swapped(t);
        // The line where it turns to a mirror, and back.
        let along = |x: f32| (x - middle.x + half) / (2.0 * half);
        let line = |(from, to): (f32, f32)| lerp(-0.15, 1.15, (s - from) / (to - from));
        let (turning, setting) = (line(TURNS), line(TURNS_BACK));
        // Along the letters' thin strokes the sky is seen whole in a few
        // pixels: they are held flatter, and light, to be read.
        let bolt = relief.shapes.icon.right() - relief.place.left();
        let letters = 1.0 - smoothstep((s - MELTS) / 0.35) * (1.0 - smoothstep((s - PARTS - FLIES_S - 0.35) / 0.4));
        let image = relief.raster(|i, p| {
            let f = field[i];
            let own = relief.cover[i];
            if f <= 0.0 && own <= 0.0 {
                return Color32::TRANSPARENT;
            }
            let (x, y) = (i % w, i / w);
            let at = |x: usize, y: usize| field[y * w + x];
            let gx = 0.5 * (at((x + 1).min(w - 1), y) - at(x.saturating_sub(1), y));
            let gy = 0.5 * (at(x, (y + 1).min(h - 1)) - at(x, y.saturating_sub(1)));
            let steep = (gx * gx + gy * gy).sqrt();
            let melted = (0.5 + (f - 1.0) / steep.max(1e-3)).clamp(0.0, 1.0);
            let (sharp, whole) = whole(s, ((p.x - middle.x).abs() / half).min(1.0));
            let c = lerp(melted.max(own * sharp), own, whole);
            // Its light on the air close about it.
            let near = (0.10 * f.min(1.0).powi(2) * (1.0 - c)) * (1.0 - whole);
            let u = along(p.x);
            let mirror = smoothstep((turning - u) / 0.10) * smoothstep((u - setting) / 0.10);
            let mut lit = [0.0f32; 3];
            if c > 0.0 {
                // Upright at its edge, lying at its top.
                let q = 1.0 - (-2.2 * (f - 1.0).max(0.0)).exp();
                let thin = if p.x > bolt { letters } else { 0.0 };
                let lean = (1.0 - q) * (1.0 - 0.62 * thin) / (steep + 0.02);
                let wave = |a: f32, b: f32| 0.07 * (p.x / side * a + p.y / side * b + 5.0 * s).sin();
                let nx = (-gx * lean + wave(9.0, 4.0)).clamp(-1.0, 1.0);
                let ny = (-gy * lean + wave(5.0, -8.0)).clamp(-1.0, 1.0);
                let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                // The way mirrored; the horizon seen a little tilted, and
                // higher or lower by the place, so that flat faces show it
                // crossing them.
                let (rx, ry) = (2.0 * nz * nx, 2.0 * nz * ny);
                let high = -ry + 0.16 * rx - 0.62 * (p.y - middle.y) / side + 0.10 * (0.8 * s + 1.7 * p.x / side).sin();
                let mut mirrored = sky(high.clamp(-1.0, 1.0));
                // A bright window moving round.
                let window = ((3.1 * rx - 1.3 * s + 0.9 * p.x / side).sin() - 0.80).max(0.0) * 5.0;
                let window = window * smoothstep((high - 0.05) / 0.2) * nz;
                for v in &mut mirrored {
                    *v = lerp(*v, 1.0, 0.75 * window.min(1.0));
                }
                for (v, light) in mirrored.iter_mut().zip([0.86, 0.80, 1.0]) {
                    *v = lerp(*v, light, 0.38 * thin);
                }
                let own = relief.colour[i];
                // White hot along the line.
                let edge = |line: f32| (-((u - line) / 0.045).powi(2)).exp();
                let white = 0.85 * edge(turning - 0.05).max(edge(setting + 0.05));
                lit = std::array::from_fn(|k| lerp(lerp(own[k], mirrored[k], mirror), 1.0, white));
            }
            let glow = [0.80, 0.42, 1.0];
            let [r, g, b] = std::array::from_fn(|k| {
                ((glow[k] * near + lit[k] * c * swapped).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            });
            Color32::from_rgba_premultiplied(r, g, b, (c * swapped * 255.0 + 0.5) as u8)
        });
        relief.show(painter, &mut self.texture, image, Vec2::ZERO);

        // A star on each shape as the line passes it, setting.
        let mut mesh = Mesh::default();
        let last = relief.corners.len().saturating_sub(1);
        for (i, &at) in relief.corners.iter().enumerate() {
            let light = (-((along(at.x) - setting) / 0.07).powi(2)).exp();
            if light > 0.02 {
                let size = if i == 0 || i == last { 0.8 } else { 0.28 };
                star(&mut mesh, at + relief.place.min.to_vec2(), side * size, light, Color32::from_rgb(255, 240, 255));
            }
        }
        painter.add(mesh);
    }
}

/// `map`, shapes blurred, as a field: 1 along the edge of as much as
/// `cover` covers, `more` times that.
fn as_field(mut map: Vec<f32>, cover: &[f32], more: f32) -> Vec<f32> {
    let much = (cover.iter().map(|&c| f64::from(c)).sum::<f64>() * f64::from(more)) as usize;
    let mut levels: Vec<f32> = map.iter().copied().filter(|&v| v > 0.02).collect();
    if levels.is_empty() {
        return map;
    }
    levels.sort_by(|a, b| b.total_cmp(a));
    let edge = levels[much.min(levels.len() - 1)].max(0.02);
    for v in &mut map {
        *v /= edge;
    }
    map
}

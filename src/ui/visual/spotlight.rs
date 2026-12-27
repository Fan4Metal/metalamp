//! The logo in a searchlight, the logo's second effect (`logo`, by turns
//! with its gleam): the lights go down, a beam from above the display
//! wanders in from the left, passes over the bolt and the name and leaves,
//! and the lights come up again. The shapes are of polished metal in it:
//! rounded in relief (`relief`), each pixel lit by the lamp where it stands now, so the shine
//! runs along their edges; their shadows swing over the wall behind, dust
//! floats in the beam, and a star glints on each as the light meets it.

use egui::{Color32, ColorImage, Mesh, Painter, Pos2, TextureHandle, Vec2, pos2, vec2};

use super::draw::{glow, lerp, smoothstep, spot};
use super::logo::star;
use super::noise;
use super::relief::{Relief, swapped};

/// How long it lasts.
pub const LASTS_S: f64 = 5.0;
/// The parts of it: the lights going down and coming up, the beam's way
/// across.
const DOWN: (f32, f32) = (0.03, 0.15);
const UP: (f32, f32) = (0.80, 0.97);
const WAY: (f32, f32) = (0.08, 0.86);
/// How much of the shapes is seen with the lights down.
const DIM: f32 = 0.17;

// In the icon's sides:
/// The pool of light on the wall, across and down.
const POOL: Vec2 = Vec2::new(1.0, 0.82);
/// The lamp: before the logo's left end, over its middle and out from the
/// wall, and how much of the pool's way it goes itself (the rest it turns).
const LAMP_LEFT: f32 = 1.7;
const LAMP_UP: f32 = 1.25;
const LAMP_OUT: f32 = 1.5;
const LAMP_GOES: f32 = 0.30;
/// The shapes stand off the wall by this, which throws their shadows.
const OFF: f32 = 0.11;
/// The picture reaches this far past the logo's ends.
pub const PAST: f32 = 2.6;

/// The light: near white in the middle of the beam, violet at its rim.
const WHITE: [f32; 3] = [1.0, 0.965, 1.0];
const RIM: [f32; 3] = [0.62, 0.45, 1.0];
/// What the wall gives back of it, and the dust in the beam.
const WALL: f32 = 0.17;
const PAINT: [f32; 3] = [0.86, 0.72, 1.0];
const DUST: f32 = 0.30;
/// The motes floating in it.
const MOTES: usize = 70;

/// The logo in the beam, while it lasts.
pub struct Spotlight {
    relief: Relief,
    texture: Option<TextureHandle>,
    seed: f32,
}

/// The beam at a moment, in points from the picture's top left.
struct Beam {
    /// The pool's middle on the wall.
    pool: Pos2,
    radii: Vec2,
    lamp: Pos2,
    out: f32,
    power: f32,
}

impl Beam {
    /// The light at `p`, `off` the wall: how strong, and how far from the
    /// beam's middle (1: at its rim).
    fn at(&self, p: Pos2, off: f32) -> (f32, f32) {
        let nearer = off / self.out;
        let middle = self.pool.lerp(self.lamp, nearer);
        let d = ((p - middle) / (self.radii * (1.0 - nearer))).length();
        let light = smoothstep((1.35 - d) / 0.85);
        (self.power * light, d)
    }

    /// The lit dust seen at `p` between the lamp and the wall.
    fn dust(&self, p: Pos2, side: f32) -> f32 {
        let way = self.pool - self.lamp;
        let long = way.length().max(1.0);
        let (along, across) = (way / long, vec2(-way.y, way.x) / long);
        let from = p - self.lamp;
        let u = from.dot(along) / long;
        let half = lerp(0.05 * side, 0.72 * self.radii.y, u.clamp(0.0, 1.2));
        let v = from.dot(across) / half;
        if !(0.0..1.25).contains(&u) || v.abs() >= 1.0 {
            return 0.0;
        }
        let round = (1.0 - v * v).powi(2);
        self.power * round * (1.3 - 0.8 * u).max(0.0) * (1.0 - smoothstep((u - 0.7) / 0.5))
    }
}

/// The beam's colour `d` from its middle.
fn tint(d: f32) -> [f32; 3] {
    let t = smoothstep((d - 0.25) / 0.85);
    std::array::from_fn(|k| lerp(WHITE[k], RIM[k], t))
}

/// How far the lights are down at `t`.
pub fn down(t: f32) -> f32 {
    smoothstep((t - DOWN.0) / (DOWN.1 - DOWN.0)) * (1.0 - smoothstep((t - UP.0) / (UP.1 - UP.0)))
}

impl Spotlight {
    pub fn new(relief: Relief, seed: f32) -> Spotlight {
        Spotlight { relief, texture: None, seed }
    }

    pub fn relief(&self) -> &Relief {
        &self.relief
    }

    fn beam(&self, t: f32) -> Beam {
        let side = self.relief.shapes.side();
        let (left, right) = self.relief.shapes.ends();
        let origin = self.relief.place.min;
        let s = ((t - WAY.0) / (WAY.1 - WAY.0)).clamp(0.0, 1.0);
        // Slowing a little over the logo's middle rather than in at the ends.
        let s = lerp(s, 0.5 + 4.0 * (s - 0.5).powi(3), 0.22);
        let x = lerp(left - 1.5 * side, right + 1.5 * side, s) - origin.x;
        let centre = pos2((left + right) / 2.0 - origin.x, self.relief.shapes.icon.center().y - origin.y);
        // As a hand turns the lamp, not quite level.
        let sway = 0.10 * side * (s * 7.0 + self.seed).sin();
        Beam {
            pool: pos2(x, centre.y + sway),
            radii: POOL * side,
            lamp: pos2(
                left - origin.x + (LAMP_GOES * s * (3.0 + (right - left) / side) - LAMP_LEFT) * side,
                centre.y - LAMP_UP * side,
            ),
            out: LAMP_OUT * side,
            power: smoothstep((t - WAY.0) / 0.08) * (1.0 - smoothstep((t - WAY.1 + 0.08) / 0.08)),
        }
    }

    /// The picture at `t` of the effect (0 to 1).
    fn picture(&self, t: f32) -> ColorImage {
        let relief = &self.relief;
        let side = relief.shapes.side();
        let beam = self.beam(t);
        let off = OFF * side;
        let room = lerp(1.0, DIM, down(t));
        let drift = t * LASTS_S as f32;
        relief.picture(swapped(t), |i, p| {
            let c = relief.cover[i];
            let mut added = [0.0f32; 3];
            if beam.power > 0.0 {
                // The wall, but where the shapes stand before the lamp.
                let (light, d) = beam.at(p, 0.0);
                if light > 0.0 && c < 1.0 {
                    let hidden = relief.hidden(p, beam.lamp, off / beam.out);
                    let light = WALL * light * (1.0 - 0.92 * hidden) * (1.0 - c);
                    let tint = tint(d);
                    added = std::array::from_fn(|k| tint[k] * PAINT[k] * light);
                }
                let dust = beam.dust(p, side);
                if dust > 0.0 {
                    let n = 0.85 + 0.40 * noise::fbm(p.x / side * 1.7 - 0.25 * drift, p.y / side * 2.3 + 0.12 * drift, 3);
                    let dust = DUST * dust * n.max(0.0);
                    for (o, r) in added.iter_mut().zip([0.84, 0.74, 1.0]) {
                        *o += r * dust;
                    }
                }
            }
            if c <= 0.0 {
                return (added, [0.0; 3]);
            }
            let own = relief.colour[i];
            let mut lit = own.map(|v| v * room);
            let (light, d) = beam.at(p, off);
            if light > 0.0 {
                let f = relief.facing(i, p, beam.lamp, beam.out - off);
                let tint = tint(d);
                for k in 0..3 {
                    // Metal shines in its own colour, white where the most.
                    lit[k] += light * tint[k] * (own[k] * (0.42 + 0.45 * f.faces + 0.5 * f.sheen) + 1.3 * f.gloss);
                }
            }
            (added, lit)
        })
    }

    pub fn paint(&mut self, painter: &Painter, t: f32) {
        let image = self.picture(t);
        self.relief.show(painter, &mut self.texture, image, Vec2::ZERO);
        let beam = self.beam(t);
        if beam.power <= 0.0 {
            return;
        }
        let side = self.relief.shapes.side();
        let mut mesh = Mesh::default();
        self.motes(&mut mesh, &beam, t);
        // A star on each shape as the middle of the beam meets it, the
        // larger on the bolt and on the last letter.
        let last = self.relief.corners.len().saturating_sub(1);
        for (i, &at) in self.relief.corners.iter().enumerate() {
            let near = (at.x - beam.pool.x) / (0.20 * side);
            let light = beam.power * (-near * near).exp();
            if light > 0.02 {
                let size = if i == 0 || i == last { 0.8 } else { 0.24 + 0.12 * (i % 2) as f32 };
                star(&mut mesh, at + self.relief.place.min.to_vec2(), side * size, light, Color32::from_rgb(255, 246, 255));
            }
        }
        painter.add(mesh);
    }

    /// The dust's larger grains, seen where the beam is.
    fn motes(&self, mesh: &mut Mesh, beam: &Beam, t: f32) {
        let side = self.relief.shapes.side();
        let any = |i: usize, k: usize| {
            let x = (self.seed + i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43_758.547;
            x - x.floor()
        };
        let age = t * LASTS_S as f32;
        let size = self.relief.place.size();
        for i in 0..MOTES {
            let drift = vec2(any(i, 2) - 0.5, 0.35 * any(i, 3) - 0.25) * 0.22 * side * age;
            let swirl = 0.05 * side * (age * (0.8 + any(i, 4)) + 6.3 * any(i, 5)).sin();
            let at = pos2(any(i, 0) * size.x, any(i, 1) * size.y) + drift + vec2(0.0, swirl);
            let light = beam.dust(at, side) + 0.5 * beam.at(at, 0.4 * side).0;
            let light = light * (0.55 + 0.45 * (age * (2.0 + 5.0 * any(i, 6)) + 6.3 * any(i, 7)).sin());
            if light > 0.02 {
                let r = side * (0.007 + 0.010 * any(i, 8));
                let at = at + self.relief.place.min.to_vec2();
                spot(mesh, at, 3.6 * r, glow(Color32::from_rgb(190, 160, 255), 0.30 * light));
                spot(mesh, at, 1.4 * r, glow(Color32::from_rgb(255, 246, 255), 0.85 * light));
            }
        }
    }
}

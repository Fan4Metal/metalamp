//! The logo in a searchlight, the logo's second effect (`logo`, by turns
//! with its gleam): the lights go down, a beam from above the display
//! wanders in from the left, passes over the bolt and the name and leaves,
//! and the lights come up again. The shapes are of polished metal in it:
//! rounded in relief (`Relief`, out of the icon and the glyphs as they are
//! painted), each pixel lit by the lamp where it stands now, so the shine
//! runs along their edges; their shadows swing over the wall behind, dust
//! floats in the beam, and a star glints on each as the light meets it.

use egui::{Color32, ColorImage, Mesh, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{glow, lerp, smoothstep, spot};
use super::logo::star;
use super::noise;

/// How long it lasts.
pub const LASTS_S: f64 = 5.0;
/// The parts of it: the picture taking the logo's place (at either end),
/// the lights going down and coming up, the beam's way across.
const SWAP: f32 = 0.03;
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
/// How round their edges are.
const ROUND: f32 = 0.030;
/// The picture reaches this far past the logo's ends.
const PAST: f32 = 2.6;

/// The light: near white in the middle of the beam, violet at its rim.
const WHITE: [f32; 3] = [1.0, 0.965, 1.0];
const RIM: [f32; 3] = [0.62, 0.45, 1.0];
/// What the wall gives back of it, and the dust in the beam.
const WALL: f32 = 0.17;
const PAINT: [f32; 3] = [0.86, 0.72, 1.0];
const DUST: f32 = 0.30;
/// The motes floating in it.
const MOTES: usize = 70;

/// A glyph as painted: its place, its part of the font's texture (0 to 1)
/// and its colour.
#[derive(Clone, Copy, PartialEq)]
pub struct Glyph {
    pub place: Rect,
    pub uv: Rect,
    pub colour: Color32,
}

/// The shapes a picture is lit from.
#[derive(Clone, PartialEq)]
pub struct Shapes {
    pub display: Rect,
    pub icon: Rect,
    pub glyphs: Vec<Glyph>,
}

impl Shapes {
    fn side(&self) -> f32 {
        self.icon.height()
    }

    /// The logo's ends.
    fn ends(&self) -> (f32, f32) {
        let right = self.glyphs.iter().map(|g| g.place.right()).fold(self.icon.right(), f32::max);
        (self.icon.left(), right)
    }
}

/// What the shapes are at each pixel.
struct Relief {
    w: usize,
    h: usize,
    /// How much of a pixel they cover, and that blurred, for the shadows.
    cover: Vec<f32>,
    shadow: Vec<f32>,
    colour: Vec<[f32; 3]>,
    /// How their surface leans, across and down.
    lean: Vec<[f32; 2]>,
}

/// The logo in the beam, while it lasts.
pub struct Spotlight {
    shapes: Shapes,
    ppp: f32,
    /// The picture's place in the display.
    place: Rect,
    relief: Relief,
    /// Where a star glints: on each shape's highest corner.
    corners: Vec<Pos2>,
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

/// Whether the picture has wholly taken the logo's place at `t`.
pub fn alone(t: f32) -> bool {
    swapped(t) >= 1.0
}

fn swapped(t: f32) -> f32 {
    (t.min(1.0 - t) / SWAP).clamp(0.0, 1.0)
}

impl Spotlight {
    /// `shapes` made ready to be lit; `icon` its pixels, a square of
    /// straight RGBA.
    pub fn new(painter: &Painter, shapes: Shapes, icon: &[u8], seed: f32) -> Spotlight {
        let ppp = painter.ctx().pixels_per_point();
        let side = shapes.side();
        let (left, right) = shapes.ends();
        let around = |x: f32| (x * ppp).round() / ppp;
        let display = shapes.display;
        let place = Rect::from_min_max(
            pos2(around((left - PAST * side).max(display.left())), around(display.top())),
            pos2(around((right + PAST * side).min(display.right())), around(display.bottom())),
        );
        let w = ((place.width() * ppp).round() as usize).clamp(1, 8192);
        let h = ((place.height() * ppp).round() as usize).clamp(1, 2048);
        let mut cover = vec![0.0f32; w * h];
        let mut colour = vec![[0.0f32; 3]; w * h];
        let mut solid = vec![0.0f32; w * h];
        // A shape's picture laid at its place: `read` its pixel (x, y) as a
        // colour and how much it covers.
        let mut lay = |at: Rect, size: Vec2, read: &dyn Fn(f32, f32) -> [f32; 4]| {
            let from = (at.min - place.min) * ppp;
            let to = (at.max - place.min) * ppp;
            let cell = size / (to - from).max(Vec2::splat(1.0));
            for y in from.y.floor().max(0.0) as usize..(to.y.ceil().max(0.0) as usize).min(h) {
                for x in from.x.floor().max(0.0) as usize..(to.x.ceil().max(0.0) as usize).min(w) {
                    let u = (x as f32 + 0.5 - from.x) * cell.x;
                    let v = (y as f32 + 0.5 - from.y) * cell.y;
                    if !(0.0..size.x).contains(&u) || !(0.0..size.y).contains(&v) {
                        continue;
                    }
                    let [r, g, b, a] = read(u, v);
                    let i = y * w + x;
                    if a > cover[i] {
                        cover[i] = a;
                        colour[i] = [r, g, b];
                    }
                    // The icon's own soft shadow is not a part of the shape.
                    solid[i] = solid[i].max(smoothstep((a - 0.4) / 0.6));
                }
            }
        };
        let n = ((icon.len() / 4) as f32).sqrt() as usize;
        if n > 0 {
            let steps = (n as f32 / (side * ppp).max(1.0)).round().clamp(1.0, 4.0) as usize;
            lay(shapes.icon, Vec2::splat(n as f32), &|u, v| {
                // The mean of the icon's pixels under one of the picture's.
                let mut sum = [0.0f32; 4];
                for j in 0..steps {
                    for i in 0..steps {
                        let at = |c: f32, k: usize| {
                            ((c + k as f32 - 0.5 * (steps as f32 - 1.0)).max(0.0) as usize).min(n - 1)
                        };
                        let p = &icon[(at(v, j) * n + at(u, i)) * 4..][..4];
                        let a = f32::from(p[3]) / 255.0;
                        for k in 0..3 {
                            sum[k] += f32::from(p[k]) / 255.0 * a;
                        }
                        sum[3] += a;
                    }
                }
                let a = sum[3].max(1e-4);
                [sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / (steps * steps) as f32]
            });
        }
        if !shapes.glyphs.is_empty() {
            let font = painter.fonts(|f| f.image());
            let [fw, fh] = font.size;
            let texel = |x: f32, y: f32| {
                let (x, y) = ((x.max(0.0) as usize).min(fw - 1), (y.max(0.0) as usize).min(fh - 1));
                f32::from(font.pixels[y * fw + x].a()) / 255.0
            };
            for g in &shapes.glyphs {
                let c = g.colour.to_array().map(|c| f32::from(c) / 255.0);
                let from = vec2(g.uv.left() * fw as f32, g.uv.top() * fh as f32);
                let size = vec2(g.uv.width() * fw as f32, g.uv.height() * fh as f32);
                lay(g.place, size, &|u, v| {
                    let (x, y) = (from.x + u - 0.5, from.y + v - 0.5);
                    let (fx, fy) = (x - x.floor(), y - y.floor());
                    let row = |y: f32| lerp(texel(x.floor(), y), texel(x.floor() + 1.0, y), fx);
                    [c[0], c[1], c[2], lerp(row(y.floor()), row(y.floor() + 1.0), fy)]
                });
            }
        }
        let corners = std::iter::once(shapes.icon)
            .chain(shapes.glyphs.iter().map(|g| g.place))
            .filter_map(|at| corner(&solid, w, h, (at.min - place.min) * ppp, (at.max - place.min) * ppp))
            .map(|p| p / ppp)
            .map(|p| pos2(p.x, p.y))
            .collect();
        // Rounded: the shapes blurred are hills, their sides the edges.
        let round = (ROUND * side * ppp).max(0.7);
        let mut hill = solid.clone();
        blur(&mut hill, w, h, round);
        let mut wide = solid;
        blur(&mut wide, w, h, 2.6 * round);
        let at = |x: usize, y: usize| 1.5 * hill[y * w + x] + 1.2 * wide[y * w + x];
        let lean = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let (l, r) = (x.saturating_sub(1), (x + 1).min(w - 1));
                let (u, d) = (y.saturating_sub(1), (y + 1).min(h - 1));
                [(at(l, y) - at(r, y)) * 1.5 * round, (at(x, u) - at(x, d)) * 1.5 * round]
            })
            .collect();
        let mut shadow = cover.clone();
        blur(&mut shadow, w, h, 0.018 * side * ppp);
        let relief = Relief { w, h, cover, shadow, colour, lean };
        Spotlight { shapes, ppp, place, relief, corners, texture: None, seed }
    }

    /// Made for these shapes at this many pixels a point.
    pub fn fits(&self, shapes: &Shapes, ppp: f32) -> bool {
        self.ppp == ppp && self.shapes == *shapes
    }

    fn beam(&self, t: f32) -> Beam {
        let side = self.shapes.side();
        let (left, right) = self.shapes.ends();
        let origin = self.place.min;
        let s = ((t - WAY.0) / (WAY.1 - WAY.0)).clamp(0.0, 1.0);
        // Slowing a little over the logo's middle rather than in at the ends.
        let s = lerp(s, 0.5 + 4.0 * (s - 0.5).powi(3), 0.22);
        let x = lerp(left - 1.5 * side, right + 1.5 * side, s) - origin.x;
        let centre = pos2((left + right) / 2.0 - origin.x, self.shapes.icon.center().y - origin.y);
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
        let Relief { w, h, cover, shadow, colour, lean } = &self.relief;
        let (w, h) = (*w, *h);
        let side = self.shapes.side();
        let beam = self.beam(t);
        let off = OFF * side;
        let room = lerp(1.0, DIM, down(t));
        let swapped = swapped(t);
        let drift = t * LASTS_S as f32;
        let mut pixels = vec![Color32::TRANSPARENT; w * h];
        pixels.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5) / self.ppp;
                let c = cover[i];
                let mut out = [0.0f32; 3];
                if beam.power > 0.0 {
                    // The wall, but where the shapes stand before the lamp.
                    let (light, d) = beam.at(p, 0.0);
                    if light > 0.0 && c < 1.0 {
                        let q = p.lerp(beam.lamp, off / beam.out) * self.ppp;
                        let (qx, qy) = (q.x as usize, q.y as usize);
                        let hidden = if q.x >= 0.0 && q.y >= 0.0 && qx < w && qy < h {
                            shadow[qy * w + qx]
                        } else {
                            0.0
                        };
                        let light = WALL * light * (1.0 - 0.92 * hidden) * (1.0 - c);
                        let tint = tint(d);
                        out = std::array::from_fn(|k| tint[k] * PAINT[k] * light);
                    }
                    let dust = beam.dust(p, side);
                    if dust > 0.0 {
                        let n = 0.85 + 0.40 * noise::fbm(p.x / side * 1.7 - 0.25 * drift, p.y / side * 2.3 + 0.12 * drift, 3);
                        let dust = DUST * dust * n.max(0.0);
                        for (o, r) in out.iter_mut().zip([0.84, 0.74, 1.0]) {
                            *o += r * dust;
                        }
                    }
                }
                if c > 0.0 {
                    let mut lit = colour[i].map(|v| v * room);
                    let (light, d) = beam.at(p, off);
                    if light > 0.0 {
                        let [nx, ny] = lean[i];
                        let long = (nx * nx + ny * ny + 1.0).sqrt();
                        let to = beam.lamp - p;
                        let far = (to.length_sq() + (beam.out - off).powi(2)).sqrt();
                        let l = [to.x / far, to.y / far, (beam.out - off) / far];
                        let across = (nx * l[0] + ny * l[1]) / long;
                        let faces = (across + l[2] / long).max(0.0);
                        // Halfway between the lamp and the eye, straight on.
                        let half = (l[0] * l[0] + l[1] * l[1] + (l[2] + 1.0).powi(2)).sqrt();
                        let shine = ((across + (l[2] + 1.0) / long) / half).clamp(0.0, 1.0);
                        let (sheen, gloss) = (shine.powi(12), shine.powi(90));
                        let tint = tint(d);
                        for k in 0..3 {
                            let own = colour[i][k];
                            // Metal shines in its own colour, white where
                            // the most.
                            lit[k] += light * tint[k] * (own * (0.42 + 0.45 * faces + 0.5 * sheen) + 1.3 * gloss);
                        }
                    }
                    for (o, v) in out.iter_mut().zip(lit) {
                        *o += v * c * swapped;
                    }
                }
                let [r, g, b] = out.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                // The light is added to the display, the shapes cover it.
                *pixel = Color32::from_rgba_premultiplied(r, g, b, (c * swapped * 255.0 + 0.5) as u8);
            }
        });
        ColorImage::new([w, h], pixels)
    }

    pub fn paint(&mut self, painter: &Painter, t: f32) {
        let image = self.picture(t);
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            None => {
                let texture = painter.ctx().load_texture("logo spotlight", image, TextureOptions::LINEAR);
                self.texture = Some(texture);
            }
        }
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), self.place, uv, Color32::WHITE);
        }
        let beam = self.beam(t);
        if beam.power <= 0.0 {
            return;
        }
        let side = self.shapes.side();
        let mut mesh = Mesh::default();
        self.motes(&mut mesh, &beam, t);
        // A star on each shape as the middle of the beam meets it, the
        // larger on the bolt and on the last letter.
        let last = self.corners.len().saturating_sub(1);
        for (i, &at) in self.corners.iter().enumerate() {
            let near = (at.x - beam.pool.x) / (0.20 * side);
            let light = beam.power * (-near * near).exp();
            if light > 0.02 {
                let size = if i == 0 || i == last { 0.8 } else { 0.24 + 0.12 * (i % 2) as f32 };
                star(&mut mesh, at + self.place.min.to_vec2(), side * size, light, Color32::from_rgb(255, 246, 255));
            }
        }
        painter.add(mesh);
    }

    /// The dust's larger grains, seen where the beam is.
    fn motes(&self, mesh: &mut Mesh, beam: &Beam, t: f32) {
        let side = self.shapes.side();
        let any = |i: usize, k: usize| {
            let x = (self.seed + i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43_758.547;
            x - x.floor()
        };
        let age = t * LASTS_S as f32;
        let size = self.place.size();
        for i in 0..MOTES {
            let drift = vec2(any(i, 2) - 0.5, 0.35 * any(i, 3) - 0.25) * 0.22 * side * age;
            let swirl = 0.05 * side * (age * (0.8 + any(i, 4)) + 6.3 * any(i, 5)).sin();
            let at = pos2(any(i, 0) * size.x, any(i, 1) * size.y) + drift + vec2(0.0, swirl);
            let light = beam.dust(at, side) + 0.5 * beam.at(at, 0.4 * side).0;
            let light = light * (0.55 + 0.45 * (age * (2.0 + 5.0 * any(i, 6)) + 6.3 * any(i, 7)).sin());
            if light > 0.02 {
                let r = side * (0.007 + 0.010 * any(i, 8));
                let at = at + self.place.min.to_vec2();
                spot(mesh, at, 3.6 * r, glow(Color32::from_rgb(190, 160, 255), 0.30 * light));
                spot(mesh, at, 1.4 * r, glow(Color32::from_rgb(255, 246, 255), 0.85 * light));
            }
        }
    }
}

/// The right end of the highest solid row between `from` and `to`, in
/// pixels (none: nothing solid there).
fn corner(solid: &[f32], w: usize, h: usize, from: Vec2, to: Vec2) -> Option<Vec2> {
    let side = |a: f32, b: f32, most: usize| (a.max(0.0) as usize).min(most)..(b.max(0.0) as usize).min(most);
    side(from.y, to.y, h).find_map(|y| {
        side(from.x, to.x, w)
            .rev()
            .find(|x| solid[y * w + x] > 0.5)
            .map(|x| vec2(x as f32, y as f32 + 1.0))
    })
}

/// `map` of `w` by `h` blurred by about `radius` pixels: thrice the mean of
/// the pixels about each, the furthest by the radius's fraction.
fn blur(map: &mut [f32], w: usize, h: usize, radius: f32) {
    let whole = radius.floor() as usize;
    let part = radius - whole as f32;
    let mean = |line: &[f32], i: usize| {
        let at = |k: isize| line[(i as isize + k).clamp(0, line.len() as isize - 1) as usize];
        let n = whole as isize;
        let sum: f32 = (-n..=n).map(at).sum::<f32>() + part * (at(-n - 1) + at(n + 1));
        sum / (2.0 * radius + 1.0)
    };
    for _ in 0..3 {
        map.par_chunks_mut(w).for_each(|row| {
            let line = row.to_vec();
            for (i, v) in row.iter_mut().enumerate() {
                *v = mean(&line, i);
            }
        });
        let columns: Vec<Vec<f32>> = (0..w)
            .into_par_iter()
            .map(|x| {
                let line: Vec<f32> = (0..h).map(|y| map[y * w + x]).collect();
                (0..h).map(|i| mean(&line, i)).collect()
            })
            .collect();
        map.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (v, column) in row.iter_mut().zip(&columns) {
                *v = column[y];
            }
        });
    }
}

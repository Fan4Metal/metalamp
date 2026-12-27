//! The logo's shapes in relief, lit pixel by pixel: what its effects
//! (`spotlight`, `discharge`, `quicksilver`) paint in the logo's place. Made out of the
//! icon and the glyphs as they are painted, at the screen's pixels, so the
//! picture with the lights up is the logo itself.

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{lerp, smoothstep};

/// How round the shapes' edges are, in the icon's sides.
const ROUND: f32 = 0.030;
/// The part of an effect the picture takes the logo's place in, at either
/// end.
const SWAP: f32 = 0.03;
/// The most points of a shape's edge kept.
const EDGES: usize = 96;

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
    pub fn side(&self) -> f32 {
        self.icon.height()
    }

    /// The logo's ends.
    pub fn ends(&self) -> (f32, f32) {
        let right = self.glyphs.iter().map(|g| g.place.right()).fold(self.icon.right(), f32::max);
        (self.icon.left(), right)
    }
}

/// How far the picture has taken the logo's place at `t` of an effect.
pub fn swapped(t: f32) -> f32 {
    (t.min(1.0 - t) / SWAP).clamp(0.0, 1.0)
}

/// What the shapes are at each pixel of the picture. Its places are in
/// points from the picture's top left.
pub struct Relief {
    pub shapes: Shapes,
    ppp: f32,
    /// The picture's place in the display.
    pub place: Rect,
    w: usize,
    h: usize,
    /// How much of a pixel they cover, and that blurred, for the shadows.
    pub cover: Vec<f32>,
    shadow: Vec<f32>,
    pub colour: Vec<[f32; 3]>,
    /// How their surface leans, across and down.
    lean: Vec<[f32; 2]>,
    /// Each shape's highest corner, and points of its edge.
    pub corners: Vec<Pos2>,
    pub edges: Vec<Vec<Pos2>>,
}

/// How a place of the surface takes a lamp's light: by the way it faces,
/// the metal's broad sheen, and its narrow gloss.
pub struct Facing {
    pub faces: f32,
    pub sheen: f32,
    pub gloss: f32,
}

impl Relief {
    /// `shapes` made ready to be lit; `icon` its pixels, a square of
    /// straight RGBA; the picture reaching `past` icons either side of the
    /// logo.
    pub fn new(painter: &Painter, shapes: Shapes, icon: &[u8], past: f32) -> Relief {
        let ppp = painter.ctx().pixels_per_point();
        let side = shapes.side();
        let (left, right) = shapes.ends();
        let around = |x: f32| (x * ppp).round() / ppp;
        let display = shapes.display;
        let place = Rect::from_min_max(
            pos2(around((left - past * side).max(display.left())), around(display.top())),
            pos2(around((right + past * side).min(display.right())), around(display.bottom())),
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
        let edges = std::iter::once(shapes.icon)
            .chain(shapes.glyphs.iter().map(|g| g.place))
            .map(|at| edges(&solid, w, h, (at.min - place.min) * ppp, (at.max - place.min) * ppp))
            .map(|points| points.into_iter().map(|p| pos2(p.x, p.y) / ppp).collect())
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
        Relief { shapes, ppp, place, w, h, cover, shadow, colour, lean, corners, edges }
    }

    /// Made for these shapes at this many pixels a point.
    pub fn fits(&self, shapes: &Shapes, ppp: f32) -> bool {
        self.ppp == ppp && self.shapes == *shapes
    }

    /// The light of a lamp over `lamp`, `out` before the surface, at `p`,
    /// the pixel `i`.
    pub fn facing(&self, i: usize, p: Pos2, lamp: Pos2, out: f32) -> Facing {
        let [nx, ny] = self.lean[i];
        let long = (nx * nx + ny * ny + 1.0).sqrt();
        let to = lamp - p;
        let far = (to.length_sq() + out.powi(2)).sqrt();
        let l = [to.x / far, to.y / far, out / far];
        let across = (nx * l[0] + ny * l[1]) / long;
        // Halfway between the lamp and the eye, straight on.
        let half = (l[0] * l[0] + l[1] * l[1] + (l[2] + 1.0).powi(2)).sqrt();
        let shine = ((across + (l[2] + 1.0) / long) / half).clamp(0.0, 1.0);
        Facing {
            faces: (across + l[2] / long).max(0.0),
            sheen: shine.powi(12),
            gloss: shine.powi(90),
        }
    }

    /// How much of a lamp's light the shapes keep from the wall at `p`:
    /// they stand the part `nearer` of the way to it.
    pub fn hidden(&self, p: Pos2, lamp: Pos2, nearer: f32) -> f32 {
        let q = p.lerp(lamp, nearer) * self.ppp;
        let (x, y) = (q.x as usize, q.y as usize);
        if q.x >= 0.0 && q.y >= 0.0 && x < self.w && y < self.h {
            self.shadow[y * self.w + x]
        } else {
            0.0
        }
    }

    /// How much the shapes cover, blurred by `radius` points.
    pub fn blurred(&self, radius: f32) -> Vec<f32> {
        let mut map = self.cover.clone();
        blur(&mut map, self.w, self.h, radius * self.ppp);
        map
    }

    /// The picture, `swapped` of it in the logo's place: `light` gives, for
    /// the pixel `i` at `p`, the light added there and the shape's colour
    /// (black where there is none).
    pub fn picture(&self, swapped: f32, light: impl Fn(usize, Pos2) -> ([f32; 3], [f32; 3]) + Sync) -> ColorImage {
        self.raster(|i, p| {
            let (added, shape) = light(i, p);
            let c = self.cover[i];
            let [r, g, b] = std::array::from_fn(|k| {
                ((added[k] + shape[k] * c * swapped).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            });
            // The light is added to the display, the shapes cover it.
            Color32::from_rgba_premultiplied(r, g, b, (c * swapped * 255.0 + 0.5) as u8)
        })
    }

    /// The picture of `colour` for each pixel `i` at `p`.
    pub fn raster(&self, colour: impl Fn(usize, Pos2) -> Color32 + Sync) -> ColorImage {
        let mut pixels = vec![Color32::TRANSPARENT; self.w * self.h];
        pixels.par_chunks_mut(self.w).enumerate().for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = colour(y * self.w + x, pos2(x as f32 + 0.5, y as f32 + 0.5) / self.ppp);
            }
        });
        ColorImage::new([self.w, self.h], pixels)
    }

    /// The picture's size in pixels, and how many there are to a point.
    pub fn pixels(&self) -> [usize; 2] {
        [self.w, self.h]
    }

    pub fn scale(&self) -> f32 {
        self.ppp
    }

    /// Where the shapes are solid: every other pixel, or fewer at a high
    /// density.
    pub fn solid_places(&self) -> Vec<Pos2> {
        let every = ((1.2 * self.ppp).round() as usize).max(1);
        (0..self.w * self.h)
            .filter(|i| (i % self.w).is_multiple_of(every) && (i / self.w).is_multiple_of(every))
            .filter(|&i| self.cover[i] > 0.7)
            .map(|i| pos2((i % self.w) as f32 + 0.5, (i / self.w) as f32 + 0.5) / self.ppp)
            .collect()
    }

    /// Paints `image` in its place, moved by `shift`.
    pub fn show(&self, painter: &Painter, texture: &mut Option<TextureHandle>, image: ColorImage, shift: Vec2) {
        match texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            None => *texture = Some(painter.ctx().load_texture("logo relief", image, TextureOptions::LINEAR)),
        }
        if let Some(texture) = texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), self.place.translate(shift), uv, Color32::WHITE);
        }
    }
}

/// Points of the solid shapes' edge between `from` and `to`, in pixels, at
/// most `EDGES`, evenly taken.
fn edges(solid: &[f32], w: usize, h: usize, from: Vec2, to: Vec2) -> Vec<Vec2> {
    let side = |a: f32, b: f32, most: usize| (a.max(0.0) as usize).min(most)..(b.max(0.0) as usize).min(most);
    let at = |x: usize, y: usize| solid[y * w + x] > 0.5;
    let mut points = Vec::new();
    for y in side(from.y, to.y, h) {
        for x in side(from.x, to.x, w) {
            let inside = x > 0 && y > 0 && x + 1 < w && y + 1 < h;
            let whole = inside && at(x - 1, y) && at(x + 1, y) && at(x, y - 1) && at(x, y + 1);
            if at(x, y) && !whole {
                points.push(vec2(x as f32 + 0.5, y as f32 + 0.5));
            }
        }
    }
    let every = points.len().div_ceil(EDGES).max(1);
    points.into_iter().step_by(every).collect()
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

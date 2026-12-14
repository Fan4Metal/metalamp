//! Sound sand. Two standing waves on a plate form a Chladni figure.
//! Grains drift to the still lines between the vibrating regions. A
//! kick scatters them, then the same notes bring back the same figure.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, vec2};

use super::beat::{Beat, Rng, glow};
use crate::{palette, settings::Visual};

pub const BANDS: usize = 24;
/// One pair of harmonics and their relative sign per pitch class.
const MODES: [(f32, f32, f32); 12] = [
    (3., 1., -1.), (4., 2., 1.), (3., 2., -1.), (5., 1., 1.),
    (2., 1., 1.), (4., 1., -1.), (5., 3., -1.), (3., 1., 1.),
    (4., 2., -1.), (3., 2., 1.), (5., 2., 1.), (4., 1., 1.),
];

struct Grain {
    /// Position in shares of the display, velocity in heights per second.
    pos: Vec2,
    origin: Vec2,
    velocity: Vec2,
    phase: f32,
    size: f32,
}

#[derive(Default)]
pub struct Sand {
    grains: Vec<Grain>,
    beat: Beat,
    rng: Rng,
    pitch: [f32; 12],
    mode: usize,
    held: f32,
    light: f32,
    treble: f32,
    time: f32,
}

/// A step towards a node, along the local slope of the displacement.
/// The two horizontal frequencies differ slightly from the vertical
/// pair so the centre and the wings of a wide plate have distinct lobes.
fn towards_node(p: Vec2, mode: usize) -> Vec2 {
    let (a, b, sign) = MODES[mode];
    let (a, b) = (a * PI, b * PI);
    let ax = a - 0.34 * PI;
    let bx = b + 0.32 * PI;
    let (sx, cx) = (ax * p.x).sin_cos();
    let (sy, cy) = (a * p.y).sin_cos();
    let (tx, dx) = (bx * p.x).sin_cos();
    let (ty, dy) = (b * p.y).sin_cos();
    let displacement = cx * dy + sign * dx * cy;
    let slope = vec2(-ax * sx * dy - sign * bx * tx * cy, -b * cx * ty - sign * a * dx * sy);
    slope * (-displacement / (slope.length_sq() + 2.0))
}

impl Sand {
    pub fn active(&self) -> bool {
        !self.grains.is_empty()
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

        // Hold the figure through ornaments and drums. A change of note
        // changes the force on the grains, never their positions directly.
        self.time += dt;
        self.held += dt;
        for (mean, &level) in self.pitch.iter_mut().zip(chroma) {
            *mean += (level * level - *mean) * (1.0 - (-dt / 0.27).exp());
        }
        let (best, &power) = self.pitch.iter().enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        if (!self.active() && power > 0.0)
            || (self.held >= 0.65 && power > self.pitch[self.mode] + 0.1)
        {
            self.mode = best;
            self.held = 0.0;
        }
        let kick = self.beat.feed(Some(levels), dt);
        let highs = levels[2 * BANDS / 3..].iter().copied().fold(0.0, f32::max);
        self.treble = highs.max(self.treble - dt * 4.0);
        let energy = levels.iter().copied().fold(0.0, f32::max);
        self.light = (energy * 1.7).min(1.0).max(self.light - dt);
        if self.light == 0.0 || size.x < 8.0 || size.y < 8.0 {
            return;
        }

        let area = (size.y * 0.17).clamp(8.0, 17.0);
        let count = ((size.x * size.y / area) as usize).clamp(240, 5600);
        self.grains.truncate(count);
        while self.grains.len() < count {
            let origin = vec2(self.rng.unit(), self.rng.unit());
            self.grains.push(Grain {
                pos: origin,
                origin,
                velocity: Vec2::ZERO,
                phase: self.rng.unit() * TAU,
                size: self.rng.between(0.55, 1.0),
            });
        }
        // A wide, shallow plate has more lobes along its long axis.
        let aspect = size.x / size.y;
        let cells = vec2((aspect / 2.05).max(1.0), 1.0);
        let scale = vec2(1.0 / aspect, 1.0);
        let settle = 1.0 - (-dt * (14.0 - 10.0 * self.beat.kick)).exp();
        let drag = (-dt * 10.0).exp();
        // A weak restoring force keeps grains spread across the plate
        // after many mode changes instead of collecting at crossings.
        let restore = 1.0 - (-dt * 0.45).exp();
        for g in &mut self.grains {
            if let Some(strength) = kick {
                let angle = self.rng.unit() * TAU;
                g.velocity = Vec2::angled(angle) * (strength * self.rng.between(0.4, 2.4));
            }
            let pull = towards_node((g.pos - Vec2::splat(0.5)) * cells, self.mode) / cells;
            // Small, independent vibrations keep a line granular even
            // under a sustained chord.
            let (y, x) = (self.time * 17.0 + g.phase).sin_cos();
            let shake = vec2(x, y) * (0.12 + 0.18 * self.treble) * g.size;
            g.pos += pull * settle + (g.origin - g.pos) * restore
                + (g.velocity * ((1.0 - drag) / 10.0) + shake * dt) * scale;
            g.velocity *= drag;
            // Reflect at the edges, avoiding a bright rim of stuck grains.
            for c in [&mut g.pos.x, &mut g.pos.y] {
                *c = 1.0 - (1.0 - c.rem_euclid(2.0)).abs();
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
        for g in &self.grains {
            let at = rect.min + g.pos * rect.size();
            let flash = ((self.time * 9.0 + g.phase).sin() - 0.85).max(0.0) * 6.0 * self.treble;
            let colour = colours.at(g.size, g.pos.x)
                .lerp_to_gamma(colours.peak(g.pos.x), flash);
            let ink = glow(colour, self.light * (0.5 + 0.32 * g.size + flash), colours.is_dark());
            let r = scale * (1.55 * g.size + 0.8 * flash);
            grain(&mut mesh, at, r, ink);
        }
        painter.with_clip_rect(rect.intersect(painter.clip_rect())).add(mesh);
    }
}

/// A point with a soft edge. A single mesh for the whole plate.
fn grain(mesh: &mut Mesh, p: Pos2, r: f32, ink: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(p, ink);
    for (i, offset) in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].into_iter().enumerate() {
        mesh.colored_vertex(p + offset * r, Color32::TRANSPARENT);
        mesh.add_triangle(base, base + 1 + i as u32, base + 1 + (i as u32 + 1) % 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grains_settle_scatter_freeze_and_fade() {
        let mut sand = Sand::default();
        let size = vec2(410.0, 100.0);
        let mut note = [0.0; 12];
        note[7] = 1.0;
        let mut levels = [0.2; BANDS];
        let distance = |s: &Sand| s.grains.iter()
            .map(|g| towards_node((g.pos - Vec2::splat(0.5)) * vec2(2.0, 1.0), s.mode).length())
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
        sand.feed(Some((&levels, &note)), 0.02, size);
        assert!(distance(&sand) > settled * 1.5);
        let pos = sand.grains[0].pos;
        sand.feed(Some((&levels, &note)), 0.0, size);
        assert_eq!(sand.grains[0].pos, pos);
        note.swap(7, 4);
        for _ in 0..50 {
            sand.feed(Some((&levels, &note)), 0.02, size);
        }
        assert_eq!(sand.mode, 4);
        assert!(sand.grains.iter().all(|g| g.pos.min_elem() >= 0.0 && g.pos.max_elem() <= 1.0));
        for _ in 0..30 {
            sand.feed(None, 0.02, Vec2::ZERO);
        }
        assert!(!sand.active());
    }
}

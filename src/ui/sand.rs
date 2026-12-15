//! Sound sand. Two standing waves on a plate form a Chladni figure.
//! Grains drift to the still lines between the vibrating regions. A
//! kick scatters them, then the same notes bring back the same figure.
//! While the tempo is sure (`BeatInfo::locked`) the kicks are the beats of
//! the bar (`BeatInfo::hit`) and a new figure waits for every fourth.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, vec2};

use crate::audio::analysis::{BeatInfo, Needs, Pulse};
use super::scene::{Scene, Sound};
use super::draw::{Rng, glow};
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
    /// Lighter or darker than the scheme's colour there, -1..1.
    tone: f32,
    /// How much farther than most it hops: a few light grains, dust,
    /// lie scattered between the lines.
    loose: f32,
    /// Half the speck's long diagonal, as a unit direction and the share
    /// of it the short one has: an irregular rhombus.
    corner: Vec2,
    narrow: f32,
}

#[derive(Default)]
pub struct Sand {
    grains: Vec<Grain>,
    /// The beat heard, and the tempo and the beats of the bar, set by the
    /// visualizer before each feed (`Analysis::pulse`, `Analysis::rhythm`).
    pub beat: Pulse,
    pub rhythm: BeatInfo,
    rng: Rng,
    pitch: [f32; 12],
    mode: usize,
    held: f32,
    /// Seconds since the last kick.
    since_kick: f32,
    light: f32,
    treble: f32,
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

/// A step towards a node, along the local slope of the displacement, and
/// how far the plate there swings (0 on a node, up to 2).
/// The two horizontal frequencies differ slightly from the vertical
/// pair so the centre and the wings of a wide plate have distinct lobes.
fn towards_node(p: Vec2, mode: usize) -> (Vec2, f32) {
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
    (slope * (-displacement / (slope.length_sq() + 2.0)), displacement.abs())
}

impl Sand {
    pub fn active(&self) -> bool {
        !self.grains.is_empty()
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
        let locked = self.rhythm.locked;
        let kick = if locked { self.rhythm.hit } else { self.beat.struck };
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
            self.rhythm.struck && self.rhythm.count.is_multiple_of(4) && self.held >= 0.6
        } else if kick.is_some() {
            self.held >= 0.6
        } else {
            self.since_kick > 1.5 && self.held >= 1.5
        };
        if (!self.active() && score > 0.0) || (due && score > fit[self.mode] * 1.15 + 0.02)
        {
            self.mode = best;
            self.held = 0.0;
        }
        let highs = levels[2 * BANDS / 3..].iter().copied().fold(0.0, f32::max);
        self.treble = highs.max(self.treble - dt * 4.0);
        let energy = levels.iter().copied().fold(0.0, f32::max);
        self.light = (energy * 1.7).min(1.0).max(self.light - dt);
        if self.light == 0.0 || size.x < 8.0 || size.y < 8.0 {
            return;
        }

        let area = (size.y * 0.11).clamp(5.0, 11.0);
        let count = ((size.x * size.y / area) as usize).clamp(320, 8000);
        self.grains.truncate(count);
        while self.grains.len() < count {
            let origin = vec2(self.rng.unit(), self.rng.unit());
            self.grains.push(Grain {
                pos: origin,
                origin,
                velocity: Vec2::ZERO,
                phase: self.rng.unit() * TAU,
                size: self.rng.between(0.45, 1.0),
                tone: self.rng.between(-1.0, 1.0),
                loose: 1.0 + 7.0 * self.rng.unit().powi(2),
                corner: Vec2::angled(self.rng.unit() * TAU),
                narrow: self.rng.between(0.5, 0.95),
            });
        }
        // A wide, shallow plate has more lobes along its long axis.
        let aspect = size.x / size.y;
        let cells = vec2((aspect / 2.05).max(1.0), 1.0);
        let scale = vec2(1.0 / aspect, 1.0);
        let rate = 10.0 - 7.0 * self.beat.kick;
        let drag = (-dt * 10.0).exp();
        // A weak restoring force keeps grains spread across the plate
        // after many mode changes instead of collecting at crossings.
        let restore = 1.0 - (-dt * 0.45).exp();
        // The plate tosses the grains where it swings: those on a still
        // line lie, those off it hop at random, the more the louder, so a
        // line has a loose fringe and strays instead of a neat edge.
        let toss = (0.5 + 1.5 * self.light + 0.9 * self.treble) * dt.sqrt();
        for g in &mut self.grains {
            if let Some(strength) = kick {
                let angle = self.rng.unit() * TAU;
                g.velocity = Vec2::angled(angle) * (strength * self.rng.between(0.4, 2.4));
            }
            let (pull, swing) = towards_node((g.pos - Vec2::splat(0.5)) * cells, self.mode);
            // Heavier grains settle faster and hop less.
            let settle = 1.0 - (-dt * rate * (0.5 + 0.7 * g.size)).exp();
            let hop = toss * (0.45 + 2.6 * swing.min(1.0)) * (1.5 - g.size) * g.loose
                * (self.rng.unit() + self.rng.unit() - 1.0).abs();
            g.velocity += Vec2::angled(self.rng.unit() * TAU) * hop;
            g.pos += pull / cells * settle + (g.origin - g.pos) * restore
                + g.velocity * ((1.0 - drag) / 10.0) * scale;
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
        let dark = colours.is_dark();
        let shade = if dark { Color32::BLACK } else { Color32::WHITE };
        for g in &self.grains {
            let at = rect.min + g.pos * rect.size();
            let flash = ((self.time * 9.0 + g.phase).sin() - 0.85).max(0.0) * 6.0 * self.treble;
            // Each grain its own shade, as real sand is.
            let base = colours.at(g.size, g.pos.x);
            let peak = colours.peak(g.pos.x);
            let colour = if g.tone < 0.0 {
                base.lerp_to_gamma(shade, -0.45 * g.tone)
            } else {
                base.lerp_to_gamma(peak, 0.5 * g.tone)
            };
            let colour = if flash > 0.0 { colour.lerp_to_gamma(peak, flash.min(1.0)) } else { colour };
            // Opaque specks: a heap stays the colour of sand, only a
            // glint is added to the ground.
            let ink = colour.gamma_multiply(self.light * (0.8 + 0.2 * g.size));
            let ink = if flash > 0.0 { glow(ink, 1.0, dark) } else { ink };
            let r = scale * (0.75 + 0.55 * g.size + 0.5 * flash);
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
        self.beat = sound.pulse();
        self.rhythm = sound.rhythm();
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
    use crate::audio::analysis::Driven;

    impl Driven<Sand> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], &[f32; 12])>, dt: f32, size: Vec2) {
            if dt > 0.0 {
                self.scene.beat = self.driver.hear(heard.map(|h| h.0), dt, 0).0;
            } else {
                self.scene.beat.struck = None;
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
            .map(|g| towards_node((g.pos - Vec2::splat(0.5)) * vec2(2.0, 1.0), s.mode).0.length())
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
            locked: true,
            struck,
            count,
            hit: struck.then_some(0.8),
            ..BeatInfo::default()
        };
        for count in 1..=3 {
            for _ in 0..20 {
                sand.scene.rhythm = locked(count, false);
                sand.feed(Some((&levels, &note)), 0.02, size);
            }
            sand.scene.rhythm = locked(count, true);
            sand.feed(Some((&levels, &note)), 0.02, size);
            assert_eq!((sand.mode, sand.since_kick), (7, 0.0), "{count}");
        }
        sand.scene.rhythm = locked(4, true);
        sand.feed(Some((&levels, &note)), 0.02, size);
        assert_eq!(sand.mode, 4);
        sand.scene.rhythm = BeatInfo::default();
        for _ in 0..30 {
            sand.feed(None, 0.02, Vec2::ZERO);
        }
        assert!(!sand.active());
    }
}

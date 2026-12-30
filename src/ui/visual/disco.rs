//! Disco: a mirror ball over a dance floor lit from below, the floor's
//! tiles the spectrum (the bass on the left, lit from the front row back as
//! high as the band is loud). The ball turns; its mirrors show the room's
//! lamps in patches, glint as one catches a spotlight, and throw rays into
//! the haze and spots of light that slide over the wall and the floor.
//! Lamps on a truss light up with their bands, swing with the tempo and
//! take another pose every few beats. A beat flares the ball, runs over the
//! floor from the middle as a wave of light, flips the tiles' chequers and
//! shakes glitter down. Now and then the lamps go down and the ball shines
//! alone. Paused, it all stands; stopped, the lights go out.
//!
//! The room has colours of its own; the lights' are the palette's
//! (`palette::visual_for`).

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, lerp, quad, ribbon, smoothstep, spot};
use super::scene::{Scene, Sound};
use super::season::{Loose, Place, Season, Step, needs, rgb};
use crate::audio::analysis::Needs;
use crate::palette::{self, VisualPalette};

/// The tiles and the lamps light up and go dim in about so many seconds.
const SPEEDS: (f32, f32) = (0.03, 0.26);
/// The ball shines alone for `SOLO_S`.
const SOLO_S: f32 = 9.0;
/// The ball's middle and radius, shares of the height; how far it is seen
/// from below.
const BALL: f32 = 0.4;
const RADIUS: f32 = 0.29;
const TILT: f32 = -0.2;
/// Turns a second in the quiet, more at the loudest, more on a beat.
const TURN: f32 = 0.05;
const TURN_LOUD: f32 = 0.05;
const TURN_KICK: f32 = 0.09;
/// The floor: its far edge and the line it vanishes at, shares of the
/// height; its rows; a tile's width at the front, in points; how much wider
/// than the display the spectrum lies along its front.
const FLOOR: f32 = 0.63;
const VANISH: f32 = 0.02;
const ROWS: usize = 5;
const TILE: f32 = 27.0;
const SPREAD: f32 = 1.2;
/// A beat's wave over the floor: widths a second, how wide.
const WAVE_SPEED: f32 = 0.95;
const WAVE_WIDE: f32 = 0.055;
/// The lamps take another of `POSES` after so many beats, in `POSE_S`.
const POSE_BEATS: u32 = 8;
const POSES: u32 = 5;
const POSE_S: f32 = 0.45;
/// How far from the ball the two white lamps on it are, in heights.
const PINS: f32 = 1.15;
/// The rays out of the ball; the rows of spots on the wall, those in a row
/// all the way round, how far the wall is behind the ball, in heights.
const RAYS: usize = 30;
const SPOT_ROWS: usize = 9;
const SPOTS: usize = 34;
const WALL: f32 = 1.35;
/// At most so much glitter in the air.
const GLITTER: usize = 130;

const NIGHT: Color32 = rgb(0x0b0720);
const GLASS: Color32 = rgb(0x120c2c);
const METAL: Color32 = rgb(0x2a2450);
const WHITE: Color32 = rgb(0xf6f2ff);

/// The spotlights the mirrors glint in, as directions from the ball.
const LIGHTS: [[f32; 3]; 5] = [
    [-0.62, 0.55, 0.56],
    [0.62, 0.55, 0.56],
    [-0.93, -0.12, 0.35],
    [0.93, -0.12, 0.35],
    [0.12, -0.5, 0.86],
];

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The point of a ball of radius 1 at `lat` and `lon`, seen a little from
/// below: x to the right, y up, z to the eye.
fn on_ball(lat: f32, lon: f32) -> [f32; 3] {
    let (x, y, z) = (lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos());
    let (sin, cos) = TILT.sin_cos();
    [x, y * cos - z * sin, y * sin + z * cos]
}

/// A mirror of the ball, facing the eye.
struct Mirror {
    middle: [f32; 3],
    corners: [[f32; 3]; 4],
    /// Its own chance, 0 to 1, the same as it turns.
    own: f32,
}

/// The mirrors seen of a ball of `rows` of them, turned by `spin`.
fn mirrors(rows: usize, spin: f32) -> Vec<Mirror> {
    const GAP: f32 = 0.45;
    let mut all = Vec::with_capacity(rows * rows);
    let tall = PI / rows as f32;
    for i in 0..rows {
        let lat = (i as f32 + 0.5) * tall - PI / 2.0;
        let many = ((2 * rows) as f32 * lat.cos()).round().max(4.0) as usize;
        let wide = TAU / many as f32;
        for k in 0..many {
            let lon = spin + wide * k as f32;
            let middle = on_ball(lat, lon);
            if middle[2] < 0.03 {
                continue;
            }
            let (a, b) = (GAP * tall, GAP * wide);
            all.push(Mirror {
                middle,
                corners: [
                    on_ball(lat + a, lon - b),
                    on_ball(lat + a, lon + b),
                    on_ball(lat - a, lon + b),
                    on_ball(lat - a, lon - b),
                ],
                own: Rng::of((i * 131 + k) as u64 + 7).unit(),
            });
        }
    }
    all
}

pub struct Disco {
    pub season: Season,
    /// How far the ball has turned.
    spin: f32,
    /// The beats' waves over the floor: how far from the middle they are
    /// (shares of the width) and how strong.
    waves: Vec<(f32, f32)>,
    /// The beats so far, the lamps' pose and the one before it, and how
    /// long ago they changed.
    beats: u32,
    pose: u32,
    before: u32,
    pose_age: f32,
    glitter: Vec<Loose>,
}

impl Default for Disco {
    fn default() -> Self {
        Self::new()
    }
}

impl Disco {
    pub fn new() -> Disco {
        Disco {
            season: Season::new(SOLO_S),
            spin: 0.0,
            waves: Vec::new(),
            beats: 0,
            pose: 0,
            before: 0,
            pose_age: POSE_S,
            glitter: Vec::new(),
        }
    }

    /// Moves on as `hear` does, by levels given.
    #[cfg(test)]
    fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        let step = self.season.feed(levels, moved, dt, SPEEDS);
        self.dance(step, size);
    }

    fn dance(&mut self, step: Option<Step>, size: Vec2) {
        let Some(step) = step else { return };
        let dt = step.dt;
        let turn = TURN + TURN_LOUD * self.season.overall() + TURN_KICK * self.season.beat.kick();
        self.spin = (self.spin + TAU * turn * self.season.lit * dt) % TAU;
        for wave in &mut self.waves {
            wave.0 += WAVE_SPEED * dt;
        }
        self.waves.retain(|w| w.0 < 1.0);
        self.pose_age += dt;
        let place = Place::of(Rect::from_min_size(Pos2::ZERO, size));
        if let Some(strength) = step.struck {
            let strength = strength.min(1.0);
            self.waves.push((0.0, strength));
            self.beats = self.beats.wrapping_add(1);
            if self.beats.is_multiple_of(POSE_BEATS) {
                self.before = self.pose;
                self.pose = (self.pose + 1) % POSES;
                self.pose_age = 0.0;
            }
            let wide = (size.x / (760.0 * place.s)).clamp(0.1, 3.0);
            for _ in 0..(strength * 6.0 * wide) as usize {
                if self.glitter.len() >= GLITTER {
                    break;
                }
                let rng = &mut self.season.rng;
                let u = rng.unit();
                let r = rng.between(0.9, 1.7);
                self.glitter.push(Loose::off(pos2(u * size.x, -3.0 * place.s), u, r, rng));
            }
        }
        for g in &mut self.glitter {
            g.blow(dt, place.s, 0.0, 21.0);
        }
        self.glitter.retain(|g| g.at.y < size.y);
    }

    /// How far the ball shines alone, 0 to 1.
    fn solo(&self) -> f32 {
        self.season.guest.map_or(0.0, |(age, _)| {
            smoothstep(age / 0.8) * smoothstep((SOLO_S - age) / 1.2)
        })
    }

    /// How far the lamp at `u` across, the `i`th, is turned to the right.
    fn aim(&self, i: usize, u: f32) -> f32 {
        let beat = &self.season.beat;
        // From side to side with the beats of the bar, else slowly.
        let swing = if beat.locked() {
            let r = &beat.rhythm;
            (PI * ((r.count % 2) as f32 + r.phase.clamp(0.0, 1.0))).cos()
        } else {
            (self.season.time * 1.8).sin()
        };
        let out = 2.0 * u - 1.0;
        let odd = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
        let at = |pose: u32| match pose {
            0 => 0.5 * swing,
            1 => 0.75 * out + 0.14 * swing * odd,
            2 => 0.5 * odd * swing,
            3 => 0.6 * (self.season.time * 1.5 + 9.0 * u).sin(),
            _ => -0.65 * out.signum() * (0.35 + 0.65 * swing.abs()),
        };
        lerp(at(self.before), at(self.pose), smoothstep(self.pose_age / POSE_S))
    }

    pub fn active(&self) -> bool {
        self.season.active() || !self.waves.is_empty() || !self.glitter.is_empty()
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let place = Place::of(rect);
        let view = View {
            scene: self,
            season: &self.season,
            place,
            colours: palette::visual_for(crate::settings::Visual::Disco),
            ball: pos2(0.5 * place.size.x, BALL * place.size.y),
            r: (RADIUS * place.size.y).min(0.3 * place.size.x),
            kick: self.season.beat.kick() * self.season.lit,
            solo: self.solo(),
        };
        let mut mesh = Mesh::default();
        view.room(&mut mesh);
        view.floor(&mut mesh);
        view.spots(&mut mesh);
        view.lamps(&mut mesh);
        view.rays(&mut mesh, false);
        view.balls(&mut mesh);
        view.rays(&mut mesh, true);
        view.glitter(&mut mesh);
        painter.add(mesh);
    }
}

struct View<'a> {
    scene: &'a Disco,
    season: &'a Season,
    place: Place,
    colours: VisualPalette,
    /// The great ball's middle and radius, in points of the display.
    ball: Pos2,
    r: f32,
    kick: f32,
    solo: f32,
}

impl View<'_> {
    /// The dark room: its wall, and the light in the haze.
    fn room(&self, mesh: &mut Mesh) {
        let (w, h) = (self.place.size.x, self.place.size.y);
        self.place.sky(
            mesh,
            &[(0.0, NIGHT), (0.4, rgb(0x1a1044)), (FLOOR, rgb(0x2c1658)), (1.01, NIGHT)],
        );
        // Each part of the haze in the light of its bands.
        for i in 0..9 {
            let u = (i as f32 + 0.5) / 9.0;
            let light = self.season.lit * (0.07 + 0.34 * self.season.level(u)) * (1.0 - 0.7 * self.solo);
            let at = pos2(u * w, 0.6 * h);
            ellipse(mesh, self.place.to(at), vec2(0.13 * w, 0.52 * h), glow(self.colours.at(1.0, u), light));
        }
        let light = self.season.lit * (0.16 + 0.24 * self.kick + 0.14 * self.solo);
        ellipse(mesh, self.place.to(self.ball), vec2(4.2, 2.3) * self.r, glow(self.colours.at(1.0, 0.5), light));
    }

    /// Where the floor's point `x` along its front is at the depth `z` (1:
    /// the front).
    fn lying(&self, x: f32, z: f32) -> Pos2 {
        let (w, h) = (self.place.size.x, self.place.size.y);
        self.place.to(pos2(0.5 * w + x / z, h * (VANISH + (1.0 - VANISH) / z)))
    }

    /// The tiles, their columns the bands.
    fn floor(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let lit = self.season.lit * (1.0 - 0.55 * self.solo);
        let far = (1.0 - VANISH) / (FLOOR - VANISH);
        let tile = (TILE * s).max(w / 60.0);
        let half = (0.5 * w * far / tile).ceil() as i32;
        let depth = (far - 1.0) / ROWS as f32;
        for col in -half..half {
            let x = (col as f32 + 0.5) * tile;
            let u = (0.5 + x / (w * SPREAD)).clamp(0.0, 1.0);
            let (level, note) = (self.season.level(u), self.season.note(u));
            for row in 0..ROWS {
                let z = 1.0 + depth * (row as f32 + 0.5);
                if x.abs() - tile > 0.5 * w * (z + depth) {
                    continue;
                }
                let full = smoothstep(1.5 * level * ROWS as f32 - row as f32 + 0.2);
                let off = (x / (z * w)).abs();
                let wave: f32 = self
                    .scene
                    .waves
                    .iter()
                    .map(|&(at, strength)| {
                        let d = (off - at) / WAVE_WIDE;
                        strength * (-d * d).exp() * (1.0 - 0.8 * at)
                    })
                    .sum();
                let odd = (col + row as i32 + self.scene.beats as i32).rem_euclid(2) == 0;
                let idle = if odd { 0.2 } else { 0.07 };
                let light = lit * (idle + 0.6 * full + 0.45 * wave + 0.3 * note * full).min(1.0);
                let c = GLASS.lerp_to_gamma(self.colours.at(0.25 + 0.75 * light, u), light.sqrt());
                let c = c.lerp_to_gamma(self.colours.peak(u), 0.55 * (light - 0.55).max(0.0));
                let (gap, deep) = (0.45 * tile, 0.44 * depth);
                let corners = [
                    self.lying(x - gap, z + deep),
                    self.lying(x + gap, z + deep),
                    self.lying(x + gap, z - deep),
                    self.lying(x - gap, z - deep),
                ];
                // Brighter over the lamp under it.
                let edge = c.lerp_to_gamma(NIGHT, 0.42);
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(self.lying(x, z), c);
                for p in corners {
                    mesh.colored_vertex(p, edge);
                }
                for k in 0..4 {
                    mesh.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 4);
                }
                if light > 0.3 {
                    let radii = vec2(0.85 * tile, 0.13 * h) / z;
                    ellipse(mesh, self.lying(x, z), radii, glow(c, 0.3 * (light - 0.3)));
                }
            }
        }
        // The floor's far edge, where the wall's foot is lit.
        let line = [self.place.to(pos2(0.0, FLOOR * h)), self.place.to(pos2(w, FLOOR * h))];
        ribbon(mesh, &line, |_| 2.2 * s, |_, _| glow(self.colours.at(1.0, 0.5), 0.35 * lit), true);
        // The ball in its polish.
        let at = self.place.to(pos2(self.ball.x, 0.86 * h));
        let shine = self.season.lit * (0.16 + 0.3 * self.kick + 0.25 * self.solo);
        ellipse(mesh, at, vec2(1.5 * self.r, 0.13 * h), glow(WHITE, shine));
    }

    /// The spots the mirrors throw on the wall, those too low for it on
    /// the floor.
    fn spots(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let wall = WALL * h;
        let foot = FLOOR * h;
        for row in 0..SPOT_ROWS {
            let rise = lerp(-0.62, 0.34, row as f32 / (SPOT_ROWS - 1) as f32) * h / wall;
            for k in 0..SPOTS {
                let own = Rng::of((row * 71 + k) as u64 + 300).unit();
                let a = self.scene.spin + TAU * (k as f32 + 0.5 * (row % 2) as f32 + 0.3 * own) / SPOTS as f32;
                // Away from the eye, to the wall.
                let back = a.cos();
                if back < 0.12 {
                    continue;
                }
                let mut at = pos2(self.ball.x - wall * a.tan(), self.ball.y - rise * wall / back);
                let mut size = vec2(lerp(1.0, 1.9, 1.0 - back), 1.0) * s * lerp(1.7, 2.9, own);
                if at.y > foot {
                    // It meets the floor on its way.
                    let way = (foot - self.ball.y) / (at.y - self.ball.y);
                    let near = 1.0 - way;
                    let y = foot + (h - foot) * near * 1.25;
                    at = pos2(self.ball.x + (at.x - self.ball.x) * (way + 0.35 * near), y);
                    size = vec2(1.45 * size.x, 0.55 * size.y);
                }
                if !(-6.0 * s..w + 6.0 * s).contains(&at.x) || !(-4.0 * s..h + 4.0 * s).contains(&at.y) {
                    continue;
                }
                let u = at.x / w;
                let light = 0.34 + 0.75 * self.season.level(u) + 0.3 * self.kick + 0.2 * self.solo;
                let light = self.season.lit * light * lerp(0.55, 1.0, own) * smoothstep(back / 0.35);
                let c = self.colours.at(1.0, u).lerp_to_gamma(WHITE, 0.3 + 0.55 * self.solo);
                self.patch(mesh, self.place.to(at), size, glow(c, light.min(0.95)));
            }
        }
    }

    /// A spot of light, even in the middle, soft at its edge.
    fn patch(&self, mesh: &mut Mesh, at: Pos2, half: Vec2, c: Color32) {
        const SIDES: u32 = 10;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(at, c);
        for i in 0..SIDES {
            let way = Vec2::angled(TAU * i as f32 / SIDES as f32) * half;
            mesh.colored_vertex(at + 0.62 * way, c);
            mesh.colored_vertex(at + 1.25 * way, Color32::TRANSPARENT);
            let (a, b) = (base + 1 + 2 * i, base + 1 + 2 * ((i + 1) % SIDES));
            mesh.add_triangle(base, a, b);
            mesh.add_triangle(a, a + 1, b + 1);
            mesh.add_triangle(a, b + 1, b);
        }
    }

    /// A beam from `from` to `to`, `halves` its half widths there, going
    /// out on its way.
    fn beam(&self, mesh: &mut Mesh, from: Pos2, to: Pos2, halves: (f32, f32), c: Color32) {
        const STEPS: usize = 5;
        let line: Vec<Pos2> = (0..=STEPS).map(|i| from.lerp(to, i as f32 / STEPS as f32)).collect();
        let along = |i: usize| i as f32 / STEPS as f32;
        ribbon(
            mesh,
            &line,
            |i| lerp(halves.0, halves.1, along(i)),
            |i, _| glow(c, (1.0 - along(i)).powf(1.3)),
            true,
        );
    }

    /// The truss, the lamps on it and their beams.
    fn lamps(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let lit = self.season.lit;
        for y in [1.2, 5.2] {
            let line = [self.place.to(pos2(0.0, y * s)), self.place.to(pos2(w, y * s))];
            ribbon(mesh, &line, |_| 0.55 * s, |_, _| METAL, false);
        }
        let braces = ((w / (9.0 * s)) as usize).clamp(2, 200);
        let line: Vec<Pos2> = (0..=braces)
            .map(|i| {
                let y = if i % 2 == 0 { 1.2 } else { 5.2 };
                self.place.to(pos2(w * i as f32 / braces as f32, y * s))
            })
            .collect();
        ribbon(mesh, &line, |_| 0.3 * s, |_, _| METAL.gamma_multiply(0.8), false);

        // Two white ones on the ball.
        for side in [-1.0, 1.0] {
            let from = pos2(self.ball.x + side * PINS * h, 6.5 * s);
            let way = (self.ball - from).normalized();
            let light = lit * (0.3 + 0.3 * self.kick + 0.3 * self.solo);
            let to = self.ball - way * 0.5 * self.r;
            self.beam(mesh, self.place.to(from), self.place.to(to + way * 0.9 * h), (0.9 * s, 1.5 * self.r), glow(WHITE, light));
            self.lamp(mesh, from, way, WHITE, light + 0.4 * lit);
        }
        let many = ((w / (52.0 * s)) as usize).clamp(2, 40);
        for i in 0..many {
            let u = (i as f32 + 0.5) / many as f32;
            let from = pos2(u * w, 6.5 * s);
            // Clear of the ball and of the white ones.
            let off = (from.x - self.ball.x).abs();
            if off < 1.3 * self.r || (off - PINS * h).abs() < 9.0 * s {
                continue;
            }
            let (level, note) = (self.season.level(u), self.season.note(u));
            let light = lit * (0.16 + 0.95 * level + 0.3 * note + 0.12 * self.kick).min(1.0) * (1.0 - 0.9 * self.solo);
            let turn = self.scene.aim(i, u);
            let way = vec2(turn.sin(), turn.cos());
            let c = self.colours.at(1.0, u);
            let long = (0.88 * h - from.y) / way.y.max(0.3);
            let to = from + way * long;
            self.beam(mesh, self.place.to(from), self.place.to(to + way * 0.35 * h), (1.1 * s, 13.0 * s), glow(c, 0.75 * light));
            self.beam(mesh, self.place.to(from), self.place.to(to), (0.6 * s, 4.5 * s), glow(self.colours.peak(u), 0.4 * light));
            ellipse(mesh, self.place.to(to), vec2(17.0, 4.5) * s, glow(c, 0.6 * light));
            self.lamp(mesh, from, way, c, light);
        }
    }

    /// A lamp's can and its lens, lit.
    fn lamp(&self, mesh: &mut Mesh, at: Pos2, way: Vec2, c: Color32, light: f32) {
        let s = self.place.s;
        let across = way.rot90();
        let p = |x: f32, y: f32| self.place.to(at + (way * y + across * x) * s);
        quad(mesh, [p(-1.7, -3.4), p(1.7, -3.4), p(2.3, 0.6), p(-2.3, 0.6)], [METAL, METAL, NIGHT, NIGHT]);
        let lens = NIGHT.lerp_to_gamma(c.lerp_to_gamma(WHITE, 0.6), light.min(1.0));
        blob(mesh, p(0.0, 0.7), vec2(2.1, 0.9) * s, across.angle(), lens);
        spot(mesh, p(0.0, 0.8), (3.0 + 5.0 * light) * s, glow(c, 0.8 * light));
    }

    /// The rays the ball throws, those to the eye (`near`) or away from it.
    fn rays(&self, mesh: &mut Mesh, near: bool) {
        let h = self.place.size.y;
        let mut rng = Rng::of(77);
        for i in 0..RAYS {
            let a = self.scene.spin + TAU * (i as f32 + 0.7 * rng.unit()) / RAYS as f32;
            let rise = rng.between(-0.42, 0.42);
            let own = rng.between(0.45, 1.0);
            let way = [rise.cos() * a.sin(), rise.sin(), rise.cos() * a.cos()];
            if (way[2] > 0.0) != near {
                continue;
            }
            let flat = vec2(way[0], -way[1]);
            // Straight at the eye or away it is no ray.
            let seen = smoothstep((flat.length() - 0.25) / 0.4);
            let from = self.ball + flat * self.r;
            let to = self.ball + flat * 3.9 * h;
            let u = (self.ball.x + flat.x * 2.0 * h) / self.place.size.x;
            let light = 0.2 + 0.55 * self.season.overall() + 0.4 * self.kick + 0.25 * self.solo;
            let light = self.season.lit * light * own * seen * if near { 1.0 } else { 0.7 };
            let c = self.colours.at(1.0, u.clamp(0.0, 1.0)).lerp_to_gamma(WHITE, 0.2 + 0.6 * self.solo);
            self.beam(mesh, self.place.to(from), self.place.to(to), (0.035 * self.r, 0.075 * h), glow(c, light));
        }
    }

    /// The great ball, and in a wide display a small one either side.
    fn balls(&self, mesh: &mut Mesh) {
        let (w, h) = (self.place.size.x, self.place.size.y);
        if w > 5.0 * h {
            for (u, way) in [(0.19, -1.0), (0.81, 1.0)] {
                self.one(mesh, pos2(u * w, 0.28 * h), 0.4 * self.r, 1.4 * way * self.scene.spin);
            }
        }
        self.one(mesh, self.ball, self.r, self.scene.spin);
    }

    /// A ball at `at` of the radius `r`, turned by `spin`.
    fn one(&self, mesh: &mut Mesh, at: Pos2, r: f32, spin: f32) {
        let s = self.place.s;
        let lit = self.season.lit;
        // The rod it hangs by, its cap.
        let rod = [self.place.to(pos2(at.x, 0.0)), self.place.to(pos2(at.x, at.y - r))];
        ribbon(mesh, &rod, |_| 0.03 * r, |_, _| rgb(0x6a62a0), false);
        blob(mesh, self.place.to(pos2(at.x, at.y - 1.01 * r)), vec2(0.17, 0.07) * r, 0.0, rgb(0x6a62a0));
        let halo = lit * (0.22 + 0.35 * self.kick + 0.15 * self.solo);
        ellipse(mesh, self.place.to(at), Vec2::splat(1.75 * r), glow(self.colours.at(1.0, at.x / self.place.size.x), halo));
        blob(mesh, self.place.to(at), Vec2::splat(0.99 * r), 0.0, rgb(0x0c0820));

        let rows = ((r / (1.75 * s.max(0.5))) as usize).clamp(6, 19);
        let mut glints = Vec::new();
        let flat = |p: [f32; 3]| self.place.to(at + vec2(p[0], -p[1]) * r);
        for mirror in mirrors(rows, spin) {
            // Each is set a little askew.
            let own = mirror.own;
            let askew = 0.16 * vec2((own * 91.0).sin(), (own * 57.0).cos());
            let [x, y, z] = mirror.middle;
            let (x, y) = (x + askew.x, y + askew.y);
            let long = (x * x + y * y + z * z).sqrt();
            let n = [x / long, y / long, z / long];
            // What of the room it shows.
            let to = [2.0 * n[2] * n[0], 2.0 * n[2] * n[1], 2.0 * n[2] * n[2] - 1.0];
            let u = 0.5 + 0.5 * to[0];
            let pattern = 0.5 + 0.5 * (6.1 * to[0] + 1.3).sin() * (4.7 * to[1] - 2.3 * to[2] + 0.6).sin();
            let shows = (0.62 * pattern + 0.5 * own - 0.08).clamp(0.0, 1.0);
            let level = self.season.level(u);
            let hue = self.colours.at(0.55 + 0.45 * shows, u);
            let steel = rgb(0x1c1640).lerp_to_gamma(rgb(0x8c86c4), shows * shows);
            let tint = lit * (0.42 + 0.75 * level) * lerp(0.45, 1.0, shows);
            let mut c = steel.lerp_to_gamma(hue, tint.min(0.9));
            // The room is darker about its edge, brighter above.
            let round = lerp(0.42, 1.0, mirror.middle[2].sqrt()) * lerp(0.75, 1.1, 0.5 + 0.5 * mirror.middle[1]).min(1.0);
            c = rgb(0x0c0820).lerp_to_gamma(c, round * lerp(0.5, 1.0, lit));
            // The spotlights in it.
            let nearest = LIGHTS.iter().map(|&l| dot(to, l)).fold(-1.0, f32::max);
            let near = smoothstep((nearest - 0.8) / 0.2);
            let struck = self.season.note(own) * smoothstep(((own * 37.0).fract() - 0.84) / 0.08);
            let white = lit * (0.8 * near * near + 0.75 * struck + 0.16 * self.kick * shows).min(1.0);
            c = c.lerp_to_gamma(self.colours.peak(u).lerp_to_gamma(Color32::WHITE, 0.5), white);
            let glint = smoothstep((nearest - 0.965) / 0.03).max(0.8 * struck);
            if glint > 0.05 {
                glints.push((flat(mirror.middle), glint, u));
            }
            quad(mesh, mirror.corners.map(flat), [c, c, c.lerp_to_gamma(NIGHT, 0.14), c.lerp_to_gamma(NIGHT, 0.22)]);
        }
        // The lamps' light round its edges, the bass's and the treble's.
        for (side, u) in [(-1.0, 0.12), (1.0, 0.88)] {
            let c = glow(self.colours.at(1.0, u), lit * (0.25 + 0.5 * self.season.level(u)));
            ellipse(mesh, self.place.to(at + vec2(0.62 * side * r, 0.1 * r)), vec2(0.42, 0.7) * r, c);
        }
        for (p, glint, u) in glints {
            let c = self.colours.peak(u).lerp_to_gamma(Color32::WHITE, 0.6);
            let long = r * lerp(0.2, 0.52, glint) * (1.0 + 0.6 * self.kick + 0.3 * self.solo);
            self.star(mesh, p, long, glow(c, lit * glint));
        }
    }

    /// A glint: a light with four rays, the level ones longer.
    fn star(&self, mesh: &mut Mesh, at: Pos2, long: f32, c: Color32) {
        spot(mesh, at, 0.42 * long, c);
        for way in [vec2(1.25, 0.0), vec2(0.0, 0.95)] {
            let thin = way.rot90().normalized() * (0.045 * long).max(0.3);
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(at, c);
            for p in [at - way * long, at - thin, at + way * long, at + thin] {
                mesh.colored_vertex(p, Color32::TRANSPARENT);
            }
            // The points fade out, the middle's sides stay lit.
            mesh.vertices[base as usize + 2].color = c;
            mesh.vertices[base as usize + 4].color = c;
            for k in 0..4 {
                mesh.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 4);
            }
        }
    }

    /// The glitter in the air, flashing as it tumbles.
    fn glitter(&self, mesh: &mut Mesh) {
        for g in &self.scene.glitter {
            let seen = g.seen();
            let r = g.size * self.place.s;
            let at = self.place.to(g.at);
            let (along, across) = (Vec2::angled(g.turn) * r, Vec2::angled(g.turn).rot90() * r * seen);
            let flash = smoothstep((seen - 0.95) / 0.05) * self.season.lit;
            let c = self.colours.at(0.45 + 0.5 * seen, g.place).lerp_to_gamma(WHITE, 0.75 * flash);
            let c = c.gamma_multiply(0.35 + 0.65 * self.season.lit);
            quad(mesh, [at - along - across, at + along - across, at + along + across, at - along + across], [c; 4]);
            if flash > 0.1 {
                self.star(mesh, at, 2.8 * r, glow(WHITE, 0.7 * flash));
            }
        }
    }
}

impl Scene for Disco {
    fn needs(&self, _size: Vec2) -> Needs {
        needs()
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let step = self.season.hear(sound, SPEEDS);
        self.dance(step, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Disco::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Disco::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::season::BANDS;
    use super::*;

    const SIZE: Vec2 = vec2(760.0, 89.0);

    #[test]
    fn the_mirrors_seen_face_the_eye_all_round_the_ball() {
        for rows in [6, 12, 19] {
            for spin in [0.0, 1.0, 5.9] {
                let all = mirrors(rows, spin);
                assert!(all.len() > rows * rows / 2, "{rows}: {}", all.len());
                for m in &all {
                    assert!(m.middle[2] > 0.0 && (dot(m.middle, m.middle) - 1.0).abs() < 1e-3);
                }
                for side in [-1.0, 1.0] {
                    assert!(all.iter().any(|m| m.middle[0] * side > 0.8));
                    assert!(all.iter().any(|m| m.middle[1] * side > 0.8));
                }
            }
        }
    }

    #[test]
    fn a_beat_sends_a_wave_and_glitter_and_the_lamps_change_their_pose() {
        let mut d = Disco::new();
        let loud = [0.7; BANDS];
        d.feed(Some(&loud), true, 0.02, SIZE);
        assert!(d.waves.is_empty() && d.glitter.is_empty());
        for beat in 1..=POSE_BEATS {
            d.season.beat.pulse.struck = Some(1.0);
            d.feed(Some(&loud), true, 0.02, SIZE);
            d.season.beat.pulse.struck = None;
            assert_eq!(d.pose, u32::from(beat == POSE_BEATS));
            assert!(!d.waves.is_empty() && !d.glitter.is_empty());
            for _ in 0..20 {
                d.feed(Some(&loud), true, 0.02, SIZE);
            }
            assert!(d.glitter.len() <= GLITTER);
        }
        // Paused it stands.
        let (spin, first) = (d.spin, d.glitter[0].at);
        d.feed(Some(&loud), false, 0.02, SIZE);
        assert_eq!((spin, first), (d.spin, d.glitter[0].at));
        // Stopped, it all goes out.
        for _ in 0..1500 {
            d.feed(None, true, 0.02, SIZE);
        }
        assert!(!d.active());
    }

    #[test]
    fn the_lamps_never_turn_up() {
        let mut d = Disco::new();
        for pose in 0..POSES {
            (d.before, d.pose) = (pose, (pose + 1) % POSES);
            for i in 0..40 {
                d.season.time = 0.3 * i as f32;
                d.pose_age = 0.02 * i as f32;
                assert!(d.aim(i, i as f32 / 39.0).abs() < 1.2);
            }
        }
    }
}

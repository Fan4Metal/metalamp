//! Summer meadow: tall grass and wild flowers under a noon sky, their
//! height the spectrum (the bass on the left). A note opens and lights the
//! flowers of its band and sends a butterfly up from them; a beat is a
//! gust from the left, which runs over the grass as a wave and carries
//! dandelion seeds off. Now and then a strong beat brings a balloon over
//! the hills. Paused, it all stands; stopped, the meadow sinks back.
//!
//! The meadow has colours of its own; the flowers' and the butterflies'
//! are the palette's (`palette::visual_for`).

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, lerp, quad, ribbon, smoothstep, spot};
use super::noise::{crag, noise};
use super::scene::{Scene, Sound};
use super::season::{Bloom, GROUPS, Loose, Place, Season, Step, disc, flower, leaf, needs, rgb, scale_of};
use crate::audio::analysis::Needs;
use crate::palette::{self, VisualPalette};

/// The meadow rises and sinks in about so many seconds.
const SPEEDS: (f32, f32) = (0.07, 0.4);
/// The balloon crosses in `GUEST_S`.
const GUEST_S: f32 = 26.0;
/// At most so many seeds and butterflies in the air; a butterfly flies for
/// `FLIGHT_S` and the next one starts `APART_S` after it at least.
const SEEDS: usize = 48;
const BUTTERFLIES: usize = 22;
const FLIGHT_S: f32 = 4.2;
const APART_S: f32 = 0.16;

const DEEP: Color32 = rgb(0x0b3a34);
const GRASS: Color32 = rgb(0x2c9a55);
const FRESH: Color32 = rgb(0x8be070);
const INK: Color32 = rgb(0x1c1c40);

const COSMOS: Bloom = Bloom { petals: 8, full: 0.92, notch: 0.1 };
const CORNFLOWER: Bloom = Bloom { petals: 9, full: 0.78, notch: 0.34 };
const DAISY: Bloom = Bloom { petals: 12, full: 0.72, notch: 0.02 };
const POPPY: Bloom = Bloom { petals: 4, full: 1.0, notch: 0.06 };

/// A flower's stem.
struct Stem {
    /// Its place across, for its band.
    u: f32,
    /// How near it stands, 0 to 1.
    near: f32,
    /// Its own share of the height.
    tall: f32,
    kind: u32,
    seed: u64,
}

/// The stems of a display of `size`, the far ones first: the same ones at
/// every start.
fn stems(size: Vec2) -> Vec<Stem> {
    let s = scale_of(size);
    let mut rng = Rng::of(606);
    let many = ((size.x / (11.5 * s)) as usize).clamp(3, 110);
    let mut all: Vec<Stem> = (0..many)
        .map(|i| Stem {
            u: (i as f32 + rng.between(0.15, 0.85)) / many as f32,
            near: ((i * 7) % 3) as f32 / 2.0,
            tall: rng.between(0.8, 1.06),
            kind: (rng.next() % 5) as u32,
            seed: 2000 + i as u64,
        })
        .collect();
    all.sort_by(|a, b| a.near.total_cmp(&b.near));
    all
}

/// A butterfly in the air, in points.
#[derive(Clone, Copy, Debug)]
struct Butterfly {
    at: Pos2,
    way: Vec2,
    age: f32,
    place: f32,
    seed: f32,
}

pub struct Summer {
    pub season: Season,
    seeds: Vec<Loose>,
    butterflies: Vec<Butterfly>,
    since: f32,
}

impl Default for Summer {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the head of a stem is, in points, and its foot.
fn head(season: &Season, stem: &Stem, size: Vec2) -> (Pos2, Pos2) {
    let h = size.y;
    let level = season.level(stem.u);
    let foot = pos2(stem.u * size.x, h * lerp(0.9, 1.04, stem.near));
    let tall = h * stem.tall * (lerp(0.2, 0.26, stem.near) + 0.6 * level);
    let bend = season.bend(stem.u);
    (foot, foot + vec2(bend * tall * 1.5, -tall * (1.0 - 0.6 * bend * bend)))
}

impl Summer {
    pub fn new() -> Summer {
        Summer { season: Season::new(GUEST_S), seeds: Vec::new(), butterflies: Vec::new(), since: 0.0 }
    }

    /// Moves on as `hear` does, by levels given.
    #[cfg(test)]
    fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        let step = self.season.feed(levels, moved, dt, SPEEDS);
        self.fly(step, size);
    }

    /// The seeds and the butterflies start and fly on.
    fn fly(&mut self, step: Option<Step>, size: Vec2) {
        let Some(step) = step else { return };
        let s = scale_of(size);
        let (w, h) = (size.x.max(1.0), size.y.max(1.0));
        let wide = (w / (760.0 * s)).clamp(0.1, 3.0);
        if let Some(strength) = step.struck {
            for _ in 0..(1.0 + 4.0 * strength * wide) as usize {
                if self.seeds.len() >= SEEDS {
                    break;
                }
                let rng = &mut self.season.rng;
                let u = rng.unit();
                let r = rng.between(1.6, 3.0);
                let low = rng.between(0.5, 0.85);
                let mut seed = Loose::off(pos2(u * w, h * low), u, r, rng);
                seed.spin *= 0.2;
                seed.way = vec2(20.0, -26.0) * s;
                self.seeds.push(seed);
            }
        }
        for p in &mut self.seeds {
            let gust = self.season.gust(p.at.x / w);
            p.blow(step.dt, s, 8.0 + self.season.wind(p.at.x / w), 1.5 - 26.0 * gust);
        }
        self.seeds.retain(|p| p.at.x < w + 8.0 * s && p.at.y > -8.0 * s && p.at.y < h + 4.0 && p.age < 9.0);

        self.since += step.dt;
        let strongest = step.started.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(&(group, _)) = strongest
            && self.since > APART_S
            && self.butterflies.len() < BUTTERFLIES
        {
            self.since = 0.0;
            // From the flower nearest to a place of the note's band.
            let u = (group as f32 + self.season.rng.unit()) / GROUPS as f32;
            let all = stems(size);
            if let Some(stem) = all.iter().min_by(|a, b| (a.u - u).abs().total_cmp(&(b.u - u).abs())) {
                let (_, at) = head(&self.season, stem, size);
                let rng = &mut self.season.rng;
                let way = vec2(rng.between(-20.0, 20.0), -30.0) * s;
                self.butterflies.push(Butterfly { at, way, age: 0.0, place: stem.u, seed: rng.unit() * 50.0 });
            }
        }
        for b in &mut self.butterflies {
            b.age += step.dt;
            let t = b.age * 1.1 + b.seed;
            // It flits about over the flowers, up if it is low.
            let up = if b.at.y > 0.45 * h { -22.0 } else { 14.0 };
            let wanted = vec2(
                70.0 * (noise(t, 61) - 0.5) + 0.35 * self.season.wind(b.at.x / w),
                up + 80.0 * (noise(t * 1.4, 62) - 0.5),
            ) * s;
            b.way += (wanted - b.way) * (1.0 - (-step.dt / 0.25).exp());
            b.at += b.way * step.dt;
            b.at.y = b.at.y.max(0.06 * h);
        }
        self.butterflies.retain(|b| b.age < FLIGHT_S);
    }

    pub fn active(&self) -> bool {
        self.season.active() || !self.seeds.is_empty() || !self.butterflies.is_empty()
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let view = View {
            scene: self,
            season: &self.season,
            place: Place::of(rect),
            colours: palette::visual_for(crate::settings::Visual::Summer),
        };
        let mut mesh = Mesh::default();
        view.noon(&mut mesh);
        view.balloon(&mut mesh);
        view.hills(&mut mesh);
        view.meadow(&mut mesh);
        view.air(&mut mesh);
        painter.add(mesh);
    }
}

struct View<'a> {
    scene: &'a Summer,
    season: &'a Season,
    place: Place,
    colours: VisualPalette,
}

impl View<'_> {
    /// The sky with the sun's haze and heaped clouds.
    fn noon(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        place.sky(
            mesh,
            &[(0.0, rgb(0x0f4aa8)), (0.45, rgb(0x2f86d6)), (0.75, rgb(0x86c8ee))],
        );
        let kick = self.season.beat.kick() * self.season.lit;
        let sun = place.to(pos2(0.8 * w, 0.08 * h));
        ellipse(mesh, sun, Vec2::splat(s * (70.0 + 14.0 * kick)), glow(rgb(0xd8f0ff), 0.24 + 0.12 * kick));
        ellipse(mesh, sun, Vec2::splat(15.0 * s), rgb(0xe8f8ff).gamma_multiply(0.8));
        blob(mesh, sun, Vec2::splat(6.0 * s), 0.0, rgb(0xfafeff));
        let mut rng = Rng::of(71);
        let clouds = ((w / (120.0 * s)) as usize).clamp(1, 20);
        for i in 0..clouds {
            let u = (i as f32 + rng.between(0.1, 0.9)) / clouds as f32 + 0.003 * self.season.time;
            let at = pos2(w * (u.rem_euclid(1.16) - 0.08), h * rng.between(0.24, 0.5));
            let big = rng.between(0.6, 1.15) * s;
            let puffs: Vec<(Vec2, f32)> = (0..9)
                .map(|k| {
                    let x = (k as f32 - 4.0) / 4.0;
                    let r = (1.0 - 0.55 * x * x) * rng.between(7.0, 12.0);
                    (vec2(30.0 * x + rng.between(-3.0, 3.0), -0.55 * r), r)
                })
                .collect();
            // Its shade below, its light above.
            for &(off, r) in &puffs {
                let c = rgb(0x8fb8e6).gamma_multiply(0.5);
                ellipse(mesh, place.to(at + (off + vec2(0.0, 2.5)) * big), vec2(1.7, 0.9) * r * big, c);
            }
            for &(off, r) in &puffs {
                let c = rgb(0xf4faff).gamma_multiply(0.62);
                ellipse(mesh, place.to(at + (off - vec2(0.0, 0.25 * r)) * big), vec2(1.35, 1.0) * r * big, c);
            }
        }
    }

    /// A balloon over the hills.
    fn balloon(&self, mesh: &mut Mesh) {
        /// Its outline from the top down: how far down, how wide.
        const SHAPE: [(f32, f32); 8] = [
            (-1.0, 0.0),
            (-0.93, 0.38),
            (-0.7, 0.74),
            (-0.3, 0.98),
            (0.1, 1.0),
            (0.5, 0.8),
            (0.9, 0.46),
            (1.15, 0.24),
        ];
        const GORES: usize = 8;
        let Some((t, way)) = self.season.guest_way() else { return };
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let r = 11.5 * s;
        let x = lerp(-2.0 * r, w + 2.0 * r, if way > 0.0 { t } else { 1.0 - t });
        let at = self.place.to(pos2(x, h * (0.3 + 0.05 * (t * 11.0).sin())));
        let edge = |k: usize| (std::f32::consts::PI * (k as f32 / GORES as f32 - 0.5)).sin();
        for k in 0..GORES {
            let c = match k % 4 {
                0 => self.colours.at(1.0, 0.1),
                2 => self.colours.at(1.0, 0.6),
                _ => rgb(0xfff4fa),
            };
            // Lit from the right.
            let c = c.lerp_to_gamma(INK, 0.34 * (1.0 - k as f32 / (GORES - 1) as f32));
            for pair in SHAPE.windows(2) {
                let p = |k: usize, (down, half): (f32, f32)| at + vec2(edge(k) * half, down) * r;
                let low = c.lerp_to_gamma(INK, 0.12 * (pair[1].0 + 1.0));
                quad(mesh, [p(k, pair[0]), p(k + 1, pair[0]), p(k + 1, pair[1]), p(k, pair[1])], [c, c, low, low]);
            }
        }
        for side in [-1.0, 1.0] {
            let rope = [at + vec2(0.22 * side, 1.15) * r, at + vec2(0.15 * side, 1.6) * r];
            ribbon(mesh, &rope, |_| 0.25 * s, |_, _| INK, false);
        }
        blob(mesh, at + vec2(0.0, 1.72 * r), vec2(0.2, 0.15) * r, 0.0, rgb(0x5a3448));
    }

    /// Hills far off, a lavender field, a line of trees.
    fn hills(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        let far = |x: f32| h * (0.7 - 0.2 * crag(x / (70.0 * s) + 3.0, 72) * noise(x / (170.0 * s), 73));
        place.land(mesh, far, h * 0.82, |_| (rgb(0x5a92cc), rgb(0x8cc0de)));
        let middle = |x: f32| h * (0.75 - 0.1 * noise(x / (120.0 * s) + 9.0, 74));
        place.land(mesh, middle, h * 0.9, |_| (rgb(0x3f9a8c), rgb(0x2c7f74)));
        let mut rng = Rng::of(75);
        let clumps = ((w / (24.0 * s)) as usize).min(120);
        for _ in 0..clumps {
            let x = rng.unit() * w;
            for _ in 0..3 {
                let r = s * rng.between(1.3, 2.7);
                let at = pos2(x + s * rng.between(-4.0, 4.0), 0.0);
                let c = rgb(0x1f6e68).lerp_to_gamma(rgb(0x48a284), rng.unit());
                blob(mesh, place.to(pos2(at.x, middle(at.x) - 0.4 * r)), vec2(1.2 * r, r), 0.0, c);
            }
        }
        // The lavender in its rows.
        let field = |x: f32| h * (0.81 - 0.05 * noise(x / (140.0 * s) + 4.0, 76));
        place.land(mesh, field, h * 0.95, |_| (rgb(0x8a78d8), rgb(0x4a4c9c)));
    }

    /// The grass and the flowers in it, a row before another.
    fn meadow(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let all = stems(self.place.size);
        for row in 0..3 {
            let near = row as f32 / 2.0;
            let foot = h * lerp(0.93, 1.05, near);
            if row == 0 {
                let top = |x: f32| foot - h * (0.07 + 0.02 * noise(x / (30.0 * s), 77));
                self.place.land(mesh, top, h + 1.0, |_| (GRASS.lerp_to_gamma(DEEP, 0.4), DEEP));
            }
            let blades = ((w / (4.6 * s)) as usize).min(420);
            let mut rng = Rng::of(80 + row);
            for i in 0..blades {
                let u = (i as f32 + rng.unit()) / blades as f32;
                let level = self.season.level(u);
                let tall = h * rng.between(0.13, 0.25) * (1.0 + 1.35 * level);
                let bend = 1.9 * self.season.bend(u) + rng.between(-0.28, 0.28);
                let root = pos2(u * w, foot);
                let at = |t: f32| self.place.to(root + vec2(bend * tall * t * t, -tall * t));
                let c = GRASS
                    .lerp_to_gamma(DEEP, 0.55 * near * rng.unit())
                    .lerp_to_gamma(FRESH, (0.5 * rng.unit() + 0.3 * level + 0.5 * self.season.gust(u)).min(0.9));
                let half = s * rng.between(0.6, 1.05);
                ribbon(
                    mesh,
                    &[at(0.0), at(0.55), at(1.0)],
                    |k| half * [1.0, 0.75, 0.08][k],
                    |k, _| [DEEP, c, c.lerp_to_gamma(FRESH, 0.3)][k],
                    false,
                );
            }
            for stem in all.iter().filter(|stem| (stem.near - near).abs() < 0.1) {
                self.bloom(mesh, stem);
            }
        }
    }

    /// A stem and its flower.
    fn bloom(&self, mesh: &mut Mesh, stem: &Stem) {
        let place = &self.place;
        let s = place.s;
        let mut rng = Rng::of(stem.seed);
        let (foot, top) = head(self.season, stem, place.size);
        let level = self.season.level(stem.u);
        let note = self.season.note(stem.u);
        let green = GRASS.lerp_to_gamma(FRESH, 0.25 + 0.2 * stem.near);
        let knee = pos2(foot.x + 0.25 * (top.x - foot.x), 0.5 * (foot.y + top.y));
        ribbon(
            mesh,
            &[place.to(foot), place.to(knee), place.to(top)],
            |k| s * [0.75, 0.6, 0.45][k],
            |k, _| [DEEP, green, green][k],
            false,
        );
        for side in [-1.0, 1.0] {
            let on = foot.lerp(knee, rng.between(0.7, 1.0));
            let angle = -1.57 + side * rng.between(0.6, 1.0);
            leaf(mesh, place.to(on + Vec2::angled(angle) * 4.2 * s), 4.4 * s, 0.9 * s, angle, green, GRASS);
        }
        let own = (stem.u + rng.between(-0.14, 0.14)).clamp(0.0, 1.0);
        let (c, pale) = (self.colours.at(1.0, own), self.colours.peak(own));
        let c = c.lerp_to_gamma(rgb(0x3a5a8a), 0.3 * (1.0 - self.season.lit));
        let open = 0.62 + 0.38 * smoothstep(1.7 * level + 0.5 * note);
        let r = s * rng.between(6.0, 7.8) * lerp(0.82, 1.0, stem.near) * open * (1.0 + 0.14 * note);
        let (turn, squash) = (rng.unit() * 6.3, rng.between(0.62, 0.95));
        let at = place.to(top);
        if note > 0.0 {
            ellipse(mesh, at, Vec2::splat(2.8 * r), glow(c, 0.5 * note));
        }
        let shade = INK.gamma_multiply(0.26);
        match stem.kind {
            0 => {
                // A lupin: its bells in rows, smaller to the top.
                let lean = self.season.bend(stem.u) * 0.8;
                for k in 0..8 {
                    let up = k as f32 / 7.0;
                    let half = r * lerp(0.44, 0.1, up);
                    let on = at + vec2(lean * 2.2 * r * up, r * (0.7 - 2.5 * up));
                    for side in [-1.0, 1.0, 0.0] {
                        let bell = c.lerp_to_gamma(pale, 0.12 + 0.3 * up + if side == 0.0 { 0.22 } else { 0.0 });
                        disc(mesh, on + vec2(side * half, 0.12 * r * side.abs()), r * lerp(0.26, 0.12, up), bell);
                    }
                }
            }
            1 => {
                ellipse(mesh, at + vec2(0.0, 0.2 * r), Vec2::splat(1.3 * r), shade);
                flower(mesh, at, r, turn, squash, CORNFLOWER, [c.lerp_to_gamma(INK, 0.45), c.lerp_to_gamma(pale, 0.2)]);
                disc(mesh, at, 0.2 * r, c.lerp_to_gamma(rgb(0x6a2a9a), 0.6));
            }
            2 => {
                ellipse(mesh, at + vec2(0.0, 0.2 * r), Vec2::splat(1.3 * r), shade);
                let white = rgb(0xffffff).lerp_to_gamma(c, 0.1);
                flower(mesh, at, 0.95 * r, turn, squash, DAISY, [white.lerp_to_gamma(c, 0.5), white]);
                disc(mesh, at, 0.27 * r, rgb(0xffa24a));
            }
            3 => {
                ellipse(mesh, at + vec2(0.0, 0.2 * r), Vec2::splat(1.3 * r), shade);
                let red = c.lerp_to_gamma(rgb(0xff3a50), 0.86);
                flower(mesh, at, 1.05 * r, turn, squash, POPPY, [red.lerp_to_gamma(INK, 0.42), red]);
                disc(mesh, at, 0.18 * r, INK);
            }
            _ => {
                ellipse(mesh, at + vec2(0.0, 0.2 * r), Vec2::splat(1.3 * r), shade);
                flower(mesh, at, 1.08 * r, turn, squash, COSMOS, [c.lerp_to_gamma(rgb(0x8a1060), 0.35), c.lerp_to_gamma(pale, 0.3)]);
                disc(mesh, at, 0.2 * r, rgb(0xffc890));
            }
        }
    }

    /// The seeds and the butterflies.
    fn air(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let s = place.s;
        for p in &self.scene.seeds {
            let fade = (p.age / 0.3).min(1.0) * (9.0 - p.age).clamp(0.0, 1.0);
            let c = rgb(0xffffff).gamma_multiply(0.85 * fade);
            let at = place.to(p.at);
            let r = p.size * s;
            let lean = 0.5 * p.turn.sin();
            let crown = at + Vec2::angled(-1.57 + lean) * 1.5 * r;
            ribbon(mesh, &[at, crown], |_| 0.13 * s, |_, _| c.gamma_multiply(0.45), false);
            for k in 0..5 {
                let ray = Vec2::angled(-1.57 + lean + 0.5 * (k as f32 - 2.0)) * r;
                ribbon(mesh, &[crown, crown + ray], |_| 0.1 * s, |k, _| c.gamma_multiply([0.3, 0.75][k]), false);
            }
            spot(mesh, crown + Vec2::angled(-1.57 + lean) * 0.5 * r, 0.9 * r, c.gamma_multiply(0.3));
            disc(mesh, at, 0.14 * r, rgb(0x6a4a5a).gamma_multiply(fade));
        }
        for b in &self.scene.butterflies {
            let fade = (b.age / 0.12).min(1.0) * ((FLIGHT_S - b.age) / 0.5).clamp(0.0, 1.0);
            self.butterfly(mesh, b, fade);
        }
    }

    fn butterfly(&self, mesh: &mut Mesh, b: &Butterfly, fade: f32) {
        let s = self.place.s;
        let at = self.place.to(b.at);
        // Its head up and to where it flies; the wings close and open.
        let angle = -1.57 + (0.03 * b.way.x / s.max(0.01)).clamp(-0.9, 0.9);
        let (along, across) = (Vec2::angled(angle), Vec2::angled(angle).rot90());
        let open = 0.25 + 0.75 * (b.age * 15.0 + b.seed).sin().abs();
        let c = self.colours.at(1.0, b.place).lerp_to_gamma(self.colours.peak(b.place), 0.25);
        let dark = c.lerp_to_gamma(INK, 0.5).gamma_multiply(fade);
        let light = c.gamma_multiply(fade);
        let pale = self.colours.peak(b.place).gamma_multiply(fade);
        for side in [-1.0, 1.0] {
            let out = |x: f32, y: f32| along * (y * s) + across * (side * x * open * s);
            let (fore, hind) = (out(3.6, 2.5), out(2.7, -2.0));
            for (wing, wide) in [(hind, 1.7), (fore, 2.0)] {
                let (long, angle) = (wing.length(), wing.angle());
                blob(mesh, at + 0.9 * wing, vec2(0.92 * long, wide * s), angle, dark);
                blob(mesh, at + 0.84 * wing, vec2(0.72 * long, 0.72 * wide * s), angle, light);
                disc(mesh, at + 1.35 * wing, 0.4 * s, pale);
            }
        }
        let ink = INK.gamma_multiply(fade);
        ribbon(mesh, &[at - along * 2.2 * s, at + along * 2.4 * s], |k| s * [0.25, 0.55][k], |_, _| ink, false);
    }
}

impl Scene for Summer {
    fn needs(&self, _size: Vec2) -> Needs {
        needs()
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let step = self.season.hear(sound, SPEEDS);
        self.fly(step, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Summer::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Summer::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::season::BANDS;
    use super::*;

    const SIZE: Vec2 = vec2(760.0, 89.0);

    #[test]
    fn the_flowers_rise_with_their_bands() {
        let mut n = Summer::new();
        let levels: Vec<f32> = (0..BANDS).map(|b| if b < BANDS / 2 { 1.0 } else { 0.3 }).collect();
        for _ in 0..60 {
            n.feed(Some(&levels), true, 0.02, SIZE);
        }
        for stem in stems(SIZE) {
            let (foot, top) = head(&n.season, &stem, SIZE);
            let tall = (foot.y - top.y) / SIZE.y;
            if stem.u < 0.45 {
                assert!(tall > 0.55, "{} {tall}", stem.u);
            } else if stem.u > 0.55 {
                assert!(tall < 0.4, "{} {tall}", stem.u);
            }
            assert!(top.y > 0.0);
        }
    }

    #[test]
    fn a_note_sends_a_butterfly_up_from_its_band() {
        let mut n = Summer::new();
        for _ in 0..20 {
            n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        }
        n.season.starts = (0..GROUPS).map(|g| if g == 6 { 0.9 } else { 0.0 }).collect();
        n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        let b = n.butterflies[0];
        assert!((b.at.x / SIZE.x - 6.5 / 12.0).abs() < 0.08, "{b:?}");
        for _ in 0..300 {
            n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        }
        assert!(n.butterflies.is_empty());
    }

    #[test]
    fn a_beat_carries_seeds_off_and_it_falls_asleep() {
        let mut n = Summer::new();
        n.season.beat.pulse.struck = Some(1.0);
        for _ in 0..100 {
            n.feed(Some(&[0.8; BANDS]), true, 0.02, SIZE);
            assert!(n.seeds.len() <= SEEDS);
        }
        assert!(n.seeds.len() > 10);
        n.season.beat.pulse.struck = None;
        for _ in 0..700 {
            n.feed(None, true, 0.02, SIZE);
        }
        assert!(!n.active());
    }

    #[test]
    fn stems_at_any_size() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 300.0), vec2(164.0, 36.0), SIZE, vec2(1600.0, 160.0)] {
            let all = stems(size);
            assert!(all.len() >= 3 && all.iter().all(|t| (0.0..=1.0).contains(&t.u)), "{size:?}");
        }
    }
}
